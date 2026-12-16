use std::{net::Ipv4Addr, path::Path, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use russh_sftp::{
    client::SftpSession,
    protocol::{FileAttributes, SftpString},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::oneshot,
};
use uuid::Uuid;
use ztermy::ssh::{Connection, Endpoint, transfer};

// Forward the authenticated session to the fixture. Cut its socket after enough
// file data crossed in the tested direction for a partial file to exist.
async fn cut_link(
    listener: TcpListener,
    host: &Endpoint,
    upload: bool,
    mut arm: oneshot::Receiver<()>,
) -> Result<()> {
    let (client, _) = listener.accept().await?;
    let server = TcpStream::connect((host.host.as_str(), host.port)).await?;
    let (cr, cw) = client.into_split();
    let (sr, sw) = server.into_split();
    let (mut source, mut dest, mut other_source, mut other_dest) = if upload {
        (cr, sw, sr, cw)
    } else {
        (sr, cw, cr, sw)
    };
    let data = async {
        let mut remaining = None;
        let mut buf = [0u8; 16 * 1024];
        loop {
            let n = source.read(&mut buf).await?;
            ensure!(n > 0, "file stream ended before the test cut");
            dest.write_all(&buf[..n]).await?;
            if remaining.is_none() && arm.try_recv().is_ok() {
                remaining = Some(256 * 1024usize);
            }
            if let Some(left) = &mut remaining {
                *left = left.saturating_sub(n);
                if *left == 0 {
                    return Ok(());
                }
            }
        }
    };
    tokio::select! {
        result = data => result,
        result = tokio::io::copy(&mut other_source, &mut other_dest) => {
            result?;
            bail!("SSH link closed before the test cut")
        }
    }
}

async fn interrupt(
    host: &Endpoint,
    fingerprints: &[String],
    local: &Path,
    remote: &str,
    upload: bool,
) -> Result<anyhow::Error> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let endpoint = Endpoint::new(
        "127.0.0.1",
        &listener.local_addr()?.port().to_string(),
        &host.user,
    )?;
    let (arm, armed) = oneshot::channel();
    let operation = async {
        let pins = tempfile::tempdir()?;
        let connection = super::connect_key(&endpoint, fingerprints, pins.path()).await?;
        let sftp = connection.files().await?;
        let (_keep, mut cancel) = oneshot::channel();
        arm.send(())
            .map_err(|_| anyhow::anyhow!("test link closed before transfer"))?;
        let copied = if upload {
            transfer::replace_remote(&sftp, local, remote, &mut cancel, |_| {}).await
        } else {
            transfer::replace_local(&sftp, remote, local, &mut cancel, |_| {}).await
        };
        copied
            .err()
            .context("interrupted transfer reported success")
    };
    let (error, ()) = tokio::try_join!(operation, cut_link(listener, host, upload, armed))?;
    Ok(error)
}

pub(super) async fn files(
    session: &Connection,
    host: &Endpoint,
    fingerprints: &[String],
) -> Result<()> {
    let inspector = session.files().await?;
    let directory = format!(".ztermy-cut-{}", Uuid::new_v4().simple());
    inspector.create_dir(directory.as_str()).await?;
    let check = tokio::time::timeout(
        Duration::from_secs(90),
        check_files(&inspector, &directory, host, fingerprints),
    )
    .await;
    // This UUID directory was created exclusively by this run. Do not follow subdirectories.
    for entry in inspector.read_dir(directory.as_str()).await? {
        ensure!(
            entry.file_type().is_file(),
            "unexpected directory in test fixture"
        );
        inspector
            .remove_file(SftpString::from(directory.as_str()).join(entry.file_name()))
            .await?;
    }
    inspector.remove_dir(directory.as_str()).await?;
    check.context("interrupted transfer did not finish in 90 s")?
}

pub(super) fn signal_after(bytes: u64) -> (oneshot::Receiver<()>, impl FnMut(u64)) {
    let (send, receive) = oneshot::channel();
    let mut send = Some(send);
    (receive, move |copied| {
        if copied >= bytes
            && let Some(send) = send.take()
        {
            let _ = send.send(());
        }
    })
}

