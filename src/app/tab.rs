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
    profile_menu::Profile,
    terminal::{Exited, Shell, Terminal},
};

pub(super) struct SessionTab {
    pub content: TabContent,
    pub custom_name: Option<SharedString>,
    pub opener: Option<EntityId>,
    identity: TabIdentity,
    connecting: Option<TabIdentity>,
}

struct TabIdentity {
    source: Option<SharedString>,
    number: usize,
}

pub(super) enum TabContent {
    Ssh(Entity<Pane>),
    Local(Entity<LocalTab>),
}

impl Workspace {
    pub(super) fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pane = self.new_pane(window, cx);
        self.insert_tab(TabContent::Ssh(pane), None, window, cx);
    }

    pub(super) fn add_local(&mut self, shell: Shell, window: &mut Window, cx: &mut Context<Self>) {
        let content = self.local_tab(shell, window, cx);
        self.insert_tab(content, None, window, cx);
    }

    fn next_identity(&self, source: Option<SharedString>) -> TabIdentity {
        // Keep the old number reserved until the replacement shell is ready.
        let number = self
            .tabs
            .iter()
            .flat_map(|tab| std::iter::once(&tab.identity).chain(&tab.connecting))
            .filter(|id| id.source == source)
            .map(|id| id.number)
            .max()
            .unwrap_or(0)
            + 1;
        TabIdentity { source, number }
    }

    pub(super) fn update_source(&mut self, pane: &Entity<Pane>, cx: &App) {
        let source = pane.read(cx).title();
        let Some(index) = self
            .tabs
            .iter()
            .position(|tab| matches!(&tab.content, TabContent::Ssh(view) if view == pane))
        else {
            return;
        };
        if self.tabs[index].identity.source == source {
            self.tabs[index].connecting = None;
            return;
        }
        let identity = self.tabs[index]
            .connecting
            .take()
            .unwrap_or_else(|| self.next_identity(source));
        if pane.read(cx).pending.is_some() {
            self.tabs[index].connecting = Some(identity);
        } else {
            self.tabs[index].identity = identity;
        }
    }

    fn insert_tab(
        &mut self,
        content: TabContent,
        after: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_tab_name(window, cx);
        self.held_tab_width = None;
        let index = after.map_or(self.tabs.len(), |i| i + 1);
        let opener = after.map(|i| self.tabs[i].id());
        let source = match &content {
            TabContent::Ssh(pane) => pane.read(cx).title(),
            TabContent::Local(tab) => Some(tab.read(cx).shell.name().into()),
        };
        let identity = self.next_identity(source);
        self.tabs.insert(
            index,
            SessionTab {
                content,
                identity,
                connecting: None,
                opener,
                custom_name: None,
            },
        );
        if after.is_some_and(|source| source < self.active) {
            self.active += 1;
        }
        self.select(index, window, cx);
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
        self.insert_tab(content, Some(index), window, cx);
    }
}

impl SessionTab {
    pub fn profile(&self, cx: &App) -> Profile {
        match &self.content {
            TabContent::Ssh(_) if self.source().is_none() => Profile::Connect,
            TabContent::Ssh(_) => Profile::Ssh,
            TabContent::Local(tab) => Profile::Local(tab.read(cx).shell),
        }
    }

    pub fn id(&self) -> EntityId {
        match &self.content {
            TabContent::Ssh(pane) => pane.entity_id(),
            TabContent::Local(tab) => tab.entity_id(),
        }
    }

    pub fn can_duplicate(&self, cx: &App) -> bool {
        match &self.content {
            TabContent::Local(_) => true,
            TabContent::Ssh(pane) => pane.read(cx).active_connection().is_some(),
        }
    }

    fn current(&self) -> &TabIdentity {
        self.connecting.as_ref().unwrap_or(&self.identity)
    }

    pub fn source(&self) -> Option<&SharedString> {
        self.current().source.as_ref()
    }

    pub fn number(&self) -> Option<usize> {
        let number = self.current().number;
        (number > 1 && self.custom_name.is_none()).then_some(number)
    }

    pub fn default_name(&self) -> SharedString {
        self.source().cloned().unwrap_or_else(|| "新建连接".into())
    }

    pub fn name(&self) -> SharedString {
        self.custom_name
            .clone()
            .unwrap_or_else(|| self.default_name())
    }

    pub fn caption(&self, cx: &App) -> SharedString {
        let name = self.name();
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
            && let Some(source) = self.source()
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
