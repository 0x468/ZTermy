use std::{io, path::PathBuf};

use anyhow::{Context, Result, bail};
use russh_sftp::{
    client::{SftpSession, error::Error as SftpError},
    protocol::{SftpString, StatusCode},
};
use tokio::sync::{mpsc, oneshot};
use ztermy::ssh::transfer;

use crate::app::settings::ConflictPolicy;

#[derive(Clone, Copy)]
pub(in crate::app::files) enum Direction {
    Upload,
    Download,
}

#[derive(Clone)]
pub(in crate::app::files) struct Paths {
    pub local: PathBuf,
    pub remote: SftpString,
}

pub(in crate::app::files) struct Conflict {
    pub direction: Direction,
    pub paths: Paths,
    pub batch: bool,
    pub answer: oneshot::Sender<Decision>,
}

pub(in crate::app::files) struct Decision {
    pub overwrite: bool,
    pub apply_to_rest: bool,
}

pub(super) struct Transfer<'a> {
    pub direction: Direction,
    pub sftp: &'a SftpSession,
    pub cancel: oneshot::Receiver<()>,
    pub policy: &'a mut ConflictPolicy,
    pub conflicts: mpsc::UnboundedSender<Conflict>,
    pub batch: bool,
}

enum Target {
    Missing,
    File,
    Other,
}

impl Direction {
    async fn inspect(self, sftp: &SftpSession, paths: &Paths) -> Result<Target> {
        match self {
            Direction::Upload => match sftp.symlink_metadata(&paths.remote).await {
                Ok(attrs) if attrs.is_regular() => Ok(Target::File),
                Ok(_) => Ok(Target::Other),
                Err(SftpError::Status(status)) if status.status_code == StatusCode::NoSuchFile => {
                    Ok(Target::Missing)
                }
                Err(error) => Err(error).context("无法检查远端文件"),
            },
            Direction::Download => match tokio::fs::symlink_metadata(&paths.local).await {
                Ok(meta) if meta.is_file() => Ok(Target::File),
                Ok(_) => Ok(Target::Other),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Target::Missing),
                Err(error) => Err(error).context("无法检查本机文件"),
            },
        }
    }
}

impl Transfer<'_> {
    async fn target(&mut self, paths: &Paths) -> Result<Target> {
        tokio::select! {
            biased;
            _ = &mut self.cancel => bail!("传输已取消"),
            target = self.direction.inspect(self.sftp, paths) => target,
        }
    }

    async fn overwrite(&mut self, paths: &Paths) -> Result<bool> {
        match *self.policy {
            ConflictPolicy::Overwrite => return Ok(true),
            ConflictPolicy::Skip => return Ok(false),
            ConflictPolicy::Ask => {}
        }
        let (answer, wait) = oneshot::channel();
        let request = Conflict {
            direction: self.direction,
            paths: paths.clone(),
            batch: self.batch,
            answer,
        };
        if self.conflicts.send(request).is_err() {
            bail!("传输已取消");
        }
        let decision = tokio::select! {
            biased;
            _ = &mut self.cancel => bail!("传输已取消"),
            response = wait => response.map_err(|_| anyhow::anyhow!("传输已取消"))?,
        };
        if decision.apply_to_rest {
            *self.policy = if decision.overwrite {
                ConflictPolicy::Overwrite
            } else {
                ConflictPolicy::Skip
            };
        }
        Ok(decision.overwrite)
    }

    pub async fn file(
        &mut self,
        paths: &Paths,
        check: bool,
        mut progress: impl FnMut(u64),
    ) -> Result<Option<u64>> {
        let Paths { local, remote } = paths;
        let target = if check {
            self.target(paths).await?
        } else {
            Target::Missing
        };
        if matches!(target, Target::Missing) {
            let result = match self.direction {
                Direction::Upload => {
                    transfer::upload(self.sftp, local, remote, &mut self.cancel, &mut progress)
                        .await
                }
                Direction::Download => {
                    transfer::download(self.sftp, remote, local, &mut self.cancel, &mut progress)
                        .await
                }
            };
            match result {
                Ok(bytes) => return Ok(Some(bytes)),
                Err(error) if super::name_taken(&error) => {
                    // Another writer created the name since the listing. Only a
                    // confirmed collision may enter the replacement path.
                    match self.target(paths).await? {
                        Target::File => progress(0),
                        Target::Other => return Ok(None),
                        Target::Missing => return Err(error),
                    }
                }
                Err(error) => return Err(error),
            }
        } else if matches!(target, Target::Other) {
            return Ok(None);
        }
        if !self.overwrite(paths).await? {
            return Ok(None);
        }
        let written = match self.direction {
            Direction::Upload => {
                transfer::replace_remote(self.sftp, local, remote, &mut self.cancel, progress).await
            }
            Direction::Download => {
                transfer::replace_local(self.sftp, remote, local, &mut self.cancel, progress).await
            }
        }?;
        Ok(Some(written))
    }
}
