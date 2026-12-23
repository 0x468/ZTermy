use alacritty_terminal::term::TermMode;
use gpui_kit::{component::WindowExt, *};

use super::{Terminal, image_paste::clipboard_image};

pub(super) fn cursor_key(final_byte: u8, app_cursor: bool) -> [u8; 3] {
    [0x1b, if app_cursor { b'O' } else { b'[' }, final_byte]
}

fn sequence(key: &Keystroke, app_cursor: bool) -> Option<Vec<u8>> {
    let m = key.modifiers;
    if m.platform || (m.control && m.alt && key.key_char.is_some()) {
        return None;
    }
    let modifier = 1 + u8::from(m.shift) + 2 * u8::from(m.alt) + 4 * u8::from(m.control);
    let final_byte = match key.key.as_str() {
        "up" => Some(b'A'),
        "down" => Some(b'B'),
        "right" => Some(b'C'),
        "left" => Some(b'D'),
        "home" => Some(b'H'),
        "end" => Some(b'F'),
        _ => None,
    };
    if let Some(byte) = final_byte {
        return Some(if modifier > 1 {
            format!("\x1b[1;{modifier}{}", char::from(byte)).into_bytes()
        } else {
            cursor_key(byte, app_cursor).to_vec()
        });
    }
    let numbered = match key.key.as_str() {
        "insert" => 2,
        "delete" => 3,
        "pageup" => 5,
        "pagedown" => 6,
        "f5" => 15,
        "f6" => 17,
        "f7" => 18,
        "f8" => 19,
        "f9" => 20,
        "f10" => 21,
        "f11" => 23,
        "f12" => 24,
        _ => 0,
    };
    if numbered != 0 {
        return Some(
            if modifier == 1 {
                format!("\x1b[{numbered}~")
            } else {
                format!("\x1b[{numbered};{modifier}~")
            }
            .into_bytes(),
        );
    }
    if let Some(byte) = match key.key.as_str() {
        "f1" => Some('P'),
        "f2" => Some('Q'),
        "f3" => Some('R'),
        "f4" if m != Modifiers::alt() => Some('S'),
        _ => None,
    } {
        return Some(
            if modifier == 1 {
                format!("\x1bO{byte}")
            } else {
                format!("\x1b[1;{modifier}{byte}")
            }
            .into_bytes(),
        );
    }
    let bytes: &[u8] = match key.key.as_str() {
        "enter" => b"\r",
        "backspace" if m.control => b"\x08",
        "backspace" => b"\x7f",
        "tab" if m.shift => b"\x1b[Z",
        "tab" => b"\t",
        "escape" => b"\x1b",
        "space" if m.control => b"\0",
        s if m.control && s.len() == 1 => {
            let c = s.as_bytes()[0].to_ascii_uppercase();
            if !(b'@'..=b'_').contains(&c) {
                return None;
            }
            &[c & 0x1f]
        }
        s if m.alt && m.shift && s.len() == 1 => &[s.as_bytes()[0].to_ascii_uppercase()],
        s if m.alt && s.len() == 1 => s.as_bytes(),
        _ => return None,
    };
    let mut result = Vec::with_capacity(bytes.len() + 1);
    if m.alt {
        result.push(0x1b);
    }
    result.extend_from_slice(bytes);
    Some(result)
}

impl Terminal {
    pub(super) fn path_target(&self) -> Option<&super::Remote> {
        let mode = self.screen.term.mode();
        self.remote.as_ref().filter(|remote| {
            !remote.connection.is_closed()
                && !self.input.is_closed()
                && !self.ime.active()
                && mode.contains(TermMode::BRACKETED_PASTE)
                && !mode.intersects(TermMode::ALT_SCREEN | TermMode::MOUSE_MODE)
        })
    }

    pub(in crate::app) fn path_drop_area(&self) -> Option<Bounds<Pixels>> {
        self.path_target()
            .map(|_| self.geometry.area.dilate(super::paint::PADDING))
    }

