use gpui_kit::{component::WindowExt, *};

use crate::app::{SessionTab, Workspace, settings, tab::ShellEnded};

impl Workspace {
    pub(in crate::app) fn shell_ended<T: 'static>(
        &mut self,
        source: &Entity<T>,
        event: &ShellEnded,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prefs = settings::preferences(cx);
        if !prefs.close_on_exit {
            if !prefs.keep_output {
                event
                    .0
                    .update(cx, |term, cx| term.discard_output(window, cx));
            }
            return;
        }
        let id = source.entity_id();
        let index = self.task_index(id).unwrap();
        let task = &self.tabs[index];
        let session = &task.sessions[task.position(id)];
        if session.transferring(cx) || session.external_count(cx) > 0 {
            return;
        }
        let dialog_focus = window
            .has_active_dialog(cx)
            .then(|| window.focused(cx))
            .flatten();
        if self.tabs.len() == 1 && task.sessions.len() == 1 {
            self.add(window, cx);
        }
        self.remove_session(index, id, window, cx);
        if let Some(focus) = dialog_focus {
            window.focus(&focus, cx);
        }
    }

    pub(in crate::app) fn close_pane(
        &mut self,
        id: EntityId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let task = &self.tabs[self.active];
        let session = &task.sessions[task.position(id)];
        let transferring = session.transferring(cx);
        let external = session.external_count(cx);
        if transferring || external > 0 {
            self.confirm_close(
                if transferring {
                    "中断文件传输并关闭会话？"
                } else {
                    "结束外部编辑并关闭会话？"
                }
                .into(),
                super::Impact {
                    transferring,
                    external,
                    ..Default::default()
                },
                window,
                cx,
                move |this, window, cx| {
                    // Another shell may have exited while the dialog was open.
                    if let Some(index) = this.task_index(id) {
                        this.remove_session(index, id, window, cx);
                    }
                },
            );
        } else {
            self.take_pane(id, window, cx);
        }
    }

    pub(in crate::app) fn remove_session(
        &mut self,
        index: usize,
        id: EntityId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_active_drag(window);
        if self.tabs[index].sessions.len() > 1 {
            self.remove_pane(index, id, window, cx);
        } else {
            self.hold_tab_slots = false;
            self.hovered_tab = None;
            self.take_group(index, window, cx);
        }
    }

    pub(in crate::app) fn take_pane(
        &mut self,
        id: EntityId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> SessionTab {
        cx.stop_active_drag(window);
        self.remove_pane(self.active, id, window, cx)
    }

    fn remove_pane(
        &mut self,
        index: usize,
        id: EntityId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> SessionTab {
        if self
            .editing_name
            .as_ref()
            .is_some_and(|edit| edit.index == index)
        {
            self.commit_tab_name(window, cx);
        }
        let task = &mut self.tabs[index];
        let was_active = task.current().id() == id;
        let removed = task.take(id);
        if was_active && index == self.active {
            self.select_pane(index, window, cx);
        }
        cx.notify();
        removed
    }
}
