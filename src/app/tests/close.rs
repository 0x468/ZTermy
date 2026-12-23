use gpui_kit::{KeyDownEvent, Keystroke, TestAppContext, base::Root, test::TestWindowExt};

use super::{Workspace, workspace};

#[gpui_kit::test]
fn held_close_cannot_target_the_next_tab(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    let view = ui.update(|window, cx| {
        Root::read(window, cx)
            .view()
            .clone()
            .downcast::<Workspace>()
            .unwrap()
    });
    ui.simulate_keystrokes("ctrl-shift-t ctrl-shift-t ctrl-shift-w");
    let remaining = view.read_with(ui, |view, _| view.tabs[view.active].current().id());
    ui.simulate_event(KeyDownEvent {
        keystroke: Keystroke::parse("ctrl-shift-w").unwrap(),
        is_held: true,
        prefer_character_input: false,
    });
    view.read_with(ui, |view, _| {
        assert_eq!(view.tabs.len(), 2);
        assert_eq!(view.tabs[view.active].current().id(), remaining);
    });
    ui.simulate_keystrokes("ctrl-shift-w");
    assert_eq!(view.read_with(ui, |view, _| view.tabs.len()), 1);
}

#[gpui_kit::test]
fn closing_to_the_right_uses_the_clicked_tab_and_only_the_confirmed_sessions(
    cx: &mut TestAppContext,
) {
    let (_runtime, ui) = workspace(cx);
    let (workspace, anchor, original) = ui.update(|window, cx| {
        let workspace = Root::read(window, cx)
            .view()
            .clone()
            .downcast::<Workspace>()
            .unwrap();
        for _ in 0..3 {
            window.click("new-tab", cx);
            window.render_frame(cx);
        }
        let anchor = workspace.read(cx).tabs[1].current().id();
        (workspace, anchor, window.focused(cx).unwrap())
    });
    for cancel in [true, false] {
        ui.update(|window, cx| {
            window.within("sessions").right_click(1usize, cx);
        });
        ui.update(|window, cx| {
            window.render_frame(cx);
            window.within("popup-menu").click(6usize, cx); // Close Right
        });
        ui.update(|window, cx| {
            window.render_frame(cx);
            if cancel {
                window.click("cancel-close", cx);
                assert_eq!(workspace.read(cx).tabs.len(), 4);
                assert_eq!(workspace.read(cx).active, 3);
                assert!(original.is_focused(window));
            } else {
                window.click("close-all", cx);
                let view = workspace.read(cx);
                assert_eq!(view.tabs.len(), 2);
                assert_eq!(view.tabs[view.active].current().id(), anchor);
            }
        });
    }
    ui.update(|window, cx| {
        window.render_frame(cx);
        window.within("sessions").right_click(1usize, cx);
    });
    ui.update(|window, cx| {
        window.render_frame(cx);
        window.within("popup-menu").click(7usize, cx); // Close All
    });
    ui.update(|window, cx| {
        window.render_frame(cx);
        // A tab opened after the prompt must survive Close All.
        let extra = workspace.update(cx, |view, cx| {
            view.add(window, cx);
            view.tabs[view.active].current().id()
        });
        window.render_frame(cx);
        window.click("close-all", cx);
        let view = workspace.read(cx);
        assert_eq!(view.tabs.len(), 1);
        assert_eq!(view.tabs[view.active].current().id(), extra);
    });
}
