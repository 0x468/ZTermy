use gpui_kit::{
    component::{ActiveTheme, button::Button, label::Label},
    prelude::FluentBuilder,
    *,
};
use tokio::runtime::Handle;
use ztermy::terminal::GridSize;

use super::{
    Workspace,
    pane::Pane,
    terminal::{Exited, Shell, Terminal},
};

pub(super) struct SessionTab {
    pub content: TabContent,
    pub custom_name: Option<SharedString>,
    pub opener: Option<EntityId>,
    number: usize,
}

pub(super) enum TabContent {
    Ssh(Entity<Pane>),
    Local(Entity<LocalTab>),
}

impl Workspace {
    pub(super) fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pane = self.new_pane(window, cx);
        self.append(TabContent::Ssh(pane), window, cx);
    }

    pub(super) fn add_local(&mut self, shell: Shell, window: &mut Window, cx: &mut Context<Self>) {
        let content = self.local_tab(shell, window, cx);
        self.append(content, window, cx);
    }

    fn append(&mut self, content: TabContent, window: &mut Window, cx: &mut Context<Self>) {
        self.tabs.push(SessionTab {
            content,
            opener: None,
            number: 1,
            custom_name: None,
        });
        self.select(self.tabs.len() - 1, window, cx);
    }

    fn local_tab(&self, shell: Shell, window: &mut Window, cx: &mut Context<Self>) -> TabContent {
        let tab = cx.new(|cx| LocalTab::new(shell, self.runtime.clone(), window, cx));
        cx.observe(&tab, |this, _, cx| {
            this.tab_scroll.scroll_to_item(this.active);
            cx.notify();
        })
        .detach();
        TabContent::Local(tab)
    }

    pub(super) fn duplicate(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let content = match &self.tabs[index].content {
            TabContent::Local(tab) => self.local_tab(tab.read(cx).shell, window, cx),
            TabContent::Ssh(source) => {
                let Some((login, connection)) = source.read(cx).active_connection() else {
                    return;
                };
                let (login, connection) = (login.clone(), connection.clone());
                let pane = self.new_pane(window, cx);
                pane.update(cx, |pane, cx| {
                    pane.open_terminal(login, connection, window, cx)
                });
                TabContent::Ssh(pane)
            }
        };
        self.commit_tab_name(window, cx);
        let source = self.tabs[index].source_title(cx);
        let number = self
            .tabs
            .iter()
            .filter(|tab| tab.source_title(cx) == source)
            .map(|tab| tab.number)
            .fold(1, usize::max)
            + 1;
        let opener = Some(self.tabs[index].view().entity_id());
        self.tabs.insert(
            index + 1,
            SessionTab {
                content,
                opener,
                number,
                custom_name: None,
            },
        );
        if self.active > index {
            self.active += 1;
        }
        self.select(index + 1, window, cx);
    }
}

impl SessionTab {
    pub fn can_duplicate(&self, cx: &App) -> bool {
        match &self.content {
            TabContent::Local(_) => true,
            TabContent::Ssh(pane) => pane.read(cx).active_connection().is_some(),
        }
    }

    pub fn source_title(&self, cx: &App) -> Option<SharedString> {
        match &self.content {
            TabContent::Ssh(pane) => pane.read(cx).title().map(Into::into),
            TabContent::Local(tab) => Some(tab.read(cx).shell.name().into()),
        }
    }

    pub fn number(&self) -> Option<usize> {
        (self.number > 1 && self.custom_name.is_none()).then_some(self.number)
    }

    pub fn default_name(&self, cx: &App) -> SharedString {
        self.source_title(cx).unwrap_or_else(|| "新建连接".into())
    }

    pub fn name(&self, cx: &App) -> SharedString {
        self.custom_name
            .clone()
            .unwrap_or_else(|| self.default_name(cx))
    }

    pub fn caption(&self, cx: &App) -> SharedString {
        let name = self.name(cx);
        if let TabContent::Ssh(pane) = &self.content
            && pane.read(cx).awaiting_identity()
        {
            format!("待确认 · {name}").into()
        } else {
            name
        }
    }

    pub fn numbered(&self, caption: &SharedString) -> SharedString {
        match self.number() {
            Some(number) => format!("{caption} · {number}").into(),
            None => caption.clone(),
        }
    }

    pub fn details(&self, mut text: SharedString, separator: &str, cx: &App) -> SharedString {
        if self.custom_name.is_some()
            && let Some(source) = self.source_title(cx)
        {
            text = format!("{text}{separator}{source}").into();
        }
        if let Some(reason) = self.end_reason(cx) {
            text = format!("{text}{separator}{reason}").into();
        }
        text
    }

    pub fn end_reason<'a>(&self, cx: &'a App) -> Option<&'a str> {
        match &self.content {
            TabContent::Ssh(pane) => pane.read(cx).end_reason(),
            TabContent::Local(tab) => tab.read(cx).ended.as_deref(),
        }
    }

    pub fn activate(&self, window: &mut Window, cx: &mut App) {
        match &self.content {
            TabContent::Ssh(pane) => pane.update(cx, |pane, cx| pane.select(true, window, cx)),
            TabContent::Local(tab) => window.focus(&tab.focus_handle(cx), cx),
        }
    }

    pub fn view(&self) -> AnyView {
        match &self.content {
            TabContent::Ssh(pane) => pane.clone().into(),
            TabContent::Local(tab) => tab.clone().into(),
        }
    }

    pub fn visible_terminal(&self, window: &Window, cx: &App) -> Option<Entity<Terminal>> {
        match &self.content {
            TabContent::Local(tab) => Some(tab.read(cx).terminal.clone()),
            TabContent::Ssh(pane) => pane.read(cx).visible_terminal(window),
        }
    }
}

pub(super) struct LocalTab {
    pub(super) shell: Shell,
    runtime: Handle,
    terminal: Entity<Terminal>,
    ended: Option<String>,
}

impl LocalTab {
    pub fn new(shell: Shell, runtime: Handle, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let terminal =
            cx.new(|cx| Terminal::local(shell, &runtime, GridSize::new(80, 24), window, cx));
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
        let font_size = self.terminal.read(cx).font_size;
        *self = Self::new(self.shell, self.runtime.clone(), window, cx);
        self.terminal
            .update(cx, |term, _| term.font_size = font_size);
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
