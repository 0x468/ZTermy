use gpui_kit::{
    component::{
        ActiveTheme, Disableable, Icon, IconName, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        label::Label,
    },
    *,
};
use zeroize::Zeroizing;
use ztermy::ssh::profiles::{self, Change, Login};

use super::{
    HostAction, OpenHost, SavedConnections, SavedEdit, SavedList, SavedView,
    sidebar::{HostSidebar, Placement},
};
use crate::app::{
    landing::LandingSection,
    pane::{Pane, Purpose},
};

impl EventEmitter<OpenHost> for Pane {}

impl HostSidebar for Pane {
    const DOCK: bool = false;
    fn purpose(&self) -> Purpose {
        self.purpose
    }
    fn saved(&self) -> &Entity<SavedConnections> {
        &self.saved
    }
    fn list(&self) -> &SavedList {
        &self.saved_list
    }
    fn list_mut(&mut self) -> &mut SavedList {
        &mut self.saved_list
    }
    fn disabled(&self, cx: &App) -> bool {
        self.pending.is_some() || self.saved_busy(cx)
    }
    fn directory_active(&mut self) {
        self.landing_section = LandingSection::Saved
    }
    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.directory_active();
        self.dismiss_saved_prompt(window, cx);
    }
    fn active_login(&self) -> Option<&Login> {
        match &self.saved_view {
            SavedView::Open(login) => Some(login),
            _ => None,
        }
    }
    fn activate_host(
        &mut self,
        login: &Login,
        action: HostAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            HostAction::Connect(purpose) if purpose != self.purpose => {
                cx.emit(OpenHost(login.clone(), action));
            }
            _ => self.choose_saved(login, matches!(action, HostAction::Edit), window, cx),
        }
    }
}

impl Pane {
    pub(in crate::app) fn catalog(
        &self,
        wide: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        if !self.saved_list.has_entries() {
            return div()
                .flex()
                .flex_col()
                .flex_1()
                .items_center()
                .justify_center()
                .gap_2()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(Icon::new(self.purpose.host_icon()).large())
                .child("暂无已保存的主机");
        }
        self.sidebar(
            if wide {
                Placement::Home
            } else {
                Placement::Compact
            },
            window,
            cx,
        )
    }
}

impl Pane {
    pub(in crate::app) fn saved_busy(&self, cx: &App) -> bool {
        self.saved.read(cx).busy
    }

    pub(in crate::app) fn saved_error(&self, cx: &App) -> Option<String> {
        self.saved.read(cx).error()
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

    pub(in crate::app) fn bookmark_button(&self, login: &Login, cx: &App) -> Button {
        let saved = self.saved.read(cx);
        let (label, matches) = match saved.account(login) {
            None => ("保存连接", false),
            Some(stored) if SavedConnections::bookmark_matches(stored, login) => {
                ("取消保存连接", true)
            }
            Some(_) => ("更新保存的连接", false),
        };
        let tooltip: SharedString = if matches {
            label.into()
        } else if login.key_path().is_some() {
            format!("{label} · 导入私钥").into()
        } else {
            format!("{label} · 记住密码").into()
        };
        Button::new("bookmark-session")
            .ghost()
            .small()
            .icon(if matches {
                IconName::StarFill
            } else {
                IconName::Star
            })
            .accessibility_label(label)
            .tooltip(tooltip)
            .disabled(saved.busy)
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
            && let SavedView::Open(current) = &self.saved_view
            && current.same_account(login)
            && current.auth == login.auth
            && current.requires_secret()
        {
            self.saved_view = SavedView::Open(login.clone());
            self.focus_content(window, cx);
            return;
        }
        self.reset_secret(window, cx);
        self.saved_list.clear_selection();
        self.error = None;
        if edit {
            let mut editor = Self::new_form(window, cx);
            editor.load(login, window, cx);
            self.saved_view = SavedView::Edit(Box::new(SavedEdit {
                original: login.clone(),
                draft: std::mem::replace(&mut self.form, editor),
            }));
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
        if self.resolve_typed_address(window, cx) {
            return;
        }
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

    pub(in crate::app) fn write_saved(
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
            saved.write(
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
        if let SavedView::Edit(edit) = std::mem::replace(&mut self.saved_view, SavedView::List) {
            self.form = edit.draft;
            self.saved_list.select_login(selected.as_ref());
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
