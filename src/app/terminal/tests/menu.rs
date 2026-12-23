use super::{Command, Output, Terminal, focus_terminal, input_bytes, terminal_window};
use crate::app::settings::{Preferences, RightClick};
use gpui_kit::{
    ClipboardItem, Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext, base::Root,
    point, px, test::TestWindowExt,
};
use tokio::sync::mpsc;

fn rooted_terminal(
    cx: &mut TestAppContext,
) -> (
    Entity<Terminal>,
    mpsc::UnboundedReceiver<Command>,
    mpsc::Sender<Output>,
    &mut VisualTestContext,
) {
    let (input, commands) = mpsc::unbounded_channel();
    let (output, packets) = mpsc::channel(3);
    let (terminal, ui) = terminal_window(cx, input, packets);
    ui.update(|window, cx| {
        window.replace_root(cx, |window, cx| Root::new(terminal.clone(), window, cx));
    });
    output.try_send(Output::Opened).unwrap();
    (terminal, commands, output, ui)
}

#[gpui_kit::test]
fn focused_terminal_receives_keys_before_kit_navigation(cx: &mut TestAppContext) {
    let (terminal, mut commands, _output, ui) = rooted_terminal(cx);
    let focus = focus_terminal(&terminal, ui);
    ui.simulate_keystrokes("tab shift-tab tab ctrl-c f10");
    assert_eq!(input_bytes(&mut commands), b"\t\x1b[Z\t\x03\x1b[21~");
    ui.update(|window, _| assert!(focus.is_focused(window)));
}

#[gpui_kit::test]
fn shift_insert_pastes_once_without_stealing_shell_keys(cx: &mut TestAppContext) {
    let (terminal, mut commands, output, ui) = rooted_terminal(cx);
    focus_terminal(&terminal, ui);
    ui.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("甲\n乙".into())));
    ui.simulate_keystrokes("insert ctrl-insert ctrl-v");
    assert_eq!(input_bytes(&mut commands), b"\x1b[2~\x1b[2;5~\x16");

    ui.simulate_keystrokes("shift-insert");
    assert!(matches!(commands.try_recv(), Ok(Command::Paste(text)) if text == "甲\r乙"));
    assert!(commands.is_empty());

    output.try_send(Output::Data("\x1b[?2004h".into())).unwrap();
    ui.run_until_parked();
    ui.simulate_keystrokes("shift-insert");
    assert_eq!(
        input_bytes(&mut commands),
        "\x1b[200~甲\n乙\x1b[201~".as_bytes()
    );
}

#[gpui_kit::test]
fn ctrl_insert_copies_a_selection_then_returns_to_the_shell(cx: &mut TestAppContext) {
    let (terminal, mut commands, output, ui) = rooted_terminal(cx);
    output.try_send(Output::Data("abc".into())).unwrap();
    focus_terminal(&terminal, ui);
    let geometry = terminal.read_with(ui, |view, _| view.geometry);
    let at = |x| geometry.area.origin + point(geometry.width * x, geometry.height * 0.5);
    ui.simulate_mouse_down(at(0.1), MouseButton::Left, Modifiers::default());
    ui.simulate_mouse_up(at(2.9), MouseButton::Left, Modifiers::default());
    ui.simulate_keystrokes("ctrl-insert");
    assert_eq!(
        ui.read_from_clipboard().unwrap().text().as_deref(),
        Some("abc")
    );
    assert!(input_bytes(&mut commands).is_empty());
    ui.simulate_keystrokes("ctrl-insert");
    assert_eq!(input_bytes(&mut commands), b"\x1b[2;5~");
}

#[gpui_kit::test]
fn explorer_files_arrive_in_one_paste_unless_the_clipboard_includes_text(cx: &mut TestAppContext) {
    use gpui_kit::{ClipboardEntry, ExternalPaths};
    let (terminal, mut commands, output, ui) = rooted_terminal(cx);
    output.try_send(Output::Data("\x1b[?2004h".into())).unwrap();
    focus_terminal(&terminal, ui);
    terminal.update(ui, |term, _| {
        term.local_shell = Some(super::super::Shell::Cmd)
    });
    let paths = ClipboardEntry::ExternalPaths(ExternalPaths(
        [r"C:\a b.txt", r"D:\c.txt"]
            .into_iter()
            .map(Into::into)
            .collect(),
    ));
    ui.update(|_, cx| {
        cx.write_to_clipboard(ClipboardItem {
            entries: vec![paths.clone()],
        })
    });
    ui.simulate_keystrokes("shift-insert");
    assert_eq!(
        input_bytes(&mut commands),
        b"\x1b[200~\"C:\\a b.txt\" \"D:\\c.txt\"\x1b[201~"
    );
    let mut item = ClipboardItem::new_string("caption".into());
    item.entries.insert(0, paths);
    ui.update(|_, cx| cx.write_to_clipboard(item));
    ui.simulate_keystrokes("ctrl-shift-v");
    assert_eq!(input_bytes(&mut commands), b"\x1b[200~caption\x1b[201~");
}

