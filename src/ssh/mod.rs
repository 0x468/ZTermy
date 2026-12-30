pub mod clipboard;
mod cwd;
pub mod edit;
pub mod forward;
pub mod mux;
pub mod profiles;
mod query;
pub mod transfer;
mod trust;

use std::{path::PathBuf, sync::Arc, time::Duration};

use anyhow::{Context, Result, ensure};
use russh::{Channel, client, keys::PrivateKeyWithHashAlg};
use russh_sftp::client::SftpSession;
use serde::{Deserialize, Serialize};
use tokio::{
    net::TcpStream,
    sync::{mpsc, oneshot, watch},
    time::timeout,
};
use zeroize::Zeroizing;

pub use trust::HostQuestion;

#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
pub struct Endpoint {
    pub host: String,
    pub port: u16,
    pub user: String,
}

impl Endpoint {
    pub fn new(host: &str, port: &str, user: &str) -> Result<Self> {
        let host = host.trim();
        let host = host
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
            .unwrap_or(host);
        let user = user.trim();
        ensure!(!host.is_empty(), "请输入主机地址");
        ensure!(!user.is_empty(), "请输入用户名");
        Ok(Self {
            host: host.to_owned(),
            port: Self::parse_port(port)?,
            user: user.to_owned(),
        })
    }

    pub fn parse_port(port: &str) -> Result<u16> {
        port.trim()
            .parse::<u16>()
            .ok()
            .filter(|p| *p > 0)
            .context("端口范围为 1–65535")
    }

