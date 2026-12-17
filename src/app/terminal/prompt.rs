use std::time::{Duration, Instant};

use alacritty_terminal::term::TermMode;
use bytes::Bytes;
use gpui_kit::{Context, Window, component::WindowExt};
use ztermy::terminal::Screen;

use super::{ShellActivity, Terminal};

pub(in crate::app) const DIRECTORY_DEBOUNCE: Duration = Duration::from_millis(150);

// Readline and ZLE re-enable bracketed paste at the start of line editing.
// The mode bit alone can still describe the previous prompt during SSH latency.
const BEGIN_EDIT: &[u8] = b"\x1b[?2004h";

#[derive(Default)]
enum Response {
    #[default]
    Idle,
    Waiting,
    Burst(Instant),
}

#[derive(Default)]
pub(super) struct Prompt {
    matched: usize,
    editing: bool,
    response: Response,
    pub(super) reported: bool,
}

impl Prompt {
    pub fn input(&mut self, bytes: &[u8], mode: TermMode) -> bool {
        self.matched = 0;
        self.reported = false;
        // The parent shell has a fresh prompt when 'q' exits a pager.
        let submitted = matches!(bytes.last(), Some(b'\r' | b'\n' | 3 | 4));
        let main = !mode.intersects(TermMode::ALT_SCREEN | TermMode::MOUSE_MODE);
        self.editing = main && mode.contains(TermMode::BRACKETED_PASTE) && !submitted;
        // Even the bracketed-paste bit may describe the previous command.
        self.response = if main && submitted {
            Response::Waiting
        } else {
            Response::Idle
        };
        submitted
    }

    // A fresh line editor is a scheduling hint, never proof of a shell or path.
    pub fn output(&mut self, chunks: &[Bytes]) -> Option<ShellActivity> {
        if self.editing || self.matched == BEGIN_EDIT.len() {
            return None;
        }
        for chunk in chunks {
            if self.matched == 0 && !chunk.contains(&0x1b) {
                continue;
            }
            for &byte in chunk {
                if byte == BEGIN_EDIT[self.matched] {
                    self.matched += 1;
                    if self.matched == BEGIN_EDIT.len() {
                        self.response = Response::Idle;
                        return Some(ShellActivity::Prompt);
                    }
                } else {
                    self.matched = usize::from(byte == 0x1b);
                }
            }
        }
        if matches!(self.response, Response::Idle) {
            return None;
        }
        self.response_at(Instant::now())
    }

    // Measure from the first reply, not Enter: a slow link can delay the echo.
    // Allow one more lookup if output resumes after a quiet gap (e.g. sleep
    // followed by cd). Neither hint marks the terminal ready for input.
    fn response_at(&mut self, now: Instant) -> Option<ShellActivity> {
        match &mut self.response {
            Response::Idle => return None,
            Response::Waiting => self.response = Response::Burst(now),
            Response::Burst(last) if now.duration_since(*last) < DIRECTORY_DEBOUNCE => {
                *last = now;
                return None;
            }
            Response::Burst(_) => self.response = Response::Idle,
        }
        Some(ShellActivity::Response)
    }

    fn ready(&self, screen: &Screen) -> bool {
        let term = &screen.term;
        let grid = term.grid();
        if self.matched != BEGIN_EDIT.len()
            || grid.display_offset() != 0
            || term.mode().intersects(TermMode::KITTY_KEYBOARD_PROTOCOL)
        {
            return false;
        }
        let cursor = grid.cursor.point;
        let end = term.line_search_right(cursor);
        if !term.bounds_to_string(cursor, end).trim().is_empty() {
            return false;
        }
        let prompt = term.bounds_to_string(term.line_search_left(cursor), cursor);
        let prompt = prompt.trim_end();
        !prompt.is_empty() && (self.reported || prompt.ends_with(['$', '#', '%', '❯']))
    }
}

