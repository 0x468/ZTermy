use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use crate::app::settings::ConflictPolicy;
use anyhow::{Result, bail};
use russh_sftp::{client::SftpSession, protocol::SftpString};
use tokio::sync::{mpsc, oneshot, watch};
use ztermy::ssh::transfer;

use super::{
    directory::{Entry, RemoteItem},
    progress::Transferred,
};

mod download;
mod file;
mod tree;
mod upload;

use download::Download;
pub(super) use download::windows_file_name;
pub(super) use file::{Conflict, Decision, Direction};
use file::{Paths, Transfer};
use tree::Counts;
use upload::{Upload, Uploads};

pub(super) struct Job {
    plan: Plan,
    pub policy: ConflictPolicy,
    processed: usize,
    counts: Counts,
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
    Folder(String),
    Skipped,
    Ignored,
}

pub(super) struct Item {
    pub local: PathBuf,
    pub remote: SftpString,
    pub action: String,
    pub size: Option<u64>,
    pub is_dir: bool,
}

impl Job {
    fn new(plan: Plan) -> Self {
        Self {
            plan,
            policy: ConflictPolicy::Ask,
            processed: 0,
            counts: Counts::default(),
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
        parent: SftpString,
        directory: PathBuf,
        items: Vec<RemoteItem>,
    ) -> Result<Self, RemoteItem> {
        let files = Download::selection(parent, directory, items)?;
        Ok(Self::new(Plan::Download(files)))
    }

    fn count(&self) -> usize {
        match &self.plan {
            Plan::Upload(batch) => batch.len(),
            Plan::Download(files) => files.len(),
        }
    }

    pub fn direction(&self) -> Direction {
        match self.plan {
            Plan::Upload(_) => Direction::Upload,
            Plan::Download(_) => Direction::Download,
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
        if self.counts.files == 0 && self.counts.created == 0 {
            return None;
        }
        match &self.plan {
            Plan::Upload(batch) => Some(Destination::Remote(&batch.parent)),
            Plan::Download(files) => files.directory().map(Destination::Local),
        }
    }

    pub fn has_results(&self) -> bool {
        let totals = &self.counts;
        totals.files != 0 || totals.created != 0 || totals.skipped != 0 || totals.ignored != 0
    }

    pub fn multiple(&self) -> bool {
        self.count() > 1
    }

    pub fn record(&mut self, outcome: &Outcome) -> bool {
        match outcome {
            Outcome::Copied { .. } => self.counts.files += 1,
            Outcome::Skipped => self.counts.skipped += 1,
            Outcome::Ignored => self.counts.ignored += 1,
            Outcome::Folder(_) => {}
        }
        self.processed += 1;
        self.processed < self.count()
    }

    pub fn summary(&self) -> String {
        let remaining = self.count() - self.processed;
        let mut message = self.counts.summary(self.action(), remaining == 0);
        if remaining > 0 && !self.counts.has_folder {
            message.push_str(&format!(" · 剩余 {remaining}"));
        }
        message
    }

    pub fn item(&self) -> Item {
        let i = self.processed;
        let action = if self.multiple() {
            format!("{} {}/{} ·", self.action(), i + 1, self.count())
        } else {
            self.action().into()
        };
        match &self.plan {
            Plan::Upload(batch) => batch.item(i, action),
            Plan::Download(files) => files.item(i, action),
        }
    }

    pub async fn run(
        &mut self,
        sftp: &Arc<SftpSession>,
        item: Item,
        mut cancel: oneshot::Receiver<()>,
        report: watch::Sender<Transferred>,
        conflicts: mpsc::UnboundedSender<Conflict>,
    ) -> Result<Outcome> {
        let Item {
            local,
            remote,
            size,
            is_dir,
            ..
        } = item;
        let paths = Paths { local, remote };
        let (folder, size, check) = match &mut self.plan {
            Plan::Upload(batch) => {
                let kind = tokio::select! {
                    biased;
                    _ = &mut cancel => bail!("传输已取消"),
                    kind = batch.prepare(self.processed) => kind?,
                };
                match kind {
                    Upload::File { size, check_name } => (false, Some(size), check_name),
                    Upload::Ignore => return Ok(Outcome::Ignored),
                    Upload::Folder => (true, None, false),
                }
            }
            Plan::Download(_) => (is_dir, size, true),
        };
        let mut transfer = Transfer {
            direction: self.direction(),
            sftp,
            cancel,
            conflicts,
            batch: self.multiple() || folder,
            policy: &mut self.policy,
        };
        if folder {
            let mut counts = Counts::folder();
            let result = tree::copy(&mut transfer, paths, report, &mut counts).await;
            self.counts.merge(&counts);
            result?;
            return Ok(Outcome::Folder(counts.summary(self.action(), true)));
        }
        let update = |copied| {
            report.send_replace(Transferred::new(copied, size));
        };
        update(0);
        match transfer.file(&paths, check, update).await? {
            Some(bytes) => Ok(Outcome::Copied {
                bytes,
                download: matches!(self.plan, Plan::Download(_)).then(|| paths.local.into()),
            }),
            None => Ok(Outcome::Skipped),
        }
    }
}

fn name_taken(error: &anyhow::Error) -> bool {
    error.is::<transfer::NameTaken>() && !error.is::<transfer::UnconfirmedUpload>()
}