    pub fn authority(&self) -> String {
        if self.host.contains(':') {
            format!("[{}]:{}", self.host, self.port)
        } else {
            format!("{}:{}", self.host.to_ascii_lowercase(), self.port)
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct TerminalOptions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mux: Option<mux::SessionName>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub utf8_locale: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sixel_terminfo: bool,
}

pub struct TerminalChannel {
    pub channel: Channel<client::Msg>,
    pub control: Option<mux::Control>,
}

pub enum Credentials {
    Password(Zeroizing<String>),
    Key(Arc<russh::keys::PrivateKey>),
}

pub struct Connection {
    peer: std::net::SocketAddr,
    transport: Arc<Transport>,
    _owner: watch::Sender<()>,
}

// A late channel reply needs cleanup while other sessions still share the
// transport. Waiting for that reply must not itself keep a session alive.
struct Transport {
    handle: client::Handle<trust::HostVerifier>,
    routes: forward::Routes,
    lifetime: watch::Sender<()>,
    owner: watch::Receiver<()>,
}

impl Transport {
    async fn released(&self) {
        let _ = self.owner.clone().changed().await;
    }
}

impl Connection {
    pub fn is_closed(&self) -> bool {
        self.transport.handle.is_closed()
    }

    pub async fn closed(&self) {
        self.transport.lifetime.closed().await;
    }

    pub async fn connect(
        endpoint: &Endpoint,
        credentials: Credentials,
        pins: PathBuf,
        questions: mpsc::Sender<HostQuestion>,
    ) -> Result<Self> {
        let socket = timeout(
            Duration::from_secs(12),
            TcpStream::connect((endpoint.host.as_str(), endpoint.port)),
        )
        .await
        .context("连接主机超时")?
        .context("无法连接主机")?;
        socket.set_nodelay(true)?;
        let peer = socket.peer_addr()?;
        // The SSH driver owns the verifier until it exits. File-only sessions
        // have no shell channel from which to observe transport shutdown.
        let (lifetime, driver) = watch::channel(());
        let routes = forward::Routes::default();
        let verifier = trust::HostVerifier::new(
            pins,
            endpoint.authority(),
            questions,
            driver,
            routes.clone(),
        );
        let config = client::Config {
            keepalive_interval: Some(Duration::from_secs(15)),
            ..Default::default()
        };
        let mut handle = client::connect_stream(Arc::new(config), socket, verifier).await?;
        let auth = async {
            match credentials {
                Credentials::Password(password) => Ok::<_, anyhow::Error>(
                    handle
                        .authenticate_password(&endpoint.user, password.as_str())
                        .await?,
                ),
                Credentials::Key(key) => {
                    let hash = if key.algorithm().is_rsa() {
                        handle.best_supported_rsa_hash().await?.flatten()
                    } else {
                        None
                    };
                    Ok(handle
                        .authenticate_publickey(
                            &endpoint.user,
                            PrivateKeyWithHashAlg::new(key, hash),
                        )
                        .await?)
                }
            }
        };
        let result = timeout(Duration::from_secs(30), auth)
            .await
            .context("身份验证超时")??;
        ensure!(result.success(), "身份验证失败，请检查用户名和凭据");
        let (owner, released) = watch::channel(());
        Ok(Self {
            peer,
            transport: Arc::new(Transport {
                routes,
                handle,
                lifetime,
                owner: released,
            }),
            _owner: owner,
        })
    }

    pub async fn shell(
        &self,
        grid: crate::terminal::GridSize,
        options: TerminalOptions,
    ) -> Result<TerminalChannel> {
        self.open_shell(grid, options, None).await
    }

    pub async fn open_mux(
        &self,
        grid: crate::terminal::GridSize,
        options: TerminalOptions,
        request: mux::Request,
    ) -> Result<TerminalChannel> {
        match request {
            mux::Request::Restore(info, focus, peers) if info.attached > 0 => {
                Err(mux::Occupied::restore(info, focus, peers).into())
            }
            request => self.open_shell(grid, options, Some(request)).await,
        }
    }

    async fn open_shell(
        &self,
        grid: crate::terminal::GridSize,
        options: TerminalOptions,
        request: Option<mux::Request>,
    ) -> Result<TerminalChannel> {
        // An unknown TERM makes zsh fall back to limited line editing. Probe on
        // a separate channel only when the user requested the custom entry.
        let sixel = options.sixel_terminfo
            && options.mux.is_none()
            && request.is_none()
            && matches!(
                timeout(
                    Duration::from_secs(2),
                    self.query("infocmp -x ztermy-sixel >/dev/null 2>&1".into(), 1024)
                )
                .await,
                Ok(Ok(query::Output {
                    status: Some(0),
                    ..
                }))
            );
        let mut control = None;
        let channel = self
            .session(async |channel| {
                if let Some(name) = request
                    .as_ref()
                    .map(mux::Request::name)
                    .or(options.mux.as_ref())
                {
                    control = Some(
                        mux::attach(channel, name, grid, options.utf8_locale, request.as_ref())
                            .await?,
                    );
                    return Ok(());
                }
                let (width, height) = grid.raster_size();
                let term_type = if sixel {
                    "ztermy-sixel"
                } else {
                    crate::terminal::TERM_TYPE
                };
                channel
                    .request_pty(
                        true,
                        term_type,
                        grid.cols.into(),
                        grid.rows.into(),
                        width,
                        height,
                        &[],
                    )
                    .await?;
                wait_for_accept(channel, "服务器拒绝分配终端").await?;
                if options.utf8_locale {
                    channel.set_env(false, "LC_CTYPE", "C.UTF-8").await?;
                }
                channel.request_shell(true).await?;
                wait_for_accept(channel, "服务器拒绝启动 Shell").await
            })
            .await?;
        Ok(TerminalChannel { channel, control })
    }

    pub async fn files(&self) -> Result<SftpSession> {
        let channel = self
            .session(async |channel| {
                channel.request_subsystem(true, "sftp").await?;
                wait_for_accept(channel, "服务器未提供 SFTP").await
            })
            .await?;
        Ok(SftpSession::new(channel.into_stream()).await?)
    }

    async fn session(
        &self,
        start: impl AsyncFnOnce(&mut Channel<client::Msg>) -> Result<()>,
    ) -> Result<Channel<client::Msg>> {
        // Only OPEN needs to outlive its caller. A late confirmation supplies
        // the channel id needed to send CLOSE on a still-shared connection.
        let transport = self.transport.clone();
        let (reply, opened) = oneshot::channel();
        tokio::spawn(async move {
            if reply.is_closed() {
                return;
            }
            let result = tokio::select! {
                _ = transport.released() => return,
                result = transport.handle.channel_open_session() => result,
            };
            let _ = reply.send(result.map(|channel| OpeningChannel(Some(channel))));
        });
        let mut pending = opened.await??;
        start(pending.0.as_mut().unwrap()).await?;
        Ok(pending.0.take().unwrap())
    }

    pub async fn disconnect(&self) -> Result<()> {
        Ok(self
            .transport
            .handle
            .disconnect(russh::Disconnect::ByApplication, "", "")
            .await?)
    }
}

// A raw russh Channel does not close on drop. Cover cancellation both during
// delivery and while waiting for PTY, Shell or subsystem acceptance.
struct OpeningChannel(Option<Channel<client::Msg>>);

impl Drop for OpeningChannel {
    fn drop(&mut self) {
        if let Some(channel) = self.0.take() {
            // Release the receive queue before waiting on the shared writer.
            let (_, write) = channel.split();
            tokio::spawn(async move {
                let _ = write.close().await;
            });
        }
    }
}

async fn wait_for_accept(channel: &mut Channel<client::Msg>, failure: &'static str) -> Result<()> {
    timeout(Duration::from_secs(15), async {
        loop {
            match channel.wait().await {
                Some(russh::ChannelMsg::Success) => return Ok(()),
                Some(russh::ChannelMsg::Failure | russh::ChannelMsg::Close) | None => {
                    anyhow::bail!(failure)
                }
                // Window adjustments may arrive before the server's request reply.
                Some(_) => {}
            }
        }
    })
    .await
    .context("等待服务器响应超时")?
}
