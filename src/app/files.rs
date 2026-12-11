mod directory;
mod navigation;
mod view;

use std::{path::PathBuf, sync::Arc};

use gpui_kit::*;
use russh_sftp::{client::SftpSession, protocol::SftpString};
use tokio::{
    runtime::Handle,
    sync::{oneshot, watch},
};
use ztermy::ssh::{Connection, transfer};

use directory::{Directory, Entry, Target, split_parent};
use navigation::Navigation;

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

struct ActiveTransfer {
    stop: Option<oneshot::Sender<()>>,
}

enum TransferNotice {
    Text(String),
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
    transfer: Option<ActiveTransfer>,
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
            transfer: None,
            listing_error: None,
            transfer_message: None,
        }
    }

    pub fn reconnect(&mut self, connection: Arc<Connection>) {
        self.listing = None;
        self.navigation.editing = false;
        self.sftp = None;
        self.connection = connection;
    }

    pub fn reveal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sftp.is_none() && self.listing.is_none() && !self.connection.is_closed() {
            self.list(Target::Directory(self.path.clone()), window, cx);
        }
    }

    fn busy(&self) -> bool {
        self.listing.is_some() || self.transfer.is_some() || self.connection.is_closed()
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
        self.list(Target::Directory(parent), window, cx);
    }

    fn list(&mut self, target: Target, window: &mut Window, cx: &mut Context<Self>) {
        let session = self.sftp.clone();
        let connection = self.connection.clone();
        self.listing_error = None;
        let job = self.runtime.spawn(async move {
            let sftp = match session {
                Some(sftp) => sftp,
                None => Arc::new(connection.files().await?),
            };
            let directory = Directory::read(&sftp, target).await?;
            Ok::<_, anyhow::Error>((sftp, directory))
        });
        let worker = job.abort_handle();
        let wait = cx.spawn_in(window, async move |view, cx| {
            let result = job.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = view.update_in(cx, |files, window, cx| {
                files.listing = None;
                match result {
                    Ok((sftp, directory)) => {
                        files.sftp = Some(sftp);
                        files.show_directory(directory, window, cx);
                    }
                    Err(error) => files.listing_error = Some(directory::read_error(&error)),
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
                        files.start_transfer(parent.join(name), local, true, window, cx);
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
            self.list(Target::Directory(remote), window, cx);
            return;
        }
        window.focus(&self.navigation.row, cx);
        cx.notify();
        let name = entry.name.to_string_lossy();
        let suggested = (!name.contains(['/', '\\', ':', '<', '>', '"', '|', '?', '*']))
            .then_some(name.as_ref());
        let picker = cx.prompt_for_new_path(&std::env::home_dir().unwrap_or_default(), suggested);
        cx.spawn_in(window, async move |view, cx| {
            if let Ok(Ok(Some(local))) = picker.await {
                let _ = view.update_in(cx, |files, window, cx| {
                    files.start_transfer(remote, local, false, window, cx)
                });
            }
        })
        .detach();
    }

    fn start_transfer(
        &mut self,
        remote: SftpString,
        local: PathBuf,
        upload: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(sftp) = self.sftp.clone() else {
            return;
        };
        let (stop, cancel) = oneshot::channel();
        let (report, mut progress) = watch::channel(0u64);
        let name = local
            .file_name()
            .unwrap_or(local.as_os_str())
            .to_string_lossy()
            .into_owned();
        self.transfer_message = Some(TransferNotice::Text(format!("{name} · 0 B")));
        self.transfer = Some(ActiveTransfer { stop: Some(stop) });
        let upload_directory = upload.then(|| split_parent(&remote).0);
        let mut job = self.runtime.spawn(async move {
            let update = |n| {
                report.send_replace(n);
            };
            if upload {
                transfer::upload(&sftp, &local, remote, cancel, update).await
            } else {
                transfer::download(&sftp, remote, &local, cancel, update).await
            }
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = loop {
                tokio::select! {
                    result = &mut job => break result.map_err(anyhow::Error::from).and_then(|r| r),
                    Ok(()) = progress.changed() => {
                        let bytes = *progress.borrow_and_update();
                        if view.update_in(cx, |files, _, cx| {
                            files.transfer_message = Some(TransferNotice::Text(format!("{name} · {}", byte_size(bytes))));
                            cx.notify();
                        }).is_err() { return; }
                    }
                }
            };
            let _ = view.update_in(cx, |files, window, cx| {
                files.transfer = None;
                if result.is_ok() && upload_directory.as_ref() == Some(&files.path)
                    && files.sftp.is_some() && files.listing.is_none() && !files.navigation.editing
                {
                    files.list(Target::Directory(files.path.clone()), window, cx);
                }
                files.transfer_message = Some(match result {
                    Ok(n) => TransferNotice::Text(format!("{name} · {} 已完成", byte_size(n))),
                    Err(error) => match error.downcast_ref::<transfer::UnconfirmedUpload>() {
                        Some(staging) => TransferNotice::CheckStaging(staging.clone()),
                        None => TransferNotice::Text(format!("{error:#}")),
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
