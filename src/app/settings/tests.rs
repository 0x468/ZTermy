use gpui_kit::{TestAppContext, px, size, test::TestWindowExt};

use crate::app::tests::workspace;

#[gpui_kit::test]
fn recovery_choices_and_last_file_row_fit_after_resizing_open_settings(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    ui.simulate_keystrokes("ctrl-,");
    for (width, height) in [(940., 640.), (455., 420.), (940., 640.)] {
        ui.simulate_resize(size(px(width), px(height)));
        ui.update(|window, cx| {
            window.render_frame(cx);
            let surface = window.within("dialog").find("surface").bounds();
            let mut bottom = surface.top();
            for control in [
                "跟随系统",
                "不恢复",
                "reset-font-size",
                "跟随程序",
                "copy-on-select",
                "保留窗格",
                "keep-output",
                "双击",
            ] {
                let item = window.find(control);
                let bounds = item.bounds();
                assert!(
                    item.visible() && bounds.top() >= bottom,
                    "{control} at {bounds:?}"
                );
                bottom = bounds.bottom();
            }
            assert!(bottom < surface.bottom(), "file row clipped by {surface:?}");
            let mut edge = surface.left();
            for name in ["不恢复", "询问", "自动恢复"] {
                let item = window.find(name);
                let bounds = item.bounds();
                assert!(
                    item.visible() && bounds.left() >= edge,
                    "{name} at {bounds:?}"
                );
                edge = bounds.right();
            }
            assert!(
                edge < surface.right(),
                "startup group clipped by {surface:?}"
            );
        });
    }
}
