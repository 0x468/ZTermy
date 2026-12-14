use std::time::Duration;

use alacritty_terminal::{grid::Scroll, index::Line};
use gpui_kit::{TestAppContext, VisualTestContext, test::TestWindowExt};
use tokio::sync::mpsc;

use super::{Output, Terminal, resize, terminal_window};
use crate::app::settings::Preferences;

#[gpui_kit::test]
fn reset_rejoins_the_default_even_when_the_current_sizes_match(cx: &mut TestAppContext) {
    let (input, _commands) = mpsc::unbounded_channel();
    let (_output, packets) = mpsc::channel(1);
    let (terminal, ui) = terminal_window(cx, input, packets);
    resize(ui, 720.);
    super::focus_terminal(&terminal, ui);
    let set_default = |ui: &mut VisualTestContext, size: i32| {
        ui.update(|window, cx| {
            cx.global_mut::<Preferences>().font_size = size.into();
            cx.refresh_windows();
            window.render_frame(cx);
            terminal.read(cx).screen.size()
        })
    };
    let original = set_default(ui, 15);
    ui.simulate_keystrokes("ctrl-=");
    let enlarged = set_default(ui, 16);
    assert!(enlarged.cols < original.cols);
    assert_eq!(set_default(ui, 24), enlarged);
    set_default(ui, 16);
    ui.simulate_keystrokes("ctrl-0");
    let maximum = set_default(ui, 48);
    assert!(maximum.cols < enlarged.cols);
    ui.simulate_keystrokes("ctrl-=");
    assert_eq!(set_default(ui, 15), original);
}

fn advance(ui: &mut VisualTestContext, millis: u64) {
    ui.background_executor
        .advance_clock(Duration::from_millis(millis));
    ui.run_until_parked();
}

// Measuring a row releases its old allocation, so sample each row only once.
fn spare_cells(term: &mut Terminal, line: i32) -> usize {
    let row = &mut term.screen.term.grid_mut()[Line(line)];
    row.front_split_off(0).capacity() - row.len()
}

#[gpui_kit::test]
fn releasing_resize_slack_waits_for_the_last_drag_and_preserves_scrolled_cells(
    cx: &mut TestAppContext,
) {
    let (input, _commands) = mpsc::unbounded_channel();
    let (output, packets) = mpsc::channel(1);
    let (terminal, ui) = terminal_window(cx, input, packets);
    resize(ui, 720.);
    terminal.update(ui, |term, _| {
        term.screen
            .feed("\x1b[31m界e\u{301}\r\n".repeat(640).as_bytes(), |_| {});
    });
    resize(ui, 760.);
    advance(ui, 700);
    resize(ui, 720.);
    advance(ui, 400);
    let (offset, cells) = terminal.update(ui, |term, _| {
        assert!(spare_cells(term, -550) > 0);
        term.screen.term.scroll_display(Scroll::Delta(500));
        let grid = term.screen.term.grid();
        (grid.display_offset(), grid[Line(-500)][..].to_vec())
    });
    advance(ui, 550);
    output
        .try_send(Output::Data(b"next".as_slice().into()))
        .unwrap();
    ui.run_until_parked();
    advance(ui, 50);
    terminal.update(ui, |term, _| assert!(spare_cells(term, -510) > 0));
    advance(ui, 50);
    terminal.update(ui, |term, _| {
        assert_eq!(spare_cells(term, -500), 0);
        assert!(spare_cells(term, -20) > 0);
    });
    advance(ui, 16);
    advance(ui, 16);
    terminal.update(ui, |term, _| {
        assert_eq!(spare_cells(term, -1), 0);
        let grid = term.screen.term.grid();
        assert_eq!(grid.display_offset(), offset);
        assert_eq!(&grid[Line(-500)][..], cells);
    });
}

#[gpui_kit::test]
fn resizing_a_full_screen_app_reclaims_primary_history_on_return(cx: &mut TestAppContext) {
    let (input, _commands) = mpsc::unbounded_channel();
    let (output, packets) = mpsc::channel(1);
    let (terminal, ui) = terminal_window(cx, input, packets);
    resize(ui, 720.);
    terminal.update(ui, |term, _| {
        term.screen.feed(&b"log\r\n".repeat(160), |_| {});
        term.screen.feed(b"\x1b[?1049happ", |_| {});
    });
    resize(ui, 760.);
    resize(ui, 720.);
    advance(ui, 1200);
    output
        .try_send(Output::Data(b"\x1b[?1049l".as_slice().into()))
        .unwrap();
    ui.run_until_parked();
    terminal.update(ui, |term, _| assert!(spare_cells(term, -60) > 0));
    advance(ui, 1000);
    terminal.update(ui, |term, _| assert_eq!(spare_cells(term, -61), 0));
}
