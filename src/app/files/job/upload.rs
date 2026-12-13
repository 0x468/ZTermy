use std::{collections::HashMap, io, path::PathBuf};

use anyhow::{Context, Result, bail};
use russh_sftp::{
    client::{SftpSession, error::Error as SftpError},
    protocol::{SftpString, StatusCode},
};

use super::{Entry, Item};

struct Source {
    path: PathBuf,
    name: String,
    check_name: bool,
}

pub(super) struct Uploads {
    pub parent: SftpString,
    sources: Vec<Source>,
    pub checking_selection: bool,
}

pub(super) enum Upload {
    File(u64),
    Folder,
    Skip,
    Ignore,
}

impl Source {
    async fn kind(&self) -> Result<Upload> {
        let metadata = match tokio::fs::symlink_metadata(&self.path).await {
            Ok(info) => info,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                bail!("找不到本机文件 {}", self.name)
            }
            Err(error) => {
                return Err(error).with_context(|| format!("无法读取本机文件 {}", self.name));
            }
        };
        Ok(if metadata.is_dir() {
            Upload::Folder
        } else if metadata.is_file() {
            Upload::File(metadata.len())
        } else {
            Upload::Ignore
        })
    }
}

impl Uploads {
    pub fn len(&self) -> usize {
        self.sources.len()
    }

    pub fn item(&self, index: usize, action: String) -> Item {
        let source = &self.sources[index];
        Item {
            local: source.path.clone(),
            remote: self.parent.join(source.name.as_str()),
            action,
            size: None,
            is_dir: false,
        }
    }

    pub fn new(parent: SftpString, paths: Vec<PathBuf>, listing: Option<&[Entry]>) -> Result<Self> {
        let mut sources = Vec::with_capacity(paths.len());
        for path in paths {
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .context("文件名无法转换为 UTF-8")?
                .to_owned();
            sources.push(Source {
                path,
                name,
                check_name: true,
            });
        }

        // Only the first occurrence can rely on the current directory listing.
        // Keep the temporary index proportional to the selection.
        if let Some(entries) = listing {
            if let [source] = sources.as_mut_slice() {
                source.check_name = entries
                    .iter()
                    .any(|entry| entry.name.as_bytes() == source.name.as_bytes());
            } else {
                let mut first = HashMap::with_capacity(sources.len());
                for source in &mut sources {
                    first
                        .entry(source.name.as_bytes())
                        .or_insert(&mut source.check_name);
                }
                for entry in entries {
                    first.remove(entry.name.as_bytes());
                }
                for absent in first.into_values() {
                    *absent = false;
                }
            }
        }
        Ok(Self {
            parent,
            checking_selection: sources.len() > 1,
            sources,
        })
    }

    pub async fn prepare(
        &mut self,
        current: usize,
        sftp: &SftpSession,
        remote: &SftpString,
    ) -> Result<Upload> {
        let source = &self.sources[current];
        let kind = source.kind().await?;
        if self.checking_selection {
            for next in &self.sources[1..] {
                next.kind().await?;
            }
            self.checking_selection = false;
        }
        if source.check_name && matches!(kind, Upload::File(_)) && exists(sftp, remote).await? {
            if self.sources.len() > 1 {
                return Ok(Upload::Skip);
            }
            bail!("远端已有同名文件");
        }
        Ok(kind)
    }
}

pub(super) async fn exists(sftp: &SftpSession, remote: &SftpString) -> Result<bool> {
    match sftp.symlink_metadata(remote).await {
        Ok(_) => Ok(true),
        Err(SftpError::Status(status)) if status.status_code == StatusCode::NoSuchFile => Ok(false),
        Err(error) => Err(error).context("无法检查远端文件"),
    }
}
