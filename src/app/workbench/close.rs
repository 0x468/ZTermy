use crate::app::Workspace;
use gpui_kit::{
    component::{
        WindowExt,
        button::{Button, ButtonVariants},
        dialog::DialogEntrance,
    },
    *,
};

impl Workspace {
    pub(in crate::app) fn watch_window_close(window: &Window, cx: &Context<Self>) {
        let owner = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            owner
                .update(cx, |this, cx| {
                    if !this
                        .tabs
                        .iter()
                        .flat_map(|task| &task.sessions)
                        .any(|session| session.transferring(cx))
                    {
                        return true;
                    }
                    if !window.has_active_dialog(cx) {
                        this.confirm_close(
                            "中断文件传输并关闭窗口？".into(),
                            true,
                            window,
                            cx,
                            |_, window, _| window.remove_window(),
                        );
                    }
                    false
                })
                .unwrap_or(true)
        });
    }

    pub(in crate::app) fn close(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sessions = &self.tabs[index].sessions;
        let transferring = sessions.iter().any(|s| s.transferring(cx));
        if sessions.len() > 1 || transferring {
            let count = sessions.len();
            let title = match (transferring, count) {
                (true, 1) => "中断文件传输并关闭会话？".to_owned(),
                (true, _) => format!("中断文件传输并关闭 {count} 个会话？"),
                _ => format!("关闭标签页中的 {count} 个会话？"),
            };
            self.confirm_close(title, transferring, window, cx, move |this, window, cx| {
                this.close_group(index, window, cx)
            });
        } else {
            self.close_group(index, window, cx);
        }
    }

    fn close_group(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.len() == 1 {
            window.remove_window();
            return;
        }
        let editing = self.editing_name.is_some();
        self.commit_tab_name(window, cx);
        let closed = self.tabs.remove(index);
        if index != self.active {
            if index < self.active {
                self.active -= 1;
            }
            if editing {
                self.tabs[self.active].current().activate(window, cx);
            }
            self.tab_scroll.scroll_to_item(self.active);
            cx.notify();
            return;
        }
        self.active = closed
            .current()
            .opener
            .and_then(|id| self.task_index(id))
            .unwrap_or_else(|| self.active.min(self.tabs.len() - 1));
        self.select(self.active, window, cx);
    }

    pub(in crate::app) fn close_pane(
        &mut self,
        id: EntityId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let task = &self.tabs[self.active];
        if task.sessions[task.position(id)].transferring(cx) {
            self.confirm_close(
                "中断文件传输并关闭会话？".into(),
                true,
                window,
                cx,
                move |this, window, cx| this.remove_pane(id, window, cx),
            );
        } else {
            self.remove_pane(id, window, cx);
        }
    }

    fn remove_pane(&mut self, id: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_active_drag(window);
        self.commit_tab_name(window, cx);
        let task = &mut self.tabs[self.active];
        let was_active = task.current().id() == id;
        let layout = task.layout(cx);
        task.take(id);
        if was_active {
            task.apply(layout, window, cx);
            self.select(self.active, window, cx);
        }
        cx.notify();
    }

    fn confirm_close(
        &self,
        title: String,
        transferring: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
        close: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + Copy + 'static,
    ) {
        let owner = cx.weak_entity();
        window.open_dialog(cx, move |dialog, _, _| {
            let owner = owner.clone();
            dialog
                .title(title.clone())
                .entrance(DialogEntrance::FadeSlide)
                .w(px(360.))
                .close_button(false)
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("cancel-close")
                                .label("取消")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("close-all")
                                .danger()
                                .label(if transferring {
                                    "中断并关闭"
                                } else {
                                    "全部关闭"
                                })
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    let _ = owner.update(cx, |this, cx| close(this, window, cx));
                                }),
                        ),
                )
        });
    }
}
