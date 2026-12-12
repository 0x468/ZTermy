use gpui_kit::{
    NavigationDirection::{Back, Forward},
    component::{
        ActiveTheme, Disableable, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        input::Input,
        live_region::LiveRegion,
    },
    prelude::FluentBuilder,
    *,
};

use super::{
    Files,
    directory::{Target, display_path},
};

impl Files {
    fn toolbar(&self, cx: &mut Context<Self>) -> Stateful<Div> {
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
            .gap_1()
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
                    .disabled(!self.can_filter())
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
                Button::new("upload")
                    .small()
                    .label("上传")
                    .disabled(busy || nav.editing || self.sftp.is_none())
                    .on_click(cx.listener(Self::upload)),
            )
    }

    fn address(&self, cx: &mut Context<Self>) -> AnyElement {
        let nav = &self.navigation;
        if nav.editing {
            Input::new(&nav.field)
                .small()
                .aria_label("远端路径")
                .into_any_element()
        } else {
            let path = display_path(&self.path).into_owned();
            Button::new("remote-location")
                .small()
                .w_full()
                .track_focus(&nav.location)
                .accessibility_label("编辑远端路径")
                .tooltip(format!("{path} · Ctrl+L"))
                .disabled(self.busy())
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
        }
    }

    pub(super) fn header(&self, cx: &mut Context<Self>) -> Div {
        div()
            .p_2()
            .flex()
            .flex_col()
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(self.toolbar(cx))
            .child(self.address(cx))
            .when_some(self.navigation.filter.as_ref(), |bar, filter| {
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
