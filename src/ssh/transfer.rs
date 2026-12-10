use std::{
    path::Path,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use russh_sftp::{
    client::SftpSession,
    protocol::{OpenFlags, SftpString},
};
use tokio::{
    fs::File,
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    sync::oneshot,
};
use uuid::Uuid;

/// Uploads to a new name. An interrupted stream never truncates the destination.
pub async fn upload(
    sftp: &SftpSession,
    local: &Path,
    remote: impl Into<SftpString>,
    cancel: oneshot::Receiver<()>,
    progress: impl FnMut(u64),
) -> Result<u64> {
    let source = File::open(local).await.context("无法打开本地文件")?;
    let remote = remote.into();
    let bytes = remote.as_bytes();
    let directory_end = bytes.iter().rposition(|&b| b == b'/').map_or(0, |n| n + 1);
    let name = format!(".ztermy-{}.part", Uuid::new_v4().simple());
    let mut staging = SftpString::from(&bytes[..directory_end]);
    staging.push_str(name);
    let mut dest = sftp
        .open_with_flags(
            &staging,
            OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::EXCLUDE,
        )
        .await?;
    let result = async {
        let bytes = copy(source, &mut dest, cancel, progress).await?;
        dest.shutdown().await?;
        // SFTP v3 RENAME rejects an existing destination.
        sftp.rename(&staging, remote)
            .await
            .context("无法保存远端文件，请检查目标名称和权限")?;
        Ok(bytes)
    }
    .await;
    if result.is_err() {
        let _ = dest.shutdown().await;
        drop(dest);
        let _ = sftp.remove_file(staging).await;
    }
    result
}

pub async fn download(
    sftp: &SftpSession,
    remote: impl Into<SftpString>,
    local: &Path,
    cancel: oneshot::Receiver<()>,
    progress: impl FnMut(u64),
) -> Result<u64> {
    let source = sftp.open(remote).await.context("无法打开远端文件")?;
    let directory = local
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let stage = tempfile::Builder::new()
        .prefix(".ztermy-")
        .tempfile_in(directory)?;
    let mut dest = File::from_std(stage.reopen()?);
    let bytes = copy(source, &mut dest, cancel, progress).await?;
    dest.sync_all().await?;
    drop(dest);
    stage
        .persist_noclobber(local)
        .context("无法保存本地文件，请检查目标名称和权限")?;
    Ok(bytes)
}

async fn copy(
    mut read: impl AsyncRead + Unpin,
    mut write: impl AsyncWrite + Unpin,
    mut cancel: oneshot::Receiver<()>,
    mut progress: impl FnMut(u64),
) -> Result<u64> {
    let mut buffer = vec![0; 128 * 1024];
    let mut copied = 0;
    let mut reported = Instant::now();
    let stream = async {
        loop {
            let length = read.read(&mut buffer).await?;
            if length == 0 {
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
        _ = &mut cancel => bail!("传输已取消"),
        result = stream => result,
    }
}
