mod view;

use std::time::Duration;

use gpui_kit::{
    component::{
        ActiveTheme, IconName, Sizable, WindowExt,
        button::{Button, ButtonVariants},
    },
    prelude::FluentBuilder,
    *,
};

use super::{TaskTab, Workspace};

const OPEN: Duration = Duration::from_millis(320);
const CLOSE: Duration = Duration::from_millis(150);

#[derive(Clone, Copy, PartialEq)]
enum Target {
    Panes(EntityId),
    Attention,
}

#[derive(Default)]
pub(super) struct Peek {
    target: Option<Target>,
    explicit: bool,
    inside: bool,
    delay: Option<Task<()>>,
}

impl Peek {
    pub fn active(&self) -> bool {
        self.target.is_some() || self.delay.is_some()
    }
}

impl TaskTab {
    pub fn has_peek(&self) -> bool {
        self.sessions.len() > 1 || self.unread() || self.current().activity.program().is_some()
    }
}

impl Workspace {
    pub(super) fn dismiss_peek(&mut self, cx: &mut Context<Self>) {
        if self.peek.target.is_some() {
            cx.notify();
        }
        self.peek = Peek::default();
    }

    pub(super) fn peek_key(
        &mut self,
        event: &KeyDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.peek.explicit && event.keystroke.key == "escape" {
            cx.stop_propagation();
        }
        self.dismiss_peek(cx);
    }

    fn peek_allowed(&self, window: &mut Window, cx: &mut App) -> bool {
        window.is_window_active()
            && !cx.has_active_drag()
            && self.preview_tab.is_none()
            && self.window_menu.is_none()
            && self.editing_name.is_none()
            && !window.has_active_dialog(cx)
    }

    fn show_peek(&mut self, target: Target, explicit: bool, cx: &mut Context<Self>) {
        self.peek = Peek {
            target: Some(target),
            explicit,
            ..Peek::default()
        };
        cx.notify();
    }

    pub(super) fn hover_session(
        &mut self,
        index: usize,
        entered: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.peek.explicit {
            return;
        }
        self.peek.delay = None;
        if !entered {
            self.leave_peek(cx);
            return;
        }
        if !self.tabs[index].has_peek() || !self.peek_allowed(window, cx) {
            self.dismiss_peek(cx);
            return;
        }
        let id = self.tabs[index].current().id();
        if self.peek.target.is_some() {
            self.show_peek(Target::Panes(id), false, cx);
            return;
        }
        let delay = cx.background_executor().timer(OPEN);
        self.peek.delay = Some(cx.spawn_in(window, async move |owner, cx| {
            delay.await;
            let _ = owner.update_in(cx, |this, window, cx| {
                if this.hovered_tab == Some(index)
                    && this.task_index(id) == Some(index)
                    && this.peek_allowed(window, cx)
                {
                    this.show_peek(Target::Panes(id), false, cx);
                }
            });
        }));
    }

    fn leave_peek(&mut self, cx: &mut Context<Self>) {
        if self.peek.target.is_none() || self.peek.explicit || self.peek.inside {
            return;
        }
        let delay = cx.background_executor().timer(CLOSE);
        self.peek.delay = Some(cx.spawn(async move |owner, cx| {
            delay.await;
            let _ = owner.update(cx, |this, cx| this.dismiss_peek(cx));
        }));
    }

    fn peek_hover(&mut self, inside: &bool, _: &mut Window, cx: &mut Context<Self>) {
        self.peek.inside = *inside;
        self.peek.delay = None;
        if !inside && self.hovered_tab.is_none() {
            self.leave_peek(cx);
        }
    }

    fn peek_trigger(&self, target: Target, button: Button, cx: &Context<Self>) -> Button {
        let selected = self.peek.explicit && self.peek.target == Some(target);
        button
            .ghost()
            .tab_stop(false)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                if selected {
                    this.dismiss_peek(cx);
                } else if this.peek_allowed(window, cx) {
                    this.show_peek(target, true, cx);
                }
            }))
    }

    pub(super) fn pane_trigger(
        &self,
        id: EntityId,
        title: &str,
        count: usize,
        cx: &Context<Self>,
    ) -> Button {
        self.peek_trigger(
            Target::Panes(id),
            Button::new(("pane-picker", id))
                .icon(IconName::ChevronDown)
                .xsmall()
                .accessibility_label(format!("查看 {count} 个窗格 · {title}")),
            cx,
        )
    }

    pub(super) fn attention_button(&self, cx: &Context<Self>) -> Option<Button> {
        let unread = self.tabs.iter().filter(|tab| tab.unread()).count();
        if unread == 0 && !self.tabs.iter().any(TaskTab::waiting) {
            return None;
        }
        let label = if unread == 0 {
            "待处理任务".to_owned()
        } else {
            format!("待处理任务 · {unread} 个标签页未读")
        };
        let button = Button::new("pane-attention")
            .small()
            .icon(IconName::Bell)
            .accessibility_label(label.clone())
            .tooltip(label)
            .when(unread > 0, |b| b.label(unread.to_string()));
        Some(self.peek_trigger(Target::Attention, button, cx))
    }

    pub(super) fn tab_indicator(&self, index: usize, cx: &App) -> Option<Div> {
        let task = &self.tabs[index];
        let unread = task.unread();
        let waiting = task.waiting();
        if !unread && !waiting {
            return None;
        }
        let color = if waiting {
            cx.theme().warning
        } else {
            cx.theme().primary
        };
        Some(
            div()
                .absolute()
                .right_0()
                .top_0()
                .size(px(7.))
                .rounded_full()
                .border_1()
                .border_color(color)
                .when(unread, |dot| dot.bg(color)),
        )
    }
}
