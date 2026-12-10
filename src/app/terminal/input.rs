use std::ops::Range;

use alacritty_terminal::term::TermMode;
use gpui_kit::*;

use super::Terminal;

fn sequence(key: &Keystroke, app_cursor: bool) -> Option<Vec<u8>> {
    let m = key.modifiers;
    if m.platform || (m.control && m.alt && key.key_char.is_some()) {
        return None;
    }
    let modifier = 1 + u8::from(m.shift) + 2 * u8::from(m.alt) + 4 * u8::from(m.control);
    let final_byte = match key.key.as_str() {
        "up" => Some('A'),
        "down" => Some('B'),
        "right" => Some('C'),
        "left" => Some('D'),
        "home" => Some('H'),
        "end" => Some('F'),
        _ => None,
    };
    if let Some(byte) = final_byte {
        return Some(
            if modifier > 1 {
                format!("\x1b[1;{modifier}{byte}")
            } else if app_cursor {
                format!("\x1bO{byte}")
            } else {
                format!("\x1b[{byte}")
            }
            .into_bytes(),
        );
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
        "f4" => Some('S'),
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
            return (b'@'..=b'_').contains(&c).then(|| vec![c & 0x1f]);
        }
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
    pub(super) fn key_down(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.marked.is_empty() {
            return;
        }
        let key = &ev.keystroke;
        if key.modifiers.control && key.modifiers.shift && key.key == "c" {
            if let Some(text) = self.screen.term.selection_to_string() {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }
        } else if key.modifiers.control && key.modifiers.shift && key.key == "v" {
            if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                self.send(self.screen.paste(&text).into_bytes(), cx);
            }
        } else if let Some(bytes) =
            sequence(key, self.screen.term.mode().contains(TermMode::APP_CURSOR))
        {
            self.send(bytes, cx);
        } else {
            return;
        }
        window.prevent_default();
        cx.stop_propagation();
    }
}

impl EntityInputHandler for Terminal {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let units: Vec<_> = self.marked.encode_utf16().collect();
        let start = range.start.min(units.len());
        let end = range.end.clamp(start, units.len());
        *adjusted = Some(start..end);
        Some(String::from_utf16_lossy(&units[start..end]))
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.marked_selection.clone(),
            reversed: false,
        })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        (!self.marked.is_empty()).then(|| 0..self.marked.encode_utf16().count())
    }
    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked.clear();
        self.marked_selection = 0..0;
        cx.notify();
    }
    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.unmark_text(window, cx);
        if !text.is_empty() {
            self.send(text.as_bytes().to_vec(), cx);
        }
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked = text.to_owned();
        let end = text.encode_utf16().count();
        self.marked_selection = selected.unwrap_or(end..end);
        cx.notify();
    }
    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(self.caret_bounds())
    }
    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
    fn paste(&mut self, item: ClipboardItem, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = item.text() {
            self.send(self.screen.paste(&text).into_bytes(), cx);
        }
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
            ("up", false, b"\x1b[A"),
            ("up", true, b"\x1bOA"),
            ("ctrl-left", true, b"\x1b[1;5D"),
            ("shift-tab", false, b"\x1b[Z"),
            ("f5", false, b"\x1b[15~"),
        ] {
            assert_eq!(
                sequence(&Keystroke::parse(key).unwrap(), app).as_deref(),
                Some(bytes)
            );
        }
    }
}
