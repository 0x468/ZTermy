mod find;
mod graphics;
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

pub(super) struct Terminal {
    screen: Screen,
    graphics: graphics::Graphics,
    input: mpsc::UnboundedSender<Command>,
    focus: FocusHandle,
    pub(super) font_size: i32,
    geometry: paint::Geometry,
    ime: ime::Composition,
    pointer: pointer::Pointer,
    find: Option<find::FindBar>,
    remote_paste: Option<image_paste::RemotePaste>,
    paste_progress: Option<PasteProgress>,
    sync_timer: Option<(Instant, Task<()>)>,
    _events: Task<()>,
}

pub(super) struct Exited(pub String);
impl EventEmitter<Exited> for Terminal {}

pub(super) struct FindChanged;
impl EventEmitter<FindChanged> for Terminal {}

impl Terminal {
    pub(super) fn local(
        shell: Shell,
        runtime: &tokio::runtime::Handle,
        initial: GridSize,
        cx: &mut Context<Self>,
    ) -> Self {
        let (input, output) = local::start(shell, runtime, initial);
        Self::new(input, output, initial, cx)
    }

    pub(super) fn ssh(
        channel: Channel<client::Msg>,
        connection: Arc<ztermy::ssh::Connection>,
        runtime: &tokio::runtime::Handle,
        initial: GridSize,
        cx: &mut Context<Self>,
    ) -> Self {
        let (input, output) = transport::start(channel, runtime);
        let mut term = Self::new(input, output, initial, cx);
        term.remote_paste = Some(image_paste::RemotePaste::new(connection, runtime.clone()));
        term
    }

    fn new(
        input: mpsc::UnboundedSender<Command>,
        mut output: mpsc::Receiver<Output>,
        initial: GridSize,
        cx: &mut Context<Self>,
    ) -> Self {
        let events = cx.spawn(async move |view, cx| {
            while let Some(first) = output.recv().await {
                let Ok(backlog) = view.update(cx, |terminal, cx| {
                    let mut next = Some(first);
                    let mut bytes = 0;
                    while let Some(packet) = next {
                        match packet {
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
                    terminal.update_graphics(cx);
                    terminal.schedule_sync_timeout(cx);
                    terminal.find_output_changed();
                    cx.notify();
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
        Self {
            screen: Screen::new(initial),
            graphics: Default::default(),
            input,
            focus: cx.focus_handle(),
            font_size: DEFAULT_FONT_SIZE,
            geometry: paint::Geometry::default(),
            ime: ime::Composition::default(),
            pointer: pointer::Pointer::default(),
            find: None,
            remote_paste: None,
            paste_progress: None,
            sync_timer: None,
            _events: events,
        }
    }

    fn update_graphics(&mut self, cx: &mut App) {
        self.graphics.update(&mut self.screen, cx);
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
                    terminal.update_graphics(cx);
                    terminal.find_output_changed();
                    cx.notify();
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
        let shift = window.modifiers().shift;
        div()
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
            .when(!tracking_mouse || shift, |view| view.cursor_text())
            .when(tracking_mouse, |view| {
                view.on_modifiers_changed(cx.listener(
                    move |_, event: &ModifiersChangedEvent, _, cx| {
                        if event.modifiers.shift != shift {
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
                        entity.update(cx, |view, cx| view.paint(bounds, window, cx));
                    },
                )
                .size_full(),
            )
    }
}
