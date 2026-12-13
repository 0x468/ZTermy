mod remote;
mod socks;

use std::{
    io::ErrorKind,
    net::{Ipv4Addr, SocketAddr},
    sync::Arc,
    time::Duration,
};

use russh::{Channel, ChannelOpenFailure};
use tokio::{
    io::copy_bidirectional,
    net::{TcpListener, TcpStream},
    runtime::Handle,
    sync::{mpsc, watch},
    task::JoinSet,
    time::timeout,
};

use super::{Connection, Transport};
pub(super) use remote::Routes;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const DISCONNECTED: &str = "SSH 连接已断开";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub host: String,
    pub port: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Local(Target),
    Remote(Target),
    Dynamic,
}

/// Port zero requests allocation by the side that owns the listener.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    pub port: u16,
    pub kind: Kind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Starting,
    Running {
        port: u16,
        active: usize,
        last_error: Option<&'static str>,
    },
    Stopping,
    Stopped,
    Failed(String),
}

pub struct Forward {
    state: watch::Receiver<State>,
    stop: watch::Sender<()>,
}

impl Forward {
    pub fn start(runtime: &Handle, connection: &Connection, rule: Rule) -> Self {
        let transport = connection.transport.clone();
        let (updates, state) = watch::channel(State::Starting);
        let (stop, signal) = watch::channel(());
        runtime.spawn(async move {
            let result = tokio::select! {
                _ = transport.released() => Ok(()),
                result = run(&transport, rule, signal, &updates) => result,
            };
            updates.send_replace(match result {
                Ok(()) => State::Stopped,
                Err(reason) => State::Failed(reason.into()),
            });
        });
        Self { state, stop }
    }

    pub fn status(&self) -> watch::Receiver<State> {
        self.state.clone()
    }

    pub fn stop(&self) {
        // Dropping the last sender also wakes the worker.
        self.stop.send_replace(());
    }
}

enum Listener {
    Local(TcpListener, Option<Target>),
    Remote(mpsc::Receiver<remote::Incoming>, Target),
}

enum Request {
    Direct(TcpStream, SocketAddr, Option<Target>),
    Forwarded(remote::Incoming, Target),
}

impl Listener {
    async fn bind(connection: &Transport, rule: Rule) -> Result<(Self, u16), &'static str> {
        let target = match rule.kind {
            Kind::Local(target) => Some(target),
            Kind::Dynamic => None,
            Kind::Remote(target) => {
                let (incoming, port) = connection.listen_remote(rule.port).await?;
                return Ok((Self::Remote(incoming, target), port));
            }
        };
        let socket = TcpListener::bind((Ipv4Addr::LOCALHOST, rule.port))
            .await
            .map_err(|error| match error.kind() {
                ErrorKind::AddrInUse => "本机端口已占用",
                ErrorKind::PermissionDenied => "本机端口已占用或禁止监听",
                _ => "本机无法监听此端口",
            })?;
        let port = socket.local_addr().map_err(|_| "无法获取监听端口")?.port();
        Ok((Self::Local(socket, target), port))
    }

    async fn accept(&mut self) -> Result<Request, &'static str> {
        match self {
            Self::Local(socket, target) => {
                let (client, origin) = socket.accept().await.map_err(|_| "本机监听中断")?;
                Ok(Request::Direct(client, origin, target.clone()))
            }
            Self::Remote(incoming, target) => incoming
                .recv()
                .await
                .map(|request| Request::Forwarded(request, target.clone()))
                .ok_or("远端监听中断"),
        }
    }
}

