//! Readline erases the rows it drew before SIGWINCH. The grid has already
//! reflowed them, so the same erase may leave a prefix or reach prior output.

use std::collections::VecDeque;

use super::{GridSize, Replies, Screen, Term, TermMode, reflow::CursorOffset};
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
    longer: Option<(usize, usize)>,
    following: VecDeque<CursorLine>,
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
            longer: None,
            following: VecDeque::new(),
            in_prompt: false,
        }
    }

    fn match_erase(&mut self, bytes: &[u8]) -> Option<usize> {
        if self.matched == 0 && bytes.first().is_some_and(|b| *b != b'\r') {
            return None;
        }
        loop {
            let remaining = &self.erase[self.matched..];
            let count = remaining.len().min(bytes.len());
            if remaining[..count] == bytes[..count] {
                return Some(count);
            }
            if self.longer.is_some() {
                return None;
            }
            // SIGWINCH may skip an intermediate width. A later erase must
            // still account for the exact prefix received in earlier packets.
            let next = self.following.pop_front()?.erase_sequence();
            if next.starts_with(&self.erase[..self.matched]) {
                self.erase = next;
            }
        }
    }

    // A longer erase starts with the complete shorter one. Only consume the
    // skipped widths once the extension is confirmed, since a colored prompt
    // also starts with ESC and may be split between packets.
    fn expect_extension(&mut self) -> bool {
        let candidate = self
            .following
            .iter()
            .enumerate()
            .map(|(index, line)| (index, line.erase_sequence()))
            .filter(|(_, seq)| seq.len() > self.erase.len() && seq.starts_with(&self.erase))
            .min_by_key(|(_, seq)| seq.len());
        let Some((index, seq)) = candidate else {
            return false;
        };
        self.longer = Some((self.erase.len(), index));
        self.erase = seq;
        true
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
        let offset = (size.cols < self.size.cols
            && !self.term.mode().contains(TermMode::ALT_SCREEN))
        .then(|| CursorOffset::capture(&self.term));
        self.term.resize(size);
        if let Some(offset) = offset {
            offset.restore(self);
        }
        let Some(before) = before else { return };
        let current = CursorLine::measure(&self.term);
        if before == current {
            return;
        }
        if let Some(redraw) = &mut self.redraw {
            redraw.following.push_back(before);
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
        let passed = redraw.matched.min(redraw.immediate);
        let Some(count) = redraw.match_erase(bytes) else {
            if let Some((short, _)) = redraw.longer {
                let prefix = redraw.erase.split_off(short);
                let consumed = redraw.matched - short;
                self.begin_repaint(redraw, prefix[0]);
                self.parser.advance(&mut self.term, &prefix[..consumed]);
            } else {
                self.parser
                    .advance(&mut self.term, &redraw.erase[passed..redraw.matched]);
            }
            return bytes;
        };
        redraw.matched += count;
        let now = redraw.matched.min(redraw.immediate);
        self.parser.advance(&mut self.term, &bytes[..now - passed]);
        let rest = &bytes[count..];
        if redraw.matched == redraw.erase.len() && !rest.is_empty() {
            if let Some((_, index)) = redraw.longer.take() {
                redraw.following.drain(..=index);
            }
            if rest[0] != b'\x1b' || !redraw.expect_extension() {
                self.begin_repaint(redraw, rest[0]);
                return rest;
            }
        }
        self.redraw = Some(redraw);
        rest
    }

    fn begin_repaint(&mut self, mut redraw: Redraw, next: u8) {
        let cursor = self.term.grid().cursor.point;
        let first = self.term.line_search_left(cursor).line;
        let last = self.term.line_search_right(cursor).line;
        // CR EL CR is also used for progress updates. A different leading
        // printable cell rules out a replay of the wrapped prefix.
        if first < cursor.line
            && redraw.erase == ERASE_ROW
            && next.is_ascii_graphic()
            && self.term.grid()[first][Column(0)].character() != char::from(next)
        {
            return;
        }
        if let Some(old) = redraw.following.pop_front() {
            let mut follow = Redraw::new(old, &CursorLine::measure(&self.term));
            follow.following = redraw.following;
            follow.in_prompt = true;
            self.redraw = Some(follow);
        }
        // Reflow can push the start of a prompt at row zero into history.
        self.term.grid_mut().reset_region(first..=last);
        self.term.goto(first.max(Line(0)).0, 0);
    }
}

#[cfg(test)]
mod tests;
