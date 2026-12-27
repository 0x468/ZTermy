use crate::app::terminal::{Exited, Shell, Terminal};
use gpui_kit::{
    component::{ActiveTheme, button::Button, label::Label},
    prelude::FluentBuilder,
    *,
};
use tokio::runtime::Handle;
use ztermy::terminal::GridSize;

pub(in crate::app) struct LocalTab {
    pub(in crate::app) shell: Shell,
    runtime: Handle,
    pub(super) terminal: Entity<Terminal>,
    pub(super) ended: Option<String>,
}

impl LocalTab {
    pub fn new(shell: Shell, runtime: Handle, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let terminal =
            cx.new(|cx| Terminal::local(shell, &runtime, GridSize::new(80, 24), window, cx));
        crate::app::activity::forward(&terminal, cx);
        cx.subscribe(&terminal, |tab, terminal, event: &Exited, cx| {
            tab.ended = Some(event.message.clone());
            if event.opened {
                cx.emit(super::ShellEnded(terminal.clone()));
            }
            cx.notify();
        })
        .detach();
        Self {
            shell,
            runtime,
            terminal,
            ended: None,
        }
    }

    fn reopen(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.emit(crate::app::activity::Update::Reset);
        let previous = self.terminal.clone();
        *self = Self::new(self.shell, self.runtime.clone(), window, cx);
        self.terminal
            .update(cx, |term, cx| term.inherit_session(&previous, true, cx));
        window.focus(&self.focus_handle(cx), cx);
        cx.notify();
    }
}

impl Focusable for LocalTab {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.terminal.focus_handle(cx)
    }
}

impl Render for LocalTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(div().flex_1().min_h_0().child(self.terminal.clone()))
            .when_some(self.ended.clone(), |body, reason| {
                body.child(
                    div()
                        .flex()
                        .min_h(px(38.))
                        .py_1()
                        .px_3()
                        .gap_2()
                        .items_center()
                        .justify_between()
                        .border_t_1()
                        .border_color(cx.theme().border)
                        .child(
                            Label::new(reason)
                                .flex_1()
                                .min_w_0()
                                .text_color(cx.theme().muted_foreground),
                        )
                        .child(
                            Button::new("restart-shell")
                                .label("重新打开")
                                .on_click(cx.listener(Self::reopen)),
                        ),
                )
            })
    }
}
