use std::{
    env,
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use russh::{
    ChannelMsg,
    keys::{HashAlg, known_hosts::known_host_keys_path},
};
use tokio::{
    sync::{mpsc, oneshot},
    time::timeout,
};
use uuid::Uuid;
use ztermy::ssh::{Connection, Credentials, Endpoint, HostQuestion, transfer};

#[path = "ssh_live/channels.rs"]
mod channels;
#[path = "ssh_live/clipboard.rs"]
mod clipboard;
#[path = "ssh_live/edit.rs"]
mod edit;
#[path = "ssh_live/forward.rs"]
mod forward;
#[path = "ssh_live/interruption.rs"]
mod interruption;
#[path = "ssh_live/throughput.rs"]
mod throughput;

fn lab_key() -> Result<Credentials> {
    let path = env::var_os("ZTERMY_LAB_KEY").context("missing lab key")?;
    Ok(Credentials::Key(
        russh::keys::load_secret_key(path, None)?.into(),
    ))
}

async fn connect_key(
    endpoint: &Endpoint,
    fingerprints: &[String],
    pins: &Path,
) -> Result<Connection> {
    let (ask, mut questions) = mpsc::channel::<HostQuestion>(1);
    let key = lab_key()?;
    let verify = async {
        let question = questions.recv().await.context("missing host identity")?;
        ensure!(
            fingerprints.contains(&question.fingerprint),
            "unexpected fixture identity"
        );
        question
            .decision
            .send(true)
            .map_err(|_| anyhow::anyhow!("connection closed during verification"))
    };
    let (connection, ()) = tokio::try_join!(
        Connection::connect(endpoint, key, pins.to_owned(), ask),
        verify
    )?;
    Ok(connection)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires the owner-provisioned SSH test machine"]
async fn password_and_key_complete_the_same_terminal_and_file_workflow() -> Result<()> {
    let local = tempfile::tempdir()?;
    let pins = local.path().join("hosts");
    let host = env::var("ZTERMY_LAB_HOST")?;
    let port = env::var("ZTERMY_LAB_PORT")?;
    let public_hosts = PathBuf::from(
        env::var_os("ZTERMY_LAB_KNOWN_HOSTS").context("missing independent host keys")?,
    );
    let expected: Vec<_> = known_host_keys_path(&host, port.parse()?, public_hosts)?
        .iter()
        .map(|(_, key)| key.fingerprint(HashAlg::Sha256).to_string())
        .collect();
    ensure!(
        !expected.is_empty(),
        "missing independently recorded server fingerprint"
    );

    let accounts = [
        (
            env::var("ZTERMY_LAB_PASSWORD_USER")?,
            Credentials::Password(env::var("ZTERMY_LAB_PASSWORD")?.into()),
        ),
        (env::var("ZTERMY_LAB_KEY_USER")?, lab_key()?),
    ];
    for (index, (user, credentials)) in accounts.into_iter().enumerate() {
        let endpoint = Endpoint::new(&host, &port, &user)?;
        let (ask, mut questions) = mpsc::channel::<HostQuestion>(1);
        let allowed = expected.clone();
        let trust = tokio::spawn(async move {
            let mut count = 0;
            while let Some(question) = questions.recv().await {
                count += 1;
                let _ = question
                    .decision
                    .send(allowed.contains(&question.fingerprint));
            }
            count
        });
        let session = timeout(
            Duration::from_secs(30),
            Connection::connect(&endpoint, credentials, pins.clone(), ask),
        )
        .await??;
        timeout(Duration::from_secs(15), terminal(&session, &user)).await??;
        timeout(Duration::from_secs(45), files(&session, local.path())).await??;
        timeout(Duration::from_secs(20), clipboard::attachments(&session)).await??;
        if index == 1 {
            timeout(
                Duration::from_secs(20),
                channels::cancel_open(&endpoint, &expected),
            )
            .await??;
            interruption::files(&session, &endpoint, &expected).await?;
            if env::var_os("ZTERMY_LAB_MEASURE_TRANSFER").is_some() {
                throughput::measure(&session, &endpoint, &expected).await?;
            }
        }
        timeout(
            Duration::from_secs(20),
            forward::exercise_and_disconnect(session),
        )
        .await
        .context("forwarding or disconnect timed out")??;
        let prompts = timeout(Duration::from_secs(5), trust).await??;
        ensure!(
            prompts == usize::from(index == 0),
            "first-use trust was not reused"
        );
    }
    let record = std::fs::read_dir(&pins)?
        .next()
        .context("missing saved pin")??;
    tokio::fs::write(record.path(), "SHA256:previous-host-key\n").await?;
    let (ask, mut questions) = mpsc::channel(1);
    let endpoint = Endpoint::new(&host, &port, &env::var("ZTERMY_LAB_PASSWORD_USER")?)?;
    let rejected = timeout(
        Duration::from_secs(10),
        Connection::connect(
            &endpoint,
            Credentials::Password(String::new().into()),
            pins,
            ask,
        ),
    )
    .await?
    .err()
    .context("changed server identity was accepted")?;
    ensure!(
        format!("{rejected:#}").contains("主机密钥已更改"),
        "wrong reason for rejection: {rejected:#}"
    );
    ensure!(
        questions.recv().await.is_none(),
        "changed identity offered first-use confirmation"
    );
    Ok(())
}

async fn terminal(session: &Connection, user: &str) -> Result<()> {
    let mut pty = session
        .shell(
            ztermy::terminal::GridSize::new(80, 24),
            ztermy::ssh::TerminalOptions::default(),
        )
        .await?
        .channel;
    pty.window_change(97, 31, 0, 0).await?;
    pty.data_bytes(b"printf 'ZTERMY:%s:%s\\n' \"$(id -un)\" \"$(stty size)\"; exit 0\r".as_slice())
        .await?;
    let mut output = Vec::new();
    let mut exit_status = None;
    while let Some(message) = pty.wait().await {
        match message {
            ChannelMsg::Data { data } => output.extend_from_slice(&data),
            ChannelMsg::ExitStatus { exit_status: code } => exit_status = Some(code),
            ChannelMsg::Close => break,
            _ => {}
        }
    }
    ensure!(
        exit_status == Some(0),
        "remote Shell failed to exit normally"
    );
    ensure!(
        String::from_utf8_lossy(&output).contains(&format!("ZTERMY:{user}:31 97")),
        "PTY identity or resize did not round-trip"
    );
    Ok(())
}

async fn files(session: &Connection, local: &Path) -> Result<()> {
    let sftp = session.files().await?;
    let directory = format!(".ztermy-test-{}", Uuid::new_v4().simple());
    sftp.create_dir(&*directory).await?;
    let remote = format!("{directory}/payload.bin");
    let result: Result<()> = async {
        let sent = local.join("source.bin");
        let received = local.join("received.bin");
        let content: Vec<_> = (0..=255u8).cycle().take(512 * 1024 + 7).collect();
        tokio::fs::write(&sent, &content).await?;
        let (stop, mut cancel) = oneshot::channel();
        ensure!(
            transfer::upload(&sftp, &sent, &remote, &mut cancel, |_| {}).await?
                == content.len() as u64
        );
        tokio::fs::write(&sent, b"collision").await?;
        ensure!(
            transfer::upload(&sftp, &sent, &remote, &mut cancel, |_| {})
                .await
                .is_err(),
            "existing remote file was overwritten"
        );
        transfer::download(&sftp, &remote, &received, &mut cancel, |_| {}).await?;
        ensure!(
            tokio::fs::read(&received).await? == content,
            "transferred binary differs"
        );
        replacements(&sftp, &remote, &sent, &received).await?;
        tokio::fs::remove_file(&received).await?;
        let _ = stop.send(());
        ensure!(
            transfer::upload(
                &sftp,
                &sent,
                &format!("{directory}/cancelled"),
                &mut cancel,
                |_| {}
            )
            .await
            .is_err()
        );
        edit::exercise(session, &sftp, &remote).await?;
        let names: Vec<_> = sftp
            .read_dir(&*directory)
            .await?
            .map(|entry| entry.file_name())
            .collect();
        ensure!(
            names == ["payload.bin"],
            "partial transfer left files behind"
        );
        Ok(())
    }
    .await;
    let cleanup_file = sftp.remove_file(remote).await;
    let cleanup_dir = sftp.remove_dir(directory).await;
    result?;
    cleanup_file?;
    cleanup_dir?;
    sftp.close().await?;
    Ok(())
}

async fn replacements(
    sftp: &russh_sftp::client::SftpSession,
    remote: &str,
    sent: &Path,
    received: &Path,
) -> Result<()> {
    let original = tokio::fs::read(received).await?;
    let replacement = tokio::fs::read(sent).await?;
    let (mut cancel, progress) = interruption::signal_after(replacement.len() as u64);
    let upload = transfer::replace_remote(sftp, sent, remote, &mut cancel, progress).await;
    ensure!(
        upload.is_err_and(|e| e.to_string() == "传输已取消")
            && sftp.read(remote).await? == original,
        "cancelled replacement damaged the remote file"
    );

    edit::chmod(sftp, &remote.into(), 0o751).await?;
    let before = sftp.symlink_metadata(remote).await?;
    let (_keep, mut cancel) = oneshot::channel();
    transfer::replace_remote(sftp, sent, remote, &mut cancel, |_| {}).await?;
    let after = sftp.symlink_metadata(remote).await?;
    ensure!(
        sftp.read(remote).await? == replacement
            && before.permissions == after.permissions
            && before.uid == after.uid
            && before.gid == after.gid,
        "upload changed the target's mode or ownership, or kept the old contents"
    );

    let (mut stop, progress) = interruption::signal_after(replacement.len() as u64);
    let download = transfer::replace_local(sftp, remote, received, &mut stop, progress).await;
    ensure!(
        download.is_err_and(|e| e.to_string() == "传输已取消")
            && tokio::fs::read(received).await? == original,
        "cancelled replacement damaged the local file"
    );
    let conflict = transfer::replace_local(sftp, remote, received, &mut cancel, |_| {
        std::fs::write(received, b"concurrent edit").unwrap();
    })
    .await;
    ensure!(
        conflict.is_err() && tokio::fs::read(received).await? == b"concurrent edit",
        "download discarded an edit made during the transfer"
    );
    transfer::replace_local(sftp, remote, received, &mut cancel, |_| {}).await?;
    ensure!(tokio::fs::read(received).await? == replacement);
    Ok(())
}
