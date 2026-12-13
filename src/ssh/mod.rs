pub mod clipboard;
pub mod edit;
pub mod forward;
pub mod profiles;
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

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct TerminalOptions {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub utf8_locale: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sixel_terminfo: bool,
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
    ) -> Result<Channel<client::Msg>> {
        let mut channel = self.transport.handle.channel_open_session().await?;
        if let Err(error) = Self::start_shell(&mut channel, grid, options).await {
            let _ = channel.close().await;
            return Err(error);
        }
        Ok(channel)
    }

    async fn start_shell(
        channel: &mut Channel<client::Msg>,
        grid: crate::terminal::GridSize,
        options: TerminalOptions,
    ) -> Result<()> {
        let (width, height) = grid.raster_size();
        let term_type = if options.sixel_terminfo {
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
    }

    pub async fn files(&self) -> Result<SftpSession> {
        // Once OPEN is sent we must receive its confirmation, even if the
        // directory request or image paste is cancelled in the meantime.
        let transport = self.transport.clone();
        let (mut reply, opened) = oneshot::channel();
        tokio::spawn(async move {
            if reply.is_closed() {
                return;
            }
            let opened = tokio::select! {
                _ = transport.released() => return,
                result = transport.handle.channel_open_session() => result,
            };
            let mut channel = match opened {
                Ok(channel) => channel,
                Err(error) => {
                    let _ = reply.send(Err(error.into()));
                    return;
                }
            };
            let start = async {
                channel.request_subsystem(true, "sftp").await?;
                wait_for_accept(&mut channel, "服务器未提供 SFTP").await
            };
            let accepted = tokio::select! {
                biased;
                _ = reply.closed() => {
                    let _ = channel.close().await;
                    return;
                }
                result = start => result,
            };
            // The stream closes on drop, including a failed or abandoned hand-off.
            let stream = channel.into_stream();
            let _ = reply.send(accepted.map(|()| stream));
        });
        Ok(SftpSession::new(opened.await??).await?)
    }

    pub async fn disconnect(&self) -> Result<()> {
        Ok(self
            .transport
            .handle
            .disconnect(russh::Disconnect::ByApplication, "", "")
            .await?)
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
