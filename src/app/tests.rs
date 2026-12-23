mod close;

use std::time::Duration;

use gpui_kit::{
    AppContext, TestAppContext, VisualTestContext, base::Root, component::ActiveTheme, px, size,
    test::TestWindowExt,
};
use tokio::{runtime::Runtime, sync::oneshot};
use ztermy::ssh::HostQuestion;

use super::{Workspace, bind_keys, identity};

pub(super) fn workspace(cx: &mut TestAppContext) -> (Runtime, &mut VisualTestContext) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    cx.update(|cx| {
        super::theme::init(cx);
        bind_keys(cx);
        cx.set_reduce_motion(true);
    });
    let (_, ui) = cx.add_window_view(|window, cx| {
        super::theme::sync_appearance(window, cx);
        let directory = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let workspace = cx.new(|cx| {
            Workspace::new(
                runtime.handle().clone(),
                Ok(directory),
                Default::default(),
                window,
                cx,
            )
        });
        Root::new(workspace, window, cx)
    });
    ui.simulate_resize(size(px(940.), px(640.)));
    ui.update(|window, cx| window.render_frame(cx));
    (runtime, ui)
}

#[gpui_kit::test]
fn host_editing_shortcuts_cut_paste_and_redo_only_the_selection(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    ui.simulate_input("node");
    ui.simulate_keystrokes("ctrl-a shift-delete");
    assert_eq!(
        ui.read_from_clipboard().unwrap().text().as_deref(),
        Some("node")
    );
    ui.simulate_input("a");
    ui.simulate_keystrokes(
        "home shift-delete end ctrl-shift-v ctrl-z ctrl-shift-z ctrl-a ctrl-insert",
    );
    assert_eq!(
        ui.read_from_clipboard().unwrap().text().as_deref(),
        Some("anode")
    );
}

#[gpui_kit::test]
fn idle_host_caret_stays_visible_and_resumes_blinking_after_edit(cx: &mut TestAppContext) {
    fn caret_after(ui: &mut VisualTestContext, ms: u64) -> Option<f32> {
        ui.background_executor
            .advance_clock(Duration::from_millis(ms));
        ui.run_until_parked();
        ui.update(|window, cx| {
            window.render_frame(cx);
            window
                .painted_quads()
                .into_iter()
                .find(|quad| {
                    quad.bounds.size.width.0 == window.scale_factor()
                        && quad.background.as_solid() == Some(cx.theme().caret)
                })
                .map(|quad| quad.bounds.origin.x.0)
        })
    }

    let (_runtime, ui) = workspace(cx);
    ui.update(|window, _| window.activate_window());
    let position = caret_after(ui, 5100).unwrap();
    assert_eq!(caret_after(ui, 500), Some(position));
    ui.simulate_input("node");
    assert!(caret_after(ui, 0).unwrap() > position);
    assert_eq!(caret_after(ui, 500), None);
}

#[gpui_kit::test]
fn login_reveals_animate_the_gap_and_keep_options_enabled(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    let spacing = |window: &gpui_kit::Window| {
        window.find("connect").bounds().top() - window.find("organization").bounds().bottom()
    };
    let closed = ui.update(|window, cx| {
        cx.set_reduce_motion(false);
        let closed = spacing(window);
        window.click("organization", cx);
        window.render_frame(cx);
        assert_eq!(spacing(window), closed);
        closed
    });
    ui.background_executor
        .advance_clock(Duration::from_millis(90));
    ui.update(|window, cx| {
        window.render_frame(cx);
        assert!(spacing(window) > closed);
        window.click("organization", cx);
        window.render_frame(cx);
        window.click("terminal-options", cx);
        window.render_frame(cx);
    });
    ui.background_executor
        .advance_clock(Duration::from_millis(90));
    ui.update(|window, cx| {
        window.render_frame(cx);
        let checked = window.find("utf8-locale").checked().unwrap();
        window.click("utf8-locale", cx);
        window.render_frame(cx);
        assert_eq!(window.find("utf8-locale").checked(), Some(!checked));
    });
    ui.background_executor.advance_clock(Duration::from_secs(1));
    ui.update(|window, cx| {
        window.render_frame(cx);
        assert_eq!(spacing(window), closed);
    });
}

#[gpui_kit::test]
fn a_new_tab_does_not_inherit_or_erase_the_previous_connection_error(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    ui.update(|window, cx| {
        window.click("connect", cx);
        window.render_frame(cx);
        assert!(window.find("login-error").visible());
        window.click("new-tab", cx);
        window.render_frame(cx);
        assert!(window.try_find("login-error").is_none());
        window.click("close-tab", cx);
        window.render_frame(cx);
        assert!(window.find("login-error").visible());
    });
}

#[gpui_kit::test]
fn pressing_an_unpainted_close_slot_selects_the_tab(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    let slot = ui.update(|window, cx| {
        window.click("connect", cx);
        window.render_frame(cx);
        let slot = window.find("close-tab").bounds().center();
        window.click("new-tab", cx);
        window.render_frame(cx);
        slot
    });

    // No hover frame between entering the background tab and pressing.
    ui.simulate_click(slot, Default::default());
    ui.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.find("login-error").visible());
    });
}

#[gpui_kit::test]
fn dismissing_the_profile_menu_restores_the_current_input(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    let original = ui.update(|window, cx| {
        let original = window.focused(cx).unwrap();
        window.press("ctrl-shift-space", cx);
        original
    });
    ui.update(|window, cx| {
        assert_eq!(
            window.find(("profile-choice", 0usize)).focused(),
            Some(true)
        );
        window.press("down", cx);
        window.render_frame(cx);
        assert_eq!(
            window.find(("profile-choice", 1usize)).focused(),
            Some(true)
        );
        window.press("escape", cx);
    });
    ui.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find(("profile-choice", 0usize)).is_none());
        assert!(original.is_focused(window));
    });
    for key in ["tab", "shift-tab"] {
        ui.update(|window, cx| window.press("ctrl-shift-space", cx));
        ui.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(
                window.find(("profile-choice", 0usize)).focused(),
                Some(true)
            );
            window.press(key, cx);
        });
        ui.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find(("profile-choice", 0usize)).is_none());
            let focused = if key == "tab" {
                window.within("landing-sections").find(0usize).focused()
            } else {
                window.find("new-tab").focused()
            };
            assert_eq!(focused, Some(true));
        });
    }
}

#[gpui_kit::test]
fn closing_a_first_use_prompt_cannot_trust_the_host(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    let (answer, mut decision) = oneshot::channel();
    ui.update(|window, cx| {
        identity::confirm(
            HostQuestion {
                host: "example.invalid:22".into(),
                algorithm: "ssh-ed25519".into(),
                fingerprint: "SHA256:example".into(),
                decision: answer,
            },
            window,
            cx,
        );
        window.render_frame(cx);
        assert!(window.find("trust-host").visible());
        window.press("escape", cx);
        assert!(window.try_find("trust-host").is_none());
    });
    assert!(matches!(
        decision.try_recv(),
        Ok(false) | Err(oneshot::error::TryRecvError::Closed)
    ));
}
