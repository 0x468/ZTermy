use anyhow::{Result, ensure};
use russh_sftp::{
    client::SftpSession,
    protocol::{FileAttributes, SftpString},
};
use ztermy::ssh::{Connection, edit};

pub(super) async fn chmod(sftp: &SftpSession, path: &SftpString, mode: u32) -> Result<()> {
    sftp.set_metadata(
        path,
        FileAttributes {
            permissions: Some(mode),
            ..FileAttributes::empty()
        },
    )
    .await?;
    Ok(())
}

pub(super) async fn exercise(
    connection: &Connection,
    sftp: &SftpSession,
    remote: &str,
) -> Result<()> {
    let path = SftpString::from(remote);
    chmod(sftp, &path, 0o750).await?;
    let before = sftp.symlink_metadata(&path).await?;
    let base = edit::read(sftp, &path).await?;
    let saved = edit::save(connection, sftp, &path, &base, b"first\n".to_vec()).await?;
    let after = sftp.symlink_metadata(&path).await?;
    ensure!(
        before.permissions == after.permissions
            && before.uid == after.uid
            && before.gid == after.gid,
        "save changed mode or ownership"
    );
    ensure!(sftp.read(&path).await? == b"first\n", "replacement differs");

    let second = connection.files().await?;
    let (left, right) = tokio::join!(
        edit::save(connection, sftp, &path, &saved, b"again\n".to_vec()),
        edit::save(connection, &second, &path, &saved, b"other\n".to_vec())
    );
    let current = match (left, right) {
        (Ok(winner), Err(error)) | (Err(error), Ok(winner))
            if error.to_string().contains("远端文件已变化") =>
        {
            winner
        }
        _ => anyhow::bail!("simultaneous saves did not produce one winner and one conflict"),
    };
    ensure!(
        edit::save(connection, sftp, &path, &saved, b"stale".to_vec())
            .await
            .is_err_and(|e| e.to_string().contains("远端文件已变化")),
        "same-length change went undetected"
    );
    ensure!(
        sftp.read(&path).await? == current.bytes,
        "lost concurrent edit"
    );

    chmod(sftp, &path, 0o600).await?;
    ensure!(
        edit::save(connection, sftp, &path, &current, Vec::new())
            .await
            .is_err_and(|e| e.to_string().contains("远端文件已变化")),
        "mode-only change went undetected"
    );
    let fresh = edit::read(sftp, &path).await?;
    let empty = edit::save(connection, sftp, &path, &fresh, Vec::new()).await?;
    ensure!(sftp.read(&path).await?.is_empty(), "empty save failed");
    ensure!(
        edit::save(connection, sftp, &path, &empty, vec![0; edit::LIMIT + 1])
            .await
            .is_err_and(|e| e.to_string().contains("1 MiB")),
        "oversized write accepted"
    );
    // Start saving in one window before another window renames the same file.
    let moved = SftpString::from(format!("{remote}.new").as_str());
    let (save, rename) = tokio::join!(
        biased;
        edit::save(connection, sftp, &path, &empty, b"last edit".to_vec()),
        edit::rename(connection, &second, &path, &moved)
    );
    rename?;
    let moved_bytes = sftp.read(&moved).await;
    sftp.remove_file(&moved).await?;
    second.close().await?;
    let saved = save?;
    ensure!(
        moved_bytes? == b"last edit",
        "rename lost a concurrent save"
    );
    ensure!(
        edit::save(connection, sftp, &path, &saved, b"stale".to_vec())
            .await
            .is_err_and(|e| e.to_string().contains("远端文件已变化"))
            && !sftp.try_exists(&path).await?,
        "save recreated the original name"
    );
    sftp.create(&path).await?.close().await?;
    sftp.set_metadata(
        &path,
        FileAttributes {
            size: Some(edit::LIMIT as u64 + 1),
            ..FileAttributes::empty()
        },
    )
    .await?;
    ensure!(
        edit::read(sftp, &path)
            .await
            .is_err_and(|e| e.to_string().contains("1 MiB")),
        "oversized read accepted"
    );
    Ok(())
}
