use std::{
    borrow::Cow,
    fmt,
    path::Path,
    time::{Duration, Instant, SystemTime},
};

use anyhow::{Context, Result, bail, ensure};
use russh_sftp::{
    client::{SftpSession, error::Error as SftpError, fs::File as RemoteFile},
    protocol::{FileAttributes, OpenFlags, SftpString, StatusCode},
};
use tokio::{
    fs::File,
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader},
    sync::oneshot,
};
use uuid::Uuid;

pub(super) mod replace;
pub use replace::{replace_local, replace_remote};

// Four 32 KiB SFTP write packets also carry their headers and file handle.
// A full 128 KiB of payload needs a fifth, nearly empty request.
const UPLOAD_BUFFER: usize = 4 * 31 * 1024;

#[derive(Debug)]
pub enum NameTaken {
    Local,
    Remote,
}

impl fmt::Display for NameTaken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Local => "本机已有同名文件，请另存为",
            Self::Remote => "远端已有同名文件",
        })
    }
}

#[derive(Clone, Debug)]
pub struct UnconfirmedUpload {
    pub path: SftpString,
}

impl UnconfirmedUpload {
    pub fn display_path(&self) -> Cow<'_, str> {
        match self.path.to_str() {
            Ok(path) => Cow::Borrowed(path),
            Err(_) => Cow::Owned(format!("{:?}", self.path)),
        }
    }
}

impl fmt::Display for UnconfirmedUpload {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "请核对远端暂存文件 {}", self.display_path())
    }
}

pub(super) async fn stage(
    sftp: &SftpSession,
    remote: &SftpString,
    attributes: FileAttributes,
) -> Result<(SftpString, RemoteFile)> {
    let bytes = remote.as_bytes();
    let directory_end = bytes.iter().rposition(|&b| b == b'/').map_or(0, |n| n + 1);
    let name = format!(".ztermy-{}.part", Uuid::new_v4().simple());
    let mut staging = SftpString::from(&bytes[..directory_end]);
    staging.push_str(name);
    let file = sftp
        .open_with_flags_and_attributes(
            &staging,
            OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::EXCLUDE,
            attributes,
        )
        .await
        .map_err(|error| match error {
            SftpError::Status(_) => anyhow::Error::new(error).context("无法创建远端暂存文件"),
            _ => anyhow::Error::new(error).context(UnconfirmedUpload {
                path: staging.clone(),
            }),
        })?;
    Ok((staging, file))
}

pub(super) async fn discard(
    sftp: &SftpSession,
    staging: SftpString,
    error: anyhow::Error,
) -> anyhow::Error {
    match sftp.remove_file(&staging).await {
        Ok(()) => error,
        Err(SftpError::Status(status)) if status.status_code == StatusCode::NoSuchFile => error,
        Err(_) => error.context(UnconfirmedUpload { path: staging }),
    }
}

/// Uploads to a new name. An interrupted stream never truncates the destination.
pub async fn upload(
    sftp: &SftpSession,
    local: &Path,
    remote: impl Into<SftpString>,
    cancel: &mut oneshot::Receiver<()>,
    progress: impl FnMut(u64),
) -> Result<u64> {
    upload_to(sftp, local, remote.into(), None, cancel, progress).await
}

async fn upload_to(
    sftp: &SftpSession,
    local: &Path,
    remote: SftpString,
    original: Option<replace::Remote>,
    cancel: &mut oneshot::Receiver<()>,
    progress: impl FnMut(u64),
) -> Result<u64> {
    let source = File::open(local).await.context("无法打开本地文件")?;
    let minimum = source
        .metadata()
        .await
        .context("无法读取本地文件大小")?
        .len();
    let attrs = if original.is_some() {
        replace::private_file()
    } else {
        FileAttributes::empty()
    };
    let (staging, mut dest) = stage(sftp, &remote, attrs).await?;
    let written = async {
        let access = match &original {
            Some(target) => Some((target.access, replace::Access::staged(&dest).await?)),
            None => None,
        };
        let bytes = copy(source, &mut dest, UPLOAD_BUFFER, minimum, cancel, progress).await?;
        if let Some((access, initial)) = access {
            access.apply(&dest, initial).await?;
        }
        Ok::<_, anyhow::Error>(bytes)
    }
    .await;
    let closed = dest.close().await;
    let result = async {
        let bytes = written?;
        closed?;
        if let Some(target) = original {
            ensure!(
                replace::Remote::read(sftp, &remote).await? == target,
                "远端文件已变化，请重试"
            );
            begin_commit(cancel)?;
            replace::commit(sftp, &staging, &remote).await?;
            return Ok(bytes);
        }
        begin_commit(cancel)?;
        // SFTP v3 RENAME rejects an existing destination.
        if let Err(error) = sftp.rename(&staging, &remote).await {
            // A name may appear after listing. Only classify a confirmed refusal,
            // never an interrupted reply to a potentially successful rename.
            if matches!(error, SftpError::Status(_)) && sftp.symlink_metadata(&remote).await.is_ok()
            {
                return Err(anyhow::Error::new(error).context(NameTaken::Remote));
            }
            return Err(error).context("无法保存远端文件，请检查目标名称和权限");
        }
        Ok(bytes)
    }
    .await;
    let Err(error) = result else { return result };
    Err(discard(sftp, staging, error).await)
}

