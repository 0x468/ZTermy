mod ime;
mod input;
mod local;
mod paint;
#[cfg(test)]
mod tests;
mod transport;

use alacritty_terminal::{
    grid::{Dimensions, Scroll},
    index::{Column, Line, Point as CellPoint, Side},
    selection::{Selection, SelectionType},
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use russh::{Channel, client};
use std::time::Instant;
use tokio::sync::mpsc;
use ztermy::terminal::{GridSize, Screen};

pub(super) use local::Shell;
use transport::{Command, Output};

pub(super) struct Terminal {
    screen: Screen,
    input: mpsc::UnboundedSender<Command>,
    focus: FocusHandle,
    geometry: paint::Geometry,
    ime: ime::Composition,
    drag: bool,
    scroll_remainder: f32,
    sync_timer: Option<(Instant, Task<()>)>,
    _events: Task<()>,
}

pub(super) struct Exited(pub String);
impl EventEmitter<Exited> for Terminal {}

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
        runtime: &tokio::runtime::Handle,
        initial: GridSize,
        cx: &mut Context<Self>,
    ) -> Self {
        let (input, output) = transport::start(channel, runtime);
        Self::new(input, output, initial, cx)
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
        Self {
            screen: Screen::new(initial),
            input,
            focus: cx.focus_handle(),
            geometry: paint::Geometry::default(),
            ime: ime::Composition::default(),
            drag: false,
            scroll_remainder: 0.,
            sync_timer: None,
            _events: events,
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
            self.scroll_remainder = 0.;
            cx.notify();
        }
    }

    fn send(&mut self, bytes: Vec<u8>, cx: &mut Context<Self>) {
        self.reveal_input(cx);
        let _ = self.input.send(Command::Input(bytes));
    }

    fn cell_at(&self, point: Point<Pixels>) -> (CellPoint, Side) {
        let grid = &self.screen.term;
        let local = point - self.geometry.area.origin;
        let x = (local.x / self.geometry.width).max(0.);
        let y = (local.y / self.geometry.height).floor() as i32;
        let row = y.clamp(0, grid.screen_lines() as i32 - 1) - grid.grid().display_offset() as i32;
        let column = (x as usize).min(grid.columns() - 1);
        (
            CellPoint::new(Line(row), Column(column)),
            if x.fract() < 0.5 {
                Side::Left
            } else {
                Side::Right
            },
        )
    }

    fn mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let (cell, side) = self.cell_at(ev.position);
        let selection = match ev.click_count {
            2 => SelectionType::Semantic,
            3.. => SelectionType::Lines,
            _ => SelectionType::Simple,
        };
        self.screen.term.selection = Some(Selection::new(selection, cell, side));
        self.drag = true;
        cx.notify();
    }

    fn mouse_move(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.drag && ev.pressed_button == Some(MouseButton::Left) {
            let (cell, side) = self.cell_at(ev.position);
            if let Some(selection) = &mut self.screen.term.selection {
                selection.update(cell, side);
                cx.notify();
            }
        }
    }

    fn scroll(&mut self, ev: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.ime.active() {
            return;
        }
        self.scroll_remainder +=
            ev.delta.pixel_delta(self.geometry.height).y / self.geometry.height;
        let lines = self.scroll_remainder.trunc() as i32;
        if lines != 0 {
            self.scroll_remainder -= lines as f32;
            self.screen.term.scroll_display(Scroll::Delta(lines));
            cx.notify();
        }
    }
}

impl Focusable for Terminal {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Terminal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity();
        let layout = entity.clone();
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
            .cursor_text()
            .on_key_down(cx.listener(Self::key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.drag = false),
            )
            .on_scroll(cx.listener(Self::scroll))
            .child(
                canvas(
                    move |bounds, window, cx| {
                        layout.update(cx, |view, cx| view.layout(bounds, window, cx))
                    },
                    move |bounds, _, window, cx| {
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
