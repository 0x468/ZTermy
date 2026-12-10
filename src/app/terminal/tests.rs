use std::time::Duration;

use bytes::Bytes;
use gpui_kit::{AppContext, TestAppContext};
use tokio::sync::mpsc;
use ztermy::terminal::GridSize;

use super::{Command, Output, Terminal};

#[gpui_kit::test]
fn incomplete_synchronized_frame_is_presented_and_replies_even_when_the_pty_goes_quiet(
    cx: &mut TestAppContext,
) {
    let (input, mut replies) = mpsc::unbounded_channel();
    let (output, packets) = mpsc::channel(4);
    let terminal = cx.new(|cx| Terminal::new(input, packets, GridSize::new(80, 24), cx));
    let screen = || terminal.read_with(cx, |view, _| view.screen.visible_text());
    output
        .try_send(Output::Data(Bytes::from_static(b"X\x1b[?2026hY\x1b[6n")))
        .unwrap();
    cx.run_until_parked();
    assert_eq!(screen(), "X");
    assert!(replies.try_recv().is_err());

    cx.background_executor.advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(screen(), "XY");
    assert!(matches!(replies.try_recv(), Ok(Command::Input(bytes)) if bytes == b"\x1b[1;3R"));

    output
        .try_send(Output::Data(Bytes::from_static(b"\x1b[?2026hZ\x1b[?2026l")))
        .unwrap();
    cx.run_until_parked();
    assert_eq!(screen(), "XYZ");
    assert!(terminal.read_with(cx, |view, _| view.sync_timer.is_none()));
}
