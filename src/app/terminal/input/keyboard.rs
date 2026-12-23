use alacritty_terminal::term::TermMode;
use gpui_kit::{Keystroke, Modifiers, PlatformKeyboardMapper};

use super::cursor_key;

pub(super) fn sequence(
    key: &Keystroke,
    mode: TermMode,
    mapper: &dyn PlatformKeyboardMapper,
) -> Option<Vec<u8>> {
    let m = key.modifiers;
    if m.platform || (m.control && m.alt && key.key_char.is_some()) {
        return None;
    }

    // GPUI folds Shift into punctuation on Windows. CSI u needs the base key
    // in the active layout, so Ctrl+? and Ctrl+/ remain distinct.
    let kitty = mode.contains(TermMode::DISAMBIGUATE_ESC_CODES);
    let mapped;
    let (key, m) = if kitty
        && (m.control || m.alt)
        && key.key.len() == 1
        && key.key.as_bytes()[0].is_ascii_punctuation()
    {
        mapped = mapper.map_key_equivalent(key.clone(), false);
        (mapped.key(), *mapped.modifiers())
    } else {
        (key.key.as_str(), m)
    };

    let modifier = 1 + u8::from(m.shift) + 2 * u8::from(m.alt) + 4 * u8::from(m.control);
    let final_byte = match key {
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
            cursor_key(byte, !kitty && mode.contains(TermMode::APP_CURSOR)).to_vec()
        });
    }
    let numbered = match key {
        "insert" => 2,
        "delete" => 3,
        "pageup" => 5,
        "pagedown" => 6,
        // CSI 1;...R overlaps with the cursor-position report.
        "f3" if kitty => 13,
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
        return Some(csi(numbered, modifier, '~'));
    }
    if let Some(byte) = match key {
        "f1" => Some('P'),
        "f2" => Some('Q'),
        "f3" => Some('R'),
        "f4" if m != Modifiers::alt() => Some('S'),
        _ => None,
    } {
        return Some(if modifier > 1 || kitty {
            csi(1, modifier, byte)
        } else {
            format!("\x1bO{byte}").into_bytes()
        });
    }
    if kitty && let Some(code) = disambiguated(key, m) {
        return Some(csi(code, modifier, 'u'));
    }
    let bytes: &[u8] = match key {
        "enter" => b"\r",
        "backspace" if m.control => b"\x08",
        "backspace" => b"\x7f",
        "tab" if m.shift => b"\x1b[Z",
        "tab" => b"\t",
        "escape" => b"\x1b",
        "space" if m.control => b"\0",
        "space" if m.alt => b" ",
        s if m.control && s.len() == 1 => &[control(s.as_bytes()[0])],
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

fn csi(code: u32, modifier: u8, end: char) -> Vec<u8> {
    match (code, modifier) {
        (1, 1) => format!("\x1b[{end}").into_bytes(),
        (_, 1) => format!("\x1b[{code}{end}").into_bytes(),
        _ => format!("\x1b[{code};{modifier}{end}").into_bytes(),
    }
}

fn control(key: u8) -> u8 {
    match key.to_ascii_uppercase() {
        b'2' => 0,
        b'3'..=b'7' => key - b'3' + 0x1b,
        b'8' | b'?' => 0x7f,
        b'/' => 0x1f,
        b'~' => 0x1e,
        c @ b'@'..=b'_' => c & 0x1f,
        other => other,
    }
}

// Flag 1 leaves ordinary text to the IME and unmodified Enter, Tab and
// Backspace to their legacy encoding.
fn disambiguated(key: &str, m: Modifiers) -> Option<u32> {
    let modified = m.alt || m.control || m.shift;
    match key {
        "escape" => Some(27),
        "enter" if modified => Some(13),
        "tab" if modified => Some(9),
        "backspace" if modified => Some(127),
        "menu" => Some(57363),
        "space" if m.control || m.alt => Some(32),
        key if key.len() == 3 && key.starts_with('f') => {
            let n = key[1..].parse::<u32>().ok()?;
            (13..=24).contains(&n).then_some(57363 + n)
        }
        key if m.control || m.alt => {
            let mut chars = key.chars();
            let first = chars.next()?;
            chars
                .next()
                .is_none()
                .then_some(u32::from(first.to_ascii_lowercase()))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::TestAppContext;

    #[gpui_kit::test]
    fn shell_and_application_cursor_keys_use_their_negotiated_protocol(cx: &mut TestAppContext) {
        let mapper = cx.update(|cx| cx.keyboard_mapper().clone());
        for (key, app, bytes) in [
            ("ctrl-c", false, &b"\x03"[..]),
            ("ctrl-alt-b", false, b"\x1b\x02"),
            ("alt-shift-b", false, b"\x1bB"),
            ("alt-v", false, b"\x1bv"),
            ("up", false, b"\x1b[A"),
            ("up", true, b"\x1bOA"),
            ("ctrl-left", true, b"\x1b[1;5D"),
            ("shift-tab", false, b"\x1b[Z"),
            ("shift-enter", false, b"\r"),
            ("f5", false, b"\x1b[15~"),
            ("f10", false, b"\x1b[21~"),
            ("ctrl-/", false, b"\x1f"),
            ("ctrl-?", false, b"\x7f"),
            ("ctrl-2", false, b"\0"),
            ("ctrl-3", false, b"\x1b"),
            ("ctrl-4", false, b"\x1c"),
            ("ctrl-5", false, b"\x1d"),
            ("ctrl-6", false, b"\x1e"),
            ("ctrl-7", false, b"\x1f"),
            ("ctrl-8", false, b"\x7f"),
        ] {
            let mut mode = TermMode::empty();
            mode.set(TermMode::APP_CURSOR, app);
            assert_eq!(
                sequence(&Keystroke::parse(key).unwrap(), mode, mapper.as_ref()).as_deref(),
                Some(bytes),
                "{key}"
            );
        }
    }

    #[gpui_kit::test]
    fn disambiguation_separates_modified_keys_but_keeps_text_and_system_keys(
        cx: &mut TestAppContext,
    ) {
        let mapper = cx.update(|cx| cx.keyboard_mapper().clone());
        let mode = TermMode::DISAMBIGUATE_ESC_CODES | TermMode::APP_CURSOR;
        for (key, bytes) in [
            ("enter", &b"\r"[..]),
            ("tab", b"\t"),
            ("backspace", b"\x7f"),
            ("shift-enter", b"\x1b[13;2u"),
            ("ctrl-enter", b"\x1b[13;5u"),
            ("ctrl-backspace", b"\x1b[127;5u"),
            ("shift-tab", b"\x1b[9;2u"),
            ("escape", b"\x1b[27u"),
            ("ctrl-i", b"\x1b[105;5u"),
            ("ctrl-c", b"\x1b[99;5u"),
            ("ctrl-shift-j", b"\x1b[106;6u"),
            ("alt-v", b"\x1b[118;3u"),
            ("up", b"\x1b[A"),
            ("f1", b"\x1b[P"),
            ("ctrl-f3", b"\x1b[13;5~"),
            ("f13", b"\x1b[57376u"),
        ] {
            assert_eq!(
                sequence(&Keystroke::parse(key).unwrap(), mode, mapper.as_ref()).as_deref(),
                Some(bytes),
                "{key}"
            );
        }
        for mode in [TermMode::empty(), mode] {
            for key in ["a", "shift-a", "alt-f4"] {
                assert_eq!(
                    sequence(&Keystroke::parse(key).unwrap(), mode, mapper.as_ref()),
                    None
                );
            }
            let mut alt_gr = Keystroke::parse("ctrl-alt-q").unwrap();
            alt_gr.key_char = Some("@".into());
            assert_eq!(sequence(&alt_gr, mode, mapper.as_ref()), None);
        }
    }
}
