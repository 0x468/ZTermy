use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    sync::Arc,
};

use crate::app::activity::{Transfer, Update};
use gpui_kit::{component::WindowExt, *};
use russh_sftp::{client::SftpSession, protocol::SftpString};
use tokio::sync::{mpsc, oneshot, watch};
use ztermy::ssh::transfer;

use super::{
    Files, TransferNotice, byte_size,
    center::{DownloadLocation, TransferEvent, TransferResult},
    directory::{RemoteItem, Target, display_path},
    job::{Destination, Direction, Job, Outcome, windows_file_name},
    progress::{ActiveTransfer, Transferred},
};

impl Files {
    pub(super) fn transfer_error(&mut self, message: &str, cx: &mut Context<Self>) {
        self.transfer_message = Some(TransferNotice::Error(message.into()));
        cx.emit(Update::Transfer(Some(Transfer::Failed)));
        cx.notify();
    }

    pub(super) fn upload_files(
        &mut self,
        parent: SftpString,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty() {
            return;
        }
        let listing = (parent == self.path).then_some(self.entries.as_slice());
        match Job::upload(parent, paths, listing) {
            Ok(job) => self.start_transfer(job, window, cx),
            Err(error) => self.transfer_error(&error.to_string(), cx),
        }
    }

    pub(super) fn local_directory<'a>(&'a self, cx: &'a App) -> Option<&'a Path> {
        self.workspace.as_ref()?.local.read(cx).directory()
    }

