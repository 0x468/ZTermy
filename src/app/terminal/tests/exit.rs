use alacritty_terminal::grid::Dimensions;
use gpui_kit::{
    App, Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext, Window, base::Root,
    component::WindowExt, point, test::TestWindowExt,
};
use tokio::sync::mpsc;

use super::{Output, Terminal, focus_terminal, terminal_window};
use crate::app::{
    Workspace, settings::Preferences, splits::Edge, terminal::Shell, tests::workspace,
};

fn root(window: &Window, cx: &App) -> Entity<Workspace> {
    Root::read(window, cx)
        .view()
        .clone()
        .downcast::<Workspace>()
        .unwrap()
}

// The workspace's current-thread runtime stays parked. Drive its real output reader
// without starting a process or relying on the machine's installed shells.
fn finish(terminal: &Entity<Terminal>, ui: &mut VisualTestContext, events: Vec<Output>) {
    let (output, packets) = mpsc::channel(events.len());
    for event in events {
        output.try_send(event).unwrap();
    }
    terminal.update(ui, |term, cx| {
        term._events = Terminal::read_output(packets, cx)
    });
    ui.run_until_parked();
}

#[gpui_kit::test]
fn exit_closes_only_the_ended_split_and_returns_the_last_tab_to_login(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    let (workspace, left, right, front) = ui.update(|window, cx| {
        cx.global_mut::<Preferences>().close_on_exit = true;
        let workspace = root(window, cx);
        let (left, right, front) = workspace.update(cx, |view, cx| {
            view.add_local(Shell::Cmd, window, cx);
            view.close(0, window, cx);
            view.split_current(Edge::Right, window, cx);
            let group = &view.tabs[0];
            let left = group.sessions[0].terminal_view(cx).unwrap();
            let right = group.sessions[1].terminal_view(cx).unwrap();
            view.add_local(Shell::Cmd, window, cx);
            let front = view.tabs[1].current().terminal_view(cx).unwrap();
            (left, right, front)
        });
        (workspace, left, right, front)
    });
    let end = || vec![Output::Opened, Output::Closed("exit".into())];
    finish(&right, ui, end());
    ui.update(|window, cx| {
        let view = workspace.read(cx);
        assert_eq!(view.tabs[0].sessions.len(), 1);
        assert_eq!(view.tabs[0].current().terminal_view(cx).unwrap(), left);
        assert_eq!(view.active, 1);
        assert!(front.read(cx).owns_focus(window, cx));
    });
    finish(&front, ui, end());
    ui.update(|window, cx| {
        assert_eq!(workspace.read(cx).tabs.len(), 1);
        assert!(left.read(cx).owns_focus(window, cx));
    });
    finish(&left, ui, end());
    ui.update(|window, cx| {
        window.render_frame(cx);
        let view = workspace.read(cx);
        assert_eq!(view.tabs.len(), 1);
        assert!(
            view.tabs[0]
                .current()
                .ssh()
                .unwrap()
                .read(cx)
                .is_login_form()
        );
    });
}

#[gpui_kit::test]
fn failed_open_is_retryable_even_with_close_on_exit_enabled(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    let (workspace, terminal) = ui.update(|window, cx| {
        cx.global_mut::<Preferences>().close_on_exit = true;
        let workspace = root(window, cx);
        let terminal = workspace.update(cx, |view, cx| {
            view.add_local(Shell::Cmd, window, cx);
            view.tabs[view.active].current().terminal_view(cx).unwrap()
        });
        (workspace, terminal)
    });
    finish(&terminal, ui, vec![Output::Closed("failed".into())]);
    ui.update(|window, cx| {
        window.render_frame(cx);
        window.click("restart-shell", cx);
        let view = workspace.read(cx);
        let tab = view.tabs[view.active].current();
        assert!(tab.end_reason(cx).is_none());
        assert_ne!(tab.terminal_view(cx).unwrap(), terminal);
    });
}

#[gpui_kit::test]
fn reopening_preserves_history_without_inheriting_the_previous_tui(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    let terminal = ui.update(|window, cx| {
        root(window, cx).update(cx, |view, cx| {
            view.add_local(Shell::Cmd, window, cx);
            view.tabs[view.active].current().terminal_view(cx).unwrap()
        })
    });
    finish(
        &terminal,
        ui,
        vec![
            Output::Opened,
            Output::Data(
                b"build result\r\n\x1b[?1049h\x1b[?1000hEDITOR"
                    .to_vec()
                    .into(),
            ),
            Output::Closed("exit".into()),
        ],
    );
    ui.update(|window, cx| {
        window.render_frame(cx);
        window.click("restart-shell", cx);
        let root = root(window, cx);
        let view = root.read(cx);
        let reopened = view.tabs[view.active].current().terminal_view(cx).unwrap();
        let screen = &reopened.read(cx).screen;
        assert!(!screen.term.mode().intersects(
            alacritty_terminal::term::TermMode::ALT_SCREEN
                | alacritty_terminal::term::TermMode::MOUSE_REPORT_CLICK
        ));
        assert_eq!(screen.term.grid().history_size(), 1);
        let line = &screen.term.grid()[alacritty_terminal::index::Line(-1)];
        assert_eq!(line[alacritty_terminal::index::Column(0)].character(), 'b');
    });
}

