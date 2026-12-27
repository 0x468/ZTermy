use alacritty_terminal::{
    grid::Dimensions,
    index::{Column, Line, Point},
};
use ztermy::terminal::GridSize;

use super::{
    super::{Command, reports::Reports},
    *,
};

#[test]
fn status_detection_precedes_device_attributes_and_preserves_path_offsets() {
    let mut screen = Screen::new(GridSize::new(40, 7));
    let (input, mut replies) = mpsc::unbounded_channel();
    let packet = b"\x1b]7;file:///one\x07main.rs:1\r\n\x1b]7501;?\x1b\\\x1b[c\x1b]7;file:///two\x07main.rs:2";
    Frame {
        chunks: vec![Bytes::from_static(packet)],
        changes: Reports::default().read("host", packet),
    }
    .parse(&mut screen, &input.into());
    assert!(
        matches!(replies.try_recv(), Ok(Command::Input(bytes)) if bytes == super::super::program::REPLY)
    );
    assert!(
        matches!(replies.try_recv(), Ok(Command::Input(bytes)) if bytes.starts_with(b"\x1b[?"))
    );
    assert_eq!(path(&screen, 0, 1).as_deref(), Some("/one/main.rs"));
    assert_eq!(path(&screen, 1, 1).as_deref(), Some("/two/main.rs"));
}

fn report(screen: &mut Screen, packet: &'static [u8]) {
    let (input, _) = mpsc::unbounded_channel();
    Frame {
        chunks: vec![Bytes::from_static(packet)],
        changes: Reports::default().read("host", packet),
    }
    .parse(screen, &input.into());
}

fn path(screen: &Screen, line: i32, column: usize) -> Option<String> {
    screen
        .path_at(Point::new(Line(line), Column(column)))
        .map(|hit| hit.path)
}

#[test]
fn a_later_report_never_retargets_an_older_diagnostic() {
    let mut screen = Screen::new(GridSize::new(40, 7));
    report(
        &mut screen,
        concat!(
            "main.rs:1\r\n",
            "\x1b]7;file:///one\x07main.rs:2\r\n",
            "\x1b]7;file:///two\x1b\\main.rs:3\r\n",
            "\x1b]7;file://other/three\x07main.rs:4",
        )
        .as_bytes(),
    );
    assert!(path(&screen, 0, 1).is_none());
    assert_eq!(path(&screen, 1, 8).as_deref(), Some("/one/main.rs"));
    assert_eq!(path(&screen, 2, 1).as_deref(), Some("/two/main.rs"));
    assert!(path(&screen, 3, 1).is_none());
    // Delete one line inside a scrolling region. Text and ownership must move together.
    screen.feed(b"\x1b[1;4r\x1b[1;1H\x1b[M", |_| {});
    assert_eq!(path(&screen, 0, 1).as_deref(), Some("/one/main.rs"));
    assert_eq!(path(&screen, 1, 8).as_deref(), Some("/two/main.rs"));
    assert!(path(&screen, 2, 1).is_none());
}

#[test]
fn wrapped_history_survives_reflow_in_both_directions() {
    let mut screen = Screen::new(GridSize::new(12, 4));
    report(
        &mut screen,
        concat!(
            "\x1b]7;file:///build%20one\x07src/example/main.rs:12:3\r\n",
            "\x1b]7;file:///build2\x07a\r\nb\r\nc\r\nd\r\ne",
        )
        .as_bytes(),
    );
    for width in [12, 9, 17, 41, 12] {
        screen.resize(GridSize::new(width, 4));
        let first = screen.term.topmost_line().0;
        for n in [0, 10, 23] {
            let row = first + (n / width) as i32;
            assert_eq!(
                path(&screen, row, (n % width) as usize).as_deref(),
                Some("/build one/src/example/main.rs"),
                "width {width} at {n}"
            );
        }
    }
}

#[test]
fn a_directory_change_inside_a_synchronized_update_does_not_relabel_pending_output() {
    let mut screen = Screen::new(GridSize::new(40, 4));
    report(
        &mut screen,
        b"\x1b]7;file:///a\x07\x1b[?2026hsrc/a.rs:9\r\n\x1b]7;file:///b\x07src/b.rs:3\x1b[?2026l",
    );
    assert_eq!(path(&screen, 0, 3).as_deref(), Some("/a/src/a.rs"));
    assert_eq!(path(&screen, 1, 3).as_deref(), Some("/b/src/b.rs"));
}

#[test]
fn mixed_directory_output_waits_for_a_clean_row() {
    let mut screen = Screen::new(GridSize::new(24, 4));
    report(
        &mut screen,
        b"\x1b]7;file:///a\x07src/a.rs:2 \x1b]7;file:///b\x07src/b.rs:3",
    );
    assert!(path(&screen, 0, 3).is_none());
    assert!(path(&screen, 0, 14).is_none());
    screen.feed(b"\r\x1b[Ksrc/b.rs:3", |_| {});
    assert_eq!(path(&screen, 0, 3).as_deref(), Some("/b/src/b.rs"));
}

#[gpui_kit::test]
fn activating_a_tab_can_take_over_a_queued_batch(cx: &mut gpui_kit::TestAppContext) {
    let (input, mut replies) = mpsc::unbounded_channel();
    let mut grid = SessionScreen::new(Screen::new(GridSize::new(80, 24)));
    let tail = b"\x1b]7;file:///old\x07main.rs:3";
    let data = Frame {
        chunks: vec![
            Bytes::from_static(b"old\r\n\x1b[6n\x1b]52;c;eA==\x07"),
            Bytes::from_static(tail),
        ],
        changes: Reports::default().read("host", tail),
    };
    let _worker = cx.update(|cx| grid.defer(data, input.into(), cx));
    grid.term.is_focused = true;
    grid.feed(b" -new", |_| {});
    cx.run_until_parked();
    assert_eq!(grid.visible_text(), "old\nmain.rs:3 -new");
    assert_eq!(path(&grid, 1, 1).as_deref(), Some("/old/main.rs"));
    assert_eq!(grid.take_clipboard_write(), None);
    assert!(matches!(replies.try_recv(), Ok(Command::Input(bytes)) if bytes == b"\x1b[2;1R"));
    assert!(replies.try_recv().is_err());
}
