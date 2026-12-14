use std::{
    net::SocketAddr,
    sync::{Arc, Weak},
};

use anyhow::{Context, Result, bail, ensure};
use russh_sftp::{
    client::{SftpSession, error::Error as SftpError, fs::File},
    protocol::{FileAttributes, OpenFlags, SftpString, StatusCode},
};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};

use super::{Connection, transfer};

pub const LIMIT: usize = 1024 * 1024;
const TOO_LARGE: &str = "编辑文件不能超过 1 MiB";
const CHANGED: &str = "远端文件已变化，请重新打开";
const PRESERVE: &str = "无法保留原文件的权限和归属";

#[derive(Clone)]
pub struct Snapshot {
    pub bytes: Vec<u8>,
    access: Access,
}

pub struct Created {
    pub size: Option<u64>,
    pub modified: Option<u32>,
    pub snapshot: Option<Snapshot>,
}

fn empty_snapshot(attrs: &FileAttributes) -> Option<Snapshot> {
    let access = Access::from_file(attrs).ok()?;
    // First save needs the original UID/GID to preserve ownership.
    (attrs.size == Some(0) && access.owner.is_some()).then_some(Snapshot {
        bytes: Vec::new(),
        access,
    })
}

fn private_file() -> FileAttributes {
    FileAttributes {
        permissions: Some(0o600),
        ..FileAttributes::empty()
    }
}

pub async fn create(sftp: &SftpSession, path: &SftpString) -> Result<Created, SftpError> {
    let file = sftp
        .open_with_flags_and_attributes(
            path,
            OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::EXCLUDE,
            private_file(),
        )
        .await?;
    // A server can allow creation but omit handle metadata. Confirm the
    // close regardless, then fall back to the normal editor read if needed.
    let attrs = file.metadata().await.ok();
    file.close().await?;
    let snapshot = attrs.as_ref().and_then(empty_snapshot);
    Ok(Created {
        size: attrs.as_ref().and_then(|a| a.size),
        modified: attrs.and_then(|a| a.mtime),
        snapshot,
    })
}

#[derive(Clone, Copy, PartialEq)]
struct Access {
    mode: u32,
    owner: Option<(u32, u32)>,
}

impl Access {
    fn from_file(attrs: &FileAttributes) -> Result<Self> {
        ensure!(attrs.is_regular(), "只能编辑普通文件");
        Ok(Self {
            mode: attrs.permissions.unwrap() & 0o7777,
            owner: attrs.uid.zip(attrs.gid),
        })
    }

    fn replacement(self, staged: Self) -> Result<FileAttributes> {
        let owner = self.owner.context(PRESERVE)?;
        let mut attrs = FileAttributes {
            permissions: Some(self.mode),
            ..FileAttributes::empty()
        };
        if self.owner != staged.owner {
            attrs.uid = Some(owner.0);
            attrs.gid = Some(owner.1);
        }
        Ok(attrs)
    }
}

