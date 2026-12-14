use gpui_kit::{
    NavigationDirection::{Back, Forward},
    component::{
        ActiveTheme, Disableable, IconName, Sizable,
        button::{Button, ButtonVariants},
        input::Input,
        live_region::LiveRegion,
    },
    prelude::FluentBuilder,
    *,
};

use super::{
    Files, OpenSftp,
    directory::{Target, display_path},
};

impl Files {
    fn toolbar(&self, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let busy = self.busy();
        let nav = &self.navigation;
        let history_button = |direction| {
            let (id, icon, label, shortcut) = match direction {
                Back => ("back", IconName::ArrowLeft, "后退", "Alt+←"),
                Forward => ("forward", IconName::ArrowRight, "前进", "Alt+→"),
            };
            let destination = nav.history.destination(direction);
            Button::new(id)
                .small()
                .ghost()
                .icon(icon)
                .accessibility_label(label)
                .when_some(destination, |button, path| {
                    button.tooltip(format!("{label} · {shortcut}\n{}", display_path(path)))
                })
                .disabled(busy || destination.is_none())
                .on_click(
                    cx.listener(move |files, _, window, cx| files.navigate(direction, window, cx)),
                )
        };
        div()
            .id("remote-file-toolbar")
            .role(Role::Toolbar)
            .aria_label("远端文件")
            .flex()
            .items_center()
            .gap(px(2.))
            .when(self.workspace.is_some(), |toolbar| {
                toolbar.child(super::view::side_label(
                    "远端",
                    nav.panel.contains_focused(window, cx),
                    cx,
                ))
            })
            .child(history_button(Back))
            .child(history_button(Forward))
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
            .child(div().flex_1())
            .child(
                Button::new("filter-files")
                    .small()
                    .ghost()
                    .icon(IconName::Search)
                    .accessibility_label("筛选文件名")
                    .tooltip("筛选文件名 · Ctrl+F")
                    .toggled(nav.filter.is_some())
                    .disabled(self.name_edit.is_some() || !self.can_filter())
                    .on_click(cx.listener(|files, _, window, cx| {
                        if files.navigation.filter.is_some() {
                            files.close_filter(window, cx);
                        } else {
                            files.open_filter(window, cx);
                        }
                    })),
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
                        files.open_target(Target::Directory(files.path.clone()), window, cx);
                    })),
            )
            .child(
                Button::new("new-file")
                    .small()
                    .ghost()
                    .icon(gpui_kit::assets::IconName::FilePlus)
                    .accessibility_label("新建文件")
                    .tooltip("新建文件 · Ctrl+N")
                    .disabled(!self.can_write())
                    .on_click(cx.listener(|files, _, window, cx| files.begin_file(window, cx))),
            )
            .child(
                Button::new("new-folder")
                    .small()
                    .ghost()
                    .icon(gpui_kit::assets::IconName::FolderPlus)
                    .accessibility_label("新建文件夹")
                    .tooltip("新建文件夹 · Ctrl+Shift+N")
                    .disabled(!self.can_write())
                    .on_click(cx.listener(|files, _, window, cx| files.begin_folder(window, cx))),
            )
            .when(self.workspace.is_none(), |toolbar| {
                toolbar.child(
                    Button::new("upload-folder")
                        .small()
                        .ghost()
                        .icon(gpui_kit::assets::IconName::FolderUp)
                        .accessibility_label("上传文件夹")
                        .tooltip("上传文件夹")
                        .disabled(!self.can_write())
                        .on_click(cx.listener(Self::upload_folder)),
                )
            })
            .child(if self.workspace.is_some() {
                let count = self.download_count();
                Button::new("download")
                    .small()
                    .label(if count > 1 {
                        format!("下载 ({count})")
                    } else {
                        "下载".into()
                    })
                    .disabled(
                        !self.can_write()
                            || count == 0
                            || self.local_directory(cx).is_none()
                            || nav.parent.is_focused(window) && !nav.marks.active(),
                    )
                    .on_click(cx.listener(|files, _, window, cx| {
                        files.download_selection(window, cx);
                    }))
            } else {
                Button::new("upload")
                    .small()
                    .ghost()
                    .icon(gpui_kit::assets::IconName::FileUp)
                    .accessibility_label("上传")
                    .tooltip("上传文件")
                    .disabled(!self.can_write())
                    .on_click(cx.listener(Self::upload))
            })
    }

    fn address(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let nav = &self.navigation;
        if nav.editing {
            Input::new(&nav.field)
                .small()
                .aria_label("远端路径")
                .into_any_element()
        } else {
            let path = self.breadcrumbs(window, cx);
            if self.workspace.is_some() {
                return path.into_any_element();
            }
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(path.flex_1())
                .when_some(self.terminal_directory(cx), |row, directory| {
                    row.child(self.directory_button(directory, cx))
                })
                .child(
                    Button::new("enter-directory")
                        .small()
                        .ghost()
                        .icon(IconName::SquareTerminal)
                        .accessibility_label("终端进入此目录")
                        .tooltip("终端进入此目录")
                        .disabled(!self.can_write())
                        .on_click(
                            cx.listener(|files, _, window, cx| files.enter_directory(window, cx)),
                        ),
                )
                .child(
                    Button::new("open-sftp")
                        .small()
                        .ghost()
                        .icon(IconName::ExternalLink)
                        .accessibility_label("在独立 SFTP 中打开")
                        .tooltip("在独立 SFTP 中打开")
                        .disabled(
                            self.sftp.is_none()
                                || self.connection.is_closed()
                                || self.listing.is_some(),
                        )
                        .on_click(cx.listener(|files, _, _, cx| {
                            cx.emit(OpenSftp(files.path.clone()));
                        })),
                )
                .into_any_element()
        }
    }

    pub(super) fn header(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let header = div()
            .p_2()
            .flex()
            .flex_col()
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(self.toolbar(window, cx))
            .child(self.address(window, cx));
        if let Some(edit) = &self.name_edit {
            return header.child(edit.editor(!self.connection.is_closed(), cx));
        }
        header.when_some(self.navigation.filter.as_ref(), |bar, filter| {
            let count = self.row_count();
            let total = self.entries.len();
            bar.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&filter.field)
                                .small()
                                .cleanable(true)
                                .aria_label("筛选文件名"),
                        ),
                    )
                    .when(count > 0 && count != total, |row| {
                        row.child(
                            LiveRegion::new("file-count", format!("{count} / {total}"))
                                .text_xs()
                                .text_color(cx.theme().muted_foreground),
                        )
                    }),
            )
        })
    }
}
