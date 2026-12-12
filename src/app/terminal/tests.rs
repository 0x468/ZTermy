use std::time::Duration;

use bytes::Bytes;
use gpui_kit::{
    AppContext, Entity, FocusHandle, Modifiers, MouseButton, ScrollDelta, ScrollEvent,
    TestAppContext, VisualTestContext, point, px, test::TestWindowExt,
};
use tokio::sync::mpsc;
use ztermy::terminal::GridSize;

use super::{Command, Output, Terminal};
use crate::app::theme;

fn terminal_window(
    cx: &mut TestAppContext,
    input: mpsc::UnboundedSender<Command>,
    packets: mpsc::Receiver<Output>,
) -> (Entity<Terminal>, &mut VisualTestContext) {
    cx.update(theme::init);
    cx.add_window_view(|window, cx| {
        Terminal::new(input, packets, GridSize::new(80, 24), window, cx)
    })
}

fn focus_terminal(view: &Entity<Terminal>, ui: &mut VisualTestContext) -> FocusHandle {
    let focus = ui.update(|window, cx| {
        window.activate_window();
        let focus = view.read(cx).focus.clone();
        window.focus(&focus, cx);
        focus
    });
    ui.run_until_parked();
    ui.update(|window, cx| window.render_frame(cx));
    focus
}

#[gpui_kit::test]
fn incomplete_synchronized_frame_is_presented_and_replies_even_when_the_pty_goes_quiet(
    cx: &mut TestAppContext,
) {
    let (input, mut replies) = mpsc::unbounded_channel();
    let (output, packets) = mpsc::channel(4);
    let terminal = cx.add_empty_window().update(|window, cx| {
        cx.new(|cx| Terminal::new(input, packets, GridSize::new(80, 24), window, cx))
    });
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

fn input_bytes(commands: &mut mpsc::UnboundedReceiver<Command>) -> Vec<u8> {
    let mut bytes = Vec::new();
    while let Ok(command) = commands.try_recv() {
        if let Command::Input(input) = command {
            bytes.extend(input);
        }
    }
    bytes
}

#[gpui_kit::test]
fn background_exit_flushes_the_last_synchronized_frame_and_replies_in_order(
    cx: &mut TestAppContext,
) {
    let (input, mut replies) = mpsc::unbounded_channel();
    let (output, packets) = mpsc::channel(4);
    let view = cx.add_empty_window().update(|window, cx| {
        cx.new(|cx| Terminal::new(input, packets, GridSize::new(80, 24), window, cx))
    });
    view.update(cx, |term, _| term.report_focus(false));
    let mut log = b"line\r\n".repeat(4096);
    log.extend(b"\x1b[2J\x1b[H1\x1b[6n\x1b[?2026h\xe5");
    output.try_send(Output::Data(log.into())).unwrap();
    output
        .try_send(Output::Data(Bytes::from_static(b"\xae\x8c\x1b[6n")))
        .unwrap();
    output.try_send(Output::Closed("done".into())).unwrap();
    cx.run_until_parked();
    assert_eq!(
        view.read_with(cx, |term, _| term.screen.visible_text()),
        "1完"
    );
    assert_eq!(input_bytes(&mut replies), b"\x1b[1;2R\x1b[1;4R");
}

#[gpui_kit::test]
fn find_copies_the_current_match_without_leaving_the_query(cx: &mut TestAppContext) {
    use gpui_kit::{Context, IntoElement, ParentElement, Render, Window, base::Root, div};

    struct SearchView(Entity<Terminal>);
    impl Render for SearchView {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let bar = self.0.update(cx, |view, cx| view.find_toolbar(cx));
            div().children(bar).child(self.0.clone())
        }
    }

    let (input, mut commands) = mpsc::unbounded_channel();
    let (_output, packets) = mpsc::channel(1);
    cx.update(theme::init);
    let (_, ui) = cx.add_window_view(|window, cx| {
        let terminal = cx.new(|cx| {
            let mut view = Terminal::new(input, packets, GridSize::new(80, 24), window, cx);
            view.screen.feed(b"Err\r\nERR", |_| {});
            window.focus(&view.focus, cx);
            view
        });
        let view = cx.new(|cx| {
            cx.subscribe(&terminal, |_, _, _: &super::FindChanged, cx| cx.notify())
                .detach();
            SearchView(terminal)
        });
        Root::new(view, window, cx)
    });
    ui.update(|window, cx| window.render_frame(cx));
    ui.simulate_keystrokes("ctrl-shift-f e r r ctrl-shift-c");
    assert_eq!(ui.read_from_clipboard().unwrap().text().unwrap(), "ERR");
    ui.simulate_keystrokes("shift-enter ctrl-shift-c");
    assert_eq!(ui.read_from_clipboard().unwrap().text().unwrap(), "Err");
    ui.simulate_keystrokes("ctrl-shift-f3 ctrl-c");
    assert_eq!(ui.read_from_clipboard().unwrap().text().unwrap(), "err");
    ui.simulate_keystrokes("x ctrl-shift-c escape ctrl-f f3");
    assert_eq!(ui.read_from_clipboard().unwrap().text().unwrap(), "err");
    assert_eq!(input_bytes(&mut commands), b"\x06\x1bOR");
}

