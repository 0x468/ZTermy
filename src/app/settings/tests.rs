use gpui_kit::{
    ScrollDelta, ScrollEvent, TestAppContext, component::WindowExt, point, px, size,
    test::TestWindowExt,
};

use super::{Preferences, controls::Item, preferences};
use crate::app::{files::Program, tests::workspace};

#[gpui_kit::test]
fn keyboard_navigation_reveals_controls_in_both_directions(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    ui.simulate_resize(size(px(455.), px(420.)));
    ui.simulate_keystrokes("ctrl-, enter");
    for (key, target) in [("tab", "内置"), ("shift-tab", "跟随系统")] {
        let mut reached = false;
        for _ in 0..40 {
            ui.simulate_keystrokes(key);
            reached = ui.update(|window, cx| {
                window.render_frame(cx);
                let control = window.find(target);
                if control.focused() != Some(true) {
                    return false;
                }
                let viewport = window.find("settings-results").bounds();
                assert!(
                    control.bounds().top() >= viewport.top()
                        && control.bounds().bottom() <= viewport.bottom(),
                    "{target} focused outside {viewport:?} at {:?}",
                    control.bounds()
                );
                true
            });
            if reached {
                break;
            }
        }
        assert!(reached, "{key} never reached {target}");
    }
}

#[gpui_kit::test]
fn settings_stay_reachable_after_resizing_and_scrolling_the_dialog(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    ui.simulate_keystrokes("ctrl-,");
    let rows = [
        "跟随系统",
        "不恢复",
        "始终开启",
        "返回首页",
        "tray",
        "always-on-top",
        "terminal-preview",
        "font-family",
        "font-size",
        "跟随程序",
        "始终菜单",
        "copy-on-select",
        "clear-after-copy",
        "保留窗格",
        "keep-output",
        "双击",
        "内置",
        "choose-editor",
        "follow-directory",
        "上传时询问",
        "下载时询问",
    ];
    for (width, height) in [(940., 640.), (455., 420.), (940., 640.)] {
        ui.simulate_resize(size(px(width), px(height)));
        let mut next = 0;
        for _ in 0..rows.len() {
            let viewport = ui.update(|window, cx| {
                window.render_frame(cx);
                let surface = window.within("dialog").find("surface").bounds();
                let viewport = window.find("settings-results").bounds();
                let nav = window.find("常规");
                assert!(nav.visible());
                if width == 455. {
                    assert!(nav.bounds().bottom() <= viewport.top());
                } else {
                    assert!(nav.bounds().right() <= viewport.left());
                }
                let mut bottom = viewport.top();
                while let Some(&row) = rows.get(next) {
                    let item = window.find(row);
                    let bounds = item.bounds();
                    if bounds.bottom() > viewport.bottom() {
                        break;
                    }
                    assert!(
                        item.visible() && bounds.top() >= bottom,
                        "{row} at {bounds:?}, viewport {viewport:?}"
                    );
                    for name in match row {
                        "不恢复" => ["不恢复", "询问", "自动恢复"].as_slice(),
                        "始终菜单" => ["复制或菜单", "始终菜单", "复制或粘贴"].as_slice(),
                        "上传时询问" => ["上传时询问", "上传时覆盖", "上传时跳过"].as_slice(),
                        "下载时询问" => ["下载时询问", "下载时覆盖", "下载时跳过"].as_slice(),
                        _ => &[],
                    } {
                        let button = window.find(*name);
                        assert!(
                            button.visible()
                                && button.bounds().left() > viewport.left()
                                && button.bounds().right() < surface.right(),
                            "{name}"
                        );
                    }
                    bottom = bounds.bottom();
                    next += 1;
                }
                viewport
            });
            if next == rows.len() {
                break;
            }
            ui.simulate_event(ScrollEvent {
                position: viewport.center(),
                delta: ScrollDelta::Pixels(point(px(0.), -viewport.size.height / 2.)),
                ..Default::default()
            });
        }
        assert_eq!(next, rows.len(), "unreachable rows: {:?}", &rows[next..]);
        let position = ui.update(|window, _| window.find("settings-results").bounds().center());
        ui.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(0.), -px(height))),
            ..Default::default()
        });
        ui.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find("文件管理").checked(), Some(true));
            window.click("终端", cx);
            window.render_frame(cx);
            assert!(window.find("terminal-preview").visible());
            assert!(window.try_find("双击").is_some());
            window.click("常规", cx);
            window.render_frame(cx);
            assert!(window.find("跟随系统").visible());
        });
    }
}

#[gpui_kit::test]
fn resetting_the_default_keeps_the_custom_editor_until_cleared(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    let path = std::path::Path::new(r"C:\Program Files\本机编辑器\Example Editor.exe");
    ui.update(|_, cx| {
        let prefs = cx.global_mut::<Preferences>();
        prefs.custom_editor = Some(path.to_owned());
        prefs.editor = Some(Program::Custom);
    });
    ui.simulate_resize(size(px(455.), px(420.)));
    ui.simulate_keystrokes("ctrl-, c u s t o m");
    ui.update(|window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("自定义").checked(), Some(true));
        let viewport = window.find("settings-results").bounds();
        for name in ["自定义", "choose-editor"] {
            let button = window.find(name);
            assert!(button.visible() && button.bounds().right() <= viewport.right());
        }
        window.click(("reset-setting", Item::Editor as usize), cx);
        window.render_frame(cx);
        assert_eq!(preferences(cx).editor, None);
        assert_eq!(preferences(cx).custom_editor.as_deref(), Some(path));
        window.click("自定义", cx);
        window.render_frame(cx);
        assert_eq!(preferences(cx).editor, Some(Program::Custom));
        window.click(("reset-setting", Item::CustomEditor as usize), cx);
        window.render_frame(cx);
        assert!(preferences(cx).custom_editor.is_none());
        assert_eq!(preferences(cx).editor, None);
        assert!(window.try_find("自定义").is_none());
        assert_eq!(window.find("内置").checked(), Some(true));
    });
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
        assert!(window.find("terminal-preview").visible());
        assert!(window.try_find("跟随系统").is_some());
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
fn new_panel_follow_is_opt_in_and_can_be_reset_alone(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    ui.simulate_keystrokes("ctrl-, c w d");
    ui.update(|window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("follow-directory").checked(), Some(false));
        window.click("follow-directory", cx);
        window.render_frame(cx);
        let json = serde_json::to_vec(preferences(cx)).unwrap();
        assert!(
            serde_json::from_slice::<Preferences>(&json)
                .unwrap()
                .follow_directory
        );
        window.click(("reset-setting", Item::FollowDirectory as usize), cx);
        assert!(!preferences(cx).follow_directory);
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
