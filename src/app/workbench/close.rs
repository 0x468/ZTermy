mod session;

use std::{collections::HashSet, rc::Rc};

use crate::app::{CloseTab, SessionTab, TaskTab, Workspace, desktop, settings};
use gpui_kit::{
    component::{
        WindowExt,
        button::{Button, ButtonVariants},
        dialog::DialogEntrance,
        menu::{PopupMenu, PopupMenuItem},
    },
    prelude::FluentBuilder,
    *,
};

#[derive(Clone, Copy)]
enum Close {
    This,
    Others,
    Left,
    Right,
    All,
}

#[derive(Default)]
struct Impact {
    ordinary: usize,
    mux: usize,
    transferring: bool,
    external: usize,
}

impl Impact {
    fn include(&mut self, session: &SessionTab, cx: &App) {
        self.transferring |= session.transferring(cx);
        self.external += session.external_count(cx);
        if session.ready(cx) && session.end_reason(cx).is_none() {
            if session
                .ssh()
                .and_then(|s| s.read(cx).mux_endpoint(cx))
                .is_some_and(|e| !e.is_closed())
            {
                self.mux += 1;
            } else {
                self.ordinary += 1;
            }
        }
    }

    fn detail(&self) -> Option<String> {
        let mux = match (self.ordinary, self.mux) {
            (_, 0) => None,
            (0, n) => Some(format!("{n} 个 tmux 窗格会继续在远端运行。")),
            (m, n) => Some(format!("结束 {m} 个普通终端，保留 {n} 个远端 tmux 窗格。")),
        };
        if self.external == 0 {
            return mux;
        }
        let message = format!("停止跟踪 {} 份外部编辑副本，保留本机文件。", self.external);
        Some(mux.map_or_else(|| message.clone(), |detail| format!("{detail}{message}")))
    }
}

