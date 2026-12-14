use std::time::Duration;

use alacritty_terminal::{
    grid::{Dimensions, Scroll},
    index::{Point as CellPoint, Side},
    selection::{Selection, SelectionType},
    term::cell::Flags,
};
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

    pub(super) fn selection_anchor(
        &self,
        cell: CellPoint,
        position: Point<Pixels>,
        kind: SelectionType,
    ) -> (CellPoint, Side) {
        // Each cell of a double-width glyph is already one half of the glyph.
        let term = &self.screen.term;
        let flags = term.grid()[cell].flags();
        if flags.contains(Flags::WIDE_CHAR) && kind == SelectionType::Simple {
            // A glyph wrapped at the margin can start with padding on the prior row.
            return (term.expand_wide(cell, Side::Left), Side::Left);
        }
        let midpoint =
            self.geometry.area.left() + self.geometry.width * (cell.column.0 as f32 + 0.5);
        let side = if flags.contains(Flags::WIDE_CHAR_SPACER) {
            Side::Right
        } else if flags.intersects(Flags::WIDE_CHAR | Flags::LEADING_WIDE_CHAR_SPACER)
            || position.x < midpoint
        {
            Side::Left
        } else {
            Side::Right
        };
        (cell, side)
    }

    pub(super) fn update_selection(&mut self, cell: CellPoint, position: Point<Pixels>) {
        let Some(mut selection) = self.screen.term.selection.take() else {
            return;
        };
        let (cell, side) = self.selection_anchor(cell, position, selection.ty);
        selection.update(cell, side);
        if selection.ty == SelectionType::Block
            && let Some(range) = selection.to_range(&self.screen.term)
            && range.start.column > range.end.column
        {
            // Alacritty orders rows before columns. Top-right to bottom-left in
            // one column inverts its range and can run past the right margin.
            // Express the same two edges on adjacent cells, keeping the anchor.
            let mut top = CellPoint::new(range.start.line, cell.column);
            let mut bottom = CellPoint::new(range.end.line, cell.column);
            let edge = if cell.column.0 == 0 {
                top.column += 1;
                Side::Left
            } else {
                bottom.column -= 1;
                Side::Right
            };
            if cell.line == top.line {
                std::mem::swap(&mut top, &mut bottom);
            }
            selection = Selection::new(SelectionType::Block, top, edge);
            selection.update(bottom, edge);
        }
        self.screen.term.selection = Some(selection);
    }

    pub(super) fn extend_selection(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        self.update_selection(self.cell_at(position), position);
        cx.notify();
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
                            || !terminal.has_input_focus(window)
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
