use std::time::Duration;

use anyhow::{Result, ensure};
use russh_sftp::{
    client::{SftpSession, error::Error},
    protocol::{FileAttributes, StatusCode},
};
use tokio::{
    sync::oneshot,
    time::{sleep, timeout},
};
use uuid::Uuid;
use ztermy::ssh::{
    Connection,
    clipboard::{self, Attachment},
};

async fn stage(session: &Connection) -> Result<Attachment> {
    let (_stop, cancel) = oneshot::channel();
    clipboard::upload(session.files().await?, b"attachment payload", cancel).await
}

async fn wait_removed(sftp: &SftpSession, path: &str) -> Result<()> {
    timeout(Duration::from_secs(5), async {
        loop {
            match sftp.symlink_metadata(path).await {
                Err(Error::Status(status)) if status.status_code == StatusCode::NoSuchFile => {
                    return Ok(());
                }
                Err(error) => return Err(error.into()),
                Ok(_) => sleep(Duration::from_millis(25)).await,
            }
        }
    })
    .await?
}

pub(super) async fn attachments(session: &Connection) -> Result<()> {
    let sftp = session.files().await?;
    let (stop, cancel) = oneshot::channel();
    drop(stop);
    ensure!(
        clipboard::upload(session.files().await?, b"cancelled", cancel)
            .await
            .is_err()
    );

    let discarded = stage(session).await?;
    let path = discarded.path.clone();
    drop(discarded);
    wait_removed(&sftp, &path).await?;

    let old = stage(session).await?;
    let old_path = old.path.clone();
    old.pasted();
    let directory = old_path.rsplit_once('/').unwrap().0;
    let other_path = format!("{directory}/note-{}.png", Uuid::new_v4());
    sftp.create(&other_path).await?.close().await?;
    let old_time = FileAttributes {
        atime: Some(1),
        mtime: Some(1),
        ..FileAttributes::empty()
    };
    let result: Result<()> = async {
        sftp.set_metadata(&old_path, old_time.clone()).await?;
        sftp.set_metadata(&other_path, old_time).await?;
        let new = stage(session).await?;
        let new_path = new.path.clone();
        ensure!(sftp.read(&new_path).await? == b"attachment payload");
        let perms = sftp.metadata(&new_path).await?.permissions.unwrap();
        ensure!(perms & 0o777 == 0o600);
        ensure!(sftp.metadata(directory).await?.permissions.unwrap() & 0o777 == 0o700);
        new.pasted();
        let pruned = wait_removed(&sftp, &old_path).await;
        sftp.remove_file(&new_path).await?;
        pruned?;
        sftp.metadata(&other_path).await?;
        Ok(())
    }
    .await;
    let _ = sftp.remove_file(&old_path).await;
    sftp.remove_file(&other_path).await?;
    result
}
