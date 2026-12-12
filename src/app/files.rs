mod breadcrumbs;
mod create;
mod directory;
mod filter;
mod header;
mod history;
mod menu;
mod navigation;
mod progress;
mod view;

use std::{path::PathBuf, sync::Arc};

use gpui_kit::*;
use russh_sftp::{client::SftpSession, protocol::SftpString};
use tokio::{
    runtime::Handle,
    sync::{oneshot, watch},
};
use ztermy::ssh::{Connection, transfer};

use create::NewFolder;
use directory::{Entry, Resolved, Target, split_parent};
use navigation::Navigation;
use progress::{ActiveTransfer, Direction, Transferred};

pub(super) struct DismissFiles;
impl EventEmitter<DismissFiles> for Files {}

struct Listing {
    worker: tokio::task::AbortHandle,
    _wait: Task<()>,
}
impl Drop for Listing {
    fn drop(&mut self) {
        self.worker.abort();
    }
}

enum TransferNotice {
    Completed(String),
    Error(String),
    CheckStaging(transfer::UnconfirmedUpload),
}

pub(super) struct Files {
    connection: Arc<Connection>,
    sftp: Option<Arc<SftpSession>>,
    runtime: Handle,
    path: SftpString,
    entries: Vec<Entry>,
    navigation: Navigation,
    listing: Option<Listing>,
    new_folder: Option<NewFolder>,
    transfer: Option<Entity<ActiveTransfer>>,
    listing_error: Option<String>,
    transfer_message: Option<TransferNotice>,
}

