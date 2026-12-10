use gpui_kit::{
    AppContext, TestAppContext, VisualTestContext, base::Root, component::ActiveTheme, px, size,
    test::TestWindowExt,
};

use super::About;

fn about_window(cx: &mut TestAppContext, reduced: bool) -> &mut VisualTestContext {
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(reduced);
    });
    let (_, ui) =
        cx.add_window_view(|window, cx| Root::new(cx.new(|_| About::default()), window, cx));
    ui.simulate_resize(size(px(440.), px(280.)));
    ui.update(|window, cx| window.render_frame(cx));
    ui
}

#[gpui_kit::test]
fn reduced_motion_keeps_the_keyboard_round_trip_immediate(cx: &mut TestAppContext) {
    let ui = about_window(cx, true);
    ui.update(|window, cx| {
        window.press("tab", cx);
        assert_eq!(window.find("build-info").focused(), Some(true));
        window.press("enter", cx);
        assert!(window.find("back").visible());
        window.press("escape", cx);
        assert!(window.try_find("back").is_none());
        assert_eq!(window.find("build-info").focused(), Some(true));
    });
}

#[gpui_kit::test]
fn dialog_moves_on_entry_and_remains_mounted_through_exit(cx: &mut TestAppContext) {
    let ui = about_window(cx, false);
    let (start, duration) = ui.update(|window, cx| {
        window.click("build-info", cx);
        (
            window.find("back").bounds().top(),
            cx.theme().motion_tokens().duration_normal,
        )
    });
    ui.background_executor.advance_clock(duration / 2);
    let middle = ui.update(|window, cx| {
        window.render_frame(cx);
        window.find("back").bounds().top()
    });
    ui.background_executor.advance_clock(duration);
    ui.update(|window, cx| {
        window.render_frame(cx);
        let end = window.find("back").bounds().top();
        assert!(
            start < middle && middle <= end,
            "entry positions: {start:?}, {middle:?}, {end:?}"
        );
        window.click("back", cx);
        assert!(window.try_find("back").is_some());
        // A click at the underlying trigger must not reopen the retiring dialog.
        window.click("build-info", cx);
    });
    ui.background_executor
        .advance_clock(duration + std::time::Duration::from_millis(16));
    ui.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("back").is_none());
    });
}
