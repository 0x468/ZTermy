use super::{Output, focus_terminal, input_bytes, terminal_window};
use gpui_kit::{
    ClipboardItem, Modifiers, MouseButton, TestAppContext, base::Root, point, px,
    test::TestWindowExt,
};
use tokio::sync::mpsc;

#[gpui_kit::test]
fn focused_terminal_receives_keys_before_kit_navigation(cx: &mut TestAppContext) {
    let (input, mut commands) = mpsc::unbounded_channel();
    let (output, packets) = mpsc::channel(1);
    let (terminal, ui) = terminal_window(cx, input, packets);
    ui.update(|window, cx| {
        window.replace_root(cx, |window, cx| Root::new(terminal.clone(), window, cx));
    });
    output.try_send(Output::Opened).unwrap();
    let focus = focus_terminal(&terminal, ui);
    ui.simulate_keystrokes("tab shift-tab tab ctrl-c f10");
    assert_eq!(input_bytes(&mut commands), b"\t\x1b[Z\t\x03\x1b[21~");
    ui.update(|window, _| assert!(focus.is_focused(window)));
}

#[gpui_kit::test]
fn terminal_menu_pastes_to_the_owner_and_returns_its_focus(cx: &mut TestAppContext) {
    let (input, mut commands) = mpsc::unbounded_channel();
    let (output, packets) = mpsc::channel(2);
    let (terminal, ui) = terminal_window(cx, input, packets);
    ui.update(|window, cx| {
        window.replace_root(cx, |window, cx| Root::new(terminal.clone(), window, cx));
        cx.write_to_clipboard(ClipboardItem::new_string("foo".into()));
    });
    output.try_send(Output::Opened).unwrap();
    output.try_send(Output::Data("\x1b[?2004h".into())).unwrap();
    let focus = focus_terminal(&terminal, ui);
    let pos = point(px(35.), px(40.));
    ui.simulate_mouse_down(pos, MouseButton::Right, Modifiers::default());
    ui.simulate_mouse_up(pos, MouseButton::Right, Modifiers::default());
    ui.run_until_parked();
    ui.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.find("popup-menu").visible());
        assert!(!focus.is_focused(window));
    });
    ui.simulate_keystrokes("down enter");
    ui.run_until_parked();
    assert_eq!(input_bytes(&mut commands), b"\x1b[200~foo\x1b[201~");
    ui.update(|window, _| assert!(focus.is_focused(window)));
    ui.simulate_keystrokes("shift-f10 escape ctrl-a");
    assert_eq!(input_bytes(&mut commands), b"\x01");
}

#[gpui_kit::test]
fn menu_can_select_history_after_exit_without_pasting_into_the_closed_session(
    cx: &mut TestAppContext,
) {
    let (input, mut commands) = mpsc::unbounded_channel();
    let (output, packets) = mpsc::channel(3);
    let (terminal, ui) = terminal_window(cx, input, packets);
    ui.update(|window, cx| {
        window.replace_root(cx, |window, cx| Root::new(terminal.clone(), window, cx));
    });
    let log = format!("first\r\n{}last", "line\r\n".repeat(100));
    output.try_send(Output::Opened).unwrap();
    output.try_send(Output::Data(log.clone().into())).unwrap();
    output.try_send(Output::Closed("end".into())).unwrap();
    focus_terminal(&terminal, ui);
    ui.simulate_keystrokes("shift-f10");
    ui.run_until_parked();
    ui.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.find("popup-menu").visible());
    });
    ui.simulate_keystrokes("down enter");
    ui.run_until_parked();
    ui.simulate_keystrokes("ctrl-shift-c");
    assert_eq!(
        ui.read_from_clipboard().unwrap().text().unwrap(),
        log.replace("\r\n", "\n")
    );
    assert!(input_bytes(&mut commands).is_empty());
}
