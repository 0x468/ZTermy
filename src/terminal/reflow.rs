use alacritty_terminal::{
    grid::Dimensions,
    index::{Column, Line},
    term::cell::Flags,
};

use super::{Replies, Screen, Term};

impl Screen {
    // Reuse trailing blank rows before pushing a wrapped line into history.
    pub(super) fn reclaim_blank_rows(&mut self, count: usize) {
        let grid = self.term.grid_mut();
        let height = grid.screen_lines();
        let width = grid.columns();
        let spare = (grid.cursor.point.line.0 + 1..height as i32)
            .rev()
            .take(count)
            .take_while(|&i| grid[Line(i)].is_clear())
            .count();
        if spare > 0 {
            let saved = grid.saved_cursor.point.line;
            grid.resize(false, height - spare, width);
            grid.resize(false, height, width);
            grid.saved_cursor.point.line = saved;
        }
    }
}

pub(super) fn wrap_width(term: &Term<Replies>, row: Line) -> Option<usize> {
    let flags = term.grid()[row][term.last_column()].flags();
    flags
        .contains(Flags::WRAPLINE)
        .then(|| term.columns() - usize::from(flags.contains(Flags::LEADING_WIDE_CHAR_SPACER)))
}

/// A wide glyph moved to the next row leaves a spacer at the right edge.
/// The spacer takes a physical column but contributes no text to the line.
pub(super) struct CursorOffset(usize);

impl CursorOffset {
    pub fn capture(term: &Term<Replies>) -> Self {
        let cursor = &term.grid().cursor;
        let mut cells = cursor.point.column.0 + usize::from(cursor.input_needs_wrap);
        let mut row = cursor.point.line;
        while row > term.topmost_line()
            && let Some(width) = wrap_width(term, row - 1)
        {
            cells += width;
            row -= 1;
        }
        Self(cells)
    }

    pub fn restore(self, screen: &mut Screen) {
        let mut cells = self.0;
        let term = &screen.term;
        let mut row = term.line_search_left(term.grid().cursor.point).line;
        if row.0 < 0 {
            screen.reclaim_blank_rows((-row.0) as usize);
            row = screen
                .term
                .line_search_left(screen.term.grid().cursor.point)
                .line;
        }
        let term = &mut screen.term;
        let mut spacer = false;
        while row < term.bottommost_line()
            && let Some(width) = wrap_width(term, row)
        {
            if cells < width {
                break;
            }
            spacer |= width < term.columns();
            cells -= width;
            row += 1;
        }
        // Leave ordinary reflow and lines truncated by the scrollback limit
        // to the grid. The cursor must stay on the live screen.
        if spacer && row.0 >= 0 && cells <= term.columns() {
            let wrap = cells == term.columns();
            let cursor = &mut term.grid_mut().cursor;
            cursor.point.line = row;
            cursor.point.column = Column(cells - usize::from(wrap));
            cursor.input_needs_wrap = wrap;
        }
    }
}
