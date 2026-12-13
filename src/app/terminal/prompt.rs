use alacritty_terminal::term::TermMode;
use bytes::Bytes;
use gpui_kit::{Context, Window, component::WindowExt};
use ztermy::terminal::Screen;

use super::Terminal;

// Readline and ZLE re-enable bracketed paste at the start of line editing.
// The mode bit alone can still describe the previous prompt during SSH latency.
const BEGIN_EDIT: &[u8] = b"\x1b[?2004h";

#[derive(Default)]
pub(super) struct Prompt {
    matched: usize,
    editing: bool,
    pub(super) reported: bool,
}

impl Prompt {
    pub fn input(&mut self, bytes: &[u8], mode: TermMode) {
        self.matched = 0;
        self.reported = false;
        // The parent shell has a fresh prompt when 'q' exits a pager.
        self.editing = mode.contains(TermMode::BRACKETED_PASTE)
            && !mode.intersects(TermMode::ALT_SCREEN | TermMode::MOUSE_MODE)
            && !matches!(bytes.last(), Some(b'\r' | b'\n' | 3 | 4));
    }

    pub fn output(&mut self, chunks: &[Bytes]) {
        if self.editing || self.matched == BEGIN_EDIT.len() {
            return;
        }
        for chunk in chunks {
            if self.matched == 0 && !chunk.contains(&0x1b) {
                continue;
            }
            for &byte in chunk {
                if byte == BEGIN_EDIT[self.matched] {
                    self.matched += 1;
                    if self.matched == BEGIN_EDIT.len() {
                        return;
                    }
                } else {
                    self.matched = usize::from(byte == 0x1b);
                }
            }
        }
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
