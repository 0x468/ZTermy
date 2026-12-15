use super::{Flags, GridSize, Span, Style, Terminal, theme};
use gpui_kit::{AppContext, TestAppContext, black, white};
use tokio::sync::mpsc;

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

#[gpui_kit::test]
fn a_confirmed_grid_applies_before_the_next_frame_without_echoing_a_resize(
    cx: &mut TestAppContext,
) {
    cx.update(theme::init);
    let (input, mut commands) = mpsc::unbounded_channel::<super::Command>();
    let (_output, packets) = mpsc::channel(1);
    let view = cx.add_empty_window().update(|window, cx| {
        cx.new(|cx| Terminal::new(input, packets, GridSize::new(80, 24), window, cx))
    });
    view.update(cx, |term, cx| {
        term.screen.feed(b"\x1b[?1049h", |_| {});
        let confirmed = GridSize::new(47, 12).with_cell_pixels(11, 25);
        term.apply_grid(confirmed, cx);
        let mut reply = String::new();
        term.screen
            .feed(b"\x1b[99;99H\x1b[6n", |s| reply.push_str(&s));
        assert_eq!(reply, "\x1b[12;47R");
        assert_eq!(term.screen.size(), confirmed);
    });
    assert!(commands.try_recv().is_err());
}