async fn run(
    connection: &Arc<Transport>,
    rule: Rule,
    mut stop: watch::Receiver<()>,
    updates: &watch::Sender<State>,
) -> Result<(), &'static str> {
    if stop.has_changed().unwrap_or(true) {
        return Ok(());
    }
    if connection.handle.is_closed() {
        return Err(DISCONNECTED);
    }
    let binding = Listener::bind(connection, rule);
    tokio::pin!(binding);
    // A cancelled remote request can still succeed, possibly with a port
    // assigned by the server. Always collect its reply and undo that mapping.
    let (mut listener, port) = tokio::select! {
        biased;
        _ = stop.changed() => {
            updates.send_replace(State::Stopping);
            if let Ok((Listener::Remote(..), port)) = binding.await {
                connection.stop_remote(port).await?;
            }
            return Ok(());
        }
        result = &mut binding => result?,
    };

    let mut streams = JoinSet::new();
    let mut last_error = None;
    let result = loop {
        updates.send_replace(State::Running {
            port,
            active: streams.len(),
            last_error,
        });
        tokio::select! {
            biased;
            _ = stop.changed() => break Ok(()),
            _ = connection.lifetime.closed() => break Err(DISCONNECTED),
            Some(outcome) = streams.join_next(), if !streams.is_empty() => {
                last_error = outcome.unwrap_or(Err("转发任务中断")).err();
            }
            accepted = listener.accept() => match accepted {
                Ok(request) => {
                    streams.spawn(request.serve(connection.clone()));
                }
                Err(reason) => break Err(reason),
            }
        }
    };
    updates.send_replace(State::Stopping);
    let remote = matches!(listener, Listener::Remote(..));
    drop(listener);
    streams.shutdown().await;
    if remote {
        connection.stop_remote(port).await?;
    }
    result
}

impl Request {
    async fn serve(self, connection: Arc<Transport>) -> Result<(), &'static str> {
        let (mut socket, mut channel) = match self {
            Self::Direct(mut socket, origin, target) => {
                let dynamic = target.is_none();
                let target = match target {
                    Some(target) => target,
                    None => match timeout(CONNECT_TIMEOUT, socks::negotiate(&mut socket)).await {
                        Ok(Ok(target)) => target,
                        Ok(Err(_)) => return Err("SOCKS5 握手失败"),
                        Err(_) => return Err("SOCKS5 握手超时"),
                    },
                };
                // A late channel confirmation still needs a Close after the
                // local socket is gone. ChannelStream sends it on drop.
                let open = tokio::spawn(async move {
                    tokio::select! {
                        _ = connection.released() => Err(russh::Error::Disconnect),
                        result = connection.handle.channel_open_direct_tcpip(
                            target.host, target.port.into(), origin.ip().to_string(), origin.port().into(),
                        ) => result.map(Channel::into_stream),
                    }
                });
                let channel = match timeout(CONNECT_TIMEOUT, open).await {
                    Ok(Ok(Ok(channel))) => channel,
                    result => {
                        let (code, message) = match result {
                            Ok(Ok(Err(russh::Error::ChannelOpenFailure(
                                ChannelOpenFailure::AdministrativelyProhibited,
                            )))) => (2, "服务器禁止转发"),
                            Err(_) => (4, "连接远端目标超时"),
                            _ => (5, "无法连接远端目标"),
                        };
                        if dynamic {
                            let _ = socks::reply(&mut socket, code).await;
                        }
                        return Err(message);
                    }
                };
                if dynamic && socks::reply(&mut socket, 0).await.is_err() {
                    return Err("SOCKS5 客户端已断开");
                }
                (socket, channel)
            }
            Self::Forwarded(incoming, target) => {
                let Ok(Ok(socket)) = timeout(
                    CONNECT_TIMEOUT,
                    TcpStream::connect((target.host.as_str(), target.port)),
                )
                .await
                else {
                    incoming
                        .reply
                        .reject(ChannelOpenFailure::ConnectFailed)
                        .await;
                    return Err("无法连接本机目标");
                };
                incoming.reply.accept().await;
                (socket, incoming.channel.into_stream())
            }
        };
        let _ = socket.set_nodelay(true);
        copy_bidirectional(&mut socket, &mut channel)
            .await
            .map(|_| ())
            .map_err(|_| "连接中断")
    }
}
