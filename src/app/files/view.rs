use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    component::{
        ActiveTheme, Disableable, IconName, Sizable,
        button::{Button, ButtonVariants},
        clipboard::Clipboard,
        label::Label,
    },
    *,
};

use super::{Files, TransferNotice, byte_size};

impl Files {
    fn rows(&self, range: std::ops::Range<usize>, cx: &mut Context<Self>) -> Vec<Div> {
        range
            .map(|index| {
                let entry = &self.entries[index];
                let folder = entry.kind.is_dir();
                let name = entry.name.to_string_lossy().into_owned();
                let icon = if folder {
                    IconName::Folder
                } else {
                    IconName::File
                };
                div()
                    .h(px(34.))
                    .w_full()
                    .px_2()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .child(
                        div().flex_1().min_w_0().overflow_hidden().child(
                            Button::new(("file", index))
                                .ghost()
                                .small()
                                .icon(icon)
                                .label(name)
                                .disabled(
                                    self.busy()
                                        || self.sftp.is_none()
                                        || !(folder || entry.kind.is_file()),
                                )
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open(index, window, cx)
                                })),
                        ),
                    )
                    .when(!folder, |row| {
                        row.when_some(entry.size, |row, n| {
                            row.child(
                                Label::new(byte_size(n))
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground),
                            )
                        })
                    })
            })
            .collect()
    }
}

impl Render for Files {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = self.busy();
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(cx.theme().background)
            .child(
                div()
                    .p_2()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .items_center()
                            .child(Label::new("远端文件").font_weight(FontWeight::SEMIBOLD))
                            .child(
                                Button::new("upload")
                                    .small()
                                    .label("上传")
                                    .disabled(busy || self.sftp.is_none())
                                    .on_click(cx.listener(Self::upload)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                Button::new("parent")
                                    .small()
                                    .ghost()
                                    .label("上一级")
                                    .disabled(busy || self.path == "/")
                                    .on_click(cx.listener(Self::parent)),
                            )
                            .child(
                                Button::new("refresh-files")
                                    .small()
                                    .ghost()
                                    .label("刷新")
                                    .disabled(busy)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.list(this.path.clone(), window, cx)
                                    })),
                            ),
                    )
                    .child(
                        Label::new(self.path.to_string_lossy().into_owned())
                            .text_xs()
                            .text_color(cx.theme().muted_foreground),
                    ),
            )
            .child(
                uniform_list(
                    "files-list",
                    self.entries.len(),
                    cx.processor(|this, range, _, cx| this.rows(range, cx)),
                )
                .flex_1(),
            )
            .when(self.listing.is_some(), |panel| {
                panel.child(Label::new("读取中…").m_2())
            })
            .when_some(self.listing_error.clone(), |panel, text| {
                panel.child(
                    div()
                        .p_2()
                        .child(Label::new(text).text_color(cx.theme().danger)),
                )
            })
            .when_some(self.transfer_message.as_ref(), |panel, notice| {
                let footer = div().p_2().border_t_1().border_color(cx.theme().border);
                panel.child(match notice {
                    TransferNotice::Text(text) => footer.child(Label::new(text.clone())),
                    TransferNotice::CheckStaging(staging) => {
                        let actions = div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(Label::new("请核对远端暂存文件").font_weight(FontWeight::MEDIUM))
                            .when_some(staging.path.to_str().ok(), |row, path| {
                                row.child(
                                    Clipboard::new("copy-staging")
                                        .value(path.to_owned())
                                        .tooltip("复制暂存路径")
                                        .accessibility_label("复制暂存路径"),
                                )
                            });
                        footer.flex().flex_col().gap_1().child(actions).child(
                            Label::new(staging.display_path().into_owned())
                                .text_xs()
                                .text_color(cx.theme().muted_foreground),
                        )
                    }
                })
            })
            .when_some(self.transfer.as_ref(), |panel, active| {
                panel.child(
                    Button::new("cancel-transfer")
                        .label("取消传输")
                        .disabled(active.stop.is_none())
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(stop) = this.transfer.as_mut().and_then(|t| t.stop.take()) {
                                let _ = stop.send(());
                            }
                            cx.notify();
                        })),
                )
            })
    }
}