async fn resize_sources(sftp: &SftpSession, directory: &str) -> Result<()> {
    // Leave room for read-ahead and resize only after the first progress event.
    const SIZE: u64 = 64 * 1024 * 1024;
    let local = tempfile::tempdir()?;
    let source = local.path().join("source.log");
    tokio::fs::File::create(&source)
        .await?
        .set_len(SIZE)
        .await?;

    let (_keep, mut cancel) = oneshot::channel();
    let (started, progress) = signal_after(1);
    let target = format!("{directory}/upload.log");
    let (upload, truncated) = tokio::join!(
        transfer::upload(sftp, &source, target, &mut cancel, progress),
        async {
            started.await?;
            tokio::fs::File::create(&source).await?;
            anyhow::Ok(())
        }
    );
    truncated?;
    ensure!(
        upload.is_err() && sftp.read_dir(directory).await?.next().is_none(),
        "truncated upload was published or left a staging file: {upload:?}"
    );

    let remote = format!("{directory}/source.log");
    sftp.create(&remote).await?.close().await?;
    let target = local.path().join("download.log");
    let length = |n| FileAttributes {
        size: Some(n),
        ..FileAttributes::empty()
    };
    const LOG: u64 = 16 * 1024 * 1024;
    for (before, after) in [(SIZE, 0), (LOG, LOG + 73)] {
        sftp.set_metadata(&remote, length(before)).await?;
        let (started, progress) = signal_after(1);
        let (download, resized) = tokio::join!(
            transfer::download(sftp, &remote, &target, &mut cancel, progress),
            async {
                started.await?;
                sftp.set_metadata(&remote, length(after)).await?;
                anyhow::Ok(())
            }
        );
        resized?;
        if after < before {
            ensure!(
                download.is_err() && std::fs::read_dir(local.path())?.count() == 1,
                "truncated download was published or left a staging file: {download:?}"
            );
        } else {
            ensure!(
                download? == after && tokio::fs::metadata(&target).await?.len() == after,
                "download cut off a growing log"
            );
        }
    }
    sftp.remove_file(remote).await?;
    Ok(())
}

async fn check_files(
    inspector: &SftpSession,
    directory: &str,
    host: &Endpoint,
    fingerprints: &[String],
) -> Result<()> {
    resize_sources(inspector, directory).await?;
    let local = tempfile::tempdir()?;
    let original = b"original destination";
    let local_dest = local.path().join("download.bin");
    let remote_dest = format!("{directory}/upload.bin");
    tokio::fs::write(&local_dest, original).await?;
    let mut existing = inspector.create(remote_dest.as_str()).await?;
    existing.write_all(original).await?;
    existing.shutdown().await?;

    let (mut cancel, progress) = signal_after(original.len() as u64);
    let upload = transfer::upload(
        inspector,
        &local_dest,
        format!("{directory}/cancelled.bin"),
        &mut cancel,
        progress,
    )
    .await;
    let (mut cancel, progress) = signal_after(original.len() as u64);
    let download = transfer::download(
        inspector,
        remote_dest.as_str(),
        &local.path().join("cancelled.bin"),
        &mut cancel,
        progress,
    )
    .await;
    ensure!(
        [&upload, &download].iter().all(|result| result
            .as_ref()
            .is_err_and(|error| error.to_string() == "传输已取消")),
        "cancellation at final progress: upload={upload:?}, download={download:?}"
    );
    ensure!(
        inspector.read_dir(directory).await?.count() == 1
            && std::fs::read_dir(local.path())?.count() == 1,
        "late cancellation left a destination or staging file"
    );

    let mut block = Vec::with_capacity(64 * 1024);
    for _ in 0..4096 {
        block.extend_from_slice(Uuid::new_v4().as_bytes());
    }
    let payload = block.repeat(16);
    let source = local.path().join("source.bin");
    tokio::fs::write(&source, &payload).await?;
    let remote_source = format!("{directory}/source.bin");
    let (_keep, mut cancel) = oneshot::channel();
    transfer::upload(
        inspector,
        &source,
        remote_source.as_str(),
        &mut cancel,
        |_| {},
    )
    .await?;

    interrupt(host, fingerprints, &local_dest, &remote_source, false).await?;
    ensure!(
        tokio::fs::read(&local_dest).await? == original,
        "interrupted download replaced its destination"
    );
    ensure!(
        std::fs::read_dir(local.path())?
            .collect::<std::io::Result<Vec<_>>>()?
            .len()
            == 2,
        "download left a local staging file"
    );

    let error = interrupt(host, fingerprints, &source, &remote_dest, true).await?;
    let mut received = Vec::new();
    inspector
        .open(remote_dest.as_str())
        .await?
        .read_to_end(&mut received)
        .await?;
    ensure!(
        received == original,
        "interrupted upload modified its destination"
    );
    let mut parts = inspector
        .read_dir(directory)
        .await?
        .filter(|entry| entry.file_name().as_bytes().ends_with(b".part"));
    let part = parts
        .next()
        .context("server has no partial file after socket loss")?;
    ensure!(parts.next().is_none(), "unexpected additional staging file");
    let length = part.metadata().size.context("missing partial file size")?;
    ensure!(
        length > 0 && length < payload.len() as u64,
        "transfer was not interrupted in flight"
    );
    let staging = format!("{directory}/{}", part.file_name().to_string_lossy());
    ensure!(
        format!("{error:#}").contains(&staging),
        "upload error did not identify the actual remote staging file"
    );
    Ok(())
}
