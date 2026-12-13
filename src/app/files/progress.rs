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

use super::{byte_size, center::ActiveRow};
use crate::app::theme::text_tooltip;

#[derive(Clone, Copy)]
pub(super) struct Transferred {
    copied: u64,
    total: Option<u64>,
    files: Option<usize>,
}

impl Transferred {
    pub fn new(copied: u64, size: Option<u64>) -> Self {
        Self {
            copied,
            total: size.filter(|&size| size > 0 && copied <= size),
            files: None,
        }
    }

    pub fn folder(copied: u64, files: usize) -> Self {
        Self {
            copied,
            total: None,
            files: Some(files),
        }
    }
}

pub(super) struct ActiveTransfer {
    local_title: SharedString,
    pub remote_title: SharedString,
    pub bytes: Transferred,
    stop: Option<oneshot::Sender<()>>,
}

impl ActiveTransfer {
    pub fn new(
        name: &str,
        remote: &str,
        action: &str,
        bytes: Transferred,
        stop: oneshot::Sender<()>,
    ) -> Self {
        Self {
            local_title: format!("{action} {name}").into(),
            remote_title: format!("{action} {remote}").into(),
            bytes,
            stop: Some(stop),
        }
    }

    pub fn cancelled(&self) -> bool {
        self.stop.is_none()
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
            cx.notify();
        }
    }

    pub fn view(&self, handle: WeakEntity<Self>, row: Option<&ActiveRow>, cx: &App) -> Div {
        let list_focus = row.map(|row| row.list_focus.clone());
        let (title, label, cancel) = match row {
            Some(row) => (&row.title, &row.label, row.cancel.clone()),
            None => (&self.local_title, &self.local_title, "取消传输".into()),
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
        if let Some(files) = self.bytes.files {
            detail = format!("{files} 个文件 · {detail}");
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
            .when_else(row.is_some(), Styled::border_b_1, Styled::border_t_1)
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
                            .text_ellipsis_middle()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .child(title.clone())
                            .tooltip(text_tooltip(label.clone())),
                    )
                    .child(
                        Button::new("cancel-transfer")
                            .ghost()
                            .small()
                            .icon(IconName::Close)
                            .accessibility_label(cancel.clone())
                            .tooltip(cancel)
                            .disabled(self.stop.is_none())
                            .on_click(move |_, window, cx| {
                                if let Some(list) = &list_focus {
                                    list.focus(window, cx);
                                }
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
                    .when_some(row, |line, row| {
                        line.child(
                            div()
                                .id("transfer-host")
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .child(row.host.clone())
                                .tooltip(text_tooltip(row.host.clone())),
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