#[gpui_kit::test]
fn terminal_menu_pastes_to_the_owner_and_returns_its_focus(cx: &mut TestAppContext) {
    let (terminal, mut commands, output, ui) = rooted_terminal(cx);
    ui.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("foo".into())));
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
fn zoom_controls_stay_open_and_reset_to_the_configured_size(cx: &mut TestAppContext) {
    let (terminal, mut commands, _output, ui) = rooted_terminal(cx);
    ui.update(|_, cx| cx.global_mut::<Preferences>().font_size = 18.into());
    let focus = focus_terminal(&terminal, ui);
    ui.simulate_keystrokes("shift-f10");
    ui.run_until_parked();
    for (button, size) in [
        ("zoom-in", 19),
        ("zoom-in", 20),
        ("zoom-out", 19),
        ("zoom-reset", 18),
    ] {
        ui.update(|window, cx| {
            window.click(button, cx);
            assert!(window.find("popup-menu").visible());
            assert_eq!(terminal.read(cx).font_size(cx).value(), size);
            assert_eq!(cx.global::<Preferences>().font_size.value(), 18);
        });
    }
    ui.simulate_keystrokes("escape tab");
    ui.update(|window, cx| {
        assert!(focus.is_focused(window));
        cx.global_mut::<Preferences>().font_size = 16.into();
        assert_eq!(terminal.read(cx).font_size(cx).value(), 16);
    });
    assert_eq!(input_bytes(&mut commands), b"\t");
}

#[gpui_kit::test]
fn right_click_copies_once_then_pastes_only_when_enabled(cx: &mut TestAppContext) {
    let (terminal, mut commands, output, ui) = rooted_terminal(cx);
    output
        .try_send(Output::Data("abc\x1b[?2004h".into()))
        .unwrap();
    let focus = focus_terminal(&terminal, ui);
    let geometry = terminal.read_with(ui, |view, _| view.geometry);
    let at = |x| geometry.area.origin + point(geometry.width * x, geometry.height * 0.5);
    let plain = Modifiers::default();
    let select = |ui: &mut VisualTestContext, x, y| {
        ui.simulate_mouse_down(at(x), MouseButton::Left, plain);
        ui.simulate_mouse_up(at(y), MouseButton::Left, plain);
    };
    let right_click = |ui: &mut VisualTestContext| {
        ui.simulate_mouse_down(at(1.1), MouseButton::Right, plain);
        ui.simulate_mouse_up(at(1.1), MouseButton::Right, plain);
        ui.run_until_parked();
    };

    select(ui, 0.1, 2.9);
    right_click(ui);
    assert_eq!(ui.read_from_clipboard().unwrap().text().unwrap(), "abc");
    assert!(terminal.read_with(ui, |view, _| view.screen.term.selection.is_none()));
    ui.update(|window, cx| {
        assert!(focus.is_focused(window));
        cx.global_mut::<Preferences>().right_click = RightClick::CopyOrPaste;
    });
    right_click(ui);
    assert_eq!(input_bytes(&mut commands), b"\x1b[200~abc\x1b[201~");
    select(ui, 5.1, 8.9);
    right_click(ui);
    assert!(input_bytes(&mut commands).is_empty());

    ui.update(|_, cx| cx.global_mut::<Preferences>().right_click = RightClick::Menu);
    select(ui, 1.1, 2.9);
    right_click(ui);
    assert_eq!(ui.read_from_clipboard().unwrap().text().unwrap(), "abc");
    ui.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.find("popup-menu").visible());
    });
    ui.simulate_keystrokes("down enter");
    ui.run_until_parked();
    assert_eq!(ui.read_from_clipboard().unwrap().text().unwrap(), "bc");
    assert!(terminal.read_with(ui, |view, _| view.screen.term.selection.is_none()));
    ui.update(|window, _| assert!(focus.is_focused(window)));
}

#[gpui_kit::test]
fn menu_can_select_history_after_exit_without_pasting_into_the_closed_session(
    cx: &mut TestAppContext,
) {
    let (terminal, mut commands, output, ui) = rooted_terminal(cx);
    let log = format!("first\r\n{}last", "line\r\n".repeat(100));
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
