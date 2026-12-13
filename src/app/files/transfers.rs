use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

use anyhow::Context as _;
use gpui_kit::*;
use russh_sftp::protocol::SftpString;
use tokio::sync::{oneshot, watch};
use ztermy::ssh::transfer;

use super::{
    Files, TransferNotice, byte_size,
    center::TransferEvent,
    directory::{Target, display_path, split_parent},
    progress::{ActiveTransfer, Direction, Transferred},
};

impl Files {
    pub(super) fn upload(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("上传文件".into()),
        });
        let parent = self.path.clone();
        let owner = self.owner.clone();
        cx.spawn_in(window, async move |view, cx| {
            if let Ok(Ok(Some(paths))) = picker.await
                && let Some(local) = paths.into_iter().next()
            {
                owner.update(view, cx, |files, window, cx| {
                    files.upload_file(&parent, local, window, cx);
                });
            }
        })
        .detach();
    }

    pub(super) fn upload_error(&mut self, message: &str, cx: &mut Context<Self>) {
        self.transfer_message = Some(TransferNotice::Error(message.into()));
        cx.notify();
    }

    pub(super) fn upload_file(
        &mut self,
        parent: &SftpString,
        local: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(name) = local.file_name().and_then(|name| name.to_str()) else {
            return self.upload_error("文件名无法转换为 UTF-8", cx);
        };
        self.start_transfer(parent.join(name), local, Direction::Upload, window, cx);
    }

    pub(super) fn local_directory<'a>(&'a self, cx: &'a App) -> Option<&'a Path> {
        self.workspace.as_ref()?.local.read(cx).directory()
    }

    pub(super) fn open(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.navigation.editing = false;
        self.navigation.selected = Some(index);
        let entry = &self.entries[index];
        if entry.kind.is_dir() {
            self.open_target(Target::Directory(self.path.join(&entry.name)), window, cx);
            return;
        }
        window.focus(&self.navigation.row, cx);
        if entry.kind.is_symlink() {
            self.open_target(Target::OpenLink(self.path.join(&entry.name)), window, cx);
            return;
        }
        self.listing_error = None;
        self.download_file(entry.name.clone(), entry.size, None, window, cx);
        cx.notify();
    }

    pub(super) fn download_file(
        &mut self,
        name: SftpString,
        size: Option<u64>,
        child: Option<OsString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let remote = self.path.join(&name);
        let Some(directory) = self.local_directory(cx) else {
            return self.choose_download(remote, &name, size, window, cx);
        };
        let mut directory = directory.to_owned();
        if let Some(child) = child {
            directory.push(child);
        }
        if let Some(name) = windows_file_name(&name) {
            directory.push(name);
            self.start_transfer(remote, directory, Direction::Download(size), window, cx);
        } else {
            self.save_as(remote, None, size, &directory, window, cx);
        }
    }

    pub(super) fn choose_download(
        &self,
        remote: SftpString,
        name: &SftpString,
        size: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let directory = self
            .local_directory(cx)
            .map(Path::to_owned)
            .or_else(std::env::home_dir)
            .unwrap_or_default();
        self.save_as(
            remote,
            windows_file_name(name),
            size,
            &directory,
            window,
            cx,
        );
    }

    fn save_as(
        &self,
        remote: SftpString,
        name: Option<&str>,
        size: Option<u64>,
        directory: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let picker = cx.prompt_for_new_path(directory, name);
        let owner = self.owner.clone();
        cx.spawn_in(window, async move |view, cx| {
            if let Ok(Ok(Some(local))) = picker.await {
                owner.update(view, cx, |files, window, cx| {
                    files.start_transfer(remote, local, Direction::Download(size), window, cx)
                });
            }
        })
        .detach();
    }

    fn start_transfer(
        &mut self,
        remote: SftpString,
        local: PathBuf,
        direction: Direction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(sftp) = self.sftp.clone().filter(|_| !self.busy()) else {
            return;
        };
        let (stop, cancel) = oneshot::channel();
        let initial = Transferred::new(0, direction.size_hint());
        let (report, mut progress) = watch::channel(initial);
        let name = local
            .file_name()
            .unwrap_or(local.as_os_str())
            .to_string_lossy()
            .into_owned();
        let active = cx
            .new(|_| ActiveTransfer::new(&name, &display_path(&remote), direction, initial, stop));
        let active_view = active.downgrade();
        self.transfer_message = None;
        cx.emit(TransferEvent::Started(active.clone()));
        self.transfer = Some(active);
        let upload_directory =
            matches!(direction, Direction::Upload).then(|| split_parent(&remote).0);
        // Dropping into a child directory bypasses its listing.
        let check_name = upload_directory.as_ref().is_some_and(|directory| {
            directory != &self.path
                || super::directory::file_index(&self.entries, name.as_bytes()).is_some()
        });
        let download_directory = local
            .parent()
            .filter(|_| matches!(direction, Direction::Download(_)))
            .map(Path::to_owned);
        let mut job = self.runtime.spawn(async move {
            let update = |copied, size| {
                report.send_replace(Transferred::new(copied, size));
            };
            match direction {
                Direction::Upload => {
                    let metadata = tokio::fs::metadata(&local)
                        .await
                        .context("无法读取本机文件")?;
                    if !metadata.is_file() {
                        anyhow::bail!("暂不支持上传文件夹");
                    }
                    if check_name && sftp.symlink_metadata(&remote).await.is_ok() {
                        anyhow::bail!("远端已有同名文件");
                    }
                    let size = Some(metadata.len());
                    update(0, size);
                    transfer::upload(&sftp, &local, remote, cancel, |n| update(n, size)).await
                }
                Direction::Download(size) => {
                    if tokio::fs::symlink_metadata(&local).await.is_ok() {
                        anyhow::bail!("本机已有同名文件，请另存为");
                    }
                    transfer::download(&sftp, remote, &local, cancel, |n| update(n, size)).await
                }
            }
        });
        let owner = self.owner.clone();
        cx.spawn_in(window, async move |view, cx| {
            let result = loop {
                tokio::select! {
                    result = &mut job => break result.map_err(anyhow::Error::from).and_then(|r| r),
                    Ok(()) = progress.changed() => {
                        let bytes = *progress.borrow_and_update();
                        if active_view.update(cx, |active, cx| {
                            active.bytes = bytes;
                            cx.notify();
                        }).is_err() { return; }
                    }
                }
            };
            owner.update(view, cx, |files, window, cx| {
                files.transfer = None;
                if result.is_ok()
                    && upload_directory.as_ref() == Some(&files.path)
                    && files.sftp.is_some()
                    && files.listing.is_none()
                    && !files.navigation.editing
                {
                    files.open_target(Target::Directory(files.path.clone()), window, cx);
                }
                if result.is_ok()
                    && let Some(downloaded) = download_directory
                    && let Some(workspace) = &files.workspace
                    && workspace.local.read(cx).directory() == Some(downloaded.as_path())
                {
                    workspace
                        .local
                        .update(cx, |local, cx| local.refresh(window, cx));
                }
                let notice = match result {
                    Ok(n) => TransferNotice::Completed(format!("{name} · {} 已完成", byte_size(n))),
                    Err(error) => match error.downcast_ref::<transfer::UnconfirmedUpload>() {
                        Some(staging) => TransferNotice::CheckStaging(staging.clone()),
                        None => TransferNotice::Error(format!("{error:#}")),
                    },
                };
                cx.emit(TransferEvent::Finished(notice.clone()));
                files.transfer_message = Some(notice);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

// A server-supplied name must describe exactly one ordinary Windows file.
fn windows_file_name(remote: &SftpString) -> Option<&str> {
    let name = remote.to_str().ok()?;
    if name.is_empty()
        || name.ends_with(['.', ' '])
        || name.contains(['/', '\\', ':', '<', '>', '"', '|', '?', '*'])
        || name.contains(char::is_control)
        || name.encode_utf16().count() > 255
    {
        return None;
    }
    let stem = name
        .split('.')
        .next()?
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    let device = matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|n| {
            matches!(
                n,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        });
    (!device).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::windows_file_name;

    #[test]
    fn direct_download_never_interprets_remote_names_as_windows_paths_or_devices() {
        for name in [
            r"..\outside",
            "/root",
            r"C:\x",
            "x:stream",
            "name.",
            "name ",
            "..",
            "report\n1",
            "nUl.txt",
            "aux .txt",
            "cOm1",
            "LPT².log",
            "CONOUT$",
        ] {
            assert!(windows_file_name(&name.into()).is_none(), "{name}");
        }
        assert!(windows_file_name(&b"\xff".as_slice().into()).is_none());
        assert!(windows_file_name(&"🌲".repeat(128).into()).is_none());
        for name in ["普通文件.txt", ".env", "COM10.txt", "auxiliary"] {
            assert_eq!(windows_file_name(&name.into()), Some(name));
        }
    }
}
