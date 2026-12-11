use std::{
    fs::{self, File},
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use super::{Credentials, Endpoint};

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct Login {
    pub endpoint: Endpoint,
    pub auth: Authentication,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sixel_terminfo: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "method", rename_all = "snake_case")]
pub enum Authentication {
    Password,
    Key { path: PathBuf, ask_passphrase: bool },
}

impl Login {
    pub fn terminal_type(&self) -> &'static str {
        if self.sixel_terminfo {
            "ztermy-sixel"
        } else {
            crate::terminal::TERM_TYPE
        }
    }

    pub fn title(&self) -> String {
        format!("{}@{}", self.endpoint.user, self.host_label())
    }

    pub fn host_label(&self) -> String {
        if self.endpoint.port != 22 {
            self.endpoint.authority()
        } else if self.endpoint.host.contains(':') {
            format!("[{}]", self.endpoint.host)
        } else {
            self.endpoint.host.clone()
        }
    }

    pub fn same_account(&self, other: &Self) -> bool {
        self.endpoint.user == other.endpoint.user
            && self.endpoint.authority() == other.endpoint.authority()
    }

    pub fn key_path(&self) -> Option<&Path> {
        match &self.auth {
            Authentication::Password => None,
            Authentication::Key { path, .. } => Some(path),
        }
    }

    pub fn requires_secret(&self) -> bool {
        match self.auth {
            Authentication::Password => true,
            Authentication::Key { ask_passphrase, .. } => ask_passphrase,
        }
    }

    pub fn credentials(&self, secret: Zeroizing<String>) -> Credentials {
        match &self.auth {
            Authentication::Password => Credentials::Password(secret),
            Authentication::Key { path, .. } => Credentials::Key {
                path: path.clone(),
                passphrase: (!secret.is_empty()).then_some(secret),
            },
        }
    }
}

pub enum Change {
    Save(Login),
    Edit { before: Login, after: Login },
    Remove(Login),
}

#[derive(Deserialize, Serialize)]
struct Document {
    version: u32,
    connections: Vec<Login>,
}

pub fn load(directory: &Path) -> Result<Vec<Login>> {
    match fs::read(directory.join("connections.json")) {
        Ok(bytes) => {
            let document: Document =
                serde_json::from_slice(&bytes).context("connections.json 格式有误")?;
            ensure!(document.version == 1, "当前程序不支持此版本的连接资料");
            Ok(document.connections)
        }
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error).context("无法读取 connections.json"),
    }
}

pub fn write(directory: &Path, change: Change) -> Result<Vec<Login>> {
    fs::create_dir_all(directory).context("无法创建连接资料目录")?;
    // The JSON file is replaced on commit. A separate lock serializes writers across processes.
    let lock = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(directory.join("connections.lock"))
        .context("无法打开连接资料锁")?;
    lock.lock().context("无法锁定连接资料")?;
    let mut entries = load(directory)?;
    match change {
        Change::Save(login) => {
            entries.retain(|entry| !entry.same_account(&login));
            entries.push(login);
        }
        Change::Edit { before, after } => {
            let index = entries
                .iter()
                .position(|entry| entry == &before)
                .context("这条连接已在其他窗口更改，请重新选择")?;
            ensure!(
                !entries
                    .iter()
                    .enumerate()
                    .any(|(i, entry)| i != index && entry.same_account(&after)),
                "该主机、端口和用户名已有保存的连接"
            );
            entries[index] = after;
        }
        Change::Remove(login) => {
            if let Some(index) = entries.iter().position(|entry| entry.same_account(&login)) {
                ensure!(
                    entries[index] == login,
                    "这条连接已在其他窗口更改，请重新选择"
                );
                entries.remove(index);
            }
        }
    }
    entries.sort_by_cached_key(Login::title);
    let mut temp = tempfile::NamedTempFile::new_in(directory).context("无法写入连接资料")?;
    let document = Document {
        version: 1,
        connections: entries,
    };
    serde_json::to_writer_pretty(&mut temp, &document)?;
    writeln!(temp)?;
    temp.as_file().sync_all()?;
    temp.persist(directory.join("connections.json"))
        .context("无法保存连接资料")?;
    Ok(document.connections)
}

#[cfg(test)]
mod tests;
