use gpui_kit::{
    component::{ActiveTheme, button::Button, label::Label},
    prelude::FluentBuilder,
    *,
};
use tokio::runtime::Handle;
use ztermy::terminal::GridSize;

use super::{
    pane::Pane,
    terminal::{Exited, Shell, Terminal},
};

pub(super) enum SessionTab {
    Ssh(Entity<Pane>),
    Local(Entity<LocalTab>),
}

impl SessionTab {
    pub fn title(&self, cx: &App) -> String {
        match self {
            Self::Ssh(pane) => pane.read(cx).title(),
            Self::Local(tab) => tab.read(cx).shell.name().into(),
        }
    }

    pub fn activate(&self, window: &mut Window, cx: &mut App) {
        match self {
            Self::Ssh(pane) => pane.update(cx, |pane, cx| pane.select(true, window, cx)),
            Self::Local(tab) => window.focus(&tab.focus_handle(cx), cx),
        }
    }

    pub fn view(&self) -> AnyView {
        match self {
            Self::Ssh(pane) => pane.clone().into(),
            Self::Local(tab) => tab.clone().into(),
        }
    }

    pub fn visible_terminal(&self, window: &Window, cx: &App) -> Option<Entity<Terminal>> {
        match self {
            Self::Local(tab) => Some(tab.read(cx).terminal.clone()),
            Self::Ssh(pane) => pane.read(cx).visible_terminal(window),
        }
    }
}

pub(super) struct LocalTab {
    shell: Shell,
    runtime: Handle,
    terminal: Entity<Terminal>,
    ended: Option<String>,
}

impl LocalTab {
    pub fn new(shell: Shell, runtime: Handle, cx: &mut Context<Self>) -> Self {
        let terminal = cx.new(|cx| Terminal::local(shell, &runtime, GridSize::new(80, 24), cx));
        cx.subscribe(&terminal, |tab, _, event: &Exited, cx| {
            tab.ended = Some(event.0.clone());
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
        *self = Self::new(self.shell, self.runtime.clone(), cx);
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
