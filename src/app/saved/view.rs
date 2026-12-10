use std::ops::Range;

use gpui_kit::{
    component::{
        ActiveTheme, Disableable, IconName, Sizable,
        button::{Button, ButtonVariants},
        label::Label,
    },
    prelude::FluentBuilder,
    *,
};
use ztermy::ssh::profiles::{Change, Login};

use super::{SavedEdit, SavedView};
use crate::app::pane::Pane;

impl Pane {
    pub(in crate::app) fn saved_busy(&self, cx: &App) -> bool {
        self.saved.read(cx).busy
    }

    pub(in crate::app) fn saved_error(&self, cx: &App) -> Option<String> {
        self.saved.read(cx).error.clone()
    }

    pub(in crate::app) fn catalog_error(&self, error: String, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(Label::new(error).text_color(cx.theme().danger))
            .child(
                Button::new("reload-saved")
                    .ghost()
                    .small()
                    .label("重新读取")
                    .on_click(cx.listener(|pane, _, _, cx| {
                        pane.saved.update(cx, |saved, cx| saved.refresh(cx))
                    })),
            )
    }

    pub(in crate::app) fn bookmark_button(&self, login: &Login, cx: &mut Context<Self>) -> Button {
        let saved = self.saved.read(cx);
        let existing = saved.entries.iter().find(|entry| entry.same_account(login));
        let matches = existing == Some(login);
        let label = if matches {
            "取消保存连接"
        } else if existing.is_some() {
            "更新保存的连接"
        } else {
            "保存连接"
        };
        let login = login.clone();
        Button::new("bookmark-session")
            .ghost()
            .small()
            .icon(if matches {
                IconName::StarFill
            } else {
                IconName::Star
            })
            .accessibility_label(label)
            .tooltip(label)
            .disabled(saved.busy)
            .on_click(cx.listener(move |pane, _, window, cx| {
                let change = if matches {
                    Change::Remove(login.clone())
                } else {
                    Change::Save(login.clone())
                };
                pane.write_saved(change, window, cx);
            }))
    }

    fn choose_saved(
        &mut self,
        login: &Login,
        edit: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.form.load(login, window, cx);
        self.reset_secret(window, cx);
        self.error = None;
        if edit {
            self.saved_view = SavedView::Edit(SavedEdit {
                original: login.clone(),
                ask_passphrase: login.key_path().is_some() && login.requires_secret(),
            });
            window.focus(&self.form.host.focus_handle(cx), cx);
        } else {
            self.saved_view = SavedView::Open(login.clone());
            if login.requires_secret() {
                self.focus_content(window, cx);
            } else {
                self.connect(window, cx);
            }
        }
        cx.notify();
    }

    pub(in crate::app) fn save_edited(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let SavedView::Edit(edit) = &self.saved_view else {
            return;
        };
        match self.form.login(edit.ask_passphrase, cx) {
            Ok(after) => self.write_saved(
                Change::Edit {
                    before: edit.original.clone(),
                    after,
                },
                window,
                cx,
            ),
            Err(error) => {
                self.error = Some(error.to_string());
                cx.notify();
            }
        }
    }

    fn write_saved(&mut self, change: Change, window: &mut Window, cx: &mut Context<Self>) {
        if self.saved_busy(cx) {
            return;
        }
        self.error = None;
        let selected = match &change {
            Change::Edit { after, .. } => Some(after.clone()),
            _ => None,
        };
        let work = self
            .saved
            .update(cx, |saved, cx| saved.run(Some(change), cx));
        if matches!(self.saved_view, SavedView::Edit(_)) {
            cx.spawn_in(window, async move |pane, cx| {
                if work.await {
                    let _ = pane.update_in(cx, |pane, window, cx| {
                        pane.saved_view = SavedView::List(
                            selected.or_else(|| pane.saved.read(cx).entries.first().cloned()),
                        );
                        if pane.active {
                            pane.focus_content(window, cx);
                        }
                        cx.notify();
                    });
                }
            })
            .detach();
        } else {
            work.detach();
            self.focus_content(window, cx);
        }
    }

