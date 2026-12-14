use std::{ffi::OsStr, path::Path};

use gpui_kit::{
    component::{
        ActiveTheme, Disableable, Icon, IconName, Selectable, Sizable,
        button::{Button, ButtonVariants},
        input::Input,
        label::Label,
        live_region::LiveRegion,
    },
    prelude::FluentBuilder,
    *,
};

use super::{
    super::{
        drag, entry,
        sort::Column,
        view::{empty_label, entry_button},
    },
    Entry, LocalFiles,
};

impl LocalFiles {
    fn sort_by(&mut self, column: Column, window: &mut Window, cx: &mut Context<Self>) {
        let marks = self.marked_names();
        self.selected =
            self.columns
                .order
                .reorder(column, &mut self.entries, Entry::key, self.selected);
        self.restore_marks(marks);
        self.refilter(cx);
        if self.selected.is_none() {
            self.list.reset();
        }
        self.focus(window, cx);
        cx.notify();
    }

    fn header(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let upload: SharedString = match self.marks.len() {
            0 | 1 => "上传".into(),
            count => format!("上传 ({count})").into(),
        };
        let toolbar = div()
            .id("local-file-toolbar")
            .role(Role::Toolbar)
            .aria_label("本机文件")
            .flex()
            .items_center()
            .gap_1()
            .child(super::super::view::side_label(
                "本机",
                self.panel.contains_focused(window, cx),
                cx,
            ))
            .child(
                Button::new("local-parent")
                    .small()
                    .ghost()
                    .icon(IconName::ArrowUp)
                    .accessibility_label("本机上一级")
                    .tooltip("上一级 · Alt+↑")
                    .disabled(self.directory().and_then(Path::parent).is_none())
                    .on_click(cx.listener(|files, _, window, cx| files.parent(window, cx))),
            )
            .child(div().flex_1())
            .child(
                Button::new("filter-local-files")
                    .small()
                    .ghost()
                    .icon(IconName::Search)
                    .accessibility_label("筛选本机文件")
                    .tooltip("筛选文件名 · Ctrl+F")
                    .toggled(self.filter.is_some())
                    .disabled(self.pending.is_some())
                    .on_click(cx.listener(|files, _, window, cx| {
                        if files.filter.is_some() {
                            files.close_filter(window, cx);
                        } else {
                            files.open_filter(window, cx);
                        }
                    })),
            )
            .child(
                Button::new("local-refresh")
                    .small()
                    .ghost()
                    .icon(IconName::RefreshCw)
                    .accessibility_label("刷新本机文件")
                    .tooltip("刷新")
                    .disabled(self.pending.is_some() || self.editing)
                    .on_click(cx.listener(|files, _, window, cx| files.refresh(window, cx))),
            )
            .child(
                Button::new("local-upload")
                    .small()
                    .label(upload)
                    .disabled(
                        !self.can_upload() || self.up.is_focused(window) && !self.marks.active(),
                    )
                    .on_click(cx.listener(|files, _, _, cx| files.upload_selection(cx))),
            );
        let header = div()
            .p_2()
            .flex()
            .flex_col()
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(toolbar);
        if self.editing {
            return header.child(Input::new(&self.field).small().aria_label("本机路径"));
        }
        let path = self
            .path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        header
            .child(
                Button::new("local-location")
                    .small()
                    .ghost()
                    .px_1()
                    .w_full()
                    .min_w_0()
                    .accessibility_label(format!("本机目录 · {path}"))
                    .tooltip(format!("{path} · Ctrl+L"))
                    .disabled(self.pending.is_some())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_ellipsis_middle()
                            .child(path),
                    )
                    .child(
                        Icon::new(gpui_kit::assets::IconName::Pencil)
                            .xsmall()
                            .text_color(cx.theme().muted_foreground),
                    )
                    .on_click(cx.listener(|files, _, window, cx| files.edit(window, cx))),
            )
            .when_some(self.filter.as_ref(), |header, filter| {
                header.child(filter.input("筛选本机文件名", self.entries.len(), cx))
            })
    }

    pub(in crate::app::files) fn drop_directory(
        &self,
        mouse: Point<Pixels>,
    ) -> Option<drag::Destination<&OsStr>> {
        let rows = self.visible_rows();
        drag::destination(&self.list, mouse, |row| {
            if row >= rows.len() {
                return None;
            }
            let entry = &self.entries[rows.index(row)];
            entry.size.is_none().then_some(entry.name.as_os_str())
        })
    }

    fn rows(
        &self,
        range: std::ops::Range<usize>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<Stateful<Div>> {
        let parent = self.up.is_focused(window);
        let visible = self.visible_rows();
        let selected = self.selected_row();
        range
            .map(|row| {
                let index = visible.index(row);
                let entry = &self.entries[index];
                let button = entry_button(
                    ("local-file", index),
                    false,
                    entry.name.to_string_lossy().into_owned().into(),
                    self.columns,
                    entry.key(),
                    (selected == Some(row)).then_some(&self.row),
                    cx,
                )
                .when(parent, |button| button.selected(false))
                .when(self.marks.active(), |button| {
                    button.selected(self.marks.contains(index))
                });
                let button = entry::bind(
                    button,
                    self.directory().is_some(),
                    window,
                    cx.listener(move |files, event: &ClickEvent, window, cx| {
                        let path = files
                            .path
                            .as_ref()
                            .unwrap()
                            .join(&files.entries[index].name);
                        if files.clicks.activates(event, path, cx) {
                            files.marks.clear();
                            files.selected = Some(index);
                            files.activate(window, cx);
                        } else {
                            files.select_row(row, entry::modifiers(event), window, cx);
                        }
                    }),
                );
                div()
                    .id(("local-row", index))
                    .h(self.list.height)
                    .w_full()
                    .pl_2()
                    .pr_4()
                    .flex()
                    .items_center()
                    .capture_key_down(cx.listener(move |files, event, window, cx| {
                        files.row_key(Some(row), event, window, cx);
                    }))
                    .child(button)
                    .when_some(
                        self.upload_target
                            .as_ref()
                            .filter(|_| self.directory().is_some()),
                        |row, target| {
                            let local = cx.entity();
                            drag::upload(row, target.clone(), move |cx| {
                                local.read(cx).dragged_names(index)
                            })
                        },
                    )
            })
            .collect()
    }
}

