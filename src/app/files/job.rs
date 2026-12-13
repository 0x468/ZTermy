use std::{
    collections::HashMap,
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context as _, Result, bail};
use russh_sftp::{
    client::{SftpSession, error::Error as SftpError},
    protocol::{SftpString, StatusCode},
};
use tokio::sync::{oneshot, watch};
use ztermy::ssh::transfer;

use super::{directory::Entry, progress::Transferred};

mod download;
use download::Download;
pub(super) use download::windows_file_name;

pub(super) struct Job {
    plan: Plan,
    copied: usize,
    skipped: usize,
}

enum Plan {
    Upload(Uploads),
    Download(Download),
}

pub(super) enum Destination<'a> {
    Local(&'a Path),
    Remote(&'a SftpString),
}

pub(super) enum Outcome {
    Copied {
        bytes: u64,
        download: Option<Arc<Path>>,
    },
    Skipped,
}

pub(super) struct Item {
    pub local: PathBuf,
    pub remote: SftpString,
    pub action: String,
    pub size: Option<u64>,
}

struct Source {
    path: PathBuf,
    name: String,
    check_name: bool,
}

struct Uploads {
    parent: SftpString,
    sources: Vec<Source>,
    checking_selection: bool,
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
    fn new(parent: SftpString, paths: Vec<PathBuf>, listing: Option<&[Entry]>) -> Result<Self> {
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

    async fn prepare(
        &mut self,
        current: usize,
        sftp: &SftpSession,
        remote: &SftpString,
    ) -> Result<Option<u64>> {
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
                Ok(_) if self.sources.len() > 1 => return Ok(None),
                Ok(_) => bail!("远端已有同名文件"),
                Err(SftpError::Status(status)) if status.status_code == StatusCode::NoSuchFile => {}
                Err(error) => return Err(error).context("无法检查远端文件"),
            }
        }
        Ok(Some(size))
    }
}

impl Job {
    fn new(plan: Plan) -> Self {
        Self {
            plan,
            copied: 0,
            skipped: 0,
        }
    }

    pub fn upload(
        parent: SftpString,
        paths: Vec<PathBuf>,
        listing: Option<&[Entry]>,
    ) -> Result<Self> {
        Ok(Self::new(Plan::Upload(Uploads::new(
            parent, paths, listing,
        )?)))
    }

    pub fn download(remote: SftpString, local: PathBuf, size: Option<u64>) -> Self {
        Self::new(Plan::Download(Download::Single {
            remote,
            local,
            size,
        }))
    }

    pub fn downloads(
        parent: &SftpString,
        directory: PathBuf,
        items: Vec<(SftpString, Option<u64>)>,
    ) -> Result<Self, SftpString> {
        let files = Download::selection(parent, directory, items)?;
        Ok(Self::new(Plan::Download(files)))
    }

    fn count(&self) -> usize {
        match &self.plan {
            Plan::Upload(batch) => batch.sources.len(),
            Plan::Download(files) => files.len(),
        }
    }

    fn action(&self) -> &'static str {
        match self.plan {
            Plan::Upload(_) => "上传",
            Plan::Download(_) => "下载",
        }
    }

    pub fn unchecked_selection(&self) -> Option<(usize, &SftpString)> {
        match &self.plan {
            Plan::Upload(batch) if batch.checking_selection => Some((self.count(), &batch.parent)),
            _ => None,
        }
    }

    pub fn destination(&self) -> Option<Destination<'_>> {
        if self.copied == 0 {
            return None;
        }
        match &self.plan {
            Plan::Upload(batch) => Some(Destination::Remote(&batch.parent)),
            Plan::Download(files) => files.directory().map(Destination::Local),
        }
    }

    pub fn processed(&self) -> usize {
        self.copied + self.skipped
    }

    pub fn multiple(&self) -> bool {
        self.count() > 1
    }

    pub fn record(&mut self, outcome: &Outcome) -> bool {
        match outcome {
            Outcome::Copied { .. } => self.copied += 1,
            Outcome::Skipped => self.skipped += 1,
        }
        self.processed() < self.count()
    }

    pub fn summary(&self) -> String {
        let mut message = format!("已{} {}", self.action(), self.copied);
        if self.skipped > 0 {
            message.push_str(&format!(" · 跳过同名 {}", self.skipped));
        } else if self.processed() == self.count() {
            message.push_str(" 个文件");
        }
        let remaining = self.count() - self.processed();
        if remaining > 0 {
            message.push_str(&format!(" · 剩余 {remaining}"));
        }
        message
    }

    pub fn item(&self) -> Item {
        let i = self.processed();
        let action = if self.multiple() {
            format!("{} {}/{} ·", self.action(), i + 1, self.count())
        } else {
            self.action().into()
        };
        match &self.plan {
            Plan::Upload(batch) => {
                let source = &batch.sources[i];
                Item {
                    local: source.path.clone(),
                    remote: batch.parent.join(source.name.as_str()),
                    action,
                    size: None,
                }
            }
            Plan::Download(files) => files.item(i, action),
        }
    }

    pub async fn run(
        &mut self,
        sftp: &SftpSession,
        item: Item,
        mut cancel: oneshot::Receiver<()>,
        report: watch::Sender<Transferred>,
    ) -> Result<Outcome> {
        let Item {
            local,
            remote,
            size,
            ..
        } = item;
        let update = |copied, size| {
            report.send_replace(Transferred::new(copied, size));
        };
        let i = self.processed();
        let result = match &mut self.plan {
            Plan::Upload(batch) => {
                let size = tokio::select! {
                    biased;
                    _ = &mut cancel => bail!("传输已取消"),
                    size = batch.prepare(i, sftp, &remote) => size?,
                };
                let Some(size) = size else {
                    return Ok(Outcome::Skipped);
                };
                update(0, Some(size));
                transfer::upload(sftp, &local, remote, cancel, |n| update(n, Some(size))).await
            }
            Plan::Download(files) => {
                tokio::select! {
                    biased;
                    _ = &mut cancel => bail!("传输已取消"),
                    check = download::exists(&local) => {
                        if check? {
                            if files.len() > 1 {
                                return Ok(Outcome::Skipped);
                            }
                            bail!("本机已有同名文件，请另存为");
                        }
                    }
                }
                transfer::download(sftp, remote, &local, cancel, |n| update(n, size)).await
            }
        };
        match result {
            Ok(bytes) => Ok(Outcome::Copied {
                bytes,
                download: matches!(self.plan, Plan::Download(_)).then(|| local.into()),
            }),
            Err(error)
                if self.multiple()
                    && error.is::<transfer::NameTaken>()
                    && !error.is::<transfer::UnconfirmedUpload>() =>
            {
                Ok(Outcome::Skipped)
            }
            Err(error) => Err(error),
        }
    }
}