#[gpui_kit::test]
fn osc52_writes_only_from_the_focused_terminal_and_never_answers_reads(cx: &mut TestAppContext) {
    let (input, mut commands) = mpsc::unbounded_channel();
    let (output, packets) = mpsc::channel(4);
    let (view, ui) = terminal_window(cx, input, packets);
    focus_terminal(&view, ui);
    let send = |bytes| {
        output
            .try_send(Output::Data(Bytes::from_static(bytes)))
            .unwrap()
    };
    send(b"\x1b]52;c;5L2g");
    send(b"5aW9\x07\x1b]52;c;?\x1b\\");
    ui.run_until_parked();
    assert_eq!(ui.read_from_clipboard().unwrap().text().unwrap(), "你好");
    assert!(input_bytes(&mut commands).is_empty());

    ui.update(|window, cx| {
        window.blur(cx);
        window.render_frame(cx);
    });
    send(b"\x1b]52;c;YmFjaw==\x07");
    ui.run_until_parked();
    assert_eq!(ui.read_from_clipboard().unwrap().text().unwrap(), "你好");
}

#[gpui_kit::test]
fn focus_reports_follow_the_programs_mode_and_keep_the_scrollback_position(
    cx: &mut TestAppContext,
) {
    use alacritty_terminal::grid::Scroll;

    let (input, mut commands) = mpsc::unbounded_channel();
    let (_output, packets) = mpsc::channel(1);
    let (view, ui) = terminal_window(cx, input, packets);
    let focus = focus_terminal(&view, ui);
    ui.update(|window, cx| {
        view.update(cx, |terminal, _| {
            terminal.screen.feed(&b"line\r\n".repeat(200), |_| {});
            terminal.screen.feed(b"\x1b[?1004h", |_| {});
            terminal.screen.term.scroll_display(Scroll::Delta(6));
        });
        window.blur(cx);
        window.render_frame(cx);
        window.focus(&focus, cx);
        window.render_frame(cx);
        window.render_frame(cx);
        view.update(cx, |terminal, _| {
            terminal.screen.feed(b"\x1b[?1004l", |_| {})
        });
        window.blur(cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).screen.term.grid().display_offset(), 6);
    });
    assert_eq!(input_bytes(&mut commands), b"\x1b[O\x1b[I");
}

#[gpui_kit::test]
fn focus_reports_follow_a_detached_terminal(cx: &mut TestAppContext) {
    let (input, mut commands) = mpsc::unbounded_channel();
    let (_output, packets) = mpsc::channel(1);
    let (view, source) = terminal_window(cx, input, packets);
    focus_terminal(&view, source);
    source.update(|window, cx| {
        view.update(cx, |term, _| term.screen.feed(b"\x1b[?1004h", |_| {}));
        window.replace_root(cx, |_, _| gpui_kit::Empty);
    });

    let target = cx.add_empty_window();
    target.update(|window, _| window.activate_window());
    target.run_until_parked();
    target.update(|window, cx| {
        view.update(cx, |term, cx| term.move_to_window(window, cx));
        window.replace_root(cx, |window, cx| {
            gpui_kit::base::Root::new(view.clone(), window, cx)
        });
        window.focus(&view.read(cx).focus.clone(), cx);
        // Windows may draw the focused terminal before GPUI flushes subscriptions.
        window.render_frame(cx);
    });
    assert_eq!(input_bytes(&mut commands), b"\x1b[O\x1b[I");
    target.update(|window, cx| {
        window.blur(cx);
        window.render_frame(cx);
    });
    assert_eq!(input_bytes(&mut commands), b"\x1b[O");
}

