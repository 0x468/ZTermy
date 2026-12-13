use std::{collections::HashMap, io, path::PathBuf};

use anyhow::{Context as _, Result, bail};
use russh_sftp::{
    client::{SftpSession, error::Error as SftpError},
    protocol::{SftpString, StatusCode},
};
use tokio::sync::{oneshot, watch};
use ztermy::ssh::transfer;

use super::{directory::Entry, progress::Transferred};

pub(super) enum Job {
    Upload(Uploads),
    Download {
        local: PathBuf,
        remote: SftpString,
        size: Option<u64>,
    },
}

pub(super) enum Outcome {
    Copied(u64),
    Skipped,
}

pub(super) struct Item {
    pub name: String,
    pub remote: SftpString,
    pub action: String,
    pub size: Option<u64>,
}

struct Source {
    path: PathBuf,
    name: String,
    check_name: bool,
}

pub(super) struct Uploads {
    pub parent: SftpString,
    sources: Vec<Source>,
    checking_selection: bool,
    pub uploaded: usize,
    skipped: usize,
}

impl Source {
    async fn size(&self, checking_batch: bool) -> Result<u64> {
        let metadata = match tokio::fs::metadata(&self.path).await {
            Ok(info) => info,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                bail!("找不到本机文件 {}", self.name)
            }
            Err(error) => {
                return Err(error).with_context(|| format!("无法读取本机文件 {}", self.name));
            }
        };
        if !metadata.is_file() {
            if checking_batch {
                bail!("所选项目含文件夹，未上传");
            }
            bail!("暂不支持上传文件夹");
        }
        Ok(metadata.len())
    }
}

impl Uploads {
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
            uploaded: 0,
            skipped: 0,
        })
    }

    pub fn processed(&self) -> usize {
        self.uploaded + self.skipped
    }

    pub fn multiple(&self) -> bool {
        self.sources.len() > 1
    }

    pub fn record(&mut self, outcome: &Outcome) -> bool {
        match outcome {
            Outcome::Copied(_) => self.uploaded += 1,
            Outcome::Skipped => self.skipped += 1,
        }
        self.processed() < self.sources.len()
    }

    pub fn summary(&self) -> String {
        let mut message = format!("已上传 {}", self.uploaded);
        if self.skipped > 0 {
            message.push_str(&format!(" · 跳过同名 {}", self.skipped));
        } else if self.processed() == self.sources.len() {
            message.push_str(" 个文件");
        }
        let remaining = self.sources.len() - self.processed();
        if remaining > 0 {
            message.push_str(&format!(" · 剩余 {remaining}"));
        }
        message
    }

    pub fn unchecked_count(&self) -> Option<usize> {
        self.checking_selection.then_some(self.sources.len())
    }

    async fn prepare(&mut self, sftp: &SftpSession, remote: &SftpString) -> Result<Option<u64>> {
        let current = self.processed();
        let source = &self.sources[current];
        let size = source.size(self.checking_selection).await?;
        if self.checking_selection {
            for next in &self.sources[1..] {
                next.size(true).await?;
            }
            self.checking_selection = false;
        }
        if source.check_name {
            match sftp.symlink_metadata(remote).await {
                Ok(_) if self.multiple() => return Ok(None),
                Ok(_) => bail!("远端已有同名文件"),
                Err(SftpError::Status(status)) if status.status_code == StatusCode::NoSuchFile => {}
                Err(error) => return Err(error).context("无法检查远端文件"),
            }
        }
        Ok(Some(size))
    }
}

impl Job {
    pub fn item(&self) -> Item {
        match self {
            Self::Upload(batch) => {
                let i = batch.processed();
                let source = &batch.sources[i];
                Item {
                    name: source.name.clone(),
                    remote: batch.parent.join(source.name.as_str()),
                    action: if batch.multiple() {
                        format!("上传 {}/{} ·", i + 1, batch.sources.len())
                    } else {
                        "上传".into()
                    },
                    size: None,
                }
            }
            Self::Download {
                local,
                remote,
                size,
            } => Item {
                name: local
                    .file_name()
                    .unwrap_or(local.as_os_str())
                    .to_string_lossy()
                    .into_owned(),
                remote: remote.clone(),
                action: "下载".into(),
                size: *size,
            },
        }
    }

    pub async fn run(
        &mut self,
        sftp: &SftpSession,
        remote: SftpString,
        mut cancel: oneshot::Receiver<()>,
        report: watch::Sender<Transferred>,
    ) -> Result<Outcome> {
        let update = |copied, size| {
            report.send_replace(Transferred::new(copied, size));
        };
        let bytes = match self {
            Self::Upload(batch) => {
                let size = tokio::select! {
                    biased;
                    _ = &mut cancel => bail!("传输已取消"),
                    size = batch.prepare(sftp, &remote) => size?,
                };
                let Some(size) = size else {
                    return Ok(Outcome::Skipped);
                };
                update(0, Some(size));
                let source = &batch.sources[batch.processed()];
                let result = transfer::upload(sftp, &source.path, remote, cancel, |n| {
                    update(n, Some(size))
                })
                .await;
                match result {
                    Err(error)
                        if batch.multiple()
                            && error.is::<transfer::NameTaken>()
                            && !error.is::<transfer::UnconfirmedUpload>() =>
                    {
                        return Ok(Outcome::Skipped);
                    }
                    other => other?,
                }
            }
            Self::Download { local, size, .. } => {
                if tokio::fs::symlink_metadata(&*local).await.is_ok() {
                    bail!("本机已有同名文件，请另存为");
                }
                transfer::download(sftp, remote, local, cancel, |n| update(n, *size)).await?
            }
        };
        Ok(Outcome::Copied(bytes))
    }
}

// A server-supplied name must describe exactly one ordinary Windows file.
pub(super) fn windows_file_name(remote: &SftpString) -> Option<&str> {
    let name = remote.to_str().ok()?;
    if name.is_empty()
        || name.ends_with(['.', ' '])
        || name.contains(['/', '\\', ':', '<', '>', '"', '|', '?', '*'])
        || name.contains(char::is_control)
        || name.encode_utf16().count() > 255
    {
        return None;
    }
    let stem = name
        .split('.')
        .next()?
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    let device = matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|n| {
            matches!(
                n,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        });
    (!device).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::windows_file_name;

    #[test]
    fn direct_download_never_interprets_remote_names_as_windows_paths_or_devices() {
        for name in [
            r"..\outside",
            "/root",
            r"C:\x",
            "x:stream",
            "name.",
            "name ",
            "..",
            "report\n1",
            "nUl.txt",
            "aux .txt",
            "cOm1",
            "LPT².log",
            "CONOUT$",
        ] {
            assert!(windows_file_name(&name.into()).is_none(), "{name}");
        }
        assert!(windows_file_name(&b"\xff".as_slice().into()).is_none());
        assert!(windows_file_name(&"🌲".repeat(128).into()).is_none());
        for name in ["普通文件.txt", ".env", "COM10.txt", "auxiliary"] {
            assert_eq!(windows_file_name(&name.into()), Some(name));
        }
    }
}
