#[cfg(test)]
mod tests;

use std::{sync::Arc, time::Duration};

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
    let mark = signature(window, cx);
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
                .child(mark)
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
                        .flex()
                        .mt_2()
                        .gap_3()
                        .items_center()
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
    let generation = window.use_keyed_state("about-playback", cx, |_, _| 0usize);
    let timing = Timing::new(Duration::from_millis(1180));
    let frames = Keyframes::try_new([Keyframe::new(0., 0.), Keyframe::new(1., 1.)]).unwrap();
    let t = animate_keyframes(
        ElementId::from(("about-glyphs", *generation.read(cx))),
        &frames,
        timing,
        window,
        cx,
    )
    .value;
    let blend = smooth((t - 0.73) * 4.);
    let replay = move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
        generation.update(cx, |n, _| *n += 1);
        window.refresh();
    };

    let scene = div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .when(blend < 1., |scene| {
            let size = px(15. * (1. - 0.34 * blend));
            scene.child(
                div()
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_size(size)
                    .line_height(size)
                    .whitespace_nowrap()
                    .child(matrix(t, blend, cx)),
            )
        })
        .child(
            div()
                .absolute()
                .size(px(80.))
                .opacity(blend)
                .child(img(Arc::clone(&APP_MARK)).size_full()),
        );
    let panel = div().w_full().h(px(116.)).relative();
    if cx.reduce_motion() {
        return panel.child(scene);
    }
    panel
        .child(
            scene
                .id("about-art")
                .cursor_pointer()
                .on_click(replay.clone()),
        )
        .child(
            div().absolute().top_0().right_0().child(
                Button::new("about-replay")
                    .small()
                    .ghost()
                    .icon(IconName::RotateCcw)
                    .accessibility_label("重播字符动效")
                    .tooltip("重播")
                    .on_click(replay),
            ),
        )
}

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0., 1.);
    x * x * (3. - 2. * x)
}

// One shaped text block for the whole sweep. The runs use UTF-8 byte offsets.
fn matrix(t: f32, blend: f32, cx: &App) -> StyledText {
    const SYMBOLS: &[u8] = b"01{}<>:/+*^~$#%";
    let theme = cx.theme();
    let (blue, shine) = if theme.is_dark() {
        (0x68c6ff, 0x88eaff)
    } else {
        (0x136aaf, 0x065ca5)
    };
    let blue = Hsla::from(rgb(blue));
    let shine = Hsla::from(rgb(shine));
    let tick = (t * 22.) as usize;
    let mut text = String::with_capacity(384);
    let mut colors = Vec::with_capacity(29 * 7);
    for (y, stroke) in [9..21, 8..21, 13..17, 11..15, 10..14, 7..19, 7..18]
        .into_iter()
        .enumerate()
    {
        if y > 0 {
            text.push('\n');
        }
        for x in 0..29 {
            let phase = ((x * 7 + y * 13) % 19) as f32 / 19.;
            let sweep = t * 37. - x as f32 - 1.3 * y as f32;
            let lit = t > (x + y * 2) as f32 / 64. + phase * 0.18;
            let (glyph, color, alpha) = if lit && stroke.contains(&x) {
                let glyph = if t > 0.85 {
                    '█'
                } else if t > 0.7 {
                    '▓'
                } else if sweep > 2. {
                    '█'
                } else {
                    '▒'
                };
                let color = if (0.0..3.0).contains(&sweep) {
                    shine
                } else {
                    blue
                };
                (glyph, color, 0.99 - y as f32 * 0.049)
            } else {
                let fade = 1. - smooth((t - 0.53 + phase * 0.15) * 2.2);
                if phase <= 0.15 || fade <= 0. {
                    text.push(' ');
                    continue;
                }
                let glyph = SYMBOLS[(tick + x * 17 + y * 13) % SYMBOLS.len()] as char;
                let color = if (0.0..2.).contains(&sweep) {
                    theme.primary
                } else {
                    theme.muted_foreground
                };
                let light = 0.23 + 0.62 * (1. - sweep.abs() * 0.23).max(0.);
                (
                    glyph,
                    color,
                    light * fade * (1. - (x as f32 - 14.).abs() * 0.042),
                )
            };
            let offset = text.len();
            text.push(glyph);
            colors.push((
                offset..text.len(),
                // A transparent highlight blends with the inherited foreground.
                // Fade the glyph itself to reveal the panel and the logo beneath.
                HighlightStyle {
                    color: Some(color),
                    fade_out: Some(1. - alpha * (1. - blend)),
                    ..Default::default()
                },
            ));
        }
    }
    StyledText::new(text).with_highlights(colors)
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
