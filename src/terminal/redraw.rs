//! Readline erases the rows it drew before SIGWINCH. The grid has already
//! reflowed them, so the same erase may leave a prefix or reach prior output.

use super::{GridSize, Replies, Screen, Term, TermMode};
use alacritty_terminal::{
    index::{Column, Line},
    vte::ansi::Handler,
};

const ERASE_ROW: &[u8] = b"\r\x1b[K\r";
const ERASE_ABOVE: &[u8] = b"\x1b[A\x1b[K\r";

#[derive(PartialEq)]
struct CursorLine {
    above: usize,
    below: usize,
}

impl CursorLine {
    fn measure(term: &Term<Replies>) -> Self {
        let cursor = term.grid().cursor.point;
        let top = term.line_search_left(cursor).line.0;
        let bottom = term.line_search_right(cursor).line.0;
        Self {
            above: (cursor.line.0 - top) as usize,
            below: (bottom - cursor.line.0) as usize,
        }
    }

    // rl_clear_visible_line first visits the last row, then clears upwards.
    fn erase_sequence(&self) -> Vec<u8> {
        let wraps = self.above + self.below;
        let mut erase = Vec::with_capacity(ERASE_ROW.len() + wraps * ERASE_ABOVE.len());
        if self.below > 0 {
            erase.push(b'\r');
            for _ in 0..self.below {
                erase.extend_from_slice(b"\r\n");
            }
        }
        erase.extend_from_slice(ERASE_ROW);
        for _ in 0..wraps {
            erase.extend_from_slice(ERASE_ABOVE);
        }
        erase
    }
}

pub(super) struct Redraw {
    erase: Vec<u8>,
    matched: usize,
    immediate: usize,
    following: Option<CursorLine>,
    in_prompt: bool,
}

impl Redraw {
    fn new(old: CursorLine, current: &CursorLine) -> Self {
        // CR and EL on the same row can be displayed immediately, even if the
        // program is only updating a progress line and never sends more bytes.
        let immediate = if old.below == 0 && current.below == 0 {
            ERASE_ROW.len()
        } else {
            1
        };
        Self {
            erase: old.erase_sequence(),
            matched: 0,
            immediate,
            following: None,
            in_prompt: false,
        }
    }
}

impl Screen {
    fn can_redraw(&self) -> bool {
        let mode = self.term.mode();
        mode.contains(TermMode::BRACKETED_PASTE)
            && !mode.intersects(TermMode::ALT_SCREEN | TermMode::ORIGIN)
            && self.sync_deadline().is_none()
    }

    pub(super) fn resize_grid(&mut self, size: GridSize) {
        let before = (self.size.cols != size.cols && self.can_redraw())
            .then(|| CursorLine::measure(&self.term))
            // A repaint cannot address rows already in scrollback.
            .filter(|line| line.above <= self.term.grid().cursor.point.line.0 as usize);
        self.term.resize(size);
        let Some(before) = before else { return };
        let current = CursorLine::measure(&self.term);
        if before == current {
            return;
        }
        if let Some(redraw) = &mut self.redraw {
            // A second SIGWINCH can arrive before the first repaint does.
            redraw.following = Some(before);
        } else {
            self.redraw = Some(Redraw::new(before, &current));
        }
    }

