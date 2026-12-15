use alacritty_terminal::{
    term::color::Colors,
    vte::ansi::{Color, NamedColor},
};
use gpui_kit::{base::TestSupportExt as _, component::ActiveTheme, *};

use super::{preferences, theme};
use crate::app::terminal::{ink, palette};

// Use only the default palette. A running shell's text and OSC overrides are private to it.
pub(super) fn sample(compact: bool, cx: &App) -> impl IntoElement {
    let colors = Colors::default();
    let palette = palette(cx);
    let color = |code| ink(palette.resolve(code, &colors));
    let ansi = |index| color(Color::Indexed(index));
    let size = px(preferences(cx).font_size.value() as f32);
    let mut prompt = div()
        .flex()
        .items_center()
        .overflow_hidden()
        .whitespace_nowrap()
        .font_family(theme::terminal_font(cx).clone())
        .text_size(size)
        .line_height(size * 1.2)
        .text_color(color(Color::Named(NamedColor::Foreground)));
    let text = |label, tone| div().flex_none().text_color(tone).child(label);
    if size <= px(if compact { 17. } else { 26. }) {
        prompt = prompt
            .child(text("dev@ztermy", ansi(2)))
            .child(text(" ~/src ", ansi(4)));
    }
    prompt = prompt
        .child(text("$ ", ansi(6)))
        .child(if compact && size > px(36.) {
            "0O 1lI"
        } else {
            "0O 1lI 中文"
        })
        .child(
            div()
                .flex_none()
                .ml_1()
                .w(size * 0.52)
                .h(size)
                .bg(color(Color::Named(NamedColor::Cursor))),
        );
    div()
        .id("terminal-preview")
        .test_support()
        .rounded(cx.theme().radius)
        .border_1()
        .border_color(cx.theme().border)
        .bg(color(Color::Named(NamedColor::Background)))
        .px_3()
        .flex_none()
        .child(div().h(px(56.)).flex().items_center().child(prompt))
        .child(
            div().flex().gap(px(3.)).pb_2().children(
                (0..16).map(|index| div().flex_1().h(px(6.)).rounded_sm().bg(ansi(index))),
            ),
        )
}
