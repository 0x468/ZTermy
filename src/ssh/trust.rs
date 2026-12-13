use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail, ensure};
use russh::{
    client,
    keys::{HashAlg, PublicKeyOrCertificate},
};
use sha2::{Digest, Sha256};
use tokio::sync::{mpsc, oneshot, watch};

use super::forward::Routes;

pub struct HostQuestion {
    pub host: String,
    pub algorithm: String,
    pub fingerprint: String,
    pub decision: oneshot::Sender<bool>,
}

pub(super) struct HostVerifier {
    routes: Routes,
    directory: PathBuf,
    host: String,
    questions: mpsc::Sender<HostQuestion>,
    _lifetime: watch::Receiver<()>,
}

impl HostVerifier {
    pub(super) fn new(
        directory: PathBuf,
        host: String,
        questions: mpsc::Sender<HostQuestion>,
        lifetime: watch::Receiver<()>,
        routes: Routes,
    ) -> Self {
        Self {
            routes,
            directory,
            host,
            questions,
            _lifetime: lifetime,
        }
    }
}

impl client::Handler for HostVerifier {
    type Error = anyhow::Error;

    async fn server_channel_open_forwarded_tcpip(
        &mut self,
        channel: russh::Channel<client::Msg>,
        address: &str,
        port: u32,
        origin: &str,
        _: u32,
        reply: client::ChannelOpenHandle,
        _: &mut client::Session,
    ) -> Result<()> {
        self.routes.route(address, port, origin, channel, reply);
        Ok(())
    }

    async fn check_server_key(&mut self, identity: &PublicKeyOrCertificate) -> Result<bool> {
        let PublicKeyOrCertificate::PublicKey { key, .. } = identity else {
            bail!("当前连接需要支持普通 SSH 主机密钥的服务器")
        };
        let fingerprint = key.fingerprint(HashAlg::Sha256).to_string();
        let path = self
            .directory
            .join(hex::encode(Sha256::digest(self.host.as_bytes())));
        match tokio::fs::read_to_string(&path).await {
            Ok(pin) => {
                check_pin(&pin, &fingerprint)?;
                return Ok(true);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e).context("无法读取已保存的主机指纹"),
        }
        let (decision, answer) = oneshot::channel();
        let question = HostQuestion {
            host: self.host.clone(),
            algorithm: key.algorithm().to_string(),
            fingerprint: fingerprint.clone(),
            decision,
        };
        self.questions
            .send(question)
            .await
            .map_err(|_| anyhow::anyhow!("连接已取消"))?;
        if !answer.await.unwrap_or(false) {
            bail!("未信任主机，连接已取消");
        }
        let directory = self.directory.clone();
        tokio::task::spawn_blocking(move || save_first_pin(&directory, &path, &fingerprint))
            .await??;
        Ok(true)
    }
}

fn check_pin(saved: &str, observed: &str) -> Result<()> {
    ensure!(
        saved.trim_end() == observed,
        "主机密钥已更改，请核实服务器身份。当前指纹 {observed}"
    );
    Ok(())
}

fn save_first_pin(directory: &Path, path: &Path, fingerprint: &str) -> Result<()> {
    fs::create_dir_all(directory)?;
    let mut temp = tempfile::NamedTempFile::new_in(directory)?;
    writeln!(temp, "{fingerprint}")?;
    temp.as_file().sync_all()?;
    // Two windows can confirm the same endpoint simultaneously.
    match temp.persist_noclobber(path) {
        Ok(_) => Ok(()),
        Err(err) if err.error.kind() == std::io::ErrorKind::AlreadyExists => {
            check_pin(&fs::read_to_string(path)?, fingerprint)
        }
        Err(err) => Err(err.error).context("无法保存主机指纹"),
    }
}
