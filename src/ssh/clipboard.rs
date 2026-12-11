use anyhow::{Context, Result, ensure};
use russh_sftp::{
    client::{SftpSession, error::Error},
    protocol::{FileAttributes, OpenFlags, StatusCode},
};
use tokio::{io::AsyncWriteExt, sync::oneshot};
use uuid::Uuid;

pub struct Attachment {
    pub path: String,
    keep: oneshot::Sender<()>,
}

impl Attachment {
    pub fn pasted(self) {
        let _ = self.keep.send(());
    }
}

fn mode(permissions: u32) -> FileAttributes {
    FileAttributes {
        permissions: Some(permissions),
        ..FileAttributes::empty()
    }
}

async fn cache_directory(sftp: &SftpSession) -> Result<String> {
    const CACHE: &str = ".ztermy-paste";
    let (home, attrs) = tokio::join!(sftp.canonicalize("."), sftp.symlink_metadata(CACHE));
    let home = home?;
    let home = home.to_str().context("远端主目录名称不是 UTF-8")?;
    ensure!(
        home.starts_with('/') && !home.chars().any(char::is_control),
        "远端主目录无法作为终端路径粘贴"
    );
    let path = format!("{}/{CACHE}", home.trim_end_matches('/'));
    let attrs = match attrs {
        Err(Error::Status(status)) if status.status_code == StatusCode::NoSuchFile => {
            // Another tab can create the directory between LSTAT and MKDIR.
            let create = sftp.create_dir(&path).await;
            match sftp.symlink_metadata(&path).await {
                Ok(attrs) => attrs,
                Err(error) => return Err(create.err().unwrap_or(error).into()),
            }
        }
        other => other?,
    };
    ensure!(
        attrs.file_type().is_dir(),
        "远端 .ztermy-paste 须为普通目录"
    );
    if attrs.permissions.map(|p| p & 0o777) != Some(0o700) {
        sftp.set_metadata(&path, mode(0o700)).await?;
    }
    Ok(path)
}

/// A file survives the UI hand-off only after its path enters the originating terminal.
pub async fn upload(
    sftp: SftpSession,
    png: &[u8],
    mut cancel: oneshot::Receiver<()>,
) -> Result<Attachment> {
    let directory = tokio::select! {
        biased;
        _ = &mut cancel => anyhow::bail!("图片粘贴已取消"),
        path = cache_directory(&sftp) => path.context("无法准备远端图片目录")?,
    };
    let path = format!("{directory}/clip-{}.png", Uuid::new_v4().simple());
    let mut file = sftp
        .open_with_flags_and_attributes(
            &path,
            OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::EXCLUDE,
            mode(0o600),
        )
        .await
        .context("无法创建远端图片")?;
    let written = tokio::select! {
        biased;
        _ = &mut cancel => Err(anyhow::anyhow!("图片粘贴已取消")),
        closed = async {
            file.write_all(png).await?;
            file.shutdown().await
        } => closed.context("未能写完远端图片"),
    };
    if let Err(error) = written {
        let _ = file.shutdown().await;
        let _ = sftp.remove_file(&path).await;
        return Err(error);
    }

    let (keep, accepted) = oneshot::channel();
    let uploaded = Attachment {
        path: path.clone(),
        keep,
    };
    tokio::spawn(async move {
        if accepted.await.is_err() {
            let _ = sftp.remove_file(path).await;
        } else {
            let _ = prune(&sftp, &directory, &path).await;
        }
    });
    Ok(uploaded)
}

async fn prune(sftp: &SftpSession, directory: &str, current: &str) -> Result<()> {
    let Some(now) = sftp.metadata(current).await?.mtime else {
        return Ok(());
    };
    let cutoff = now.saturating_sub(7 * 24 * 60 * 60);
    for entry in sftp.read_dir(directory).await? {
        let name = entry.file_name();
        let Some(id) = name
            .to_str()
            .ok()
            .and_then(|s| s.strip_prefix("clip-")?.strip_suffix(".png"))
        else {
            continue;
        };
        if id.len() == 32
            && id.bytes().all(|b| b.is_ascii_hexdigit())
            && entry.file_type().is_file()
            && entry.metadata().mtime.is_some_and(|time| time < cutoff)
        {
            let _ = sftp.remove_file(format!("{directory}/clip-{id}.png")).await;
        }
    }
    Ok(())
}