impl Render for LocalFiles {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let selected = self.selected_row();
        let count = self.visible_rows().len();
        self.clicks
            .panel()
            .size_full()
            .flex()
            .flex_col()
            .track_focus(&self.panel)
            .capture_key_down(cx.listener(Self::key))
            .bg(cx.theme().background)
            .child(self.header(window, cx))
            .when(!self.entries.is_empty(), |panel| {
                panel.child(self.columns.header(
                    "本机",
                    self.directory().is_some(),
                    |files| &mut files.columns,
                    Self::sort_by,
                    cx,
                ))
            })
            .when_some(self.error.clone(), |panel, text| {
                panel.child(
                    LiveRegion::new("local-path-error", text)
                        .px_3()
                        .py_1()
                        .text_sm()
                        .text_color(cx.theme().danger),
                )
            })
            .when(
                self.filter.is_none() && self.path.as_deref().and_then(Path::parent).is_some(),
                |panel| {
                    panel.child(entry::parent_row(
                        "本机上级目录",
                        &self.up,
                        self.directory().is_some(),
                        cx.listener(|files, event, window, cx| {
                            let path = files.path.as_ref().unwrap().join("..");
                            if files.clicks.activates(event, path, cx) {
                                files.parent(window, cx);
                            } else {
                                window.focus(&files.up, cx);
                            }
                        }),
                        window,
                        cx,
                    ))
                },
            )
            .child(
                self.list
                    .view(
                        uniform_list(
                            "local-list",
                            count,
                            cx.processor(|files, range, window, cx| files.rows(range, window, cx)),
                        ),
                        &self.row,
                        move |_| selected,
                    )
                    .flex_1()
                    .min_h_0()
                    .when(
                        count == 0 && self.pending.is_none() && self.error.is_none(),
                        |list| {
                            let message = if self.entries.is_empty() {
                                "空目录"
                            } else {
                                "没有匹配的文件"
                            };
                            list.child(empty_label("local-empty", message, cx))
                        },
                    ),
            )
            .when(self.pending.is_some(), |panel| {
                panel.child(Label::new("读取中…").m_2())
            })
    }
}