impl Files {
    pub fn new(
        connection: Arc<Connection>,
        runtime: Handle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            connection,
            sftp: None,
            runtime,
            path: ".".into(),
            entries: Vec::new(),
            navigation: Navigation::new(window, cx),
            listing: None,
            new_folder: None,
            transfer: None,
            listing_error: None,
            transfer_message: None,
        }
    }

    pub fn reconnect(&mut self, connection: Arc<Connection>) {
        self.listing = None;
        self.new_folder = None;
        self.navigation.editing = false;
        self.navigation.filter = None;
        self.sftp = None;
        self.connection = connection;
    }

    pub fn reveal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sftp.is_none() && self.listing.is_none() && !self.connection.is_closed() {
            self.open_target(Target::Directory(self.path.clone()), window, cx);
        }
    }

    pub(super) fn cancel_read(&mut self) {
        self.listing = None;
    }

    pub(super) fn transferring(&self) -> bool {
        self.transfer.is_some()
    }

    fn busy(&self) -> bool {
        self.listing.is_some()
            || self.new_folder.is_some()
            || self.transfer.is_some()
            || self.connection.is_closed()
    }

    fn can_write(&self) -> bool {
        self.sftp.is_some() && !self.busy() && !self.navigation.editing
    }

    fn parent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The last directory may have been removed while disconnected. Resolve
        // its parent from the canonical name without traversing the missing child.
        let (parent, _) = split_parent(&self.path);
        if self.sftp.is_none() {
            self.path = parent.clone();
            self.entries.clear();
            self.navigation.selected = None;
        }
        self.navigation.editing = false;
        self.open_target(Target::Directory(parent), window, cx);
    }

    fn open_target(&mut self, target: Target, window: &mut Window, cx: &mut Context<Self>) {
        self.request(target, None, window, cx);
    }

    fn request(
        &mut self,
        target: Target,
        step: Option<NavigationDirection>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let session = self.sftp.clone();
        let connection = self.connection.clone();
        let opening_link = matches!(target, Target::OpenLink(_));
        self.listing_error = None;
        let job = self.runtime.spawn(async move {
            let sftp = match session {
                Some(sftp) => sftp,
                None => Arc::new(connection.files().await?),
            };
            let resolved = target.resolve(&sftp).await?;
            Ok::<_, anyhow::Error>((sftp, resolved))
        });
        let worker = job.abort_handle();
        let wait = cx.spawn_in(window, async move |view, cx| {
            let result = job.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = view.update_in(cx, |files, window, cx| {
                files.listing = None;
                match result {
                    Ok((sftp, Resolved::Directory(directory))) => {
                        let selection = files.leave_directory(&directory.path, step);
                        files.sftp = Some(sftp);
                        files.show_directory(directory, selection, window, cx);
                    }
                    Ok((_, Resolved::Download { path, name, size })) => {
                        if files.navigation.panel.contains_focused(window, cx) {
                            Self::choose_download(path, &name, size, window, cx);
                        }
                    }
                    Err(error) => {
                        files.listing_error = Some(directory::read_error(&error, opening_link));
                        let panel = &files.navigation.panel;
                        if panel.is_focused(window)
                            || (step.is_some() && panel.contains_focused(window, cx))
                        {
                            files.focus_content(window, cx);
                        }
                    }
                }
                cx.notify();
            });
        });
        self.listing = Some(Listing {
            worker,
            _wait: wait,
        });
        cx.notify();
    }

    fn upload(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("上传文件".into()),
        });
        let parent = self.path.clone();
        cx.spawn_in(window, async move |view, cx| {
            if let Ok(Ok(Some(paths))) = picker.await
                && let Some(local) = paths.into_iter().next()
            {
                let _ = view.update_in(cx, |files, window, cx| {
                    if let Some(name) = local.file_name().and_then(|s| s.to_str()) {
                        files.start_transfer(
                            parent.join(name),
                            local,
                            Direction::Upload,
                            window,
                            cx,
                        );
                    }
                });
            }
        })
        .detach();
    }

    fn open(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.navigation.editing = false;
        self.navigation.selected = Some(index);
        let entry = &self.entries[index];
        let remote = self.path.join(&entry.name);
        if entry.kind.is_dir() {
            self.open_target(Target::Directory(remote), window, cx);
            return;
        }
        window.focus(&self.navigation.row, cx);
        if entry.kind.is_symlink() {
            self.open_target(Target::OpenLink(remote), window, cx);
            return;
        }
        self.listing_error = None;
        Self::choose_download(remote, &entry.name, entry.size, window, cx);
        cx.notify();
    }

    fn choose_download(
        remote: SftpString,
        name: &SftpString,
        size: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = directory::display_path(name);
        let suggested = (!name.contains(['/', '\\', ':', '<', '>', '"', '|', '?', '*']))
            .then_some(name.as_ref());
        let picker = cx.prompt_for_new_path(&std::env::home_dir().unwrap_or_default(), suggested);
        cx.spawn_in(window, async move |view, cx| {
            if let Ok(Ok(Some(local))) = picker.await {
                let _ = view.update_in(cx, |files, window, cx| {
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
        let Some(sftp) = self.sftp.clone() else {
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
        let active = cx.new(|_| ActiveTransfer::new(&name, direction, initial, stop));
        let active_view = active.downgrade();
        self.transfer_message = None;
        self.transfer = Some(active);
        let upload_directory =
            matches!(direction, Direction::Upload).then(|| split_parent(&remote).0);
        let mut job = self.runtime.spawn(async move {
            let update = |copied, size| {
                report.send_replace(Transferred::new(copied, size));
            };
            match direction {
                Direction::Upload => {
                    let size = tokio::fs::metadata(&local).await.ok().map(|m| m.len());
                    update(0, size);
                    transfer::upload(&sftp, &local, remote, cancel, |n| update(n, size)).await
                }
                Direction::Download(size) => {
                    transfer::download(&sftp, remote, &local, cancel, |n| update(n, size)).await
                }
            }
        });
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
            let _ = view.update_in(cx, |files, window, cx| {
                files.transfer = None;
                if result.is_ok()
                    && upload_directory.as_ref() == Some(&files.path)
                    && files.sftp.is_some()
                    && files.listing.is_none()
                    && !files.navigation.editing
                {
                    files.open_target(Target::Directory(files.path.clone()), window, cx);
                }
                files.transfer_message = Some(match result {
                    Ok(n) => TransferNotice::Completed(format!("{name} · {} 已完成", byte_size(n))),
                    Err(error) => match error.downcast_ref::<transfer::UnconfirmedUpload>() {
                        Some(staging) => TransferNotice::CheckStaging(staging.clone()),
                        None => TransferNotice::Error(format!("{error:#}")),
                    },
                });
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

fn byte_size(n: u64) -> String {
    if n < 1024 {
        return format!("{n} B");
    }
    let mut value = n as f64 / 1024.;
    for unit in ["KiB", "MiB", "GiB"] {
        if value < 1024. {
            return format!("{value:.1} {unit}");
        }
        value /= 1024.;
    }
    format!("{value:.1} TiB")
}
