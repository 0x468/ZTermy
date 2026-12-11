use std::time::Duration;

use alacritty_terminal::grid::{Dimensions, Scroll};
use gpui_kit::*;

use super::{Button, PressOwner, Terminal};

impl Terminal {
    pub(in crate::app::terminal) fn listen_for_selection_drag(
        view: &Entity<Self>,
        window: &mut Window,
    ) {
        let view = view.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase != DispatchPhase::Capture
                || view.read(cx).pointer.buttons[Button::Left as usize] != PressOwner::Selection
            {
                return;
            }
            view.update(cx, |terminal, cx| {
                if event.pressed_button == Some(MouseButton::Left) {
                    terminal.extend_selection(event.position, cx);
                    terminal.track_selection_edge(event.position, window, cx);
                } else {
                    terminal.pointer.buttons[Button::Left as usize] = PressOwner::None;
                    terminal.pointer.edge_scroll = None;
                }
            });
        });
    }

    pub(super) fn extend_selection(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let (cell, side) = self.cell_at(position);
        if let Some(selection) = &mut self.screen.term.selection {
            selection.update(cell, side);
            cx.notify();
        }
    }

    fn edge_scroll_lines(&self, position: Point<Pixels>) -> i32 {
        let grid = self.screen.term.grid();
        let offset = grid.display_offset();
        let top = self.geometry.area.top();
        let bottom = top + self.geometry.height * grid.screen_lines() as f32;
        let (sign, distance, available) = if position.y < top {
            (1, top - position.y, grid.history_size() - offset)
        } else if position.y >= bottom {
            (-1, position.y - bottom, offset)
        } else {
            return 0;
        };
        let rows = 1 + (distance / self.geometry.height) as usize;
        sign * rows.min(8).min(available) as i32
    }

    fn track_selection_edge(
        &mut self,
        position: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.edge_scroll_lines(position) == 0 {
            self.pointer.edge_scroll = None;
        } else if self.pointer.edge_scroll.is_none() {
            self.pointer.edge_scroll = Some(cx.spawn_in(window, async move |view, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(50))
                        .await;
                    let keep_scrolling = view.update_in(cx, |terminal, window, cx| {
                        let position = window.mouse_position();
                        let lines = terminal.edge_scroll_lines(position);
                        if lines == 0
                            || !window.is_window_active()
                            || !terminal.focus.is_focused(window)
                            || terminal.screen.term.selection.is_none()
                        {
                            terminal.pointer.edge_scroll = None;
                            return false;
                        }
                        terminal.screen.term.scroll_display(Scroll::Delta(lines));
                        terminal.extend_selection(position, cx);
                        true
                    });
                    if !matches!(keep_scrolling, Ok(true)) {
                        break;
                    }
                }
            }));
        }
    }
}
