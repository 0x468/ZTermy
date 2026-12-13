mod protection;
mod vault;

use std::{
    fs::{self, File},
    io::{BufWriter, ErrorKind, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{Endpoint, TerminalOptions};
pub use vault::Protected;

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct Login {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    pub endpoint: Endpoint,
    pub auth: Authentication,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protected: Option<Protected>,
    #[serde(flatten)]
    pub terminal: TerminalOptions,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "method", rename_all = "snake_case")]
pub enum Authentication {
    Password,
    Key { path: PathBuf, ask_passphrase: bool },
}

impl Login {
    pub fn display_title(&self) -> String {
        if self.name.is_empty() {
            self.title()
        } else {
            format!("{} · {}", self.name, self.title())
        }
    }

    pub fn title(&self) -> String {
        let host = if self.endpoint.port == 22 {
            self.host_label()
        } else {
            self.endpoint.authority()
        };
        format!("{}@{host}", self.endpoint.user)
    }

    pub fn host_label(&self) -> String {
        if self.endpoint.host.contains(':') {
            format!("[{}]", self.endpoint.host)
        } else {
            self.endpoint.host.clone()
        }
    }

    pub fn same_account(&self, other: &Self) -> bool {
        let (a, b) = (&self.endpoint, &other.endpoint);
        a.port == b.port
            && a.user == b.user
            && (a.host == b.host || (!a.host.contains(':') && a.host.eq_ignore_ascii_case(&b.host)))
    }

    pub fn key_path(&self) -> Option<&Path> {
        match &self.auth {
            Authentication::Password => None,
            Authentication::Key { path, .. } => Some(path),
        }
    }

    pub fn requires_secret(&self) -> bool {
        self.protected.is_none() && self.needs_input()
    }

    pub fn needs_input(&self) -> bool {
        match self.auth {
            Authentication::Password => true,
            Authentication::Key { ask_passphrase, .. } => ask_passphrase,
        }
    }
}

#[derive(Clone)]
pub enum Change {
    Save(Login),
    Edit { before: Login, after: Login },
    Remove(Login),
    RenameGroup { from: String, to: String },
}

#[derive(Deserialize, Serialize)]
struct Document {
    version: u32,
    connections: Vec<Login>,
}

pub fn load(directory: &Path) -> Result<Vec<Login>> {
    read(directory)?.map_or_else(|| Ok(Vec::new()), |bytes| decode(&bytes))
}

fn read(directory: &Path) -> Result<Option<Vec<u8>>> {
    match fs::read(directory.join("connections.json")) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).context("无法读取 connections.json"),
    }
}

fn decode(bytes: &[u8]) -> Result<Vec<Login>> {
    let document: Document = serde_json::from_slice(bytes).context("connections.json 格式有误")?;
    ensure!(document.version == 1, "当前程序不支持此版本的连接资料");
    Ok(document.connections)
}

// Compare actual content even if an external editor preserves the size and timestamps.
#[derive(Clone, Copy, Default)]
pub struct Revision(Option<[u8; 32]>);

impl Revision {
    pub fn reload(&mut self, directory: &Path) -> Result<Option<Vec<Login>>> {
        let Some(bytes) = read(directory)? else {
            self.0 = None;
            return Ok(Some(Vec::new()));
        };
        let hash = Sha256::digest(&bytes).into();
        if self.0 == Some(hash) {
            return Ok(None);
        }
        let entries = decode(&bytes)?;
        self.0 = Some(hash);
        Ok(Some(entries))
    }
}

pub fn lock(directory: &Path) -> Result<File> {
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
    Ok(lock)
}

pub fn write(directory: &Path, change: Change) -> Result<Vec<Login>> {
    let _lock = lock(directory)?;
    let mut entries = load(directory)?;
    match change {
        Change::Save(login) => {
            ensure!(
                !entries.iter().any(|entry| entry.same_account(&login)),
                "该账号已保存，请从列表编辑"
            );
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
        Change::RenameGroup { from, to } => {
            ensure!(
                !from.is_empty() && from != "未分组" && to != "未分组",
                "“未分组”是保留名称"
            );
            let mut found = false;
            for entry in &mut entries {
                ensure!(to.is_empty() || entry.group != to, "分组名称已存在");
                if entry.group == from {
                    entry.group.clone_from(&to);
                    found = true;
                }
            }
            ensure!(found, "原分组已不存在");
        }
    }
    entries.sort_by_cached_key(Login::display_title);
    let mut temp = tempfile::NamedTempFile::new_in(directory).context("无法写入连接资料")?;
    let document = Document {
        version: 1,
        connections: entries,
    };
    {
        let mut writer = BufWriter::new(&mut temp);
        serde_json::to_writer_pretty(&mut writer, &document)?;
        writeln!(writer)?;
        writer.flush()?;
    }
    temp.as_file().sync_all()?;
    temp.persist(directory.join("connections.json"))
        .context("无法保存连接资料")?;
    Ok(document.connections)
}

#[cfg(test)]
mod tests;