impl Workspace {
    pub(in crate::app) fn close_menu(
        &self,
        menu: PopupMenu,
        index: usize,
        owner: &WeakEntity<Self>,
    ) -> PopupMenu {
        let tab = &self.tabs[index];
        let anchor = tab.current().id();
        let item = |label: &'static str, scope| {
            let owner = owner.clone();
            PopupMenuItem::new(label).on_click(move |_, window, cx| {
                let _ = owner.update(cx, |this, cx| {
                    if let Some(index) = this.task_index(anchor) {
                        this.close_tabs(index, scope, window, cx);
                    }
                });
            })
        };
        let mut current = item("关闭标签页", Close::This);
        if tab.sessions.len() == 1 && self.active == index {
            current = current.action(Box::new(CloseTab));
        }
        let menu = menu.item(current);
        if self.tabs.len() == 1 {
            return menu;
        }
        menu.item(item("关闭其他标签页", Close::Others))
            .item(item("关闭左侧标签页", Close::Left).disabled(index == 0))
            .item(item("关闭右侧标签页", Close::Right).disabled(index + 1 == self.tabs.len()))
            .item(item("关闭全部标签页", Close::All))
    }

    pub(in crate::app) fn watch_window_close(window: &Window, cx: &Context<Self>) {
        let owner = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            owner
                .update(cx, |this, cx| this.should_close_window(window, cx))
                .unwrap_or(true)
        });
    }

    pub(in crate::app) fn should_close_window(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if settings::preferences(cx).close_to_tray {
            desktop::hide(window, cx);
            return false;
        }
        self.confirm_window_exit(window, cx)
    }

    pub(in crate::app) fn confirm_window_exit(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut impact = Impact::default();
        for session in self.tabs.iter().flat_map(|task| &task.sessions) {
            impact.include(session, cx);
        }
        let running = impact.ordinary + impact.mux;
        let title = match (impact.transferring, running) {
            (false, _) if impact.external > 0 => "结束外部编辑并关闭窗口？".into(),
            (false, 0 | 1) => return true,
            (false, _) if impact.mux > 0 => "关闭窗口？".into(),
            (false, _) => format!("关闭窗口中的 {running} 个终端？"),
            (true, _) if impact.mux > 0 => "中断文件传输并关闭窗口？".into(),
            (true, 0 | 1) => "中断文件传输并关闭窗口？".to_owned(),
            (true, _) => format!("中断传输并关闭窗口中的 {running} 个终端？"),
        };
        if !window.has_active_dialog(cx) {
            self.confirm_close(title, impact, window, cx, |_, window, _| {
                window.remove_window()
            });
        }
        false
    }

    pub(in crate::app) fn close(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_tabs(index, Close::This, window, cx);
    }

    fn close_tabs(
        &mut self,
        index: usize,
        scope: Close,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab = &self.tabs[index];
        if matches!(scope, Close::This)
            && tab.sessions.len() == 1
            && !tab.current().transferring(cx)
            && tab.current().external_count(cx) == 0
        {
            self.close_group(index, window, cx);
            return;
        }
        let anchor = tab.current().id();
        let mut targets = HashSet::new();
        let mut impact = Impact::default();
        let mut count = 0usize;
        for (pos, tab) in self.tabs.iter().enumerate() {
            let selected = match scope {
                Close::This => pos == index,
                Close::Others => pos != index,
                Close::Left => pos < index,
                Close::Right => pos > index,
                Close::All => true,
            };
            if !selected {
                continue;
            }
            count += 1;
            for session in &tab.sessions {
                impact.include(session, cx);
                targets.insert(session.id());
            }
        }
        let sessions = targets.len();
        let transferring = impact.transferring;
        if sessions == 1 && !transferring && impact.external == 0 {
            self.remove_tabs(anchor, &targets, window, cx);
            return;
        }
        let title = match (transferring, count, sessions) {
            (false, 1, 1) if impact.external > 0 => "结束外部编辑并关闭会话？".into(),
            (true, _, _) if impact.mux > 0 => format!("中断传输并关闭 {count} 个标签页？"),
            (false, 1, _) if impact.mux > 0 => "关闭标签页？".into(),
            (false, _, _) if impact.mux > 0 => format!("关闭 {count} 个标签页？"),
            (true, _, 1) => "中断文件传输并关闭会话？".to_owned(),
            (true, _, _) => format!("中断文件传输并关闭 {sessions} 个会话？"),
            (false, 1, _) => format!("关闭标签页中的 {sessions} 个会话？"),
            (false, _, _) if count == sessions => format!("关闭 {count} 个标签页？"),
            _ => format!("关闭 {count} 个标签页中的 {sessions} 个会话？"),
        };
        self.confirm_close(title, impact, window, cx, move |this, window, cx| {
            this.remove_tabs(anchor, &targets, window, cx);
        });
    }

    fn remove_tabs(
        &mut self,
        anchor: EntityId,
        targets: &HashSet<EntityId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.finish_rename(window, cx);
        let active = self.tabs[self.active].current();
        let current = active.id();
        let next = if targets.contains(&anchor) {
            active.opener(cx)
        } else {
            Some(anchor)
        };
        // Indices can move while the dialog is open. Never close an unconfirmed session.
        self.tabs
            .retain(|tab| tab.sessions.iter().any(|s| !targets.contains(&s.id())));
        self.hold_tab_slots = false;
        self.hovered_tab = None;
        if self.tabs.is_empty() {
            self.active = 0;
            self.finish_last_tab(window, cx);
            return;
        }
        self.after_removal(self.task_index(current), next, window, cx);
    }

    // Moving a group to another window still removes an empty source window.
    fn close_group(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.len() > 1 {
            self.take_group(index, window, cx);
        } else {
            self.finish_rename(window, cx);
            self.tabs.clear();
            self.finish_last_tab(window, cx);
        }
    }

    fn finish_last_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prefs = settings::preferences(cx);
        if !prefs.close_last_tab {
            self.add(window, cx);
        } else if prefs.close_to_tray {
            self.add(window, cx);
            desktop::hide(window, cx);
        } else {
            window.remove_window();
        }
    }

    pub(in crate::app) fn take_group(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> TaskTab {
        if let Some(edit) = &mut self.editing_name
            && edit.index != index
            && self.active != index
        {
            edit.index -= usize::from(index < edit.index);
        } else {
            self.finish_rename(window, cx);
        }
        let removed = self.tabs.remove(index);
        let active = (index != self.active).then(|| self.active - usize::from(index < self.active));
        self.after_removal(active, removed.current().opener(cx), window, cx);
        removed
    }

    fn after_removal(
        &mut self,
        active: Option<usize>,
        next: Option<EntityId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tabs.is_empty() {
            window.remove_window();
        } else if let Some(index) = active {
            self.active = index;
            self.tab_scroll.scroll_to_item(index);
            cx.notify();
        } else {
            self.active = next
                .and_then(|id| self.task_index(id))
                .unwrap_or_else(|| self.active.min(self.tabs.len() - 1));
            self.select(self.active, window, cx);
        }
    }

    fn confirm_close(
        &self,
        title: String,
        impact: Impact,
        window: &mut Window,
        cx: &mut Context<Self>,
        close: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let owner = cx.weak_entity();
        let transferring = impact.transferring;
        let detail = impact.detail();
        let external = impact.external > 0;
        let restore = self.dialog_return(window, cx);
        // A menu restores its previous focus after running the action. Let the
        // dialog remember that input target instead of the disappearing menu.
        window.defer(cx, move |window, cx| {
            let close = Rc::new(close);
            window.open_dialog(cx, move |dialog, _, _| {
                let owner = owner.clone();
                let close = close.clone();
                let cancel_focus = restore.clone();
                let cancel =
                    Button::new("cancel-close")
                        .label("取消")
                        .on_click(move |event, window, cx| {
                            window.close_dialog(cx);
                            cancel_focus(event, window, cx);
                        });
                let confirm = Button::new("close-all")
                    .danger()
                    .label(if transferring {
                        "中断并关闭"
                    } else if external {
                        "保留副本并关闭"
                    } else {
                        "全部关闭"
                    })
                    .on_click(move |_, window, cx| {
                        window.close_dialog(cx);
                        let _ = owner.update(cx, |this, cx| close(this, window, cx));
                    });
                dialog
                    .title(title.clone())
                    .on_close(restore.clone())
                    .entrance(DialogEntrance::FadeSlide)
                    .w(px(360.))
                    .close_button(false)
                    .when_some(detail.clone(), |dialog, detail| {
                        dialog.child(
                            div()
                                .id("close-impact")
                                .role(Role::Status)
                                .aria_label(detail.clone())
                                .text_sm()
                                .pb_3()
                                .child(detail),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap_2()
                            .child(cancel)
                            .child(confirm),
                    )
            });
        });
    }
}