async fn prefetch_download(source: &mut BufReader<RemoteFile>) -> Result<u64> {
    // Queue the first READ without waiting for its reply, so it can share a
    // round trip with FSTAT. BufReader retains data even on immediate success.
    tokio::select! {
        biased;
        first = source.fill_buf() => { first?; }
        _ = std::future::ready(()) => {}
    }
    Ok(download_size(source.get_ref()).await?.unwrap_or(0))
}

pub async fn download_size(file: &RemoteFile) -> Result<Option<u64>> {
    match file.metadata().await {
        Ok(attrs) => Ok(attrs.size),
        Err(SftpError::Status(status)) if status.status_code == StatusCode::OpUnsupported => {
            Ok(None)
        }
        Err(error) => Err(error).context("无法读取远端文件大小"),
    }
}

pub async fn download(
    sftp: &SftpSession,
    remote: impl Into<SftpString>,
    local: &Path,
    cancel: &mut oneshot::Receiver<()>,
    progress: impl FnMut(u64),
) -> Result<u64> {
    download_to(sftp, remote.into(), local, None, cancel, progress).await
}

async fn download_to(
    sftp: &SftpSession,
    remote: SftpString,
    local: &Path,
    original: Option<(u64, SystemTime)>,
    cancel: &mut oneshot::Receiver<()>,
    progress: impl FnMut(u64),
) -> Result<u64> {
    let mut source = BufReader::new(sftp.open(remote).await.context("无法打开远端文件")?);
    let minimum = tokio::select! {
        biased;
        _ = &mut *cancel => bail!("传输已取消"),
        size = prefetch_download(&mut source) => size?,
    };
    let directory = local
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let stage = tempfile::Builder::new()
        .prefix(".ztermy-")
        .tempfile_in(directory)?;
    let mut dest = File::from_std(stage.reopen()?);
    let bytes = copy(source, &mut dest, 128 * 1024, minimum, cancel, progress).await?;
    dest.sync_all().await?;
    drop(dest);
    if let Some(target) = original {
        ensure!(
            replace::local_stamp(local).await? == target,
            "本机文件已变化，请重试"
        );
        begin_commit(cancel)?;
        stage
            .persist(local)
            .context("无法替换本机文件，请检查占用和权限")?;
    } else {
        begin_commit(cancel)?;
        commit_download(stage, local)?;
    }
    Ok(bytes)
}

// Closing or syncing the staging file may outlast the last progress update.
// Once the rename starts, its actual result must win over cancellation.
fn begin_commit(cancel: &mut oneshot::Receiver<()>) -> Result<()> {
    match cancel.try_recv() {
        Err(oneshot::error::TryRecvError::Empty) => Ok(()),
        _ => bail!("传输已取消"),
    }
}

fn commit_download(stage: tempfile::NamedTempFile, local: &Path) -> Result<()> {
    match stage.persist_noclobber(local) {
        Ok(_) => Ok(()),
        Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => {
            Err(error.error).context(NameTaken::Local)
        }
        Err(error) => Err(error.error).context("无法保存本地文件，请检查目标名称和权限"),
    }
}

async fn copy(
    mut read: impl AsyncRead + Unpin,
    mut write: impl AsyncWrite + Unpin,
    buffer_size: usize,
    minimum: u64,
    cancel: &mut oneshot::Receiver<()>,
    mut progress: impl FnMut(u64),
) -> Result<u64> {
    let mut buffer = vec![0; buffer_size];
    let mut copied = 0;
    let mut reported = Instant::now();
    let stream = async {
        loop {
            let length = read.read(&mut buffer).await?;
            if length == 0 {
                // Read appended log data through EOF, even beyond the starting size.
                ensure!(copied >= minimum, "源文件提前结束，请检查后重试");
                break;
            }
            write.write_all(&buffer[..length]).await?;
            copied += length as u64;
            if reported.elapsed() >= Duration::from_millis(100) {
                progress(copied);
                reported = Instant::now();
            }
        }
        write.flush().await?;
        progress(copied);
        Ok(copied)
    };
    tokio::select! {
        biased;
        _ = cancel => bail!("传输已取消"),
        result = stream => result,
    }
}

#[cfg(test)]
mod tests {
    use super::{NameTaken, commit_download};

    #[test]
    fn download_does_not_replace_a_file_created_during_transfer() {
        let dir = tempfile::tempdir().unwrap();
        let local = dir.path().join("result.txt");
        let stage = tempfile::NamedTempFile::new_in(dir.path()).unwrap();
        let staging = stage.path().to_owned();
        std::fs::write(&local, b"original").unwrap();
        let error = commit_download(stage, &local).unwrap_err();
        assert!(matches!(
            error.downcast_ref::<NameTaken>(),
            Some(NameTaken::Local)
        ));
        assert_eq!(std::fs::read(local).unwrap(), b"original");
        assert!(!staging.exists());
    }
}