#[gpui_kit::test]
fn selection_and_application_drags_keep_their_owner_until_release(cx: &mut TestAppContext) {
    let (input, mut commands) = mpsc::unbounded_channel();
    let (output, packets) = mpsc::channel(4);
    let (view, ui) = terminal_window(cx, input, packets);
    output
        .try_send(Output::Data(Bytes::from_static(
            b"abcdef\x1b[?1003h\x1b[?1006h",
        )))
        .unwrap();
    ui.run_until_parked();
    let geometry = ui.update(|window, cx| {
        window.render_frame(cx);
        view.read(cx).geometry
    });
    let at = |x: f32| geometry.area.origin + point(geometry.width * x, geometry.height * 0.5);
    let shift = Modifiers {
        shift: true,
        ..Default::default()
    };
    let plain = Modifiers::default();
    ui.simulate_mouse_down(at(0.1), MouseButton::Left, shift);
    ui.simulate_mouse_move(at(2.9), MouseButton::Left, plain);
    ui.simulate_mouse_up(at(2.9), MouseButton::Left, plain);
    ui.simulate_keystrokes("ctrl-shift-c");
    assert_eq!(
        ui.read_from_clipboard().unwrap().text().as_deref(),
        Some("abc")
    );
    assert!(input_bytes(&mut commands).is_empty());

    ui.simulate_mouse_down(at(3.1), MouseButton::Left, shift);
    ui.simulate_mouse_up(at(4.9), MouseButton::Left, plain);
    ui.simulate_mouse_down(at(4.9), MouseButton::Right, shift);
    ui.simulate_mouse_up(at(4.9), MouseButton::Right, shift);
    assert_eq!(
        ui.read_from_clipboard().unwrap().text().as_deref(),
        Some("de")
    );
    assert!(input_bytes(&mut commands).is_empty());

    ui.simulate_mouse_move(at(3.2), None, plain);
    ui.simulate_mouse_move(at(3.7), None, plain);
    ui.simulate_mouse_down(at(3.7), MouseButton::Right, plain);
    ui.simulate_mouse_move(at(4.2), MouseButton::Right, shift);
    ui.simulate_mouse_up(point(px(-20.), px(-20.)), MouseButton::Right, shift);
    assert_eq!(
        input_bytes(&mut commands),
        b"\x1b[<35;4;1M\x1b[<2;4;1M\x1b[<38;5;1M\x1b[<6;1;1m"
    );
}

#[gpui_kit::test]
fn a_column_selection_keeps_its_anchor_when_extended_and_pastes_only_the_paths(
    cx: &mut TestAppContext,
) {
    let (input, mut commands) = mpsc::unbounded_channel();
    let (output, packets) = mpsc::channel(4);
    let (view, ui) = terminal_window(cx, input, packets);
    output
        .try_send(Output::Data(Bytes::from_static(
            "ok  /甲.log  12\r\nok  /乙.log  20\r\nok  /丙.log  99\x1b[?2004h".as_bytes(),
        )))
        .unwrap();
    ui.run_until_parked();
    let geometry = ui.update(|window, cx| {
        window.render_frame(cx);
        view.read(cx).geometry
    });
    let at = |col, row| geometry.area.origin + point(geometry.width * col, geometry.height * row);
    let plain = Modifiers::default();
    ui.simulate_mouse_down(at(4.1, 0.5), MouseButton::Left, Modifiers::alt());
    ui.simulate_mouse_move(at(10.9, 1.5), MouseButton::Left, plain);
    ui.simulate_mouse_up(at(10.9, 1.5), MouseButton::Left, plain);
    ui.simulate_click(at(10.9, 2.5), Modifiers::shift());
    ui.simulate_keystrokes("ctrl-shift-c ctrl-shift-v");
    assert_eq!(
        input_bytes(&mut commands),
        "\x1b[200~/甲.log\n/乙.log\n/丙.log\x1b[201~".as_bytes()
    );
}

#[gpui_kit::test]
fn partial_wheel_movement_does_not_leak_across_history_pagers_and_mouse_tracking(
    cx: &mut TestAppContext,
) {
    let (input, mut commands) = mpsc::unbounded_channel();
    let (output, packets) = mpsc::channel(4);
    let (view, ui) = terminal_window(cx, input, packets);
    let geometry = ui.update(|window, cx| {
        window.render_frame(cx);
        view.read(cx).geometry
    });
    let wheel = |lines| ScrollEvent {
        position: geometry.area.origin + point(geometry.width * 2.5, geometry.height * 1.5),
        delta: ScrollDelta::Pixels(point(px(0.), geometry.height * lines)),
        ..Default::default()
    };
    ui.simulate_event(wheel(0.75));
    output
        .try_send(Output::Data(Bytes::from_static(b"\x1b[?1049h\x1b[?1h")))
        .unwrap();
    ui.run_until_parked();
    ui.simulate_event(wheel(0.5));
    assert!(input_bytes(&mut commands).is_empty());
    ui.simulate_event(wheel(0.5));
    assert_eq!(input_bytes(&mut commands), b"\x1bOA");
    output
        .try_send(Output::Data(Bytes::from_static(b"\x1b[?1l")))
        .unwrap();
    ui.run_until_parked();
    ui.simulate_event(wheel(-2.));
    assert_eq!(input_bytes(&mut commands), b"\x1b[B\x1b[B");
    output
        .try_send(Output::Data(Bytes::from_static(b"\x1b[?1000h\x1b[?1006h")))
        .unwrap();
    ui.run_until_parked();
    ui.simulate_event(wheel(2.));
    assert_eq!(input_bytes(&mut commands), b"\x1b[<64;3;2M\x1b[<64;3;2M");
    output
        .try_send(Output::Data(Bytes::from_static(b"\x1b[?1000l\x1b[?1007l")))
        .unwrap();
    ui.run_until_parked();
    ui.simulate_event(wheel(-2.));
    assert!(input_bytes(&mut commands).is_empty());
}
