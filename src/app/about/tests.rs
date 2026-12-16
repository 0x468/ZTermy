use std::time::Duration;

use gpui_kit::{
    Context, IntoElement, Render, TestAppContext, Window, component::WindowExt, point, px,
    test::TestWindowExt,
};

use crate::app::{handoff::window_min_size, tests::workspace};

#[gpui_kit::test]
fn version_replaces_about_and_returns_to_the_original_input_at_minimum_size(
    cx: &mut TestAppContext,
) {
    let (_runtime, ui) = workspace(cx);
    ui.simulate_resize(window_min_size());
    let original = ui.update(|window, cx| {
        window.render_frame(cx);
        window.focused(cx).unwrap()
    });
    ui.simulate_keystrokes("ctrl-shift-m left down enter");
    ui.update(|window, cx| {
        window.render_frame(cx);
        window.click("show-version", cx);
    });
    ui.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("show-version").is_none());
        window.click("copy-version", cx);
        let details = cx.read_from_clipboard().unwrap().text().unwrap();
        assert!(details.contains(&format!("ztermy {}", crate::VERSION)));
        if let Some(revision) = option_env!("ZTERMY_REVISION") {
            assert!(details.contains(&format!("项目提交 {revision}")));
        }
        assert!(details.contains(env!("ZTERMY_TARGET")));
        assert!(details.contains("编译器 rustc "));
    });
    ui.simulate_keystrokes("escape");
    ui.update(|window, cx| {
        window.render_frame(cx);
        assert!(!window.has_active_dialog(cx));
        assert!(original.is_focused(window));
    });
    ui.simulate_keystrokes("ctrl-shift-m left down enter");
    ui.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.find("show-version").visible());
    });
}

#[gpui_kit::test]
fn glyphs_replay_and_stop_at_the_logo_unless_motion_is_disabled(cx: &mut TestAppContext) {
    // Isolate the mark from the terminal caret and the dialog's own entrance.
    struct Mark;
    impl Render for Mark {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            super::signature(window, cx)
        }
    }

    cx.update(crate::app::theme::init);
    for reduced in [false, true] {
        cx.update(|cx| cx.set_reduce_motion(reduced));
        let (_, ui) = cx.add_window_view(|_, _| Mark);
        ui.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.render_frame(cx);
            assert_eq!(window.simulate_next_frame(cx) > 0, !reduced);
        });
        ui.background_executor
            .advance_clock(Duration::from_millis(600));
        ui.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.render_frame(cx);
            assert_eq!(window.simulate_next_frame(cx) > 0, !reduced);
        });
        ui.background_executor
            .advance_clock(Duration::from_millis(700));
        let center = ui.update(|window, cx| {
            // Deliver the last pending tick before checking whether the
            // frame at the new clock time requests another one.
            window.simulate_next_frame(cx);
            window.render_frame(cx);
            assert_eq!(window.simulate_next_frame(cx), 0);
            point(window.viewport_size().width / 2., px(58.))
        });
        ui.simulate_click(center, Default::default());
        ui.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(window.simulate_next_frame(cx) > 0, !reduced);
        });
    }
}
