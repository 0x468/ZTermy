use gpui_kit::{
    component::{
        ActiveTheme, Disableable, IconName, Sizable,
        button::{Button, ButtonVariants},
        label::Label,
    },
    *,
};
use ztermy::ssh::profiles::{Change, Login};

use super::{SavedEdit, SavedView};
use crate::app::{landing::LandingSection, pane::Pane};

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

    pub(in crate::app) fn choose_saved(
        &mut self,
        login: &Login,
        edit: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.landing_section = LandingSection::Saved;
        if !edit
            && login.requires_secret()
            && matches!(&self.saved_view, SavedView::Open(current) if current == login)
        {
            self.focus_content(window, cx);
            return;
        }
        self.reset_secret(window, cx);
        self.error = None;
        if edit {
            let mut editor = Self::new_form(window, cx);
            editor.load(login, window, cx);
            self.saved_view = SavedView::Edit(SavedEdit {
                original: login.clone(),
                draft: std::mem::replace(&mut self.form, editor),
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
                        let selected = selected.or_else(|| pane.saved_list.first().cloned());
                        pane.leave_editor(selected);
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
            self.leave_editor(Some(edit.original.clone()));
            self.error = None;
            self.focus_content(window, cx);
            cx.notify();
        }
    }

    fn leave_editor(&mut self, selected: Option<Login>) {
        if let SavedView::Edit(edit) =
            std::mem::replace(&mut self.saved_view, SavedView::List(selected))
        {
            self.form = edit.draft;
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
}
