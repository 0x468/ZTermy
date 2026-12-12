use gpui_kit::{
    component::{
        ActiveTheme, Disableable, IconName, Sizable,
        button::{Button, ButtonVariants},
        label::Label,
        progress::Progress,
        tooltip::Tooltip,
    },
    *,
};
use tokio::sync::oneshot;

use super::byte_size;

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
    title: SharedString,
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

    fn cancel(&mut self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
            cx.notify();
        }
    }
}

impl Render for ActiveTransfer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut bar = Progress::new("file-transfer-progress")
            .xsmall()
            .accessibility_label(self.title.clone());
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
        let title = self.title.clone();
        div()
            .flex()
            .flex_col()
            .gap_1()
            .px_3()
            .py_2()
            .border_t_1()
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
                            .child(title.clone())
                            .tooltip(move |window, cx| {
                                Tooltip::new(title.clone()).build(window, cx)
                            }),
                    )
                    .child(
                        Button::new("cancel-transfer")
                            .ghost()
                            .small()
                            .icon(IconName::Close)
                            .accessibility_label("取消传输")
                            .tooltip("取消传输")
                            .disabled(self.stop.is_none())
                            .on_click(cx.listener(Self::cancel)),
                    ),
            )
            .child(bar)
            .child(
                Label::new(detail)
                    .text_xs()
                    .text_color(cx.theme().muted_foreground),
            )
    }
}
