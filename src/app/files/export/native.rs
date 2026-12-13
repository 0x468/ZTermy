use std::{cell::Cell, time::Duration};

use gpui_kit::{
    App, BackgroundExecutor, Bounds, MouseButton, MouseMoveEvent, Point, Subscription, Window,
};
use tokio::sync::{oneshot, watch};
use virtual_file_transfer::{
    CancellationToken, TransferHandle, TransferStatus,
    windows::{FileGroup, begin_deferred_drag},
};
use windows::System::{DispatcherQueueController, DispatcherQueueHandler};
use winsafe::{self as win, HWND, co};

pub(in crate::app::files) fn outside(event: &MouseMoveEvent, window: &Window) -> bool {
    event.pressed_button == Some(MouseButton::Left)
        && !Bounds::new(Point::default(), window.viewport_size()).contains(&event.position)
        && win::GetCursorPos()
            .ok()
            .and_then(HWND::WindowFromPoint)
            .is_some_and(|hwnd| hwnd.GetWindowThreadProcessId().1 != std::process::id())
}

// DoDragDrop pumps a nested message loop. Keep it and synchronous stream
// reads off GPUI. Only share input queues for the physical drag.
fn drag(
    ui: u32,
    token: CancellationToken,
    load: impl FnOnce() -> Option<FileGroup> + Send + Sync + 'static,
) -> Result<TransferHandle, TransferStatus> {
    let sta = win::GetCurrentThreadId();
    let primary = if win::GetSystemMetrics(co::SM::SWAPBUTTON) == 0 {
        co::VK::LBUTTON
    } else {
        co::VK::RBUTTON
    };
    if !win::GetAsyncKeyState(primary) {
        return Err(TransferStatus::Cancelled);
    }
    win::AttachThreadInput(sta, ui, true).map_err(|_| TransferStatus::Failed)?;
    let result = begin_deferred_drag(token, load);
    let _ = win::AttachThreadInput(sta, ui, false);
    result.map_err(|_| TransferStatus::Failed)
}

struct Apartment(DispatcherQueueController);

impl Drop for Apartment {
    fn drop(&mut self) {
        let _ = self.0.ShutdownQueueAsync();
    }
}

pub(super) struct Handoff {
    _queue: Apartment,
    escape: Subscription,
    result: oneshot::Receiver<Result<TransferHandle, TransferStatus>>,
}

pub(super) fn start(
    load: impl FnOnce() -> Option<FileGroup> + Send + Sync + 'static,
    stop: watch::Sender<()>,
    cx: &mut App,
) -> windows::core::Result<(Handoff, CancellationToken)> {
    let queue = Apartment(DispatcherQueueController::CreateOnDedicatedThread()?);
    let (send, result) = oneshot::channel();
    let ui = win::GetCurrentThreadId();
    let token = CancellationToken::new();
    let escape_token = token.clone();
    let escape = cx.intercept_keystrokes(move |event, window, cx| {
        if event.keystroke.key == "escape" {
            escape_token.cancel();
            let _ = stop.send(());
            window.prevent_default();
            cx.stop_propagation();
        }
    });
    let once = Cell::new(Some((load, token.clone(), send)));
    let handler = DispatcherQueueHandler::new(move || {
        let (load, token, send) = once.take().unwrap();
        let _ = send.send(drag(ui, token, load));
        Ok(())
    });
    if let Some(capture) = HWND::GetCapture() {
        // Drop the capture guard before OLE takes over the drag.
        drop(capture.SetCapture());
    }
    if !queue.0.DispatcherQueue()?.TryEnqueue(&handler)? {
        return Err(windows::core::Error::empty());
    }
    Ok((
        Handoff {
            _queue: queue,
            escape,
            result,
        },
        token,
    ))
}

impl Handoff {
    // Explorer requests file contents after accepting the drop. Even a cancelled
    // asynchronous copy needs this STA to receive its final EndOperation call.
    pub async fn finish(self, executor: BackgroundExecutor) -> TransferStatus {
        let result = self.result.await;
        drop(self.escape);
        let handle = match result {
            Ok(Ok(handle)) => handle,
            Ok(Err(status)) => return status,
            Err(_) => return TransferStatus::Failed,
        };
        loop {
            match handle.status() {
                TransferStatus::Pending => executor.timer(Duration::from_millis(80)).await,
                status => return status,
            }
        }
    }
}
