use gpui_kit::{
    component::{
        ActiveTheme, Disableable, IconName, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        label::Label,
    },
    *,
};
use zeroize::Zeroizing;
use ztermy::ssh::profiles::{self, Change, Login};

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
        let existing = saved.account(login).cloned();
        let matches = existing.as_ref() == Some(login);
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
            .tooltip(if matches {
                label.to_owned()
            } else if login.key_path().is_some() {
                format!("{label} · 导入私钥")
            } else {
                format!("{label} · 记住密码")
            })
            .disabled(saved.busy)
            .on_click(cx.listener(move |pane, _, window, cx| {
                let change = if matches {
                    Change::Remove(login.clone())
                } else if let Some(before) = existing.clone() {
                    Change::Edit {
                        before,
                        after: login.clone(),
                    }
                } else {
                    Change::Save(login.clone())
                };
                pane.write_saved(change, None, window, cx);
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

    pub(in crate::app) fn save_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let original = match &self.saved_view {
            SavedView::Edit(edit) => Some(&edit.original),
            _ => None,
        };
        let secret = Zeroizing::new(self.form.secret.read(cx).text().to_string());
        let passphrase = !secret.is_empty()
            || original.is_some_and(|old| old.key_path().is_some() && old.needs_input());
        match self.form.login(passphrase, cx) {
            Ok(after) => {
                let change = match original {
                    Some(before) => Change::Edit {
                        before: before.clone(),
                        after,
                    },
                    None => Change::Save(after),
                };
                self.write_saved(change, Some(secret), window, cx);
            }
            Err(error) => {
                self.error = Some(error.to_string());
                cx.notify();
            }
        }
    }

    fn write_saved(
        &mut self,
        mut change: Change,
        secret: Option<Zeroizing<String>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.saved_busy(cx) {
            return;
        }
        self.error = None;
        let selected = match &change {
            Change::Edit { after, .. } => Some(after.clone()),
            _ => None,
        };
        let adding = secret.is_some() && matches!(change, Change::Save(_));
        let work = self.saved.update(cx, |saved, cx| {
            saved.run(
                move |directory| {
                    match (&mut change, secret) {
                        (Change::Save(login), Some(secret)) => login.save_fields(None, secret)?,
                        (Change::Edit { before, after }, Some(secret)) => {
                            after.save_fields(Some(before), secret)?
                        }
                        _ => {}
                    }
                    profiles::write(directory, change)
                },
                cx,
            )
        });
        if adding || matches!(self.saved_view, SavedView::Edit(_)) {
            cx.spawn_in(window, async move |pane, cx| {
                if work.await {
                    let _ = pane.update_in(cx, |pane, window, cx| {
                        if adding {
                            if pane.active {
                                window.push_notification("连接已保存", cx);
                            }
                        } else {
                            let selected = selected.or_else(|| pane.saved_list.first().cloned());
                            pane.leave_editor(selected);
                            if pane.active {
                                pane.focus_content(window, cx);
                            }
                            cx.notify();
                        }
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
                            pane.write_saved(
                                Change::Remove(edit.original.clone()),
                                None,
                                window,
                                cx,
                            );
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
                                cx.listener(|pane, _, window, cx| pane.save_form(window, cx)),
                            ),
                    ),
            )
    }
}
