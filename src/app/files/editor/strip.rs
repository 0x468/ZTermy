use super::local::Local;
use super::*;
use crate::app::theme::text_tooltip;
use gpui_kit::{
    component::{
        ActiveTheme, Disableable, IconName, Sizable,
        button::{Button, ButtonVariants},
        dialog::DialogEntrance,
        label::Label,
        menu::{DropdownMenu, PopupMenuItem},
    },
    prelude::FluentBuilder,
};

impl Files {
    pub(in crate::app::files) fn external_bar(&self, cx: &Context<Self>) -> Option<Div> {
        let local = self.edits.copies.last()?;
        let copy = local.copy.clone();
        let path = copy.path().to_owned();
        let problem = local.error.clone().or_else(|| local.issue.clone());
        let dirty = local.dirty();
        let reveal = dirty || problem.is_some();
        let upload = dirty && local.issue.is_none();
        let mut row = h_flex()
            .gap_1()
            .child(
                Button::new("reopen-copy")
                    .ghost()
                    .xsmall()
                    .icon(IconName::ExternalLink)
                    .accessibility_label("重新打开副本")
                    .tooltip(format!("重新打开副本\n{}", path.display()))
                    .disabled(local.busy)
                    .on_click(cx.listener({
                        let copy = copy.clone();
                        move |files, _, window, cx| {
                            if let Some(local) = files.local_mut(&copy) {
                                local.reopen(None, window, cx);
                            }
                        }
                    })),
            )
            .child(
                div()
                    .id("copy-name")
                    .flex_1()
                    .min_w_0()
                    .text_sm()
                    .whitespace_nowrap()
                    .text_ellipsis_middle()
                    .child(local.source.name.clone())
                    .tooltip(text_tooltip(
                        display_path(&local.source.path).into_owned().into(),
                    )),
            );
        if self.edits.copies.len() > 1 {
            let count = self.edits.copies.len();
            let waiting = self.edits.copies[..count - 1].iter().any(Local::dirty);
            let owner = cx.weak_entity();
            row = row.child(
                Button::new("external-list")
                    .ghost()
                    .xsmall()
                    .label(if waiting {
                        format!("● {count}")
                    } else {
                        count.to_string()
                    })
                    .icon(IconName::ChevronDown)
                    .tooltip("外部编辑")
                    .accessibility_label("切换外部编辑副本")
                    .dropdown_menu(move |mut menu, _, cx| {
                        let Some(files) = owner.upgrade() else {
                            return menu;
                        };
                        for local in &files.read(cx).edits.copies {
                            let copy = local.copy.clone();
                            let owner = owner.clone();
                            let mark = if local.dirty() { "● " } else { "" };
                            let label = format!("{mark}{}", display_path(&local.source.path));
                            menu =
                                menu.item(PopupMenuItem::new(label).on_click(move |_, _, cx| {
                                    let _ = owner.update(cx, |files, cx| {
                                        let copies = &mut files.edits.copies;
                                        if let Some(i) = copies
                                            .iter()
                                            .position(|item| Arc::ptr_eq(&item.copy, &copy))
                                        {
                                            let local = copies.remove(i);
                                            copies.push(local);
                                            cx.notify();
                                        }
                                    });
                                }));
                        }
                        menu
                    }),
            );
        }
        let actions = row
            .when(reveal, |row| {
                row.child(
                    Button::new("locate-copy")
                        .ghost()
                        .xsmall()
                        .icon(IconName::FolderOpen)
                        .tooltip("打开副本位置")
                        .accessibility_label("打开副本位置")
                        .on_click(move |_, _, cx| cx.reveal_path(&path)),
                )
            })
            .when(upload, |row| {
                row.child(
                    Button::new("upload-copy")
                        .primary()
                        .xsmall()
                        .label("上传更改")
                        .disabled(local.busy)
                        .on_click(cx.listener({
                            let copy = copy.clone();
                            move |files, _, window, cx| {
                                if let Some(local) = files.local_mut(&copy) {
                                    local.upload(window, cx);
                                }
                            }
                        })),
                )
            })
            .child(
                Button::new("close-copy")
                    .ghost()
                    .xsmall()
                    .icon(IconName::Close)
                    .tooltip("结束外部编辑")
                    .accessibility_label("结束外部编辑")
                    .disabled(local.busy)
                    .on_click(cx.listener(move |files, _, window, cx| {
                        if let Some(local) = files.local_mut(&copy) {
                            local.confirm(window, cx);
                        }
                    })),
            );
        Some(
            div()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .px_2()
                .py_1()
                .border_t_1()
                .border_color(cx.theme().border)
                .child(actions)
                .when_some(problem, |panel, text| {
                    panel.child(Label::new(text).text_sm().text_color(cx.theme().danger))
                }),
        )
    }
}

impl Local {
    fn confirm(&self, window: &mut Window, cx: &mut Context<Files>) {
        let copy = self.copy.clone();
        let can_delete = self.issue.is_none() || self.pending.is_some();
        let current = self.pending.clone();
        let owner = cx.weak_entity();
        let title = if self.dirty() {
            "结束外部编辑？更改尚未上传"
        } else {
            "结束外部编辑？"
        };
        let name = display_path(&self.source.path).into_owned();
        window.open_dialog(cx, move |dialog, _, _| {
            let keep = owner.clone();
            let discard = owner.clone();
            let kept = copy.clone();
            let removed = copy.clone();
            dialog
                .title(title)
                .entrance(DialogEntrance::FadeSlide)
                .w(px(410.))
                .close_button(false)
                .child(
                    div()
                        .text_sm()
                        .whitespace_nowrap()
                        .text_ellipsis_middle()
                        .child(name.clone()),
                )
                .footer(
                    h_flex()
                        .gap_2()
                        .child(
                            Button::new("cancel")
                                .label("取消")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(Button::new("keep").label("保留并关闭").on_click(
                            move |_, window, cx| {
                                window.close_dialog(cx);
                                let _ = keep.update(cx, |files, cx| {
                                    files
                                        .edits
                                        .copies
                                        .retain(|item| !Arc::ptr_eq(&item.copy, &kept));
                                    files.focus_content(window, cx);
                                    cx.reveal_path(kept.path());
                                    cx.notify();
                                });
                            },
                        ))
                        .when(can_delete, |row| {
                            let expected = current.clone();
                            row.child(Button::new("discard").danger().label("删除副本").on_click(
                                move |_, window, cx| {
                                    window.close_dialog(cx);
                                    let _ = discard.update(cx, |files, cx| {
                                        files.focus_content(window, cx);
                                        if let Some(local) = files.local_mut(&removed) {
                                            local.discard(expected.clone(), window, cx);
                                        }
                                    });
                                },
                            ))
                        }),
                )
        });
    }
}
