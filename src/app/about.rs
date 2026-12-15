#[cfg(test)]
mod tests;

use std::sync::Arc;

use gpui_kit::{
    assets::IconName,
    base::{Keyframe, Keyframes, Timing, animate_keyframes},
    component::{
        ActiveTheme, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        clipboard::Clipboard,
        dialog::{Dialog, DialogEntrance},
        menu::{PopupMenu, PopupMenuItem},
    },
    prelude::FluentBuilder,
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
    let echo = signature(window, cx);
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
                .child(img(Arc::clone(&APP_MARK)).size(px(64.)))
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
                .child(echo)
                .child(
                    Button::new("show-version")
                        .small()
                        .label("版本信息")
                        .on_click(|_, window, cx| {
                            window.open_dialog(cx, version);
                        }),
                ),
        )
}

fn signature(window: &mut Window, cx: &mut App) -> Div {
    const COMMAND: &str = concat!(env!("CARGO_PKG_NAME"), " --version");
    let replay = window.use_keyed_state("about-replay", cx, |_, _| 0usize);
    let end = COMMAND.len() as f32;
    let typing = Keyframes::try_new([
        Keyframe::new(0., 0.),
        Keyframe::new(0.78, end),
        Keyframe::new(1., end + 1.),
    ])
    .unwrap();
    let timing = Timing::new(cx.theme().motion_tokens().duration_slow * 5);
    let step = animate_keyframes(
        ElementId::from(("about-command", *replay.read(cx))),
        &typing,
        timing,
        window,
        cx,
    )
    .value as usize;
    let theme = cx.theme();
    let cursor = || div().w(px(7.)).h(px(15.)).bg(theme.primary);
    let prompt = || div().text_color(theme.primary).child("❯");
    div()
        .w_full()
        .flex()
        .items_start()
        .justify_between()
        .my_2()
        .p_3()
        .rounded(theme.radius)
        .border_1()
        .border_color(theme.border)
        .bg(theme.background)
        .font_family(theme.mono_font_family.clone())
        .text_sm()
        .line_height(px(20.))
        .child(
            div()
                .flex()
                .flex_col()
                .child(
                    div()
                        .h(px(20.))
                        .flex()
                        .items_center()
                        .child(prompt())
                        .child(div().ml_2().child(&COMMAND[..step.min(COMMAND.len())]))
                        .when(step <= COMMAND.len(), |line| line.child(cursor())),
                )
                .child(div().h(px(20.)).when(step > COMMAND.len(), |line| {
                    line.child(concat!(
                        env!("CARGO_PKG_NAME"),
                        " ",
                        env!("CARGO_PKG_VERSION")
                    ))
                }))
                .child(
                    div()
                        .h(px(20.))
                        .flex()
                        .items_center()
                        .when(step > COMMAND.len(), |line| {
                            line.child(prompt()).child(cursor().ml_2())
                        }),
                ),
        )
        .when(!cx.reduce_motion(), |panel| {
            panel.child(
                Button::new("about-replay-command")
                    .small()
                    .ghost()
                    .icon(IconName::RotateCcw)
                    .accessibility_label("重播命令回显")
                    .tooltip("重播")
                    .on_click(move |_, window, cx| {
                        replay.update(cx, |generation, _| *generation += 1);
                        window.refresh();
                    }),
            )
        })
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
