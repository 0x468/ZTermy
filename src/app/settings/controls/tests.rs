use std::time::Duration;

use gpui_kit::{
    Hsla, Role, Scene, TestAppContext, Window, component::ActiveTheme, test::TestWindowExt,
};

use super::{Item, Motion, Preferences};
use crate::app::{settings::Appearance, tests::workspace, theme};

// Read the painted thumb. The control's accessible state changes immediately,
// including while the thumb is still travelling.
fn thumb_left(window: &Window, id: &'static str, fill: Hsla) -> f32 {
    // GPUI Fast places descendants of a rounded clip in their own scene.
    fn find(scene: &Scene, y: f32, max_width: f32, fill: Hsla) -> Option<f32> {
        scene
            .quads
            .iter()
            .find(|quad| {
                let bounds = quad.bounds;
                quad.background.as_solid() == Some(fill)
                    && (bounds.origin.y.0 + bounds.size.height.0 / 2. - y).abs() < 1.
                    && bounds.size.width.0 <= max_width + 1.
            })
            .map(|quad| quad.bounds.origin.x.0)
            .or_else(|| {
                scene
                    .layers
                    .frames
                    .iter()
                    .filter_map(|layer| layer.content.scene())
                    .find_map(|child| find(child, y, max_width, fill))
            })
    }
    let control = window.find(id).bounds();
    let scale = window.scale_factor();
    let y = f32::from(control.center().y) * scale;
    let width = f32::from(control.size.width) * scale;
    find(window.painted_scene(), y, width, fill).unwrap_or_else(|| panic!("missing thumb for {id}"))
        / scale
}

#[gpui_kit::test]
fn appearance_slide_survives_theme_changes_and_reverses_from_midway(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    ui.simulate_keystrokes("ctrl-, ctrl-f m o t i o n");
    ui.update(|window, cx| {
        cx.global_mut::<Preferences>().appearance = Appearance::Light;
        theme::sync_appearance(window, cx);
        cx.set_reduce_motion(false);
    });
    // Mount the filtered row with a nonzero selection and motion already enabled.
    ui.simulate_keystrokes("ctrl-f a p p e a r a n c e");
    let (start, end) = ui.update(|window, cx| {
        window.render_frame(cx);
        let start = f32::from(window.find("浅色").bounds().left());
        let end = f32::from(window.find("深色").bounds().left());
        assert_eq!(thumb_left(window, "浅色", cx.theme().popover), start);
        window.click("深色", cx);
        window.render_frame(cx);
        assert!(cx.theme().is_dark());
        assert_eq!(window.find("深色").checked(), Some(true));
        assert_eq!(thumb_left(window, "深色", cx.theme().popover), start);
        (start, end)
    });
    ui.background_executor
        .advance_clock(Duration::from_millis(70));
    ui.update(|window, cx| {
        window.render_frame(cx);
        let midway = thumb_left(window, "深色", cx.theme().popover);
        assert!(start < midway && midway < end);
        window.click(("reset-setting", Item::Appearance as usize), cx);
        window.render_frame(cx);
        assert_eq!(thumb_left(window, "跟随系统", cx.theme().popover), midway);
    });
    ui.background_executor.advance_clock(Duration::from_secs(1));
    ui.update(|window, cx| {
        window.render_frame(cx);
        let reset = f32::from(window.find("跟随系统").bounds().left());
        assert_eq!(thumb_left(window, "跟随系统", cx.theme().popover), reset);
    });
}

#[gpui_kit::test]
fn motion_buttons_keep_keyboard_focus_and_disabling_motion_settles_in_one_frame(
    cx: &mut TestAppContext,
) {
    let (_runtime, ui) = workspace(cx);
    ui.simulate_keystrokes("ctrl-, ctrl-f m o t i o n enter tab");
    ui.update(|window, cx| {
        window.press("enter", cx);
        let on = window.find("始终开启");
        assert_eq!(on.role(), Some(Role::Button));
        assert_eq!(on.focused(), Some(true));
        assert_eq!(on.checked(), Some(true));
        assert!(!cx.reduce_motion());
        window.press("tab", cx);
        window.press("space", cx);
        assert!(cx.reduce_motion());
        let off = window.find("始终关闭");
        assert_eq!(off.focused(), Some(true));
        assert_eq!(off.checked(), Some(true));
        assert_eq!(
            thumb_left(window, "始终关闭", cx.theme().popover),
            f32::from(off.bounds().left())
        );
        window.click(("reset-setting", Item::Motion as usize), cx);
        window.render_frame(cx);
        assert!(cx.global::<Preferences>().motion == Motion::System);
        assert_eq!(window.find("系统默认").checked(), Some(true));
    });
}

#[gpui_kit::test]
fn selection_switch_moves_its_thumb_after_the_value_takes_effect(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    ui.simulate_keystrokes("ctrl-, ctrl-f c l i p b o a r d");
    let start = ui.update(|window, cx| {
        window.render_frame(cx);
        let start = thumb_left(window, "copy-on-select", cx.theme().switch_thumb);
        cx.set_reduce_motion(false);
        window.click("copy-on-select", cx);
        window.render_frame(cx);
        assert!(cx.global::<Preferences>().copy_on_select);
        assert_eq!(
            thumb_left(window, "copy-on-select", cx.theme().switch_thumb),
            start
        );
        start
    });
    ui.background_executor
        .advance_clock(Duration::from_millis(70));
    let midway = ui.update(|window, cx| {
        window.render_frame(cx);
        thumb_left(window, "copy-on-select", cx.theme().switch_thumb)
    });
    ui.background_executor.advance_clock(Duration::from_secs(1));
    ui.update(|window, cx| {
        window.render_frame(cx);
        let end = thumb_left(window, "copy-on-select", cx.theme().switch_thumb);
        assert!(start < midway && midway < end);
        cx.set_reduce_motion(true);
        window.click("copy-on-select", cx);
        window.render_frame(cx);
        assert_eq!(
            thumb_left(window, "copy-on-select", cx.theme().switch_thumb),
            start
        );
    });
}
