use std::{
    net::Ipv4Addr,
    path::Path,
    time::{Duration, Instant},
};

use anyhow::{Result, bail, ensure};
use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};
use russh_sftp::client::SftpSession;
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader},
    net::TcpListener,
    sync::oneshot,
    time::{sleep, timeout},
};
use uuid::Uuid;
use ztermy::{
    ssh::{Connection, Endpoint, clipboard, transfer},
    terminal::GridSize,
};

#[path = "latency.rs"]
mod latency;

async fn wait_line(input: &mut (impl AsyncBufRead + Unpin), marker: &str) -> Result<()> {
    timeout(Duration::from_secs(8), async {
        let mut line = String::new();
        loop {
            line.clear();
            ensure!(input.read_line(&mut line).await? != 0, "echo shell closed");
            if line.trim_end().ends_with(marker) {
                return Ok(());
            }
        }
    })
    .await?
}

async fn echo(shell: &mut BufReader<impl AsyncRead + AsyncWrite + Unpin>) -> Result<f64> {
    let start = Instant::now();
    shell.get_mut().write_all(b"probe\r").await?;
    wait_line(shell, "reply-probe").await?;
    Ok(start.elapsed().as_secs_f64() * 1000.)
}

fn echo_summary(times: &mut [f64]) -> String {
    times.sort_unstable_by(f64::total_cmp);
    let n = times.len();
    format!(
        "n={n} p50={:.1} p95={:.1}",
        times[n.div_ceil(2) - 1],
        times[(95 * n).div_ceil(100) - 1]
    )
}

async fn paste_samples(
    link: &str,
    connection: &Connection,
    inspector: &SftpSession,
    shell: &mut BufReader<impl AsyncRead + AsyncWrite + Unpin>,
    png: &[u8],
) -> Result<()> {
    let mut samples = Vec::new();
    for _ in 0..3 {
        let (_keep, cancel) = oneshot::channel();
        let start = Instant::now();
        let image = clipboard::upload(connection.files().await?, png, cancel).await?;
        let path = image.path.clone();
        shell
            .get_mut()
            .write_all(format!("{path}\r").as_bytes())
            .await?;
        wait_line(shell, &format!("reply-{path}")).await?;
        samples.push(start.elapsed().as_secs_f64() * 1000.);
        image.pasted();
        let content = inspector.read(&path).await;
        let cleanup = inspector.remove_file(path).await;
        ensure!(content? == png, "attachment contents differ");
        cleanup?;
    }
    println!(
        "PNG {link} bytes={} path_received_ms={samples:.1?}",
        png.len()
    );
    Ok(())
}

async fn small_downloads(link: &str, sftp: &SftpSession, data: &[u8]) -> Result<()> {
    let dir = tempfile::tempdir()?;
    let remote = format!(".ztermy-small-{}.bin", Uuid::new_v4().simple());
    let mut samples = Vec::new();
    let mut source = sftp.create(&remote).await?;
    let result = async {
        source.write_all(data).await?;
        source.shutdown().await?;
        for i in 0..7 {
            let dest = dir.path().join(i.to_string());
            let (_keep, mut cancel) = oneshot::channel();
            let start = Instant::now();
            transfer::download(sftp, &remote, &dest, &mut cancel, |_| {}).await?;
            samples.push(start.elapsed().as_secs_f64() * 1000.);
            ensure!(tokio::fs::read(dest).await? == data, "small file differs");
        }
        anyhow::Ok(())
    }
    .await;
    let cleanup = sftp.remove_file(remote).await;
    result?;
    cleanup?;
    println!("SFTP {link} bytes={} download_ms={samples:.1?}", data.len());
    Ok(())
}

async fn sample(
    link: &str,
    connection: &Connection,
    source: &Path,
    payload: &[u8],
    png: &[u8],
) -> Result<()> {
    let sftp = connection.files().await?;
    small_downloads(link, &sftp, &payload[..4096]).await?;
    let channel = connection
        .shell(GridSize::new(80, 24), Default::default())
        .await?
        .channel;
    let mut shell = BufReader::new(channel.into_stream());
    shell.get_mut().write_all(b"stty -echo; printf 'ready-%s\\n' shell; while IFS= read -r token; do printf 'reply-%s\\n' \"$token\"; done\r").await?;
    wait_line(&mut shell, "ready-shell").await?;
    let mut idle = Vec::new();
    for _ in 0..12 {
        idle.push(echo(&mut shell).await?);
    }
    let mut busy = Vec::new();
    let mut upload = Vec::new();
    let mut download = Vec::new();
    let local = tempfile::tempdir()?;
    for round in 0..5 {
        let remote = format!(".ztermy-throughput-{}.bin", Uuid::new_v4().simple());
        let dest = local.path().join(round.to_string());
        let (done, mut finished) = oneshot::channel::<()>();
        let send = async {
            let (_keep, mut cancel) = oneshot::channel();
            let start = Instant::now();
            let result =
                transfer::upload(&sftp, source, remote.as_str(), &mut cancel, |_| {}).await;
            upload.push(start.elapsed().as_secs_f64() * 1000.);
            drop(done);
            ensure!(result? == payload.len() as u64, "incomplete upload");
            Ok(())
        };
        let probe = async {
            loop {
                busy.push(echo(&mut shell).await?);
                tokio::select! {
                    _ = &mut finished => return anyhow::Ok(()),
                    _ = sleep(Duration::from_millis(20)) => {},
                }
            }
        };
        let result = async {
            tokio::try_join!(send, probe)?;
            let (_keep, mut cancel) = oneshot::channel();
            let start = Instant::now();
            transfer::download(&sftp, remote.as_str(), &dest, &mut cancel, |_| {}).await?;
            download.push(start.elapsed().as_secs_f64() * 1000.);
            ensure!(
                tokio::fs::read(&dest).await? == payload,
                "file contents differ"
            );
            anyhow::Ok(())
        }
        .await;
        let cleanup = sftp.remove_file(remote).await;
        result?;
        cleanup?;
    }
    println!("SFTP {link} upload_ms={upload:.1?} download_ms={download:.1?}");
    println!(
        "PTY {link} idle_ms({}) upload_ms({})",
        echo_summary(&mut idle),
        echo_summary(&mut busy)
    );
    paste_samples(link, connection, &sftp, &mut shell, png).await
}

pub(super) async fn measure(
    connection: &Connection,
    host: &Endpoint,
    fingerprints: &[String],
) -> Result<()> {
    let local = tempfile::tempdir()?;
    let file = local.path().join("source.bin");
    let mut payload = vec![0; 16 * 1024 * 1024];
    let mut state = 1u64;
    for word in payload.as_chunks_mut::<8>().0 {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
        *word = state.to_le_bytes();
    }
    tokio::fs::write(&file, &payload).await?;
    let mut png = Vec::new();
    PngEncoder::new(&mut png).write_image(
        &payload[..1920 * 1080 * 3],
        1920,
        1080,
        ExtendedColorType::Rgb8,
    )?;
    sample("LAN", connection, &file, &payload, &png).await?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let endpoint = Endpoint::new(
        "127.0.0.1",
        &listener.local_addr()?.port().to_string(),
        &host.user,
    )?;
    let measure = async {
        let delayed =
            super::connect_key(&endpoint, fingerprints, &local.path().join("hosts")).await?;
        sample("20ms/way", &delayed, &file, &payload, &png).await
    };
    tokio::select! {
        result = measure => result,
        result = latency::relay(listener, host, Duration::from_millis(20)) => {
            result?;
            bail!("test relay closed during transfer")
        }
    }
}
