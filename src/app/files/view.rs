use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    NavigationDirection::{Back, Forward},
    component::{
        ActiveTheme, Icon, IconName, Selectable, Sizable,
        button::{Button, ButtonVariants},
        clipboard::Clipboard,
        label::Label,
        live_region::LiveRegion,
    },
    *,
};

use super::{
    Files, TransferNotice,
    columns::{self, Columns},
    directory::{Entry, display_path},
    entry,
    sort::{Column, Key},
};

pub(super) fn side_label(name: &'static str, active: bool, cx: &App) -> impl IntoElement {
    Label::new(name)
        .text_sm()
        .font_weight(FontWeight::MEDIUM)
        .text_color(if active {
            cx.theme().primary
        } else {
            cx.theme().muted_foreground
        })
        .mx_1()
}

pub(super) fn entry_button(
    id: (&'static str, usize),
    icon: IconName,
    name: SharedString,
    columns: Columns,
    key: Key<'_>,
    focus: Option<&FocusHandle>,
    cx: &App,
) -> Button {
    let muted = cx.theme().muted_foreground;
    let label = if matches!(icon, IconName::ExternalLink) {
        format!("{name} · 符号链接").into()
    } else {
        name.clone()
    };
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
                .child(name),
        );
    Button::new(id)
        .ghost()
        .small()
        .w_full()
        .h(px(30.))
        .px_2()
        .selected(focus.is_some())
        .when_some(focus, |button, handle| button.track_focus(handle))
        .accessibility_label(label.clone())
        .child(
            columns
                .details(content, key, cx)
                .id("file-details")
                .tooltip(columns::tooltip(label, key)),
        )
}

impl Files {
    fn sort_by(&mut self, column: Column, window: &mut Window, cx: &mut Context<Self>) {
        self.pause_follow();
        let names = self.marked_names();
        self.navigation.selected = self.columns.order.reorder(
            column,
            &mut self.entries,
            Entry::key,
            self.navigation.selected,
        );
        self.restore_marks(names);
        self.refilter(cx);
        self.reveal_selection();
        if !self.navigation.row.is_focused(window) {
            self.focus_content(window, cx);
        }
        cx.notify();
    }

    fn rows(
        &self,
        range: std::ops::Range<usize>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let selected_row = self.selected_row();
        let parent = self.navigation.parent.is_focused(window);
        let ready = !self.busy() && self.sftp.is_some();
        range
            .map(|row| {
                let index = self.entry_index(row);
                let entry = &self.entries[index];
                let name: SharedString = display_path(&entry.name).into_owned().into();
                let icon = if entry.kind.is_symlink() {
                    IconName::ExternalLink
                } else if entry.kind.is_dir() {
                    IconName::Folder
                } else {
                    IconName::File
                };
                let enabled = ready && entry.can_open();
                let focus = (selected_row == Some(row)).then_some(&self.navigation.row);
                let button = entry_button(
                    ("file", index),
                    icon,
                    name,
                    self.columns,
                    entry.key(),
                    focus,
                    cx,
                )
                .when(parent, |button| button.selected(false))
                .when(self.navigation.marks.active(), |button| {
                    button.selected(self.navigation.marks.contains(index))
                });
                let button = entry::bind(
                    button,
                    enabled,
                    window,
                    cx.listener(move |files, event: &ClickEvent, window, cx| {
                        let path = files.path.join(&files.entries[index].name);
                        if files.navigation.clicks.activates(event, path, cx) {
                            files.navigation.marks.clear();
                            files.open(index, window, cx);
                        } else if files.workspace.is_some() {
                            files.select_remote(row, event.modifiers(), window, cx);
                        } else {
                            files.focus_row(row, window, cx);
                        }
                    }),
                );
                let line = div()
                    .h(self.navigation.list.height)
                    .w_full()
                    .pl_2()
                    .pr_4()
                    .flex()
                    .items_center()
                    .capture_key_down(cx.listener(move |files, event, window, cx| {
                        files.row_key(row, event, window, cx)
                    }))
                    .child(button);
                if enabled {
                    self.row_menu(line, index, cx)
                } else {
                    line.into_any_element()
                }
            })
            .collect()
    }

    fn file_list(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let selected = self.selected_row();
        let list = self
            .navigation
            .list
            .view(
                uniform_list(
                    "files-list",
                    self.row_count(),
                    cx.processor(|this, range, window, cx| this.rows(range, window, cx)),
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
            }));
        self.accept_upload(list, window, cx)
    }
}

impl Render for Files {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.follow_when_visible(window, cx);
        let mut panel = div()
            .size_full()
            .flex()
            .flex_col()
            .track_focus(&self.navigation.panel)
            .on_action(cx.listener(Self::toggle_follow))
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
        let panel = panel
            .child(self.header(window, cx))
            .when(!self.entries.is_empty(), |panel| {
                panel.child(self.columns.header(
                    "远端",
                    self.can_write(),
                    |files| &mut files.columns,
                    Self::sort_by,
                    cx,
                ))
            })
            .when_some(self.listing_error.clone(), |panel, text| {
                panel.child(
                    LiveRegion::new("file-path-error", text)
                        .px_3()
                        .py_1()
                        .text_sm()
                        .text_color(cx.theme().danger),
                )
            })
            .when(self.show_parent(), |panel| {
                panel.child(entry::parent_row(
                    "远端上级目录",
                    &self.navigation.parent,
                    !self.busy(),
                    cx.listener(|files, event, window, cx| {
                        if files
                            .navigation
                            .clicks
                            .activates(event, files.path.join(".."), cx)
                        {
                            files.parent(window, cx);
                        } else {
                            window.focus(&files.navigation.parent, cx);
                        }
                    }),
                    window,
                    cx,
                ))
            })
            .child(self.file_list(window, cx).when(
                self.sftp.is_some()
                    && self.row_count() == 0
                    && self.listing.is_none()
                    && self.listing_error.is_none(),
                |list| {
                    let message = if self.entries.is_empty() {
                        "空目录"
                    } else {
                        "没有匹配的文件"
                    };
                    list.child(empty_label("files-empty", message, cx))
                },
            ))
            .when(self.listing.is_some(), |panel| {
                panel.child(Label::new("读取中…").m_2())
            });
        let content = if let Some(workspace) = &self.workspace {
            workspace.view(panel, self.can_write(), window, cx)
        } else {
            panel
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(cx.theme().background)
            .child(content.flex_1().min_h_0())
            .when_some(self.transfer_message.as_ref(), |panel, notice| {
                let footer = div()
                    .p_2()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .when(self.workspace.is_none(), |footer| {
                        footer.capture_key_down(cx.listener(Self::panel_key))
                    });
                panel.child(match notice {
                    TransferNotice::Completed(text, download) => footer
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .text_ellipsis_middle()
                                .child(
                                    Label::new(text.clone())
                                        .text_sm()
                                        .text_color(cx.theme().muted_foreground),
                                ),
                        )
                        .when_some(download.as_ref(), |row, file| {
                            row.child(file.button("reveal-download"))
                        }),
                    TransferNotice::Error(text) => footer.child(Label::new(text.clone()).text_sm()),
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

pub(super) fn empty_label(id: &'static str, text: &'static str, cx: &App) -> impl IntoElement {
    LiveRegion::new(id, text)
        .absolute()
        .left_3()
        .top_3()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
}
