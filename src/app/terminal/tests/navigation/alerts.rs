use super::*;

#[gpui_kit::test]
fn read_only_the_pane_chosen_from_a_combined_alert_and_keep_the_live_request(
    cx: &mut TestAppContext,
) {
    let (_runtime, ui) = workspace(cx);
    let split = background(ui);
    let mut first = Reports::default();
    let mut second = Reports::default();
    let request = Bytes::from_static(b"\x1b]7501;state=blocked:kind=permission:msg=b2s=\x07");
    deliver(&split.term[0], ui, vec![first.packet("", request.clone())]);
    deliver(
        &split.term[1],
        ui,
        vec![second.packet("", Bytes::from_static(b"\x1b]7501;state=error\x07"))],
    );
    ui.update(|window, cx| {
        window.render_frame(cx);
        let view = split.work.read(cx);
        assert!(view.tabs[0].sessions.iter().all(|s| s.activity.unread()));
        assert!(split.front.read(cx).owns_focus(window, cx));
        window.click("pane-attention", cx);
        window.render_frame(cx);
        window.click(("pane-choice", split.id[0]), cx);
    });
    deliver(&split.term[0], ui, vec![first.packet("", request)]);
    ui.update(|window, cx| {
        window.render_frame(cx);
        let tab = &split.work.read(cx).tabs[0];
        assert!(tab.unread() && tab.waiting());
        assert!(split.term[0].read(cx).owns_focus(window, cx));
        assert!(!tab.sessions[0].activity.unread());
        assert!(tab.sessions[1].activity.unread());
        window.click(("pane-picker", split.id[0]), cx);
        window.render_frame(cx);
        window.click(("pane-choice", split.id[1]), cx);
    });
    ui.update(|window, cx| {
        window.render_frame(cx);
        let tab = &split.work.read(cx).tabs[0];
        assert!(!tab.unread() && tab.waiting());
        assert!(window.try_find("pane-attention").is_some());
    });
    deliver(
        &split.term[0],
        ui,
        vec![first.packet("", Bytes::from_static(b"\x1b]7501;state=working\x07"))],
    );
    ui.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("pane-attention").is_none());
        assert!(split.term[1].read(cx).owns_focus(window, cx));
    });
}

#[gpui_kit::test]
fn a_report_under_the_switcher_stays_unread_when_navigating_to_another_task(
    cx: &mut TestAppContext,
) {
    let (_runtime, ui) = workspace(cx);
    let split = background(ui);
    let packet = |data: &'static [u8]| Reports::default().packet("", Bytes::from_static(data));
    deliver(&split.front, ui, vec![Output::Opened]);
    deliver(
        &split.term[0],
        ui,
        vec![packet(
            b"\x1b]7;file:///work\x07\x1b]7501;state=blocked:app=tools:title=UmVsZWFzZQ==:msg=RGVwbG95Pw==\x07",
        )],
    );
    ui.simulate_keystrokes("ctrl-shift-p");
    tick(ui, 180);
    deliver(&split.front, ui, vec![packet(b"\x1b]7501;state=error\x07")]);
    ui.simulate_input("work tools deploy");
    tick(ui, 100);
    ui.simulate_keystrokes("enter");
    tick(ui, 300);
    ui.update(|window, cx| {
        let view = split.work.read(cx);
        assert!(split.term[0].read(cx).owns_focus(window, cx));
        assert!(view.tabs[0].waiting() && !view.tabs[0].unread());
        assert!(view.tabs[1].unread());
    });
}

#[gpui_kit::test]
fn an_inactive_window_does_not_mark_read_and_a_restarted_shell_gets_fresh_notices(
    cx: &mut TestAppContext,
) {
    let (_runtime, ui) = workspace(cx);
    let split = background(ui);
    ui.deactivate_window();
    let done = || Reports::default().packet("", Bytes::from_static(b"\x1b]7501;state=done\x07"));
    deliver(
        &split.front,
        ui,
        vec![Output::Opened, done(), Output::ExitStatus(0)],
    );
    ui.update(|window, cx| {
        assert!(split.work.read(cx).tabs[1].unread());
        window.activate_window();
    });
    tick(ui, 40);
    let next = ui.update(|window, cx| {
        assert!(!split.work.read(cx).tabs[1].unread());
        window.click("restart-shell", cx);
        let next = split.work.read(cx).tabs[1]
            .current()
            .terminal_view(cx)
            .unwrap();
        split.work.update(cx, |view, cx| view.select(0, window, cx));
        next
    });
    deliver(&next, ui, vec![Output::Opened, done()]);
    ui.update(|window, cx| {
        assert!(split.work.read(cx).tabs[1].unread());
        assert!(split.term[1].read(cx).owns_focus(window, cx));
    });
}

#[gpui_kit::test]
fn a_normal_exit_does_not_hide_another_panes_connection_failure(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    let split = background(ui);
    deliver(&split.term[0], ui, vec![Output::ExitStatus(3)]);
    deliver(&split.term[1], ui, vec![Output::ExitStatus(0)]);
    ui.update(|window, cx| {
        window.render_frame(cx);
        let view = split.work.read(cx);
        assert!(view.tabs[0].sessions[0].activity.unread());
        assert!(!view.tabs[0].sessions[1].activity.unread());
        window.click("pane-attention", cx);
        window.render_frame(cx);
        assert!(window.try_find(("pane-choice", split.id[0])).is_some());
        assert!(window.try_find(("pane-choice", split.id[1])).is_none());
    });
}
