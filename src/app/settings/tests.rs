use gpui_kit::{
    ScrollDelta, ScrollEvent, TestAppContext, component::WindowExt, point, px, size,
    test::TestWindowExt,
};

use super::{Preferences, controls::Item, preferences};
use crate::app::tests::workspace;

#[gpui_kit::test]
fn settings_stay_reachable_after_resizing_and_scrolling_the_dialog(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    ui.simulate_keystrokes("ctrl-,");
    for (width, height) in [(940., 640.), (455., 420.), (940., 640.)] {
        ui.simulate_resize(size(px(width), px(height)));
        let center = ui.update(|window, cx| {
            window.render_frame(cx);
            let surface = window.within("dialog").find("surface").bounds();
            let mut bottom = surface.top();
            for control in [
                "跟随系统",
                "不恢复",
                "font-family",
                "font-size",
                "跟随程序",
                "始终菜单",
                "copy-on-select",
                "clear-after-copy",
                "保留窗格",
            ] {
                let item = window.find(control);
                let bounds = item.bounds();
                assert!(
                    item.visible() && bounds.top() >= bottom,
                    "{control} at {bounds:?}"
                );
                bottom = bounds.bottom();
            }
            for group in [
                ["不恢复", "询问", "自动恢复"],
                ["复制或菜单", "始终菜单", "复制或粘贴"],
            ] {
                let mut edge = surface.left();
                for name in group {
                    let item = window.find(name);
                    let bounds = item.bounds();
                    assert!(
                        item.visible() && bounds.left() >= edge && bounds.right() < surface.right(),
                        "{name} at {bounds:?}"
                    );
                    edge = bounds.right();
                }
            }
            surface.center()
        });
        ui.simulate_event(ScrollEvent {
            position: center,
            delta: ScrollDelta::Pixels(point(px(0.), px(-500.))),
            ..Default::default()
        });
        ui.update(|window, cx| {
            window.render_frame(cx);
            let surface = window.within("dialog").find("surface").bounds();
            assert!(window.find("全部").visible());
            let mut bottom = window.find("全部").bounds().bottom();
            for name in ["keep-output", "双击", "内置"] {
                let item = window.find(name);
                assert!(item.visible() && item.bounds().top() >= bottom, "{name}");
                bottom = item.bounds().bottom();
            }
            assert!(bottom < surface.bottom(), "file row clipped by {surface:?}");
        });
    }
}

#[gpui_kit::test]
fn filter_enter_focuses_the_first_result_and_escape_recovers_the_scope(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    ui.simulate_keystrokes("ctrl-, ctrl-f s f t p space f 4 enter");
    ui.update(|window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("内置").focused(), Some(true));
        assert!(window.try_find("单击").is_none());
        assert!(window.try_find("跟随系统").is_none());
    });
    ui.simulate_keystrokes("escape");
    ui.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.find("跟随系统").visible());
        window.click("终端", cx);
    });
    ui.simulate_keystrokes("ctrl-f n o n e enter");
    ui.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.find("empty-settings").visible());
    });
    ui.simulate_keystrokes("escape");
    ui.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.find("copy-on-select").visible());
        assert!(window.try_find("跟随系统").is_none());
    });
    ui.simulate_keystrokes("escape");
    ui.update(|window, cx| assert!(!window.has_active_dialog(cx)));
}

#[gpui_kit::test]
fn searching_for_retention_also_exposes_the_setting_that_disables_it(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    ui.update(|_, cx| cx.global_mut::<Preferences>().close_on_exit = true);
    ui.simulate_keystrokes("ctrl-, o u t p u t");
    ui.update(|window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("keep-output").checked(), Some(false));
        assert!(window.try_find("copy-on-select").is_none());
        window.click("保留窗格", cx);
        window.render_frame(cx);
        assert_eq!(window.find("keep-output").checked(), Some(true));
    });
}

#[gpui_kit::test]
fn resetting_a_modified_item_preserves_the_other_choices(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    ui.update(|_, cx| {
        let prefs = cx.global_mut::<Preferences>();
        prefs.copy_on_select = true;
        prefs.single_click = true;
    });
    ui.simulate_keystrokes("ctrl-,");
    ui.update(|window, cx| {
        window.render_frame(cx);
        window.click("已修改", cx);
        window.render_frame(cx);
        assert!(window.try_find("跟随系统").is_none());
        window.click(("reset-setting", Item::Copy as usize), cx);
        window.render_frame(cx);
        assert!(!preferences(cx).copy_on_select);
        assert!(preferences(cx).single_click);
        assert!(window.find("单击").visible());
        assert!(window.try_find("copy-on-select").is_none());
        window.click("双击", cx);
        window.render_frame(cx);
        assert!(window.find("empty-settings").visible());
    });
}
