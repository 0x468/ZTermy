use gpui_kit::{
    component::{
        ActiveTheme, Disableable, IconName, Sizable,
        button::{Button, ButtonVariants},
        label::Label,
        progress::Progress,
    },
    prelude::FluentBuilder,
    *,
};
use tokio::sync::oneshot;

use super::byte_size;
use crate::app::theme::text_tooltip;

#[derive(Clone, Copy)]
pub(super) enum Direction {
    Upload,
    Download(Option<u64>),
}

impl Direction {
    pub fn size_hint(self) -> Option<u64> {
        match self {
            Self::Upload => None,
            Self::Download(size) => size,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Transferred {
    copied: u64,
    total: Option<u64>,
}

impl Transferred {
    pub fn new(copied: u64, size: Option<u64>) -> Self {
        Self {
            copied,
            total: size.filter(|&size| size > 0 && copied <= size),
        }
    }
}

pub(super) struct ActiveTransfer {
    pub title: SharedString,
    pub bytes: Transferred,
    stop: Option<oneshot::Sender<()>>,
}

impl ActiveTransfer {
    pub fn new(
        name: &str,
        direction: Direction,
        bytes: Transferred,
        stop: oneshot::Sender<()>,
    ) -> Self {
        let action = match direction {
            Direction::Upload => "上传",
            Direction::Download(_) => "下载",
        };
        Self {
            title: format!("{action} {name}").into(),
            bytes,
            stop: Some(stop),
        }
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
            cx.notify();
        }
    }

    pub fn view(&self, handle: WeakEntity<Self>, host: Option<&SharedString>, cx: &App) -> Div {
        let (label, cancel) = match host {
            Some(host) => {
                let label = format!("{host} · {}", self.title);
                let cancel = format!("取消传输 · {label}");
                (label.into(), SharedString::from(cancel))
            }
            None => (self.title.clone(), "取消传输".into()),
        };
        let mut bar = Progress::new("file-transfer-progress")
            .xsmall()
            .accessibility_label(label.clone());
        let mut detail = byte_size(self.bytes.copied);
        if let Some(total) = self.bytes.total {
            bar = bar.value((100. * self.bytes.copied as f64 / total as f64) as f32);
            detail = format!("{detail} / {}", byte_size(total));
        } else {
            bar = bar.loading(true);
        }
        if self.stop.is_none() {
            detail = format!("正在取消 · {detail}");
        }
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap_1()
            .px_3()
            .py_2()
            .when_else(host.is_some(), Styled::border_b_1, Styled::border_t_1)
            .border_color(cx.theme().border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .id("file-transfer-name")
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .child(self.title.clone())
                            .tooltip(text_tooltip(label)),
                    )
                    .child(
                        Button::new("cancel-transfer")
                            .ghost()
                            .small()
                            .icon(IconName::Close)
                            .accessibility_label(cancel)
                            .tooltip("取消传输")
                            .disabled(self.stop.is_none())
                            .on_click(move |_, _, cx| {
                                let _ = handle.update(cx, Self::cancel);
                            }),
                    ),
            )
            .child(bar)
            .child(
                div()
                    .flex()
                    .gap_2()
                    .items_center()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .when_some(host, |line, host| {
                        line.child(
                            div()
                                .id("transfer-host")
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .child(host.clone())
                                .tooltip(text_tooltip(host.clone())),
                        )
                    })
                    .child(
                        Label::new(detail)
                            .flex_none()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground),
                    ),
            )
    }
}

impl Render for ActiveTransfer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.view(cx.weak_entity(), None, cx)
    }
}
