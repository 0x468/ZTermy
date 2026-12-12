use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    NavigationDirection::{Back, Forward},
    component::{
        ActiveTheme, Disableable, Icon, IconName, Selectable, Sizable,
        button::{Button, ButtonVariants},
        clipboard::Clipboard,
        label::Label,
        live_region::LiveRegion,
    },
    *,
};

use super::{Files, TransferNotice, byte_size, directory::display_path};

impl Files {
    fn rows(&self, range: std::ops::Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let selected_row = self.selected_row();
        let ready = !self.busy() && self.sftp.is_some();
        range
            .map(|row| {
                let index = self.entry_index(row);
                let entry = &self.entries[index];
                let name: SharedString = display_path(&entry.name).into_owned().into();
                let (icon, label) = if entry.kind.is_symlink() {
                    (IconName::ExternalLink, format!("{name} · 符号链接").into())
                } else if entry.kind.is_dir() {
                    (IconName::Folder, name.clone())
                } else {
                    (IconName::File, name.clone())
                };
                let muted = cx.theme().muted_foreground;
                let selected = selected_row == Some(row);
                let enabled = ready && entry.can_open();
                let content = div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(Icon::new(icon).small().text_color(muted))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .text_ellipsis_middle()
                            .when(self.new_folder.is_some(), |name| name.text_color(muted))
                            .child(name),
                    )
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
                let line = div()
                    .h(self.navigation.list.height)
                    .w_full()
                    .pl_2()
                    .pr_4()
                    .flex()
                    .items_center()
                    .on_key_down(cx.listener(move |files, event, window, cx| {
                        files.row_key(row, event, window, cx)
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
                            .disabled(!enabled)
                            .on_click(cx.listener(move |files, _, window, cx| {
                                files.open(index, window, cx)
                            })),
                    );
                if enabled {
                    self.row_menu(line, index, cx)
                } else {
                    line.into_any_element()
                }
            })
            .collect()
    }

    fn file_list(&self, cx: &mut Context<Self>) -> Div {
        let selected = self.selected_row();
        self.navigation
            .list
            .view(
                uniform_list(
                    "files-list",
                    self.row_count(),
                    cx.processor(|this, range, _, cx| this.rows(range, cx)),
                ),
                &self.navigation.row,
                move |_| selected,
            )
            .flex_1()
            .min_h_0()
            .on_key_down(cx.listener(|files, event, window, cx| {
                if files.navigation.list.focus.is_focused(window)
                    && let Some(row) = files.selected_row()
                {
                    files.row_key(row, event, window, cx);
                }
            }))
    }
}

impl Render for Files {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut panel = div()
            .size_full()
            .flex()
            .flex_col()
            .track_focus(&self.navigation.panel)
            .capture_key_down(cx.listener(Self::panel_key))
            .bg(cx.theme().background);
        for direction in [Back, Forward] {
            panel = panel.on_mouse_up(
                MouseButton::Navigate(direction),
                cx.listener(move |files, _, window, cx| {
                    files.navigate(direction, window, cx);
                    cx.stop_propagation();
                }),
            );
        }
        panel
            .child(self.header(window, cx))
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
                    && self.row_count() == 0
                    && self.listing.is_none()
                    && self.listing_error.is_none(),
                |panel| {
                    panel.child(
                        LiveRegion::new(
                            "files-empty",
                            if self.entries.is_empty() {
                                "空目录"
                            } else {
                                "没有匹配的文件"
                            },
                        )
                        .m_3()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground),
                    )
                },
            )
            .child(self.file_list(cx))
            .when(self.listing.is_some(), |panel| {
                panel.child(Label::new("读取中…").m_2())
            })
            .when_some(self.transfer_message.as_ref(), |panel, notice| {
                let footer = div().p_2().border_t_1().border_color(cx.theme().border);
                panel.child(match notice {
                    TransferNotice::Completed(text) => footer.child(
                        Label::new(text.clone())
                            .text_sm()
                            .text_color(cx.theme().muted_foreground),
                    ),
                    TransferNotice::Error(text) => footer.child(Label::new(text.clone())),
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
            .children(self.transfer.clone())
    }
}
