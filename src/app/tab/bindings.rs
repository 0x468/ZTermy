use gpui_kit::*;

use super::{SessionTab, TabContent, Workspace};
use crate::app::{
    files::OpenSftp,
    pane::{Purpose, TabChanged},
};

impl TabContent {
    // Dropping these subscriptions severs the old workspace's event routes.
    pub(super) fn bind(
        &self,
        focus: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Vec<Subscription> {
        let mut bindings = Vec::with_capacity(4);
        let id = match self {
            Self::Local(tab) => {
                bindings.push(cx.observe(tab, |this, _, cx| {
                    this.tab_scroll.scroll_to_item(this.active);
                    cx.notify();
                }));
                tab.entity_id()
            }
            Self::Ssh(pane) => {
                bindings.push(cx.observe(pane, |_, pane, cx| {
                    if pane.read(cx).active {
                        cx.notify();
                    }
                }));
                bindings.push(cx.subscribe_in(
                    pane,
                    window,
                    |this, pane, _: &TabChanged, window, cx| {
                        this.pane_changed(pane, window, cx);
                        if pane.read(cx).active {
                            this.set_session_title(window);
                        }
                        cx.notify();
                    },
                ));
                if pane.read(cx).purpose == Purpose::Terminal {
                    bindings.push(cx.subscribe_in(
                        pane,
                        window,
                        |this, source, path: &OpenSftp, window, cx| {
                            this.open_sftp(source, path.0.clone(), window, cx);
                        },
                    ));
                }
                pane.entity_id()
            }
        };
        bindings.push(cx.on_focus_in(focus, window, move |this, window, cx| {
            if this.tabs[this.active].current().id() != id {
                this.focus_pane(id, window, cx);
                // Focus enters after the workspace for this frame has already been drawn.
                cx.on_next_frame(window, |_, _, cx| cx.notify());
            }
        }));
        bindings
    }
}

impl SessionTab {
    pub(in crate::app) fn move_to_window(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        self._bindings = self.content.bind(&self.focus, window, cx);
        if let Some(terminal) = self.terminal_view(cx) {
            terminal.update(cx, |terminal, cx| terminal.move_to_window(window, cx));
        }
        if let Some(pane) = self.ssh() {
            pane.update(cx, |pane, cx| {
                pane.move_to_window(window, cx);
                if let Some(files) = pane.file_view() {
                    files.update(cx, |files, cx| files.move_to_window(window, cx));
                }
            });
        }
    }
}

impl Workspace {
    pub(in crate::app) fn assign_numbers(&self, incoming: &mut [SessionTab]) {
        for index in 0..incoming.len() {
            let (previous, next) = incoming.split_at_mut(index);
            let id = &mut next[0].identity;
            let mut highest = 0;
            let mut collision = false;
            for used in self
                .tabs
                .iter()
                .flat_map(|task| &task.sessions)
                .chain(previous.iter())
                .flat_map(|s| std::iter::once(&s.identity).chain(&s.connecting))
                .filter(|used| used.source == id.source)
            {
                highest = highest.max(used.number);
                collision |= used.number == id.number;
            }
            if collision {
                id.number = highest + 1;
            }
        }
    }
}