    pub(super) fn open(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.navigation.address = None;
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

    fn download_directory(&self, child: Option<OsString>, cx: &App) -> Option<PathBuf> {
        let mut directory = self.local_directory(cx)?.to_owned();
        if let Some(child) = child {
            directory.push(child);
        }
        Some(directory)
    }

    pub(super) fn download_files(
        &mut self,
        items: Vec<RemoteItem>,
        child: Option<OsString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match items.as_slice() {
            [] => return,
            [item] if !item.is_dir => {
                return self.download_file(item.name.clone(), item.size, child, window, cx);
            }
            _ => {}
        }
        let Some(directory) = self.download_directory(child, cx) else {
            return;
        };
        self.download_into(self.path.clone(), directory, items, window, cx);
    }

    pub(super) fn download_into(
        &mut self,
        parent: SftpString,
        directory: PathBuf,
        items: Vec<RemoteItem>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match Job::downloads(parent, directory, items) {
            Ok(job) => self.start_transfer(job, window, cx),
            Err(item) => self.transfer_error(
                &format!(
                    "“{}”无法在 Windows 中保存，{}",
                    display_path(&item.name),
                    if item.is_dir {
                        "请先重命名"
                    } else {
                        "请单独另存"
                    }
                ),
                cx,
            ),
        }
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
        let Some(mut directory) = self.download_directory(child, cx) else {
            return self.choose_download(remote, &name, size, window, cx);
        };
        if let Some(name) = windows_file_name(&name) {
            directory.push(name);
            self.start_transfer(Job::download(remote, directory, size), window, cx);
        } else {
            self.save_as(remote, None, size, &directory, window, cx);
        }
    }

    pub(super) fn start_transfer(
        &mut self,
        mut job: Job,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(sftp) = self.sftp.clone().filter(|_| !self.busy()) else {
            return;
        };
        let preferences = crate::app::settings::preferences(cx);
        job.policy = match job.direction() {
            Direction::Upload => preferences.upload_conflict,
            Direction::Download => preferences.download_conflict,
        };
        cx.emit(Update::Transfer(None));
        self.run_item(job, sftp, window, cx);
    }

    fn run_item(
        &mut self,
        mut job: Job,
        sftp: Arc<SftpSession>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let item = job.item();
        let name = item
            .local
            .file_name()
            .unwrap_or(item.local.as_os_str())
            .to_string_lossy()
            .into_owned();
        let (stop, cancel) = oneshot::channel();
        let initial = Transferred::new(0, item.size);
        let (report, mut progress) = watch::channel(initial);
        let active = cx.new(|_| {
            ActiveTransfer::new(
                &name,
                &display_path(&item.remote),
                &item.action,
                initial,
                stop,
            )
        });
        let active_view = active.downgrade();
        self.transfer_message = None;
        cx.emit(TransferEvent::Started(active.clone()));
        self.transfer = Some(active);
        let (conflicts, mut requests) = mpsc::unbounded_channel();
        let mut worker = self.runtime.spawn(async move {
            let result = job.run(&sftp, item, cancel, report, conflicts).await;
            ((job, sftp), result)
        });
        let owner = self.owner.clone();
        cx.spawn_in(window, async move |view, cx| {
            let result = loop {
                tokio::select! {
                    result = &mut worker => break result,
                    Some(request) = requests.recv() => {
                        owner.update(view.clone(), cx, |files, _, cx| {
                            files.prompt = Some(super::conflict::Prompt::Waiting(request));
                            if files.connection.is_closed() {
                                // Disconnect raced the queued question.
                                files.disconnect(cx);
                            } else {
                                cx.emit(Update::Transfer(Some(Transfer::Conflict)));
                            }
                        });
                    }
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
                if let Some(super::conflict::Prompt::Open(id)) = files.prompt.take() {
                    window.close_dialog_by_id(id, cx);
                }
                let cancelled = files.transfer.take().unwrap().read(cx).cancelled();
                let (job, result) = match result {
                    Ok((job, outcome)) => (Some(job), outcome),
                    Err(error) => (None, Err(error.into())),
                };
                files.finish_transfer(job, result, &name, cancelled, window, cx);
            });
        })
        .detach();
        cx.notify();
    }

    fn finish_transfer(
        &mut self,
        job: Option<(Job, Arc<SftpSession>)>,
        result: anyhow::Result<Outcome>,
        name: &str,
        cancelled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut notice = match &result {
            Ok(Outcome::Copied { bytes, download }) => TransferNotice::Completed(
                format!("{name} · {} 已完成", byte_size(*bytes)),
                download.as_ref().map(DownloadLocation::new),
            ),
            Ok(Outcome::Folder(message)) => TransferNotice::Completed(message.clone(), None),
            Ok(Outcome::Ignored) => TransferNotice::Completed("已跳过链接或特殊文件".into(), None),
            Ok(Outcome::Skipped) => TransferNotice::Completed("已跳过同名文件".into(), None),
            Err(error) => match error.downcast_ref::<transfer::UnconfirmedUpload>() {
                Some(staging) => TransferNotice::CheckStaging(staging.clone()),
                None => TransferNotice::Error(format!("{error:#}")),
            },
        };
        let (status, download) = match &notice {
            TransferNotice::Completed(_, file) if matches!(result, Ok(Outcome::Copied { .. })) => {
                ("已完成".into(), file.clone())
            }
            TransferNotice::Completed(text, _) | TransferNotice::Error(text) => {
                (text.clone().into(), None)
            }
            TransferNotice::CheckStaging(staging) => (staging.to_string().into(), None),
        };
        // A failed selection check belongs to the batch, not its first file.
        let selection = job
            .as_ref()
            .and_then(|(job, _)| job.unchecked_selection())
            .map(|(count, parent)| {
                format!("上传 {count} 个项目 · {}", display_path(parent)).into()
            });
        cx.emit(TransferEvent::Finished(TransferResult {
            status,
            selection,
            download,
        }));

        if let Some((mut job, sftp)) = job {
            if let Ok(outcome) = result {
                let more = job.record(&outcome);
                // A cancellation during the final rename still stops the next item.
                if more
                    && !cancelled
                    && !self.connection.is_closed()
                    && self
                        .sftp
                        .as_ref()
                        .is_some_and(|current| Arc::ptr_eq(current, &sftp))
                {
                    return self.run_item(job, sftp, window, cx);
                }
                if more {
                    let reason = if cancelled {
                        "传输已取消"
                    } else {
                        "连接已断开"
                    };
                    notice = TransferNotice::Error(format!("{reason} · {}", job.summary()));
                } else if job.multiple() {
                    notice = TransferNotice::Completed(job.summary(), None);
                }
            } else if job.has_results()
                && let TransferNotice::Error(message) = &mut notice
            {
                *message = format!("{message}\n{}", job.summary());
            }
            match job.destination() {
                Some(Destination::Remote(parent)) if parent == &self.path => {
                    if self.navigation.address.is_some() {
                        self.navigation.refresh_after_edit = true;
                    } else if self.can_write() {
                        self.open_target(Target::Directory(parent.clone()), window, cx);
                    }
                }
                Some(Destination::Local(directory)) => {
                    if let Some(workspace) = &self.workspace {
                        workspace
                            .local
                            .update(cx, |local, cx| local.after_download(directory, window, cx));
                    }
                }
                _ => {}
            }
        }
        cx.emit(Update::Transfer(match &notice {
            TransferNotice::CheckStaging(_) => Some(Transfer::Check),
            TransferNotice::Error(_) if !cancelled => Some(Transfer::Failed),
            _ => None,
        }));
        self.transfer_message = Some(notice);
        cx.notify();
    }
}
