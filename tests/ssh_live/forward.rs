use std::{io::ErrorKind, net::Ipv4Addr};

use anyhow::{Context, Result, bail, ensure};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    runtime::Handle,
    sync::watch,
};
use ztermy::ssh::{
    Connection,
    forward::{Forward, Kind, Rule, State, Target},
};

const LOCAL: Ipv4Addr = Ipv4Addr::LOCALHOST;

fn target(port: u16) -> Target {
    Target {
        host: LOCAL.to_string(),
        port,
    }
}

async fn start(ssh: &Connection, port: u16, kind: Kind) -> Result<(Forward, u16)> {
    let forward = Forward::start(&Handle::current(), ssh, Rule { port, kind });
    let mut status = forward.status();
    let state = status
        .wait_for(|state| !matches!(state, State::Starting))
        .await?
        .clone();
    match state {
        State::Running { port, .. } => Ok((forward, port)),
        other => bail!("expected a live listener, got {other:?}"),
    }
}

async fn conflict(ssh: &Connection, port: u16, kind: Kind) -> Result<()> {
    let duplicate = Forward::start(&Handle::current(), ssh, Rule { port, kind });
    let mut status = duplicate.status();
    let state = status
        .wait_for(|state| !matches!(state, State::Starting))
        .await?;
    ensure!(
        matches!(&*state, State::Failed(_)),
        "duplicate listener: {state:?}"
    );
    Ok(())
}

async fn ended(mut status: watch::Receiver<State>) -> Result<State> {
    Ok(status
        .wait_for(|state| matches!(state, State::Failed(_) | State::Stopped))
        .await?
        .clone())
}

async fn stop(forward: &Forward) -> Result<()> {
    forward.stop();
    let state = ended(forward.status()).await?;
    ensure!(state == State::Stopped, "stop failed: {state:?}");
    Ok(())
}

async fn active(forward: &Forward, count: usize) -> Result<()> {
    let mut status = forward.status();
    let state = status
        .wait_for(|state| match state {
            State::Running { active, .. } => *active == count,
            _ => true,
        })
        .await?;
    ensure!(
        matches!(*state, State::Running { .. }),
        "listener ended early: {state:?}"
    );
    Ok(())
}

async fn dynamic_client(port: u16, remote: u16) -> Result<TcpStream> {
    let mut client = TcpStream::connect((LOCAL, port)).await?;
    client.write_all(&[5, 1, 0]).await?;
    let mut method = [0; 2];
    client.read_exact(&mut method).await?;
    ensure!(method == [5, 0], "SOCKS negotiation failed");
    let [hi, lo] = remote.to_be_bytes();
    client
        .write_all(&[5, 1, 0, 1, 127, 0, 0, 1, hi, lo])
        .await?;
    let mut reply = [0; 10];
    client.read_exact(&mut reply).await?;
    ensure!(reply[..4] == [5, 0, 0, 1], "SOCKS connection failed");
    Ok(client)
}

async fn expect_closed(stream: &mut TcpStream) -> Result<()> {
    match stream.read(&mut [0]).await {
        Ok(0) => Ok(()),
        Err(e)
            if matches!(
                e.kind(),
                ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted
            ) =>
        {
            Ok(())
        }
        other => bail!("stream survived stopping its listener: {other:?}"),
    }
}

pub(super) async fn exercise_and_disconnect(ssh: Connection) -> Result<()> {
    let service = TcpListener::bind((LOCAL, 0)).await?;
    let reverse = Kind::Remote(target(service.local_addr()?.port()));
    let (remote, remote_port) = start(&ssh, 0, reverse.clone())
        .await
        .context("remote listener")?;
    let (local, local_port) = start(&ssh, 0, Kind::Local(target(remote_port))).await?;
    let (dynamic, proxy_port) = start(&ssh, 0, Kind::Dynamic).await?;
    conflict(&ssh, remote_port, reverse.clone()).await?;
    conflict(&ssh, local_port, Kind::Dynamic).await?;

    // The listener must stay usable if its destination restarts.
    let address = service.local_addr()?;
    drop(service);
    let mut unavailable = TcpStream::connect((LOCAL, local_port)).await?;
    expect_closed(&mut unavailable).await?;
    drop(unavailable);
    active(&local, 0).await?;
    active(&remote, 0).await?;
    ensure!(
        matches!(
            *remote.status().borrow(),
            State::Running {
                last_error: Some(_),
                ..
            }
        ),
        "destination failure was not reported"
    );
    let service = TcpListener::bind(address).await?;

    // Both clients go to the server's loopback listener, which returns through
    // an independent forwarded channel to the test service on this machine.
    let mut direct = TcpStream::connect((LOCAL, local_port)).await?;
    let (mut first, _) = service.accept().await?;
    let mut proxy = dynamic_client(proxy_port, remote_port).await?;
    let (mut second, _) = service.accept().await?;
    active(&remote, 2).await?;
    active(&local, 1).await?;
    active(&dynamic, 1).await?;

    let payload: Vec<u8> = (0..=255).cycle().take(96 * 1024).collect();
    direct.write_all(&payload).await?;
    direct.shutdown().await?;
    let mut received = Vec::new();
    first.read_to_end(&mut received).await?;
    ensure!(received == payload, "forwarded request was truncated");
    first.write_all(b"response").await?;
    first.shutdown().await?;
    received.clear();
    direct.read_to_end(&mut received).await?;
    ensure!(received == b"response", "response lost after half-close");
    drop((direct, first));
    active(&local, 0).await?;
    active(&remote, 1).await?;
    ensure!(
        matches!(
            *remote.status().borrow(),
            State::Running {
                last_error: None,
                ..
            }
        ),
        "successful connection retained the old error"
    );
    stop(&local).await?;
    TcpListener::bind((LOCAL, local_port))
        .await
        .context("local port not released")?;

    proxy.write_all(b"hello").await?;
    let mut message = [0; 5];
    second.read_exact(&mut message).await?;
    ensure!(&message == b"hello", "dynamic request differs");
    second.write_all(b"world").await?;
    proxy.read_exact(&mut message).await?;
    ensure!(&message == b"world", "dynamic response differs");
    stop(&remote).await?;
    expect_closed(&mut second).await?;
    expect_closed(&mut proxy).await?;
    drop((second, proxy));
    active(&dynamic, 0).await?;
    let pending = Forward::start(
        &Handle::current(),
        &ssh,
        Rule {
            port: remote_port,
            kind: reverse.clone(),
        },
    );
    let status = pending.status();
    drop(pending);
    ensure!(ended(status).await? == State::Stopped, "early close failed");
    let (rebound, _) = start(&ssh, remote_port, reverse)
        .await
        .context("remote port not released")?;
    stop(&rebound).await?;

    ssh.disconnect().await?;
    let state = ended(dynamic.status()).await?;
    ensure!(
        matches!(state, State::Failed(_)),
        "lost SSH session: {state:?}"
    );
    TcpListener::bind((LOCAL, proxy_port))
        .await
        .context("dynamic port not released on disconnect")?;
    Ok(())
}
