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
fn resizing_across_a_wide_character_keeps_the_next_write_after_the_draft() {
    for resize in [Screen::resize, Screen::resize_conpty] {
        for suffix in ["abc", "abcd", "abcde"] {
            let draft = format!("12345界{suffix}");
            let mut screen = editing(16, &draft);
            for width in [6, 16, 6, 16, 6] {
                resize(&mut screen, GridSize::new(width, 10));
                let direct = editing(width, &draft);
                let actual = &screen.term.grid().cursor;
                let expected = &direct.term.grid().cursor;
                assert_eq!(
                    (actual.point.column, actual.input_needs_wrap),
                    (expected.point.column, expected.input_needs_wrap),
                    "{draft} at {width}"
                );
            }
            screen.feed(b"X", |_| {});
            screen.term.scroll_display(Scroll::Top);
            assert_eq!(
                screen.visible_text().replace('\n', ""),
                format!("keep{draft}X")
            );
        }
    }
}

#[test]
fn three_resizes_before_the_first_reply_preserve_the_previous_result() {
    let draft = "abc$ echo 123456789";
    let short = format!("\r\x1b[K\r{draft}");
    let long = format!("\r\x1b[K\r\x1b[A\x1b[K\r{draft}");
    // Readline can receive all three signals or coalesce intermediate widths.
    for replies in [
        format!("{short}{long}{short}"),
        format!("{short}{short}"),
        short,
    ] {
        for packet in [1, replies.len()] {
            let mut screen = editing(40, draft);
            for width in [13, 40, 13] {
                screen.resize(GridSize::new(width, 10));
            }
            for chunk in replies.as_bytes().chunks(packet) {
                screen.feed(chunk, |_| {});
            }
            screen.feed(b"X", |_| {});
            screen.term.scroll_display(Scroll::Top);
            assert_eq!(
                screen.visible_text().trim(),
                "keep\nabc$ echo 123\n456789X",
                "{replies:?} split at {packet}"
            );
        }
    }
}

#[test]
fn coalesced_resize_can_skip_a_shorter_erase_before_a_longer_one() {
    let draft = "abc$ echo 123456789";
    let first = "\r\x1b[K\r\x1b[A\x1b[K\r";
    let long = format!("{first}\x1b[A\x1b[K\r{draft}X");
    // If no resize was skipped the next ESC can introduce prompt color.
    for replies in [
        format!("{first}{draft}{long}"),
        format!("{first}{draft}\r\x1b[K\r\x1b[31m{draft}\x1b[0m{long}"),
    ] {
        for packet in [1, replies.len()] {
            let mut screen = editing(13, draft);
            for width in [40, 9, 40] {
                screen.resize(GridSize::new(width, 10));
            }
            for chunk in replies.as_bytes().chunks(packet) {
                screen.feed(chunk, |_| {});
            }
            assert_eq!(screen.visible_text().trim(), "keep\nabc$ echo 123456789X");
        }
    }
}

#[test]
fn reflow_from_the_first_row_keeps_the_insertion_point() {
    let mut screen = Screen::new(GridSize::new(16, 10));
    screen.feed("12345界abc".as_bytes(), |_| {});
    screen.resize(GridSize::new(6, 10));
    screen.resize(GridSize::new(16, 10));
    screen.feed(b"X", |_| {});
    screen.term.scroll_display(Scroll::Top);
    assert_eq!(screen.visible_text().trim(), "12345界abcX");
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