    // The first response may straddle SSH packets. Only retain the length
    // matched against the known controls, never a copy of the command.
    pub(super) fn reconcile_redraw<'a>(
        &mut self,
        mut redraw: Redraw,
        mut bytes: &'a [u8],
    ) -> &'a [u8] {
        if redraw.in_prompt {
            // A pair of redraws may share one SSH packet. Let the terminal
            // consume the first prompt before interpreting the next erase.
            let end = bytes
                .iter()
                .position(|&b| b == b'\r')
                .unwrap_or(bytes.len());
            self.parser.advance(&mut self.term, &bytes[..end]);
            bytes = &bytes[end..];
            if !self.can_redraw() {
                return bytes;
            }
            redraw.in_prompt = bytes.is_empty();
        }
        let remaining = &redraw.erase[redraw.matched..];
        let count = remaining.len().min(bytes.len());
        let passed = redraw.matched.min(redraw.immediate);
        if remaining[..count] != bytes[..count] {
            self.parser
                .advance(&mut self.term, &redraw.erase[passed..redraw.matched]);
            return bytes;
        }
        redraw.matched += count;
        let now = redraw.matched.min(redraw.immediate);
        self.parser.advance(&mut self.term, &bytes[..now - passed]);
        let rest = &bytes[count..];
        if redraw.matched < redraw.erase.len() || rest.is_empty() {
            self.redraw = Some(redraw);
        } else {
            self.begin_repaint(redraw, rest[0]);
        }
        rest
    }

    fn begin_repaint(&mut self, redraw: Redraw, next: u8) {
        let cursor = self.term.grid().cursor.point;
        let first = self.term.line_search_left(cursor).line;
        let last = self.term.line_search_right(cursor).line;
        // CR EL CR is also used for progress updates. A different leading
        // printable cell rules out a replay of the wrapped prefix.
        if first < cursor.line
            && redraw.erase == ERASE_ROW
            && next.is_ascii_graphic()
            && self.term.grid()[first][Column(0)].c != char::from(next)
        {
            return;
        }
        if let Some(old) = redraw.following {
            let mut follow = Redraw::new(old, &CursorLine::measure(&self.term));
            follow.in_prompt = true;
            self.redraw = Some(follow);
        }
        // Reflow can push the start of a prompt at row zero into history.
        self.term.grid_mut().reset_region(first..=last);
        self.term.goto(first.max(Line(0)).0, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alacritty_terminal::grid::Scroll;

    fn editing(cols: u16, draft: &str) -> Screen {
        let mut screen = Screen::new(GridSize::new(cols, 10));
        screen.feed(b"keep\r\n\x1b[?2004h", |_| {});
        screen.feed(draft.as_bytes(), |_| {});
        screen
    }

    #[test]
    fn resize_during_fragmented_redraw_preserves_previous_output_and_wide_input() {
        let draft = "user$ echo 项目测试";
        let mut screen = editing(28, draft);
        screen.resize(GridSize::new(15, 10));
        screen.feed(b"\r\x1b[", |_| {});
        screen.resize(GridSize::new(12, 10));
        screen.feed(b"K\r", |_| {});
        screen.feed(draft.as_bytes(), |_| {});
        screen.term.scroll_display(Scroll::Top);
        assert_eq!(screen.visible_text().trim(), "keep\nuser$ echo\n项目测试");

        screen.resize(GridSize::new(32, 10));
        for byte in b"\r\x1b[K\r\x1b[A\x1b[K\r" {
            screen.feed(&[*byte], |_| {});
        }
        screen.feed(draft.as_bytes(), |_| {});
        assert_eq!(screen.visible_text().trim(), format!("keep\n{draft}"));
    }

    #[test]
    fn widening_with_cursor_in_middle_keeps_the_editing_position() {
        let draft = "abc$ abcdefghijklmnop";
        let mut screen = editing(13, draft);
        screen.feed(b"\r\x1b[A\x1b[6C", |_| {});
        screen.resize(GridSize::new(40, 10));
        screen.feed(
            b"\r\r\n\r\x1b[K\r\x1b[A\x1b[K\rabc$ abcdefghijklmnop\r\x1b[6CX",
            |_| {},
        );
        assert_eq!(screen.visible_text().trim(), "keep\nabc$ aXcdefghijklmnop");
    }

    #[test]
    fn redraw_after_clear_does_not_leave_a_duplicate_in_scrollback() {
        let mut screen = Screen::new(GridSize::new(60, 8));
        screen.feed(b"\x1b[?2004huser$ echo red green blue", |_| {});
        screen.resize(GridSize::new(14, 8));
        screen.feed(b"\r\x1b[K\ruser$ echo red green blue", |_| {});
        screen.term.scroll_display(Scroll::Top);
        assert_eq!(screen.visible_text().trim(), "user$ echo red\n green blue");
    }

    #[test]
    fn two_redraws_in_one_packet_do_not_erase_the_previous_result() {
        let mut screen = editing(40, "abc$ echo 123456789");
        screen.resize(GridSize::new(13, 10));
        screen.resize(GridSize::new(40, 10));
        screen.feed(
            b"\r\x1b[K\rabc$ echo 123456789\r\x1b[K\r\x1b[A\x1b[K\rabc$ echo 123456789",
            |_| {},
        );
        assert_eq!(screen.visible_text().trim(), "keep\nabc$ echo 123456789");
    }

    #[test]
    fn partial_erase_takes_effect_before_any_more_output() {
        let mut screen = editing(40, "abcdefghijklmnop");
        screen.resize(GridSize::new(12, 10));
        screen.feed(b"\r", |_| {});
        assert_eq!(screen.term.grid().cursor.point.column.0, 0);
        screen.feed(b"\x1b[K", |_| {});
        assert_eq!(screen.visible_text(), "abcdefghijkl");
        screen.feed(b"\r", |_| {});
        screen.feed(b"done", |_| {});
        assert_eq!(screen.visible_text(), "abcdefghijkl\ndone");
    }

    #[test]
    fn ordinary_output_reflows_and_a_different_escape_sequence_still_runs() {
        let mut screen = editing(40, "12345678901234567890123 ls -la");
        screen.resize(GridSize::new(26, 10));
        screen.term.scroll_display(Scroll::Top);
        assert_eq!(
            screen.visible_text().trim(),
            "keep\n12345678901234567890123 ls\n -la"
        );
        screen.feed(b"\r\x1b[", |_| {});
        screen.feed(b"2Kdone", |_| {});
        assert_eq!(
            screen.visible_text().trim(),
            "keep\n12345678901234567890123 ls\ndone"
        );
    }
}
