use std::{
    cell::OnceCell,
    ops::{Deref, DerefMut},
    sync::{Arc, Mutex},
    time::Instant,
};

use bytes::Bytes;
use gpui_kit::{App, ClipboardItem, Context, Task, Window};
use tokio::sync::mpsc;
use ztermy::terminal::Screen;

use super::{
    Command, Exited, FindChanged, Output, ShellOpened, State, Terminal, transport::OUTPUT_CAPACITY,
};

const OFFLOAD_BYTES: usize = 8 * 1024;
const BATCH_BYTES: usize = 128 * 1024;

fn parse(screen: &mut Screen, data: &mut Vec<Bytes>, input: &mpsc::UnboundedSender<Command>) {
    for chunk in data.drain(..) {
        screen.feed(&chunk, |reply| {
            let _ = input.send(Command::Input(reply.into_bytes()));
        });
    }
}

struct Batch {
    screen: Box<Screen>,
    data: Vec<Bytes>,
    input: mpsc::UnboundedSender<Command>,
}

/// The reader waits for each batch before receiving the next one. If the UI
/// needs the grid first (e.g. on tab switch), it can finish the same batch
/// without waiting for a queued worker to start.
pub(super) struct SessionScreen {
    local: OnceCell<Box<Screen>>,
    pending: Arc<Mutex<Option<Batch>>>,
}

impl SessionScreen {
    pub(super) fn new(screen: Screen) -> Self {
        Self {
            local: OnceCell::from(Box::new(screen)),
            pending: Arc::default(),
        }
    }

    pub(super) fn idle_screen(&mut self) -> Option<&mut Screen> {
        self.local.get_mut().map(Box::as_mut)
    }

    fn defer(
        &mut self,
        data: Vec<Bytes>,
        input: mpsc::UnboundedSender<Command>,
        cx: &App,
    ) -> Task<Vec<Bytes>> {
        *self.pending.lock().unwrap() = Some(Batch {
            screen: self.local.take().unwrap(),
            data,
            input,
        });
        let pending = self.pending.clone();
        cx.background_executor().spawn(async move {
            let mut slot = pending.lock().unwrap();
            let Some(batch) = slot.as_mut() else {
                return Vec::new();
            };
            parse(&mut batch.screen, &mut batch.data, &batch.input);
            std::mem::take(&mut batch.data)
        })
    }
}

impl Deref for SessionScreen {
    type Target = Screen;

    fn deref(&self) -> &Screen {
        self.local.get_or_init(|| {
            let mut batch = self.pending.lock().unwrap().take().unwrap();
            parse(&mut batch.screen, &mut batch.data, &batch.input);
            batch.screen
        })
    }
}

impl DerefMut for SessionScreen {
    fn deref_mut(&mut self) -> &mut Screen {
        let _ = Self::deref(self);
        self.local.get_mut().unwrap()
    }
}

impl Terminal {
    pub(super) fn read_output(
        mut output: mpsc::Receiver<Output>,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        cx.spawn(async move |view, cx| {
            let mut data = Vec::with_capacity(OUTPUT_CAPACITY);
            while let Some(first) = output.recv().await {
                let mut next = Some(first);
                let mut bytes = 0;
                while let Some(Output::Data(chunk)) = next {
                    bytes += chunk.len();
                    data.push(chunk);
                    next = if bytes >= BATCH_BYTES || data.len() == OUTPUT_CAPACITY {
                        None
                    } else {
                        output.try_recv().ok()
                    };
                }

                let Ok(worker) = view.update(cx, |term, cx| {
                    // A query can take over a queued batch before the worker returns.
                    if !data.is_empty() {
                        // Hidden tabs can receive OSC colour queries without a layout pass.
                        term.screen.palette = super::paint::palette(cx);
                        term.find_output_changed();
                        if let Some(remote) = &mut term.remote {
                            remote.prompt.output(&data);
                        }
                    }
                    // Keep key echoes and in-progress synchronized frames on the UI thread.
                    if bytes >= OFFLOAD_BYTES
                        && !term.screen.term.is_focused
                        && term.sync_timer.is_none()
                    {
                        return Some(term.screen.defer(
                            std::mem::take(&mut data),
                            term.input.clone(),
                            cx,
                        ));
                    }
                    parse(&mut term.screen, &mut data, &term.input);
                    term.finish_output(next.take(), cx);
                    None
                }) else {
                    break;
                };

                if let Some(worker) = worker {
                    data = worker.await;
                    if view
                        .update(cx, |term, cx| term.finish_output(next, cx))
                        .is_err()
                    {
                        break;
                    }
                } else if !output.is_empty() {
                    tokio::task::yield_now().await;
                }
            }
        })
    }

