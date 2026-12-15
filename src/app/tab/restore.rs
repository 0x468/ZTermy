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
                let window = remote
                    .mux
                    .as_deref()
                    .and_then(|target| target.window.as_deref());
                remote.purpose.labels(&login, source, window)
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
            Target::Remote(mut remote) => {
                let login = remote.form();
                if let Some(target) = remote.mux.as_deref_mut()
                    && self.prepare_mux_history(&login, target, window, cx)
                {
                    return;
                }
                let pane = self.new_pane(remote.purpose, window, cx);
                let saved = self.shared.saved.read(cx).restore_login(&login);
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
        let id = self.replace_offline(old, content, window, cx);
        self.focus_pane(id, window, cx);
    }

    pub(in crate::app) fn replace_offline(
        &mut self,
        old: EntityId,
        content: TabContent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> EntityId {
        let index = self.task_index(old).unwrap();
        let group = &mut self.tabs[index];
        let position = group.position(old);
        let session = &mut group.sessions[position];
        session._bindings = content.bind(&session.focus, window, cx);
        session.content = content;
        let id = session.id();
        group.replace_id(old, id);
        id
    }
}
