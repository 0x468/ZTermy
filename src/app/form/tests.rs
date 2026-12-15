use gpui_kit::{App, Entity, TestAppContext, Window, base::Root, test::TestWindowExt};

use super::{Pane, Purpose};
use crate::app::{Workspace, handoff::window_min_size, tests::workspace};

fn first_pane(window: &Window, cx: &App) -> Entity<Pane> {
    let workspace = Root::read(window, cx)
        .view()
        .clone()
        .downcast::<Workspace>()
        .unwrap();
    workspace.read(cx).tabs[0].current().ssh().unwrap().clone()
}

#[gpui_kit::test]
fn tmux_drafts_only_apply_to_ssh_and_loading_another_account_clears_them(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    ui.update(|window, cx| {
        first_pane(window, cx).update(cx, |pane, cx| {
            let form = &mut pane.form;
            for (field, value) in [(&form.host, "node.invalid"), (&form.user, "ops")] {
                field.update(cx, |input, cx| input.set_value(value, window, cx));
            }
            let plain = form.login(false, Purpose::Terminal, cx).unwrap();
            assert_eq!(plain.terminal.mux, None);
            form.mux
                .update(cx, |input, cx| input.set_value("build", window, cx));
            let saved = form.login(false, Purpose::Terminal, cx).unwrap();
            assert_eq!(saved.terminal.mux.as_ref().unwrap().as_str(), "build");
            form.load(&saved, window, cx);
            form.mux
                .update(cx, |input, cx| input.set_value("bad:name", window, cx));
            assert!(form.login(false, Purpose::Terminal, cx).is_err());
            assert_eq!(form.login(false, Purpose::Sftp, cx).unwrap(), saved);
            form.load(&plain, window, cx);
            assert_eq!(form.login(false, Purpose::Terminal, cx).unwrap(), plain);
            form.load(&saved, window, cx);
            assert_eq!(form.login(false, Purpose::Terminal, cx).unwrap(), saved);
            form.mux
                .update(cx, |input, cx| input.set_value("   ", window, cx));
            assert_eq!(form.login(false, Purpose::Terminal, cx).unwrap(), plain);
        });
    });
}

#[gpui_kit::test]
fn terminal_options_leave_room_for_a_key_and_a_login_error(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    ui.simulate_resize(window_min_size());
    ui.update(|window, cx| {
        first_pane(window, cx).update(cx, |pane, cx| {
            pane.form.key_auth = true;
            cx.notify();
        });
        window.render_frame(cx);
        window.click("terminal-options", cx);
        window.render_frame(cx);
        window.click("sixel-terminfo", cx);
        window.render_frame(cx);
        assert_eq!(window.find("sixel-terminfo").checked(), Some(true));
        let mux = first_pane(window, cx).read(cx).form.mux.clone();
        mux.update(cx, |input, cx| input.set_value("build", window, cx));
        window.render_frame(cx);
        assert_eq!(window.find("sixel-terminfo").checked(), Some(false));
        mux.update(cx, |input, cx| input.set_value("", window, cx));
        window.render_frame(cx);
        assert_eq!(window.find("sixel-terminfo").checked(), Some(true));
        window.click("connect", cx);
        window.render_frame(cx);
        assert!(window.find("login-error").visible());
        assert!(window.find("connect").bounds().bottom() <= window.viewport_size().height);
    });
}
