use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    component::{
        ActiveTheme, Disableable, Icon, IconName, Selectable, Sizable,
        button::{Button, ButtonVariants},
        clipboard::Clipboard,
        input::Input,
        label::Label,
        live_region::LiveRegion,
    },
    *,
};

use super::{Files, TransferNotice, byte_size, directory::Target};

impl Files {
    fn rows(&self, range: std::ops::Range<usize>, cx: &mut Context<Self>) -> Vec<Div> {
        range
            .map(|index| {
                let entry = &self.entries[index];
                let name: SharedString = entry.name.to_string_lossy().into_owned().into();
                let (icon, label) = if entry.kind.is_symlink() {
                    (IconName::ExternalLink, format!("{name} · 符号链接").into())
                } else if entry.kind.is_dir() {
                    (IconName::Folder, name.clone())
                } else {
                    (IconName::File, name.clone())
                };
                let muted = cx.theme().muted_foreground;
                let selected = self.navigation.selected == Some(index);
                let content = div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(Icon::new(icon).small().text_color(muted))
                    .child(div().min_w_0().flex_1().truncate().child(name))
                    .when(entry.kind.is_file(), |row| {
                        row.when_some(entry.size, |row, n| {
                            row.child(
                                Label::new(byte_size(n))
                                    .flex_shrink_0()
                                    .text_xs()
                                    .text_color(muted),
                            )
                        })
                    });
                div()
                    .h(px(34.))
                    .w_full()
                    .px_2()
                    .flex()
                    .items_center()
                    .on_key_down(cx.listener(move |files, event, window, cx| {
                        files.row_key(index, event, window, cx)
                    }))
                    .child(
                        Button::new(("file", index))
                            .ghost()
                            .small()
                            .w_full()
                            .h(px(30.))
                            .px_2()
                            .selected(selected)
                            .when(selected, |button| button.track_focus(&self.navigation.row))
                            .accessibility_label(label.clone())
                            .tooltip(label)
                            .child(content)
                            .disabled(self.busy() || self.sftp.is_none() || !entry.can_open())
                            .on_click(cx.listener(move |files, _, window, cx| {
                                files.open(index, window, cx)
                            })),
                    )
            })
            .collect()
    }

    fn header(&self, cx: &mut Context<Self>) -> Div {
        let busy = self.busy();
        let nav = &self.navigation;
        let address = if nav.editing {
            Input::new(&nav.field)
                .small()
                .aria_label("远端路径")
                .into_any_element()
        } else {
            let path = self.path.to_string_lossy().into_owned();
            Button::new("remote-location")
                .small()
                .w_full()
                .track_focus(&nav.location)
                .accessibility_label("编辑远端路径")
                .tooltip(format!("{path} · Ctrl+L"))
                .disabled(busy)
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            Icon::new(IconName::FolderOpen)
                                .small()
                                .text_color(cx.theme().muted_foreground),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_ellipsis_start()
                                .child(path),
                        ),
                )
                .on_click(cx.listener(|files, _, window, cx| files.edit_address(window, cx)))
                .into_any_element()
        };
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
                    .items_center()
                    .gap_1()
                    .child(
                        Label::new("远端文件")
                            .flex_1()
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(
                        Button::new("refresh-files")
                            .small()
                            .ghost()
                            .icon(IconName::RefreshCw)
                            .accessibility_label("刷新")
                            .tooltip("刷新")
                            .disabled(busy)
                            .on_click(cx.listener(|files, _, window, cx| {
                                files.navigation.editing = false;
                                files.open_target(
                                    Target::Directory(files.path.clone()),
                                    window,
                                    cx,
                                );
                            })),
                    )
                    .child(
                        Button::new("upload")
                            .small()
                            .label("上传")
                            .disabled(busy || nav.editing || self.sftp.is_none())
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
                            .icon(IconName::ArrowUp)
                            .accessibility_label("上一级")
                            .tooltip("上一级 · Alt+↑")
                            .disabled(busy || self.path == "/")
                            .on_click(cx.listener(|files, _, window, cx| files.parent(window, cx))),
                    )
                    .child(div().flex_1().min_w_0().child(address)),
            )
    }
}

impl Render for Files {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .track_focus(&self.navigation.panel)
            .capture_key_down(cx.listener(Self::panel_key))
            .bg(cx.theme().background)
            .child(self.header(cx))
            .when_some(self.listing_error.clone(), |panel, text| {
                panel.child(
                    LiveRegion::new("file-path-error", text)
                        .px_3()
                        .py_1()
                        .text_sm()
                        .text_color(cx.theme().danger),
                )
            })
            .when(
                self.sftp.is_some()
                    && self.entries.is_empty()
                    && self.listing.is_none()
                    && self.listing_error.is_none(),
                |panel| {
                    panel.child(
                        Label::new("空目录")
                            .m_3()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground),
                    )
                },
            )
            .child(
                uniform_list(
                    "files-list",
                    self.entries.len(),
                    cx.processor(|this, range, _, cx| this.rows(range, cx)),
                )
                .track_scroll(&self.navigation.scroll)
                .flex_1(),
            )
            .when(self.listing.is_some(), |panel| {
                panel.child(Label::new("读取中…").m_2())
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
