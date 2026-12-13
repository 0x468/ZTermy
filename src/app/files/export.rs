mod native;
mod reader;

use std::{
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

use gpui_kit::*;
use russh_sftp::protocol::SftpString;
use tokio::sync::{oneshot, watch};
use virtual_file_transfer::{TransferEffect, TransferStatus};

use super::{
    ActiveTransfer, Files, TransferNotice,
    center::{TransferEvent, TransferResult},
    directory::display_path,
    progress::Transferred,
};
pub(super) use native::outside;
use reader::{Activity, Channel};

pub(super) type Item = (SftpString, Option<u64>);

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
    pub(super) fn export(&mut self, items: Vec<Item>, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_write() || !cx.stop_active_drag(window) {
            return;
        }
        let (name, remote) = match items.as_slice() {
            [(name, _)] => (display_path(name).into_owned(), self.path.join(name)),
            _ => (format!("{} 个文件", items.len()), self.path.clone()),
        };
        let total = items
            .iter()
            .try_fold(0u64, |n, (_, size)| n.checked_add((*size)?));
        let (running, stop) = watch::channel(());
        let activity = Arc::new(Activity::default());
        let channel = Channel {
            runtime: self.runtime.clone(),
            sftp: self.sftp.clone().unwrap(),
            stop,
            activity: activity.clone(),
        };
        let Some(files) = items
            .into_iter()
            .map(|item| channel.offer(&self.path, item))
            .collect()
        else {
            return self.transfer_error("文件名不适用于 Windows，请另存为", cx);
        };
        let Ok((handoff, token)) = native::start(files, cx) else {
            return self.transfer_error("无法启动 Windows 拖放", cx);
        };
        let (cancel, mut cancelled) = oneshot::channel();
        let active = cx.new(|_| {
            ActiveTransfer::new(
                &name,
                &display_path(&remote),
                "拖出",
                Transferred::new(0, total),
                cancel,
            )
        });
        let progress = active.downgrade();
        self.transfer_message = None;
        self.transfer = Some(active);
        let owner = self.owner.clone();
        cx.notify();
        cx.spawn_in(window, async move |view, cx| {
            let mut result = std::pin::pin!(handoff.finish(cx.background_executor().clone()));
            let mut started = false;
            let mut drain = false;
            let mut last = 0;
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
                        if !started && activity.opened.load(Ordering::Relaxed) {
                            started = true;
                            let _ = view.update(cx, |files, cx| {
                                cx.emit(TransferEvent::Started(files.transfer.clone().unwrap()));
                            });
                        }
                        let bytes = activity.bytes.load(Ordering::Relaxed);
                        if bytes != last {
                            last = bytes;
                            let _ = progress.update(cx, |active, cx| {
                                active.bytes = Transferred::new(bytes, total);
                                cx.notify();
                            });
                        }
                    }
                }
            };
            owner.update(view, cx, |files, _, cx| {
                let active = files.transfer.take().unwrap();
                let message = match outcome(status, &activity) {
                    Ok(text) => text,
                    Err(reason) => {
                        files.transfer_message = Some(TransferNotice::Error(reason.into()));
                        reason
                    }
                };
                if started || activity.opened.load(Ordering::Relaxed) {
                    if !started {
                        cx.emit(TransferEvent::Started(active));
                    }
                    cx.emit(TransferEvent::Finished(TransferResult {
                        status: message.into(),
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
