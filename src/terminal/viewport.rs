//! Keep live output and the reader's scroll position anchored across reflow.

use super::{GridSize, Replies, Screen, Term, TermMode, reflow::wrap_width};
use alacritty_terminal::{
    grid::{Dimensions, Scroll},
    index::Line,
    term::cell::{Flags, LineLength},
    vte::ansi::Handler,
};

struct RowAnchor {
    breaks: usize,
    remaining: Option<usize>,
}

fn end_width(term: &Term<Replies>, row: Line) -> usize {
    let cursor = &term.grid().cursor;
    if row == cursor.point.line {
        cursor.point.column.0 + usize::from(cursor.input_needs_wrap)
    } else {
        let cells = &term.grid()[row];
        let len = cells.line_length();
        len.0 + usize::from(len.0 > 0 && cells[len - 1].flags().contains(Flags::WIDE_CHAR))
    }
}

impl RowAnchor {
    // Hard breaks survive reflow. If a line began in history, measure from
    // its end because a narrower grid may evict its beginning entirely.
    fn capture(term: &Term<Replies>, row: Line) -> Self {
        let cursor = term.grid().cursor.point.line;
        let breaks = (row.0..cursor.0)
            .filter(|&i| wrap_width(term, Line(i)).is_none())
            .count();
        let continued = row > term.topmost_line() && wrap_width(term, row - 1).is_some();
        let remaining = continued.then(|| {
            let mut end = row;
            let mut cells = 0;
            while end < cursor {
                let Some(width) = wrap_width(term, end) else {
                    break;
                };
                cells += width;
                end += 1;
            }
            cells + end_width(term, end)
        });
        Self { breaks, remaining }
    }

    fn locate(self, term: &Term<Replies>) -> Line {
        let mut end = term.grid().cursor.point;
        for _ in 0..self.breaks {
            let start = term.line_search_left(end);
            if start.line == term.topmost_line() {
                return start.line;
            }
            end.line = start.line - 1;
        }
        let Some(remaining) = self.remaining else {
            return term.line_search_left(end).line;
        };
        let mut cells = end_width(term, end.line);
        while cells < remaining && end.line > term.topmost_line() {
            let Some(width) = wrap_width(term, end.line - 1) else {
                break;
            };
            cells += width;
            end.line -= 1;
        }
        end.line
    }
}

impl Screen {
    /// Returns whether the text grid changed shape.
    pub fn resize(&mut self, size: GridSize) -> bool {
        let grid = self.term.grid();
        if self.size.cols != size.cols
            && !self.term.mode().contains(TermMode::ALT_SCREEN)
            && grid.cursor.point.line < grid.bottommost_line()
            && grid[grid.bottommost_line()].is_clear()
        {
            // Short output should occupy unused rows before entering history.
            return self.resize_anchored(size);
        }
        self.apply_size(size)
    }

    pub fn resize_conpty(&mut self, size: GridSize) -> bool {
        // ConPTY addresses rows relative to the active screen, including after
        // height-only growth and when the last row is occupied.
        if self.term.mode().contains(TermMode::ALT_SCREEN)
            || self.size.cols == size.cols && self.size.rows >= size.rows
        {
            return self.apply_size(size);
        }
        self.resize_anchored(size)
    }

    fn resize_anchored(&mut self, size: GridSize) -> bool {
        let grid = self.term.grid();
        let cursor = grid.cursor.point.line;
        let saved = grid.saved_cursor.point.line;
        let offset = grid.display_offset() as i32;
        let rewrap = size.cols != self.size.cols;
        let top = rewrap.then(|| RowAnchor::capture(&self.term, Line(0)));
        let history = (rewrap && offset > 0).then(|| RowAnchor::capture(&self.term, Line(-offset)));
        self.apply_size(size);
        let shift = match top {
            Some(top) => top.locate(&self.term).0,
            None => self.term.grid().cursor.point.line.0 - cursor.0,
        };
        self.align_viewport(shift);
        self.term.grid_mut().saved_cursor.point.line = saved.min(self.term.bottommost_line());
        // The line the reader is looking at is independent of the live screen.
        if offset > 0 {
            let target = history.map_or(offset, |row| -row.locate(&self.term).0);
            self.term.scroll_display(Scroll::Delta(
                target - self.term.grid().display_offset() as i32,
            ));
        }
        true
    }

