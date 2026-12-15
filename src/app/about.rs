#[cfg(test)]
mod tests;

use std::sync::Arc;

use gpui_kit::{
    base::{Keyframe, Keyframes, Timing, animate_keyframes},
    component::{
        ActiveTheme, Sizable, WindowExt,
        button::Button,
        clipboard::Clipboard,
        dialog::{Dialog, DialogEntrance},
        menu::{PopupMenu, PopupMenuItem},
    },
    *,
};

use super::{Workspace, frame::APP_MARK};
use crate::{NAME, VERSION};

pub(super) fn menu(menu: PopupMenu, owner: &WeakEntity<Workspace>) -> PopupMenu {
    let item = |label: &'static str, build: fn(Dialog, &mut Window, &mut App) -> Dialog| {
        let owner = owner.clone();
        PopupMenuItem::new(label).on_click(move |_, window, cx| {
            let _ = owner.update(cx, |workspace, cx| {
                workspace.workspace_dialog(window, cx, build);
            });
        })
    };
    menu.accessibility_label("关于")
        .item(item("关于 ztermy", about))
        .item(item("版本信息", version))
}

fn about(dialog: Dialog, window: &mut Window, cx: &mut App) -> Dialog {
    let logo = signature(window, cx);
    let theme = cx.theme();
    dialog
        .centered()
        .entrance(DialogEntrance::FadeSlide)
        .w(px(384.).min(window.viewport_size().width - px(40.)))
        .title("关于")
        .child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap_2()
                .pb_1()
                .child(logo)
                .child(
                    div()
                        .text_size(px(28.))
                        .font_weight(FontWeight::BOLD)
                        .child(NAME),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child("SSH · SFTP · tmux"),
                )
                .child(
                    div()
                        .mt_3()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .font_family(theme.mono_font_family.clone())
                                .text_sm()
                                .child(format!("v{VERSION}")),
                        )
                        .child(
                            Button::new("show-version")
                                .small()
                                .label("版本信息")
                                .on_click(|_, window, cx| {
                                    window.open_dialog(cx, version);
                                }),
                        ),
                ),
        )
}

fn signature(window: &mut Window, cx: &mut App) -> Div {
    let heights = [8., 18., 28., 12., 20., 8., 14., 6., 4.];
    // One pulse travels out from the mark. The Kit clock stops requesting
    // frames at the end and jumps straight there with reduced motion.
    let sweep = Keyframes::try_new([
        Keyframe::new(0., -2.),
        Keyframe::new(1., heights.len() as f32 + 2.),
    ])
    .unwrap();
    let timing = Timing::new(cx.theme().motion_tokens().duration_slow * 2);
    let position = animate_keyframes("about-signal", &sweep, timing, window, cx).value;
    let bars = heights.into_iter().enumerate().map(|(index, height)| {
        let distance = index as f32;
        let peak = (1. - (position - distance).abs() * 0.5).max(0.);
        let color = cx
            .theme()
            .primary
            .opacity(0.45 - 0.04 * distance + peak * 0.5);
        div()
            .w(px(3.))
            .h(px(height + peak * 18.))
            .rounded_full()
            .bg(color)
    });
    div()
        .flex()
        .items_center()
        .gap_1p5()
        .children(bars.clone().rev())
        .child(div().mx_3().child(img(Arc::clone(&APP_MARK)).size(px(64.))))
        .children(bars)
}

const DETAILS: [(&str, &str); 5] = [
    (NAME, VERSION),
    ("构建", env!("ZTERMY_PROFILE")),
    ("目标平台", env!("ZTERMY_TARGET")),
    ("编译器", env!("ZTERMY_RUSTC")),
    (
        "ConPTY",
        if cfg!(feature = "bundled-conpty") {
            "自动选择"
        } else {
            "系统"
        },
    ),
];

fn version(dialog: Dialog, window: &mut Window, cx: &mut App) -> Dialog {
    let theme = cx.theme();
    dialog
        .centered()
        .entrance(DialogEntrance::FadeSlide)
        .w(px(448.).min(window.viewport_size().width - px(40.)))
        .title("版本信息")
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .py_2()
                .text_sm()
                .children(DETAILS.map(|(key, value)| {
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .flex_none()
                                .w(px(72.))
                                .text_color(theme.muted_foreground)
                                .child(key),
                        )
                        .child(
                            div()
                                .flex_1()
                                .font_family(theme.mono_font_family.clone())
                                .child(value),
                        )
                })),
        )
        .footer(
            div().flex().justify_end().child(
                Clipboard::new("copy-version")
                    .small()
                    .label("复制版本信息")
                    .value_fn(|_, _| {
                        DETAILS
                            .map(|(name, value)| format!("{name} {value}"))
                            .join("\n")
                            .into()
                    }),
            ),
        )
}
