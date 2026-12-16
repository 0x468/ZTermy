use std::{path::Path, time::SystemTime};

use anyhow::{Context, Result, bail, ensure};
use russh_sftp::{
    client::{SftpSession, error::Error as SftpError, fs::File},
    protocol::{FileAttributes, SftpString},
};
use tokio::sync::oneshot;

const PRESERVE: &str = "无法保留原文件的权限和归属";

pub fn private_file() -> FileAttributes {
    FileAttributes {
        permissions: Some(0o600),
        ..FileAttributes::empty()
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct Access {
    mode: u32,
    pub owner: Option<(u32, u32)>,
}

impl Access {
    pub fn from_file(attrs: &FileAttributes) -> Result<Self> {
        ensure!(attrs.is_regular(), "仅支持普通文件");
        Ok(Self {
            mode: attrs.permissions.unwrap() & 0o7777,
            owner: attrs.uid.zip(attrs.gid),
        })
    }

    pub fn check(self) -> Result<()> {
        ensure!(self.mode & 0o7000 == 0, "无法替换带特殊权限的文件");
        self.owner.context(PRESERVE)?;
        Ok(())
    }

    pub async fn staged(file: &File) -> Result<Self> {
        let initial = Self::from_file(&file.metadata().await.context(PRESERVE)?)?;
        ensure!(initial.mode & !0o600 == 0, "服务器未限制暂存文件权限");
        Ok(initial)
    }

    pub async fn apply(self, file: &File, initial: Self) -> Result<()> {
        if initial == self {
            return Ok(());
        }
        let mut attrs = FileAttributes {
            permissions: Some(self.mode),
            ..FileAttributes::empty()
        };
        if self.owner != initial.owner {
            (attrs.uid, attrs.gid) = self.owner.unzip();
        }
        file.set_metadata(attrs).await.context(PRESERVE)?;
        let actual = Self::from_file(&file.metadata().await.context(PRESERVE)?)?;
        ensure!(actual == self, PRESERVE);
        Ok(())
    }
}

// A failed rename must never fall back to deleting the original first.
pub async fn commit(sftp: &SftpSession, stage: &SftpString, path: &SftpString) -> Result<()> {
    match sftp.posix_rename(stage, path).await {
        Ok(true) => Ok(()),
        Ok(false) => bail!("服务器不支持原子替换"),
        Err(SftpError::Status(_)) => bail!("远端拒绝替换文件，请检查目录权限"),
        Err(error) => Err(error).context("未确认保存结果，请核对远端文件"),
    }
}

#[derive(PartialEq)]
pub(super) struct Remote {
    pub access: Access,
    size: Option<u64>,
    modified: Option<u32>,
}

impl Remote {
    pub async fn read(sftp: &SftpSession, path: &SftpString) -> Result<Self> {
        let attrs = sftp
            .symlink_metadata(path)
            .await
            .context("无法核对远端文件")?;
        let access = Access::from_file(&attrs)?;
        access.check()?;
        Ok(Self {
            access,
            size: attrs.size,
            modified: attrs.mtime,
        })
    }
}

pub(super) async fn local_stamp(path: &Path) -> Result<(u64, SystemTime)> {
    let attrs = tokio::fs::symlink_metadata(path)
        .await
        .context("无法核对本机文件")?;
    ensure!(attrs.is_file(), "仅支持普通文件");
    Ok((attrs.len(), attrs.modified()?))
}

/// Stage an explicitly approved replacement in the destination directory.
pub async fn replace_remote(
    sftp: &SftpSession,
    local: &Path,
    remote: impl Into<SftpString>,
    cancel: &mut oneshot::Receiver<()>,
    progress: impl FnMut(u64),
) -> Result<u64> {
    let remote = remote.into();
    let original = Remote::read(sftp, &remote).await?;
    super::upload_to(sftp, local, remote, Some(original), cancel, progress).await
}

pub async fn replace_local(
    sftp: &SftpSession,
    remote: impl Into<SftpString>,
    local: &Path,
    cancel: &mut oneshot::Receiver<()>,
    progress: impl FnMut(u64),
) -> Result<u64> {
    let original = local_stamp(local).await?;
    super::download_to(sftp, remote.into(), local, Some(original), cancel, progress).await
}