    fn align_viewport(&mut self, shift: i32) {
        if shift > 0 {
            // Return rows which the grid pulled from history to fill the screen.
            self.term.scroll_up(shift as usize);
            self.term.grid_mut().cursor.point.line -= shift;
        } else if shift < 0 {
            self.reclaim_blank_rows((-shift) as usize);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssh_keeps_the_first_output_line_above_a_separate_prompt() {
        for history in [false, true] {
            let mut screen = Screen::new(GridSize::new(16, 6));
            if history {
                screen.feed(b"old\r\n".repeat(9).as_slice(), |_| {});
                screen.feed(b"\x1b[2J\x1b[H", |_| {});
            }
            screen.feed("12345界abc\r\n$ ".as_bytes(), |_| {});
            for _ in 0..3 {
                screen.resize(GridSize::new(6, 6));
                assert_eq!(screen.visible_text(), "12345\n界abc\n$");
                screen.resize(GridSize::new(16, 6));
                assert_eq!(screen.visible_text(), "12345界abc\n$");
            }
            screen.feed(b"echo", |_| {});
            assert_eq!(screen.visible_text(), "12345界abc\n$ echo");
        }
    }

    #[test]
    fn ssh_keeps_scrolled_history_separate_from_the_wrapping_live_screen() {
        let mut screen = Screen::new(GridSize::new(16, 5));
        screen.feed(
            b"0\r\n1\r\n2\r\n3\r\n4\r\n5\r\n6\x1b[2J\x1b[Habcdefghi\r\n$ ",
            |_| {},
        );
        screen.term.scroll_display(Scroll::Delta(2));
        assert_eq!(screen.visible_text(), "5\n6\nabcdefghi\n$");
        screen.resize(GridSize::new(6, 5));
        assert_eq!(screen.visible_text(), "5\n6\nabcdef\nghi\n$");
        screen.term.scroll_display(Scroll::Bottom);
        assert_eq!(screen.visible_text(), "abcdef\nghi\n$");
    }

    #[test]
    fn a_status_line_below_the_prompt_is_not_spare_space() {
        let mut screen = Screen::new(GridSize::new(16, 4));
        screen.feed(b"abcdefghi\r\n$ \x1b[4;1HEND\x1b[2;3H", |_| {});
        screen.resize(GridSize::new(6, 4));
        screen.feed(b"X", |_| {});
        assert_eq!(screen.visible_text(), "ghi\n$ X\n\nEND");
    }

    fn prompt() -> Screen {
        let mut screen = Screen::new(GridSize::new(16, 6));
        screen.feed(
            b"0\r\n1\r\n2\r\n3\r\n4\r\n5\r\nabcdefghi\r\nready\r\nuser> ",
            |_| {},
        );
        screen
    }

    #[test]
    fn absolute_echo_after_repeated_reflow_preserves_the_prompt_and_previous_result() {
        let mut screen = prompt();
        for _ in 0..2 {
            screen.resize_conpty(GridSize::new(8, 6));
            assert_eq!(screen.visible_text(), "4\n5\nabcdefgh\ni\nready\nuser>");
            screen.resize_conpty(GridSize::new(16, 6));
            assert_eq!(screen.visible_text(), "4\n5\nabcdefghi\nready\nuser>");
        }
        let mut reply = String::new();
        screen.feed(b"\x1b[6n", |s| reply.push_str(&s));
        assert_eq!(reply, "\x1b[5;7R");
        screen.feed(b"\x1b[5;7Hecho OK\r\nOK\r\nuser> ", |_| {});
        assert_eq!(
            screen.visible_text(),
            "5\nabcdefghi\nready\nuser> echo OK\nOK\nuser>"
        );
        screen.term.scroll_display(Scroll::Top);
        assert_eq!(screen.visible_text(), "0\n1\n2\n3\n4\n5");
    }

    #[test]
    fn reflow_keeps_the_visible_part_of_a_line_that_began_in_history() {
        let mut screen = Screen::new(GridSize::new(6, 4));
        screen.feed("old\r\n01234界789abcdefghij\r\nOK\r\np>".as_bytes(), |_| {});
        screen.term.scroll_display(Scroll::Delta(1));
        screen.resize_conpty(GridSize::new(8, 6));
        assert_eq!(screen.visible_text(), "01234界7\n89abcdef\nghij\nOK\np>");
        screen.term.scroll_display(Scroll::Bottom);
        assert_eq!(screen.visible_text(), "89abcdef\nghij\nOK\np>");
    }

    #[test]
    fn shrinking_a_long_line_past_the_history_limit_keeps_the_prompt_at_the_bottom() {
        let mut screen = Screen::new(GridSize::new(8, 4));
        screen.term.grid_mut().update_history(4);
        screen.feed(format!("{}\r\np>", "01234567".repeat(6)).as_bytes(), |_| {});
        screen.resize_conpty(GridSize::new(4, 4));
        assert_eq!(screen.visible_text(), "4567\n0123\n4567\np>");
        assert_eq!(screen.term.grid().cursor.point.line, Line(3));
    }

    #[test]
    fn taller_console_keeps_cursor_and_scrollback_separate() {
        let mut screen = prompt();
        screen.term.scroll_display(Scroll::Top);
        screen.resize_conpty(GridSize::new(16, 10));
        assert_eq!(
            screen.visible_text(),
            "0\n1\n2\n3\n4\n5\nabcdefghi\nready\nuser>"
        );
        screen.term.scroll_display(Scroll::Bottom);
        assert_eq!(screen.term.grid().cursor.point.line, Line(5));
        assert_eq!(screen.visible_text(), "3\n4\n5\nabcdefghi\nready\nuser>");
    }
}
