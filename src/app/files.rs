mod view;

use std::{path::PathBuf, sync::Arc};

use gpui_kit::*;
use russh_sftp::{
    client::SftpSession,
    protocol::{FileType, SftpString},
};
use tokio::{
    runtime::Handle,
    sync::{oneshot, watch},
};
use ztermy::ssh::{Connection, transfer};

struct Entry {
    name: SftpString,
    kind: FileType,
    size: Option<u64>,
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
    listing: Option<Task<()>>,
    transfer: Option<ActiveTransfer>,
    listing_error: Option<String>,
    transfer_message: Option<TransferNotice>,
}

impl Files {
    pub fn new(connection: Arc<Connection>, runtime: Handle) -> Self {
        Self {
            connection,
            sftp: None,
            runtime,
            path: ".".into(),
            entries: Vec::new(),
            listing: None,
            transfer: None,
            listing_error: None,
            transfer_message: None,
        }
    }

    pub fn reconnect(&mut self, connection: Arc<Connection>) {
        self.listing = None;
        self.sftp = None;
        self.connection = connection;
    }

    pub fn reveal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sftp.is_none() && self.listing.is_none() && !self.connection.is_closed() {
            self.list(self.path.clone(), window, cx);
        }
    }

    fn busy(&self) -> bool {
        self.listing.is_some() || self.transfer.is_some() || self.connection.is_closed()
    }

    fn parent(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        // The last directory may have been removed while disconnected. Resolve
        // its parent from the canonical name without traversing the missing child.
        let bytes = self.path.as_bytes();
        let bytes = bytes.strip_suffix(b"/").unwrap_or(bytes);
        self.path = match bytes.iter().rposition(|&byte| byte == b'/') {
            Some(separator) => SftpString::from(&bytes[..separator.max(1)]),
            None => "..".into(),
        };
        self.entries.clear();
        self.list(self.path.clone(), window, cx);
    }

    fn list(&mut self, path: SftpString, window: &mut Window, cx: &mut Context<Self>) {
        let session = self.sftp.clone();
        let connection = self.connection.clone();
        self.listing_error = None;
        let job = self.runtime.spawn(async move {
            let sftp = match session {
                Some(sftp) => sftp,
                None => Arc::new(connection.files().await?),
            };
            let path = sftp.canonicalize(path).await?;
            let mut entries = sftp
                .read_dir(&path)
                .await?
                .map(|e| Entry {
                    name: e.file_name(),
                    kind: e.file_type(),
                    size: e.metadata().size,
                })
                .collect::<Vec<_>>();
            entries.sort_by(|a, b| {
                b.kind
                    .is_dir()
                    .cmp(&a.kind.is_dir())
                    .then_with(|| a.name.cmp(&b.name))
            });
            Ok::<_, anyhow::Error>((sftp, path, entries))
        });
        self.listing = Some(cx.spawn_in(window, async move |view, cx| {
            let result = job.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = view.update_in(cx, |files, _, cx| {
                files.listing = None;
                match result {
                    Ok((sftp, path, entries)) => {
                        files.sftp = Some(sftp);
                        files.path = path;
                        files.entries = entries;
                    }
                    Err(error) => files.listing_error = Some(format!("读取目录失败 · {error:#}")),
                }
                cx.notify();
            });
        }));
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
        let entry = &self.entries[index];
        let remote = self.path.join(&entry.name);
        if entry.kind.is_dir() {
            self.list(remote, window, cx);
            return;
        }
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
                if upload && result.is_ok() && files.sftp.is_some() {
                    files.list(files.path.clone(), window, cx);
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
