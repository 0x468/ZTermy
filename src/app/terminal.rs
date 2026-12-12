mod find;
mod graphics;
mod history;
mod image_paste;
mod ime;
mod input;
mod local;
mod paint;
mod pointer;
#[cfg(test)]
mod tests;
mod transport;

use alacritty_terminal::{grid::Scroll, term::TermMode};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use russh::{Channel, client};
use std::{sync::Arc, time::Instant};
use tokio::sync::mpsc;
use ztermy::terminal::{GridSize, Screen};

pub(super) use image_paste::{ImagePasteChanged, PasteProgress};
pub(super) use local::Shell;
use transport::{Command, Output};

const DEFAULT_FONT_SIZE: i32 = 15;

struct Remote {
    connection: Arc<ztermy::ssh::Connection>,
    runtime: tokio::runtime::Handle,
}

pub(super) struct Terminal {
    screen: Screen,
    graphics: graphics::Graphics,
    input: mpsc::UnboundedSender<Command>,
    focus: FocusHandle,
    pub(super) font_size: i32,
    geometry: paint::Geometry,
    history: Entity<history::HistoryBar>,
    ime: ime::Composition,
    pointer: pointer::Pointer,
    find: Option<find::FindBar>,
    remote: Option<Remote>,
    paste_progress: Option<PasteProgress>,
    sync_timer: Option<(Instant, Task<()>)>,
    _focus_events: [Subscription; 3],
    _events: Task<()>,
}

pub(super) struct ShellOpened;
impl EventEmitter<ShellOpened> for Terminal {}

pub(super) struct Exited(pub String);
impl EventEmitter<Exited> for Terminal {}

pub(super) struct FindChanged;
impl EventEmitter<FindChanged> for Terminal {}

pub(super) struct RevealPath(pub String);
impl EventEmitter<RevealPath> for Terminal {}

impl Terminal {
    pub(super) fn local(
        shell: Shell,
        runtime: &tokio::runtime::Handle,
        initial: GridSize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (input, output) = local::start(shell, runtime, initial);
        Self::new(input, output, initial, window, cx)
    }

    pub(super) fn ssh(
        open: impl Future<Output = anyhow::Result<Channel<client::Msg>>> + Send + 'static,
        connection: Arc<ztermy::ssh::Connection>,
        runtime: &tokio::runtime::Handle,
        initial: GridSize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (input, output) = transport::start(open, runtime);
        let mut term = Self::new(input, output, initial, window, cx);
        term.remote = Some(Remote {
            connection,
            runtime: runtime.clone(),
        });
        term
    }

    fn new(
        input: mpsc::UnboundedSender<Command>,
        mut output: mpsc::Receiver<Output>,
        initial: GridSize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let events = cx.spawn(async move |view, cx| {
            while let Some(first) = output.recv().await {
                let Ok(backlog) = view.update(cx, |terminal, cx| {
                    let mut next = Some(first);
                    let mut bytes = 0;
                    while let Some(packet) = next {
                        match packet {
                            Output::Opened => cx.emit(ShellOpened),
                            Output::Data(data) => {
                                bytes += data.len();
                                terminal.screen.feed(&data, |reply| {
                                    let _ = terminal.input.send(Command::Input(reply.into_bytes()));
                                });
                            }
                            Output::Closed(message) => {
                                terminal.cancel_image_paste(cx);
                                if terminal.screen.sync_deadline().is_some() {
                                    terminal.finish_sync();
                                }
                                cx.emit(Exited(message));
                            }
                        }
                        if bytes >= 256 * 1024 {
                            break;
                        }
                        next = output.try_recv().ok();
                    }
                    terminal.schedule_sync_timeout(cx);
                    terminal.present_output(cx);
                    !output.is_empty()
                }) else {
                    break;
                };
                if backlog {
                    tokio::task::yield_now().await;
                }
            }
        });
        cx.on_release(|terminal, cx| terminal.graphics.release(cx))
            .detach();
        let focus = cx.focus_handle();
        let focus_events = [
            cx.on_focus(&focus, window, |terminal, _, _| terminal.report_focus(true)),
            cx.on_blur(&focus, window, |terminal, _, _| {
                terminal.report_focus(false)
            }),
            // A minimized window may not draw the frame that dispatches blur until it is restored.
            cx.observe_window_activation(window, |terminal, window, _| {
                terminal.report_focus(terminal.has_input_focus(window));
            }),
        ];
        let terminal = cx.weak_entity();
        Self {
            screen: Screen::new(initial),
            graphics: Default::default(),
            input,
            focus,
            font_size: DEFAULT_FONT_SIZE,
            geometry: paint::Geometry::default(),
            history: cx.new(|_| history::HistoryBar::new(terminal)),
            ime: ime::Composition::default(),
            pointer: pointer::Pointer::default(),
            find: None,
            remote: None,
            paste_progress: None,
            sync_timer: None,
            _focus_events: focus_events,
            _events: events,
        }
    }

    fn has_input_focus(&self, window: &Window) -> bool {
        window.is_window_active() && self.focus.is_focused(window)
    }

    pub(super) fn owns_focus(&self, window: &Window, cx: &App) -> bool {
        self.focus.is_focused(window)
            || self
                .find
                .as_ref()
                .is_some_and(|find| find.field.focus_handle(cx).is_focused(window))
    }

