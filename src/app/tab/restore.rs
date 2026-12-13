use gpui_kit::*;

use super::{SessionTab, TabContent, TabIdentity, Workspace};
use crate::app::history::{Decision, Leaf, Offline, Target};

impl Target {
    pub(super) fn labels(&self) -> (Option<SharedString>, Option<SharedString>) {
        match self {
            Self::Local(shell) => (Some(shell.name().into()), None),
            Self::Remote(remote) => {
                let login = remote.form();
                let source = remote.purpose.title(&login);
                (
                    Some(source),
                    (!login.name.is_empty()).then(|| login.name.into()),
                )
            }
        }
    }
}

impl SessionTab {
    pub(in crate::app) fn offline(
        leaf: Leaf,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Self {
        let page = cx.new(|cx| Offline::new(leaf.target, cx));
        let mut session = Self::new(
            TabContent::Offline(page),
            None,
            |source| TabIdentity {
                source,
                number: leaf.number.max(1) as usize,
            },
            window,
            cx,
        );
        session.custom_name = leaf.custom_name.map(SharedString::from);
        session
    }
}

impl Workspace {
    pub(super) fn offline_decision(
        &mut self,
        page: &Entity<Offline>,
        action: &Decision,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let old = page.entity_id();
        self.focus_pane(old, window, cx);
        if matches!(action, Decision::Close) {
            if self.tabs[self.active].sessions.len() > 1 {
                self.close_pane(old, window, cx);
            } else {
                self.close(self.active, window, cx);
            }
            return;
        }
        let content = match page.read(cx).target.clone() {
            Target::Local(shell) => self.local_tab(shell, window, cx),
            Target::Remote(remote) => {
                let pane = self.new_pane(remote.purpose, window, cx);
                let login = remote.form();
                let saved = self.shared.saved.read(cx).account(&login).cloned();
                pane.update(cx, |pane, cx| {
                    pane.restoring = Some(Box::new(remote));
                    if let Some(saved) = saved {
                        pane.choose_saved(&saved, false, window, cx);
                    } else {
                        pane.form.load(&login, window, cx);
                        pane.activate_manual_form();
                    }
                });
                TabContent::Ssh(pane)
            }
        };
        let group = &mut self.tabs[self.active];
        let session = group.current_mut();
        session._bindings = content.bind(&session.focus, window, cx);
        session.content = content;
        let id = session.id();
        group.replace_id(old, id);
        self.focus_pane(id, window, cx);
    }
}
