mod manifest;
mod native;
mod reader;

use std::{
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

use gpui_kit::*;
use tokio::sync::{oneshot, watch};
use virtual_file_transfer::{TransferEffect, TransferStatus};

use super::{
    ActiveTransfer, Files,
    center::{TransferEvent, TransferResult},
    directory::{RemoteItem, display_path},
    progress::Transferred,
};
pub(super) use native::outside;
use reader::{Activity, Channel};

fn outcome(status: TransferStatus, activity: &Activity) -> Result<&'static str, &'static str> {
    if status == TransferStatus::Cancelled {
        return Ok("已取消");
    }
    if let Some(reason) = activity.error.get() {
        return Err(reason);
    }
    match status {
        TransferStatus::Dropped
        | TransferStatus::AsyncFinished {
            succeeded: true,
            effect: TransferEffect::Copy,
            ..
        } => Ok("已交给 Windows"),
        TransferStatus::AsyncFinished {
            effect: TransferEffect::None,
            ..
        } => Ok("未复制"),
        _ => Err("拖出未完成"),
    }
}

impl Files {
    pub(super) fn export(
        &mut self,
        items: Vec<RemoteItem>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_write() || !cx.stop_active_drag(window) {
            return;
        }
        let (name, remote) = match items.as_slice() {
            [RemoteItem { name, .. }] => (display_path(name).into_owned(), self.path.join(name)),
            _ => (format!("{} 项", items.len()), self.path.clone()),
        };
        let initial = Transferred::new(
            0,
            items.iter().try_fold(0u64, |n, i| n.checked_add(i.size?)),
        );
        let (running, stop) = watch::channel(());
        let activity = Arc::new(Activity::default());
        let channel = Arc::new(Channel {
            runtime: self.runtime.clone(),
            sftp: self.sftp.clone().unwrap(),
            stop,
            activity: activity.clone(),
        });
        let base = self.path.clone();
        let Ok((handoff, token)) =
            native::start(move || channel.manifest(base, items), running.clone(), cx)
        else {
            return self.transfer_error("无法启动 Windows 拖放", cx);
        };
        let (cancel, mut cancelled) = oneshot::channel();
        let active =
            cx.new(|_| ActiveTransfer::new(&name, &display_path(&remote), "拖出", initial, cancel));
        let progress = active.downgrade();
        self.transfer_message = None;
        cx.emit(crate::app::activity::Update::Transfer(None));
        self.transfer = Some(active);
        let owner = self.owner.clone();
        cx.notify();
        cx.spawn_in(window, async move |view, cx| {
            let mut result = std::pin::pin!(handoff.finish(cx.background_executor().clone()));
            let mut drain = false;
            let mut last = None;
            let status = loop {
                let next = cx.background_executor().timer(Duration::from_millis(100));
                tokio::select! {
                    done = &mut result => break done,
                    _ = &mut cancelled => {
                        token.cancel();
                        let _ = running.send(());
                        drain = true;
                        break TransferStatus::Cancelled;
                    }
                    _ = next => {
                        if !activity.opened.load(Ordering::Relaxed) {
                            continue;
                        }
                        if last.is_none() {
                            let _ = view.update(cx, |files, cx| {
                                cx.emit(TransferEvent::Started(files.transfer.clone().unwrap()));
                            });
                        }
                        let bytes = match activity.summary.get() {
                            Some(s) => Transferred::new(activity.bytes.load(Ordering::Relaxed), s.total),
                            None => Transferred::Scanning,
                        };
                        if last != Some(bytes) {
                            last = Some(bytes);
                            let _ = progress.update(cx, |active, cx| {
                                active.bytes = bytes;
                                cx.notify();
                            });
                        }
                    }
                }
            };
            owner.update(view, cx, |files, _, cx| {
                let active = files.transfer.take().unwrap();
                let status = if token.is_cancelled() {
                    TransferStatus::Cancelled
                } else {
                    status
                };
                let message = match outcome(status, &activity) {
                    Ok(text) => text,
                    Err(reason) => {
                        files.transfer_error(reason, cx);
                        reason
                    }
                };
                if activity.opened.load(Ordering::Relaxed) {
                    if last.is_none() {
                        cx.emit(TransferEvent::Started(active));
                    }
                    cx.emit(TransferEvent::Finished(TransferResult {
                        status: match activity.summary.get() {
                            Some(summary) if summary.ignored > 0 => {
                                format!("{message} · 跳过链接或特殊文件 {}", summary.ignored).into()
                            }
                            _ => message.into(),
                        },
                        selection: None,
                        download: None,
                    }));
                }
                cx.notify();
            });
            if drain {
                let _ = result.await;
            }
        })
        .detach();
    }
}
