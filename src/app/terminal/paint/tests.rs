use super::{Flags, Span, Style};
use gpui_kit::{black, white};

fn row(flags: Flags) -> Span {
    Span {
        style: Style {
            fg: white(),
            bg: black(),
            flags,
        },
        text: String::new(),
        row: 0,
        column: 0,
        cells: 0,
        ascii: true,
    }
}

#[test]
fn padding_aligns_columns_and_extends_the_background_past_the_last_glyph() {
    let mut line = row(Flags::empty());
    for ch in "  a   b  ".chars() {
        line.push(ch, 1, None);
    }
    assert_eq!(line.text, "  a   b");
    assert_eq!(line.cells, 9);
}

#[test]
fn spaces_with_visible_marks_reach_the_text_renderer() {
    for flags in [Flags::UNDERLINE, Flags::STRIKEOUT] {
        let mut line = row(flags);
        line.push(' ', 1, None);
        assert_eq!(line.text, " ");
    }
    let mut accent = row(Flags::empty());
    accent.ascii = false;
    accent.push(' ', 1, Some(&['\u{301}']));
    assert_eq!(accent.text, " \u{301}");
}