async fn bounded(file: impl AsyncRead + Unpin, size: Option<u64>) -> Result<Vec<u8>> {
    let mut bytes = Vec::with_capacity(size.unwrap_or_default() as usize + 1);
    file.take(LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .await
        .context("无法读取远端文件")?;
    ensure!(bytes.len() <= LIMIT, TOO_LARGE);
    ensure!(size.is_none_or(|n| n == bytes.len() as u64), CHANGED);
    Ok(bytes)
}

pub async fn read(sftp: &SftpSession, path: &SftpString) -> Result<Snapshot> {
    let attrs = sftp
        .symlink_metadata(path)
        .await
        .context("无法读取远端文件属性")?;
    let access = Access::from_file(&attrs)?;
    ensure!(attrs.size.is_none_or(|n| n <= LIMIT as u64), TOO_LARGE);
    let file = sftp.open(path).await.context("无法打开远端文件")?;
    let bytes = bounded(file, attrs.size).await?;
    Ok(Snapshot { bytes, access })
}

async fn check_current(sftp: &SftpSession, path: &SftpString, base: &Snapshot) -> Result<()> {
    let attrs = match sftp.symlink_metadata(path).await {
        Ok(attrs) => attrs,
        Err(SftpError::Status(s)) if s.status_code == StatusCode::NoSuchFile => bail!(CHANGED),
        Err(error) => return Err(error).context("无法核对远端文件"),
    };
    ensure!(
        Access::from_file(&attrs).ok() == Some(base.access)
            && attrs.size.is_none_or(|n| n == base.bytes.len() as u64),
        CHANGED
    );
    let file = sftp.open(path).await.context("无法核对远端文件")?;
    ensure!(bounded(file, attrs.size).await? == base.bytes, CHANGED);
    Ok(())
}

async fn prepare(
    sftp: &SftpSession,
    path: &SftpString,
    base: &Snapshot,
    bytes: &[u8],
    mut file: File,
) -> Result<()> {
    let initial = Access::from_file(&file.metadata().await.context(PRESERVE)?)?;
    ensure!(initial.mode & !0o600 == 0, "服务器未限制暂存文件权限");
    let attrs = base.access.replacement(initial)?;
    file.write_all(bytes).await.context("写入暂存文件失败")?;
    file.flush().await.context("无法同步暂存文件")?;

    // Compare content even when size and SFTP's second-resolution timestamps match.
    // Keep the staged copy private until this check succeeds.
    check_current(sftp, path, base).await?;
    if initial != base.access {
        file.set_metadata(attrs).await.context(PRESERVE)?;
        let actual = Access::from_file(&file.metadata().await.context(PRESERVE)?)?;
        ensure!(actual == base.access, PRESERVE);
    }
    file.close().await.context("无法关闭暂存文件")
}

// Two editor windows can have different SFTP sessions to the same server.
// Saves and renames of the same file share a lock. Idle entries retain no paths.
struct Writer {
    peer: SocketAddr,
    path: SftpString,
    lock: tokio::sync::Mutex<()>,
}

impl Writer {
    async fn for_file(peer: SocketAddr, path: &SftpString) -> Arc<Self> {
        static ACTIVE: tokio::sync::Mutex<Vec<Weak<Writer>>> =
            tokio::sync::Mutex::const_new(Vec::new());
        let mut active = ACTIVE.lock().await;
        active.retain(|entry| entry.strong_count() > 0);
        if let Some(writer) = active
            .iter()
            .filter_map(Weak::upgrade)
            .find(|entry| entry.peer == peer && entry.path == *path)
        {
            return writer;
        }
        let writer = Arc::new(Self {
            peer,
            path: path.clone(),
            lock: tokio::sync::Mutex::new(()),
        });
        active.push(Arc::downgrade(&writer));
        writer
    }
}

/// Serialize with a save's final check and replacement so a save cannot
/// recreate the original name. Standard SFTP rename rejects existing targets.
pub async fn rename(
    connection: &Connection,
    sftp: &SftpSession,
    source: &SftpString,
    destination: &SftpString,
) -> Result<(), SftpError> {
    let writer = Writer::for_file(connection.peer, source).await;
    let _write = writer.lock.lock().await;
    sftp.rename(source, destination).await
}

/// POSIX rename replaces the destination atomically. SFTP has no conditional
/// rename, so another writer can still race the last check.
pub async fn save(
    connection: &Connection,
    sftp: &SftpSession,
    path: &SftpString,
    base: &Snapshot,
    bytes: Vec<u8>,
) -> Result<Snapshot> {
    ensure!(bytes.len() <= LIMIT, TOO_LARGE);
    ensure!(base.access.mode & 0o7000 == 0, "无法替换带特殊权限的文件");
    let writer = Writer::for_file(connection.peer, path).await;
    let _write = writer.lock.lock().await;
    let (stage, file) = transfer::stage(sftp, path, private_file()).await?;
    let result = async {
        prepare(sftp, path, base, &bytes, file).await?;
        match sftp.posix_rename(&stage, path).await {
            Ok(true) => Ok(()),
            Ok(false) => bail!("服务器不支持原子替换"),
            Err(SftpError::Status(_)) => bail!("远端拒绝替换文件，请检查目录权限"),
            Err(error) => Err(error).context("未确认保存结果，请核对远端文件"),
        }
    }
    .await;
    if let Err(error) = result {
        return Err(transfer::discard(sftp, stage, error).await);
    }
    Ok(Snapshot {
        bytes,
        access: base.access,
    })
}

#[cfg(test)]
mod tests {
    use super::{Access, CHANGED, FileAttributes, LIMIT, TOO_LARGE, bounded, empty_snapshot};

    #[test]
    fn new_file_needs_a_read_if_ownership_is_missing_or_content_already_arrived() {
        let mut attrs = FileAttributes::empty();
        attrs.set_regular(true);
        attrs.size = Some(0);
        assert!(empty_snapshot(&attrs).is_none());
        attrs.uid = Some(1000);
        attrs.gid = Some(1001);
        let base = empty_snapshot(&attrs).unwrap();
        assert_eq!(base.access.owner, Some((1000, 1001)));
        attrs.size = Some(1);
        assert!(empty_snapshot(&attrs).is_none());
    }

    #[test]
    fn a_symlink_cannot_stand_in_for_the_file_being_edited() {
        let mut attrs = FileAttributes::empty();
        attrs.set_symlink(true);
        assert!(Access::from_file(&attrs).is_err());
    }

    #[tokio::test]
    async fn reading_caps_unknown_and_growing_files_and_rejects_a_short_read() {
        let contents = vec![b'x'; LIMIT + 2];
        let mut stream = contents.as_slice();
        assert_eq!(
            bounded(&mut stream, None).await.unwrap_err().to_string(),
            TOO_LARGE
        );
        assert_eq!(stream.len(), 1, "read past the first oversized byte");
        assert_eq!(
            bounded(contents.as_slice(), Some(LIMIT as u64))
                .await
                .unwrap_err()
                .to_string(),
            TOO_LARGE
        );
        assert_eq!(
            bounded(&contents[..LIMIT], Some(LIMIT as u64))
                .await
                .unwrap()
                .len(),
            LIMIT
        );
        assert_eq!(
            bounded(&b"one"[..], Some(5)).await.unwrap_err().to_string(),
            CHANGED
        );
    }
}