impl Terminal {
    pub(in crate::app) fn enter_directory(
        &mut self,
        argument: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.paste_progress.is_some()
            || !self
                .path_target()
                .is_some_and(|remote| remote.prompt.ready(&self.screen))
        {
            window.push_notification("请先返回空闲的 Shell 提示符", cx);
            return false;
        }
        self.send(format!("builtin cd -- {argument}\r").into_bytes(), cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ztermy::terminal::GridSize;

    #[test]
    fn only_a_new_line_editor_confirms_the_prompt() {
        let mut prompt = Prompt::default();
        assert!(prompt.output(&[Bytes::from_static(b"\x1b[?20")]).is_none());
        assert!(matches!(
            prompt.output(&[Bytes::from_static(b"04h$ ")]),
            Some(ShellActivity::Prompt)
        ));
        let begin = [Bytes::from_static(BEGIN_EDIT)];
        assert!(prompt.output(&begin).is_none());
        prompt.input(b"x", TermMode::BRACKETED_PASTE);
        assert!(prompt.output(&begin).is_none());
        assert!(prompt.input(b"\r", TermMode::BRACKETED_PASTE));
        assert!(matches!(
            prompt.output(&[Bytes::from_static(b"long-running output")]),
            Some(ShellActivity::Response)
        ));
        assert!(matches!(prompt.output(&begin), Some(ShellActivity::Prompt)));
    }

    #[test]
    fn plain_submission_refreshes_without_authorizing_terminal_input() {
        let mut prompt = Prompt::default();
        let mut screen = Screen::new(GridSize::new(80, 24));
        screen.feed(b"user@host:~$ ", |_| {});
        assert!(!prompt.input(b"x", TermMode::empty()));
        assert!(prompt.input(b"\r", TermMode::empty()));
        let start = Instant::now() + DIRECTORY_DEBOUNCE * 2;
        assert!(matches!(
            prompt.response_at(start),
            Some(ShellActivity::Response)
        ));
        assert!(prompt.response_at(start + DIRECTORY_DEBOUNCE / 2).is_none());
        assert!(prompt.response_at(start + DIRECTORY_DEBOUNCE).is_none());
        assert!(matches!(
            prompt.response_at(start + DIRECTORY_DEBOUNCE * 2),
            Some(ShellActivity::Response)
        ));
        assert!(prompt.response_at(start + DIRECTORY_DEBOUNCE * 3).is_none());
        assert!(!prompt.ready(&screen));
    }

    #[test]
    fn typing_and_real_prompts_cancel_the_plain_retry() {
        let mut prompt = Prompt::default();
        let echo = [Bytes::from_static(b"\r\n")];
        for mode in [TermMode::ALT_SCREEN, TermMode::MOUSE_MODE] {
            prompt.input(b"\r", mode);
            assert!(prompt.output(&echo).is_none());
        }
        prompt.input(b"\r", TermMode::empty());
        prompt.input(b"x", TermMode::empty());
        assert!(prompt.output(&echo).is_none());
        prompt.input(b"\r", TermMode::empty());
        assert!(matches!(
            prompt.output(&[Bytes::from_static(BEGIN_EDIT)]),
            Some(ShellActivity::Prompt)
        ));
        assert!(matches!(prompt.response, Response::Idle));
    }

    #[test]
    fn a_draft_and_a_submitted_command_cannot_reuse_the_previous_prompt() {
        let mut screen = Screen::new(GridSize::new(80, 24));
        screen.feed(b"\x1b[?2004huser@host:~$ ", |_| {});
        let mut prompt = Prompt::default();
        prompt.output(&[Bytes::from_static(b"welcome\r\n\x1b[?20")]);
        prompt.output(&[Bytes::from_static(b"04huser@host:~$ ")]);
        assert!(prompt.ready(&screen));
        prompt.input(b"echo $", *screen.term.mode());
        prompt.output(&[Bytes::from_static(BEGIN_EDIT)]);
        assert!(!prompt.ready(&screen));
        prompt.input(b"\r", *screen.term.mode());
        assert!(!prompt.ready(&screen));
        prompt.output(&[Bytes::from_static(BEGIN_EDIT)]);
        screen.feed(b"\r\n>>> ", |_| {});
        assert!(!prompt.ready(&screen));
        prompt.input(b"q", TermMode::ALT_SCREEN | TermMode::BRACKETED_PASTE);
        prompt.output(&[Bytes::from_static(BEGIN_EDIT)]);
        screen.feed(b"\r\ncustom> ", |_| {});
        prompt.reported = true;
        assert!(prompt.ready(&screen));
        screen.feed(b"draft\x1b[5D", |_| {});
        assert!(!prompt.ready(&screen));
    }
}
