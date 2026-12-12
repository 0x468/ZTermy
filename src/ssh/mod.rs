pub mod clipboard;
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
    sync::{mpsc, watch},
    time::timeout,
};
use zeroize::Zeroizing;

pub use trust::HostQuestion;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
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
    Key {
        path: PathBuf,
        passphrase: Option<Zeroizing<String>>,
    },
}

pub struct Connection {
    handle: client::Handle<trust::HostVerifier>,
    lifetime: watch::Sender<()>,
}

impl Connection {
    pub fn is_closed(&self) -> bool {
        self.handle.is_closed()
    }

    pub async fn closed(&self) {
        self.lifetime.closed().await;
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
        // The SSH driver owns the verifier until it exits. File-only sessions
        // have no shell channel from which to observe transport shutdown.
        let (lifetime, driver) = watch::channel(());
        let verifier = trust::HostVerifier::new(pins, endpoint.authority(), questions, driver);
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
                Credentials::Key { path, passphrase } => {
                    let key = tokio::task::spawn_blocking(move || {
                        russh::keys::load_secret_key(path, passphrase.as_ref().map(|p| p.as_str()))
                    })
                    .await?
                    .context("无法读取私钥，请检查文件或口令")?;
                    let hash = if key.algorithm().is_rsa() {
                        handle.best_supported_rsa_hash().await?.flatten()
                    } else {
                        None
                    };
                    Ok(handle
                        .authenticate_publickey(
                            &endpoint.user,
                            PrivateKeyWithHashAlg::new(Arc::new(key), hash),
                        )
                        .await?)
                }
            }
        };
        let result = timeout(Duration::from_secs(30), auth)
            .await
            .context("身份验证超时")??;
        ensure!(result.success(), "身份验证失败，请检查用户名和凭据");
        Ok(Self { handle, lifetime })
    }

    pub async fn shell(
        &self,
        grid: crate::terminal::GridSize,
        options: TerminalOptions,
    ) -> Result<Channel<client::Msg>> {
        let mut channel = self.handle.channel_open_session().await?;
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
        let mut channel = self.handle.channel_open_session().await?;
        channel.request_subsystem(true, "sftp").await?;
        wait_for_accept(&mut channel, "服务器未提供 SFTP").await?;
        Ok(SftpSession::new(channel.into_stream()).await?)
    }

    pub async fn disconnect(&self) -> Result<()> {
        Ok(self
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
