use std::{io, time::Duration};

use bytes::Bytes;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{
        TcpListener, TcpStream,
        tcp::{OwnedReadHalf, OwnedWriteHalf},
    },
    sync::mpsc,
    time::{Instant, sleep_until},
};
use ztermy::ssh::Endpoint;

async fn forward(
    mut input: OwnedReadHalf,
    mut output: OwnedWriteHalf,
    delay: Duration,
) -> io::Result<()> {
    // Timestamp on arrival so bytes share the delay instead of paying it per block.
    let (send, mut receive) = mpsc::channel::<(Instant, Bytes)>(128);
    let read = async move {
        let mut buffer = vec![0; 64 * 1024];
        loop {
            let n = input.read(&mut buffer).await?;
            if n == 0 {
                break;
            }
            let block = (Instant::now() + delay, Bytes::copy_from_slice(&buffer[..n]));
            if send.send(block).await.is_err() {
                break;
            }
        }
        io::Result::Ok(())
    };
    let write = async move {
        while let Some((due, bytes)) = receive.recv().await {
            if due > Instant::now() {
                sleep_until(due).await;
            }
            output.write_all(&bytes).await?;
        }
        output.shutdown().await
    };
    tokio::try_join!(read, write)?;
    Ok(())
}

pub(super) async fn relay(
    listener: TcpListener,
    host: &Endpoint,
    delay: Duration,
) -> io::Result<()> {
    let (client, _) = listener.accept().await?;
    let server = TcpStream::connect((host.host.as_str(), host.port)).await?;
    client.set_nodelay(true)?;
    server.set_nodelay(true)?;
    let (client_read, client_write) = client.into_split();
    let (server_read, server_write) = server.into_split();
    tokio::try_join!(
        forward(client_read, server_write, delay),
        forward(server_read, client_write, delay)
    )?;
    Ok(())
}
