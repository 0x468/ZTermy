use std::net::Ipv4Addr;

use anyhow::{Context, Result, bail, ensure};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::{mpsc, oneshot},
};
use ztermy::{ssh::Endpoint, terminal::GridSize};

// Hold the next server response until the client has abandoned the open.
// No timing assumptions about how quickly the VM answers.
struct Pause {
    arrived: oneshot::Sender<()>,
    release: oneshot::Receiver<()>,
}

pub(super) async fn cancel_open(host: &Endpoint, fingerprints: &[String]) -> Result<()> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let endpoint = Endpoint::new(
        "127.0.0.1",
        &listener.local_addr()?.port().to_string(),
        &host.user,
    )?;
    let (pause, mut pauses) = mpsc::channel::<Pause>(1);
    let relay = async {
        let (mut client, _) = listener.accept().await?;
        let mut server = TcpStream::connect((host.host.as_str(), host.port)).await?;
        let (mut cr, mut cw) = client.split();
        let (mut sr, mut sw) = server.split();
        let responses = async {
            let mut buf = [0; 16 * 1024];
            loop {
                let n = sr.read(&mut buf).await?;
                ensure!(n > 0, "server disconnected during channel test");
                if let Ok(gate) = pauses.try_recv() {
                    let _ = gate.arrived.send(());
                    let _ = gate.release.await;
                }
                cw.write_all(&buf[..n]).await?;
            }
        };
        tokio::select! {
            result = responses => result,
            result = tokio::io::copy(&mut cr, &mut sw) => {
                result?;
                bail!("client disconnected during channel test")
            }
        }
    };
    let check = async {
        let pins = tempfile::tempdir()?;
        let session = super::connect_key(&endpoint, fingerprints, pins.path()).await?;
        let active = session.files().await?;
        let home = active.canonicalize(".").await?;
        // Exceed the server's session limit for each channel type.
        for attempt in 1..=40 {
            let (arrived, blocked) = oneshot::channel();
            let (resume, release) = oneshot::channel();
            pause.send(Pause { arrived, release }).await?;
            let open = async {
                if attempt % 2 == 0 {
                    session
                        .shell(GridSize::new(80, 24), Default::default())
                        .await?;
                } else {
                    session.files().await?;
                }
                anyhow::Ok(())
            };
            tokio::select! {
                result = open => {
                    result.with_context(|| format!("opening channel {attempt}"))?;
                    bail!("channel opened before server reply")
                }
                held = blocked => held?,
            }
            drop(resume);
            ensure!(active.canonicalize(".").await? == home);
        }
        let fresh = session
            .files()
            .await
            .context("new SFTP channel after cancellations")?;
        ensure!(fresh.canonicalize(".").await? == home);
        super::terminal(&session, &host.user)
            .await
            .context("new Shell after cancellations")
    };
    tokio::select! {
        result = relay => result,
        result = check => result,
    }
}