    fn finish_output(&mut self, event: Option<Output>, cx: &mut Context<Self>) {
        match event {
            Some(Output::Opened) => {
                self.state = State::Running;
                cx.emit(ShellOpened);
            }
            Some(Output::Directory(directory)) => {
                let remote = self.remote.as_mut().unwrap();
                remote.prompt.reported = directory.0.is_some();
                let current = &remote.directory;
                if current.read(cx) != &directory {
                    current.update(cx, |path, cx| {
                        *path = directory;
                        cx.notify();
                    });
                }
            }
            Some(Output::Closed(message)) => {
                if let Some(remote) = &self.remote {
                    remote.directory.update(cx, |path, cx| {
                        if path.0.take().is_some() {
                            cx.notify();
                        }
                    });
                }
                self.cancel_image_paste(cx);
                if self.screen.sync_deadline().is_some() {
                    self.finish_sync(cx);
                }
                let opened = matches!(self.state, State::Running);
                self.state = State::Ended;
                self.ime = Default::default();
                cx.emit(Exited { message, opened });
            }
            _ => {}
        }
        self.schedule_sync_timeout(cx);
        self.present_output(cx);
    }

    pub(in crate::app) fn discard_output(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(find) = self.find.take() {
            if find.has_focus(window, cx) {
                window.focus(&self.focus, cx);
            }
            cx.emit(FindChanged);
        }
        self.history.read(cx).discard_request();
        self.history_trim = Default::default();
        self.pointer = Default::default();
        self.graphics.drop_tiles(cx);
        self.graphics = Default::default();
        self.screen = SessionScreen::new(Screen::new(self.screen.size()));
        self.screen.term.is_focused = self.has_input_focus(window);
        cx.notify();
    }

    fn schedule_sync_timeout(&mut self, cx: &mut Context<Self>) {
        let deadline = self.screen.sync_deadline();
        if self.sync_timer.as_ref().map(|(time, _)| *time) == deadline {
            return;
        }
        self.sync_timer = deadline.map(|time| {
            let timer = cx
                .background_executor()
                .timer(time.saturating_duration_since(Instant::now()));
            let task = cx.spawn(async move |view, cx| {
                timer.await;
                let _ = view.update(cx, |terminal, cx| {
                    terminal.sync_timer = None;
                    terminal.finish_sync(cx);
                    terminal.present_output(cx);
                });
            });
            (time, task)
        });
    }

    fn finish_sync(&mut self, cx: &App) {
        self.find_output_changed();
        self.screen.palette = super::paint::palette(cx);
        self.screen.finish_sync(|reply| {
            let _ = self.input.send(Command::Input(reply.into_bytes()));
        });
    }

    fn present_output(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = self.screen.take_clipboard_write() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
        self.graphics.update(&mut self.screen, cx);
        self.resume_history_trim(cx);
        cx.notify();
        // Let the first reply paint without waiting for the next paced frame.
        if let Some(window) = self.echo_window.take()
            && winsafe::HWND::GetActiveWindow().as_ref() == Some(&window)
        {
            let _ = window.InvalidateRect(None, false);
        }
    }
}

#[cfg(test)]
#[gpui_kit::test]
fn activating_a_tab_can_take_over_a_queued_batch(cx: &mut gpui_kit::TestAppContext) {
    let (input, mut replies) = mpsc::unbounded_channel();
    let mut grid = SessionScreen::new(Screen::new(ztermy::terminal::GridSize::new(80, 24)));
    let batch = vec![Bytes::from_static(b"old\x1b[6n\x1b]52;c;eA==\x07")];
    let _worker = cx.update(|cx| grid.defer(batch, input, cx));
    grid.term.is_focused = true;
    grid.feed(b"-new", |_| {});
    cx.run_until_parked();
    assert_eq!(grid.visible_text(), "old-new");
    assert_eq!(grid.take_clipboard_write(), None);
    assert!(matches!(replies.try_recv(), Ok(Command::Input(bytes)) if bytes == b"\x1b[1;4R"));
    assert!(replies.try_recv().is_err());
}