    pub(in crate::app) fn cancel_saved_edit(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let SavedView::Edit(edit) = &self.saved_view {
            self.form.load(&edit.original, window, cx);
            self.saved_view = SavedView::List(Some(edit.original.clone()));
            self.error = None;
            self.focus_content(window, cx);
            cx.notify();
        }
    }

    pub(in crate::app) fn saved_edit_actions(&self, cx: &mut Context<Self>) -> Div {
        let busy = self.saved_busy(cx);
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                Button::new("remove-saved")
                    .ghost()
                    .label("移除连接")
                    .disabled(busy)
                    .on_click(cx.listener(|pane, _, window, cx| {
                        if let SavedView::Edit(edit) = &pane.saved_view {
                            pane.write_saved(Change::Remove(edit.original.clone()), window, cx);
                        }
                    })),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        Button::new("cancel-saved-edit")
                            .ghost()
                            .label("取消")
                            .disabled(busy)
                            .on_click(cx.listener(|pane, _, window, cx| {
                                pane.cancel_saved_edit(window, cx)
                            })),
                    )
                    .child(
                        Button::new("save-edited")
                            .primary()
                            .label("保存更改")
                            .disabled(busy)
                            .on_click(
                                cx.listener(|pane, _, window, cx| pane.save_edited(window, cx)),
                            ),
                    ),
            )
    }

    fn saved_rows(&self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<Div> {
        let saved = self.saved.read(cx);
        let disabled = self.pending.is_some() || saved.busy;
        range
            .map(|index| {
                let entry = &saved.entries[index];
                let login = entry.clone();
                let edit = entry.clone();
                let title = entry.title();
                let edit_label = format!("编辑 {title}");
                let selected =
                    matches!(&self.saved_view, SavedView::List(Some(current)) if current == entry);
                div()
                    .h(px(36.))
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_1()
                    .on_key_down(cx.listener(move |pane, event, window, cx| {
                        pane.navigate_saved(index, event, window, cx)
                    }))
                    .child(
                        div().flex_1().min_w_0().overflow_hidden().child(
                            Button::new(("open-saved", index))
                                .ghost()
                                .small()
                                .w_full()
                                .icon(IconName::SquareTerminal)
                                .when(selected, |button| button.track_focus(&self.saved_row_focus))
                                .accessibility_label(title.clone())
                                .child(div().flex_1().min_w_0().truncate().child(title.clone()))
                                .tooltip(title)
                                .disabled(disabled)
                                .on_click(cx.listener(move |pane, _, window, cx| {
                                    pane.choose_saved(&login, false, window, cx)
                                })),
                        ),
                    )
                    .child(
                        Button::new(("edit-saved", index))
                            .ghost()
                            .small()
                            .flex_shrink_0()
                            .icon(IconName::Settings2)
                            .accessibility_label(edit_label.clone())
                            .tooltip(edit_label)
                            .disabled(disabled)
                            .on_click(cx.listener(move |pane, _, window, cx| {
                                pane.choose_saved(&edit, true, window, cx)
                            })),
                    )
            })
            .collect()
    }

    pub(in crate::app) fn with_saved_connections(
        &self,
        form: Div,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let count = self.saved.read(cx).entries.len();
        let error = self.saved_error(cx);
        let form = form.when_some(error, |form, error| {
            form.child(self.catalog_error(error, cx))
        });
        if count == 0 || !matches!(self.saved_view, SavedView::List(_)) || self.editing_connection()
        {
            return form;
        }
        let wide = window.viewport_size().width >= px(760.);
        let list = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(Label::new("已保存的连接").font_weight(FontWeight::SEMIBOLD))
            .child(
                uniform_list(
                    "saved-connections",
                    count,
                    cx.processor(|pane, range, _, cx| pane.saved_rows(range, cx)),
                )
                .track_scroll(&self.saved_scroll)
                .w_full()
                .h(px(36. * count.min(if wide { 9 } else { 3 }) as f32)),
            );
        div()
            .w_full()
            .flex()
            .when(wide, |body| body.max_w(px(750.)).gap_8().items_start())
            .when(!wide, |body| body.max_w(px(448.)).flex_col().gap_5())
            .child(
                div()
                    .when(wide, |list| list.w(px(270.)).flex_shrink_0())
                    .child(list),
            )
            .child(div().flex_1().min_w_0().child(form))
    }
}