    pub(super) fn drop_path(
        &mut self,
        drag: &crate::app::files::DraggedPath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if drag.target == cx.weak_entity()
            && let Some(argument) = drag.argument(window, cx)
        {
            self.insert_path(argument, window, cx);
        }
    }

    pub(in crate::app) fn insert_path(
        &mut self,
        argument: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.path_target().is_none() || !self.send(self.screen.paste(argument).into_bytes(), cx)
        {
            window.push_notification("当前终端无法插入路径，可复制为 Shell 参数", cx);
            return false;
        }
        self.focus_body(window, cx);
        true
    }

    pub(super) fn copy_selection(&self, cx: &mut App) -> bool {
        if let Some(text) = self
            .screen
            .term
            .selection_to_string()
            .filter(|s| !s.is_empty())
        {
            return cx.try_write_to_clipboard(ClipboardItem::new_string(text));
        }
        false
    }

    pub(super) fn key_down(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.ime.active() {
            return;
        }
        let key = &ev.keystroke;
        let control = key.modifiers == Modifiers::control();
        let control_shift = key.modifiers == Modifiers::control_shift();
        match key.key.as_str() {
            "insert" if control && (self.has_selection() || ev.is_held) => {
                if !ev.is_held {
                    self.copy_and_finish(cx);
                }
            }
            _ if let Some(scroll) = self.history_key(key) => {
                self.history.read(cx).discard_request();
                self.jump_history(scroll);
                cx.notify();
            }
            "e" if control_shift => {
                if !ev.is_held && self.has_remote_files() {
                    let path = self.screen.selected_path();
                    if path.is_some() {
                        // A later round trip should restore the filter, not locate this file again.
                        self.screen.term.selection = None;
                        cx.notify();
                    }
                    cx.emit(super::OpenFiles(path));
                }
            }
            // Inserting from a file row moves focus here before Enter is released.
            "enter" if control && ev.is_held && self.remote.is_some() => {}
            "=" | "+" if control => self.zoom(1, cx),
            "-" if control => self.zoom(-1, cx),
            "0" if control => self.zoom(0, cx),
            "f3" if control_shift => self.open_find(window, cx),
            "v" if key.modifiers == Modifiers::alt()
                && self.has_remote_files()
                && let Some(image) = cx.read_from_clipboard().and_then(clipboard_image) =>
            {
                self.paste_image(image, cx);
            }
            _ => {
                let Some(bytes) =
                    sequence(key, self.screen.term.mode().contains(TermMode::APP_CURSOR))
                else {
                    return;
                };
                self.send(bytes, cx);
            }
        }
        window.prevent_default();
        cx.stop_propagation();
    }
}

#[cfg(test)]
mod tests {
    use super::sequence;
    use gpui_kit::Keystroke;

    #[test]
    fn shell_and_application_cursor_keys_use_their_negotiated_protocol() {
        for (key, app, bytes) in [
            ("ctrl-c", false, &b"\x03"[..]),
            ("ctrl-alt-b", false, b"\x1b\x02"),
            ("alt-shift-b", false, b"\x1bB"),
            ("alt-v", false, b"\x1bv"),
            ("up", false, b"\x1b[A"),
            ("up", true, b"\x1bOA"),
            ("ctrl-left", true, b"\x1b[1;5D"),
            ("shift-tab", false, b"\x1b[Z"),
            ("f5", false, b"\x1b[15~"),
            ("f10", false, b"\x1b[21~"),
        ] {
            assert_eq!(
                sequence(&Keystroke::parse(key).unwrap(), app).as_deref(),
                Some(bytes)
            );
        }
        assert_eq!(sequence(&Keystroke::parse("alt-f4").unwrap(), false), None);
        let mut alt_gr = Keystroke::parse("ctrl-alt-q").unwrap();
        alt_gr.key_char = Some("@".into());
        assert_eq!(sequence(&alt_gr, false), None);
    }
}
