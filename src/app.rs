use std::{cell::Cell, process::ExitCode, rc::Rc};

use gpui_kit::component::{
    ActiveTheme, Disableable, WindowExt,
    button::{Button, ButtonVariants},
    dialog::DialogEntrance,
    label::Label,
};
use gpui_kit::*;

use crate::{NAME, VERSION};

#[derive(Default)]
struct About {
    details_open: bool,
}

struct BuildInfo;

impl Render for BuildInfo {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(Label::new(format!(
                "目标平台  {} / {}",
                std::env::consts::OS,
                std::env::consts::ARCH
            )))
            .child(Label::new("界面框架  GPUI + GPUI Kit"))
    }
}

impl About {
    fn show_build_info(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.details_open {
            return;
        }
        let details = cx.new(|_| BuildInfo);
        self.details_open = true;
        cx.notify();
        // The dialog owns the view until Kit unmounts its final exit frame.
        cx.observe_release(&details, |this, _, cx| {
            this.details_open = false;
            cx.notify();
        })
        .detach();
        window.open_dialog(cx, move |dialog, _, _| {
            dialog
                .title("构建信息")
                .w(px(320.))
                .entrance(DialogEntrance::FadeSlide)
                .close_button(false)
                .child(details.clone())
                .footer(
                    Button::new("back")
                        .primary()
                        .label("返回")
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                )
        });
    }
}

impl Render for About {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let heading = cx.theme().typography_tokens().xl;
        div()
            .size_full()
            .flex()
            .flex_col()
            .justify_between()
            .p_6()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        Label::new(NAME)
                            .text_size(heading.size)
                            .line_height(heading.line_height)
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(
                        Label::new(format!("版本 {VERSION}"))
                            .text_color(cx.theme().muted_foreground),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        Button::new("build-info")
                            .ghost()
                            .label("构建信息")
                            .disabled(self.details_open)
                            .on_click(cx.listener(Self::show_build_info)),
                    )
                    .child(
                        Button::new("close-window")
                            .label("关闭窗口")
                            .disabled(self.details_open)
                            .on_click(|_, window, _| window.remove_window()),
                    ),
            )
    }
}

pub fn run() -> ExitCode {
    let status = Rc::new(Cell::new(ExitCode::SUCCESS));
    let window_status = Rc::clone(&status);
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();

            let options = WindowOptions {
                window_bounds: Some(WindowBounds::centered(None, size(px(440.), px(280.)), cx)),
                window_min_size: Some(size(px(360.), px(260.))),
                ..Default::default()
            };
            let opening = gpui_kit::open_window(options, cx, |window, cx| {
                window.set_window_title(NAME);
                cx.new(|_| About::default())
            });
            cx.spawn(async move |cx| {
                if let Err(error) = opening.await {
                    eprintln!("Could not open {NAME}: {error:#}");
                    window_status.set(ExitCode::FAILURE);
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
        });
    status.get()
}

#[cfg(test)]
mod tests;