    fn report_focus(&mut self, focused: bool) {
        if self.screen.term.is_focused == focused {
            return;
        }
        self.screen.term.is_focused = focused;
        if self.screen.term.mode().contains(TermMode::FOCUS_IN_OUT) {
            let report = if focused { b"\x1b[I" } else { b"\x1b[O" };
            let _ = self.input.send(Command::Input(report.to_vec()));
        }
    }

    fn present_output(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = self.screen.take_clipboard_write() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
        self.graphics.update(&mut self.screen, cx);
        self.find_output_changed();
        cx.notify();
    }

    fn has_remote_files(&self) -> bool {
        self.remote
            .as_ref()
            .is_some_and(|remote| !remote.connection.is_closed())
    }

    fn set_font_size(&mut self, size: i32, cx: &mut Context<Self>) {
        let size = size.clamp(8, 48);
        if self.font_size != size {
            self.font_size = size;
            if !self.ime.active() {
                cx.notify();
            }
        }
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
                    terminal.finish_sync();
                    terminal.present_output(cx);
                });
            });
            (time, task)
        });
    }

    fn finish_sync(&mut self) {
        self.screen.finish_sync(|reply| {
            let _ = self.input.send(Command::Input(reply.into_bytes()));
        });
    }

    fn reveal_input(&mut self, cx: &mut Context<Self>) {
        self.history.read(cx).discard_request();
        if self.screen.term.grid().display_offset() != 0 {
            self.screen.term.scroll_display(Scroll::Bottom);
            self.pointer.reset_scroll();
            cx.notify();
        }
    }

    fn send(&mut self, bytes: Vec<u8>, cx: &mut Context<Self>) -> bool {
        self.cancel_image_paste(cx);
        if self.screen.term.selection.take().is_some() {
            cx.notify();
        }
        self.reveal_input(cx);
        self.input.send(Command::Input(bytes)).is_ok()
    }
}

impl Focusable for Terminal {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.find
            .as_ref()
            .map_or_else(|| self.focus.clone(), |find| find.field.focus_handle(cx))
    }
}

impl Render for Terminal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.schedule_find_refresh(cx);
        let entity = cx.entity();
        let layout = entity.clone();
        let tracking_mouse = self.screen.term.mode().intersects(TermMode::MOUSE_MODE);
        let modifiers = window.modifiers();
        let remote_links = !tracking_mouse && self.has_remote_files();
        let linking = remote_links && modifiers == Modifiers::control();
        let hover_cell = if linking {
            self.path_cell(window.mouse_position())
        } else {
            None
        };
        let link = hover_cell
            .and_then(|p| self.screen.path_at(p))
            .map(|hit| hit.range);
        let surface = div()
            .id("terminal")
            .size_full()
            .overflow_hidden()
            .track_focus(&self.focus)
            .tab_index(0)
            .role(Role::Terminal)
            .aria_label("终端")
            .when(window.is_a11y_active(), |view| {
                view.aria_value(self.screen.visible_text())
            })
            .when(!tracking_mouse || modifiers.shift, |view| {
                view.cursor_text()
            })
            .when(link.is_some(), |view| view.cursor_pointer())
            .when(linking, |view| {
                view.on_mouse_move(cx.listener(move |terminal, event: &MouseMoveEvent, _, cx| {
                    if terminal.path_cell(event.position) != hover_cell {
                        cx.notify();
                    }
                }))
                .on_hover(cx.listener(|_, inside: &bool, _, cx| {
                    if !inside {
                        cx.notify();
                    }
                }))
            })
            .when(tracking_mouse || remote_links, |view| {
                view.on_modifiers_changed(cx.listener(
                    move |_, event: &ModifiersChangedEvent, _, cx| {
                        if (tracking_mouse && event.modifiers.shift != modifiers.shift)
                            || (remote_links
                                && (event.modifiers == Modifiers::control()) != linking)
                        {
                            cx.notify();
                        }
                    },
                ))
            })
            .on_key_down(cx.listener(Self::key_down))
            .on_any_mouse_down(cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .map(|mut view| {
                view.interactivity()
                    .on_any_mouse_up(cx.listener(Self::mouse_up));
                for button in [MouseButton::Left, MouseButton::Middle, MouseButton::Right] {
                    view = view.on_mouse_up_out(button, cx.listener(Self::mouse_up));
                }
                view
            })
            .on_scroll(cx.listener(Self::scroll))
            .child(
                canvas(
                    move |bounds, window, cx| {
                        layout.update(cx, |view, cx| view.layout(bounds, window, cx))
                    },
                    move |bounds, _, window, cx| {
                        Self::listen_for_selection_drag(&entity, window);
                        let view = entity.read(cx);
                        let focus = view.focus.clone();
                        window.handle_input(
                            &focus,
                            ElementInputHandler::new(bounds, entity.clone()),
                            cx,
                        );
                        entity.update(cx, |view, cx| view.paint(bounds, link, window, cx));
                    },
                )
                .size_full(),
            );
        div()
            .relative()
            .size_full()
            .child(surface)
            .child(self.history_bar())
    }
}