#[gpui_kit::test]
fn exit_discard_clears_scrollback_and_restores_focus_from_find(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    let terminal = ui.update(|window, cx| {
        cx.global_mut::<Preferences>().keep_output = false;
        let workspace = root(window, cx);
        workspace.update(cx, |view, cx| {
            view.add_local(Shell::Cmd, window, cx);
            let terminal = view.tabs[view.active].current().terminal_view(cx).unwrap();
            terminal.update(cx, |term, cx| term.open_find(window, cx));
            terminal
        })
    });
    finish(
        &terminal,
        ui,
        vec![
            Output::Opened,
            Output::Data(b"old text\r\n".repeat(500).into()),
            Output::Closed("exit".into()),
        ],
    );
    ui.update(|window, cx| {
        window.render_frame(cx);
        let term = terminal.read(cx);
        assert_eq!(term.screen.term.grid().history_size(), 0);
        assert!(term.screen.visible_text().is_empty());
        assert!(term.find.is_none());
        assert!(term.focus.is_focused(window));
    });
}

#[gpui_kit::test]
fn exit_removing_the_find_field_under_settings_returns_to_the_terminal(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    let terminal = ui.update(|window, cx| {
        cx.global_mut::<Preferences>().keep_output = false;
        root(window, cx).update(cx, |view, cx| {
            view.add_local(Shell::Cmd, window, cx);
            view.tabs[view.active].current().terminal_view(cx).unwrap()
        })
    });
    ui.update(|window, cx| window.render_frame(cx));
    ui.simulate_keystrokes("ctrl-shift-f ctrl-,");
    ui.run_until_parked();
    ui.update(|window, cx| {
        assert!(terminal.read(cx).find.is_some());
        assert!(window.has_active_dialog(cx));
    });
    finish(
        &terminal,
        ui,
        vec![Output::Opened, Output::Closed("exit".into())],
    );
    ui.update(|window, cx| window.render_frame(cx));
    ui.simulate_keystrokes("escape");
    ui.run_until_parked();
    ui.update(|window, cx| {
        window.render_frame(cx);
        assert!(terminal.read(cx).focus.is_focused(window));
    });
}

#[gpui_kit::test]
fn exit_replaces_a_pane_under_dialogs_without_stealing_focus(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    let previous = ui.update(|window, cx| {
        cx.global_mut::<Preferences>().close_on_exit = true;
        root(window, cx).update(cx, |view, cx| {
            view.add_local(Shell::Cmd, window, cx);
            view.tabs[view.active].current().terminal_view(cx).unwrap()
        })
    });
    for shortcut in ["ctrl-,", "ctrl-shift-p", "close-escape", "close-cancel"] {
        let terminal = ui.update(|window, cx| {
            root(window, cx).update(cx, |view, cx| {
                view.split_current(Edge::Bottom, window, cx);
                view.tabs[view.active].current().terminal_view(cx).unwrap()
            })
        });
        ui.update(|window, cx| window.render_frame(cx));
        if shortcut.starts_with("close-") {
            ui.update(|window, cx| {
                let can_close =
                    root(window, cx).update(cx, |view, cx| view.should_close_window(window, cx));
                assert!(!can_close);
            });
        } else {
            ui.simulate_keystrokes(shortcut);
        }
        ui.run_until_parked();
        let modal = ui.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.has_active_dialog(cx), "{shortcut}");
            window.focused(cx).unwrap()
        });
        finish(
            &terminal,
            ui,
            vec![Output::Opened, Output::Closed("exit".into())],
        );
        ui.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.has_active_dialog(cx), "{shortcut}");
            assert!(modal.is_focused(window), "{shortcut}");
        });
        if shortcut == "close-cancel" {
            ui.update(|window, cx| window.click("cancel-close", cx));
        } else {
            ui.simulate_keystrokes("escape");
        }
        ui.run_until_parked();
        ui.update(|window, cx| {
            window.render_frame(cx);
            assert!(!window.has_active_dialog(cx), "{shortcut}");
            assert!(previous.read(cx).owns_focus(window, cx), "{shortcut}");
        });
    }
}

#[gpui_kit::test]
fn disconnected_mouse_reporting_application_allows_copy_after_exit(cx: &mut TestAppContext) {
    let (input, _commands) = mpsc::unbounded_channel();
    let (output, packets) = mpsc::channel(3);
    let (terminal, ui) = terminal_window(cx, input, packets);
    focus_terminal(&terminal, ui);
    output.try_send(Output::Opened).unwrap();
    output
        .try_send(Output::Data("\x1b[?1000hfinal".into()))
        .unwrap();
    output.try_send(Output::Closed("end".into())).unwrap();
    ui.run_until_parked();
    let geo = terminal.read_with(ui, |term, _| term.geometry);
    let at = |x| geo.area.origin + point(geo.width * x, geo.height * 0.5);
    ui.simulate_mouse_down(at(0.1), MouseButton::Left, Modifiers::default());
    ui.simulate_mouse_up(at(4.9), MouseButton::Left, Modifiers::default());
    ui.simulate_keystrokes("enter ctrl-shift-c");
    assert_eq!(ui.read_from_clipboard().unwrap().text().unwrap(), "final");
}
