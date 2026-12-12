mod bindings;
mod local;
use gpui_kit::*;
use local::LocalTab;

use super::{
    TaskTab, Workspace,
    pane::{Pane, Purpose},
    profile_menu::Profile,
    terminal::{Shell, Terminal},
};

pub(super) struct SessionTab {
    pub content: TabContent,
    pub custom_name: Option<SharedString>,
    pub opener: Option<EntityId>,
    pub focus: FocusHandle,
    _bindings: Vec<Subscription>,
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
    fn new_pane(
        &self,
        purpose: Purpose,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<Pane> {
        cx.new(|cx| {
            Pane::new(
                purpose,
                self.shared.runtime.clone(),
                self.shared.saved.clone(),
                self.shared.transfers.clone(),
                window,
                cx,
            )
        })
    }

    pub(super) fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pane = self.new_pane(Purpose::Terminal, window, cx);
        self.insert_tab(TabContent::Ssh(pane), None, window, cx);
    }

    pub(super) fn open_host(
        &mut self,
        open: &super::saved::OpenHost,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pane = self.new_pane(open.1, window, cx);
        self.insert_tab(TabContent::Ssh(pane.clone()), Some(self.active), window, cx);
        pane.update(cx, |pane, cx| pane.choose_saved(&open.0, false, window, cx));
    }

    pub(super) fn add_sftp(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pane = self.new_pane(Purpose::Sftp, window, cx);
        self.insert_tab(TabContent::Ssh(pane), None, window, cx);
    }

    pub(super) fn open_sftp(
        &mut self,
        source: &Entity<Pane>,
        path: russh_sftp::protocol::SftpString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((login, connection)) = source.read(cx).connection_for(Purpose::Sftp) else {
            return;
        };
        let (login, connection) = (login.clone(), connection.clone());
        let pane = self.new_pane(Purpose::Sftp, window, cx);
        pane.update(cx, |pane, cx| {
            pane.open_sftp(login, connection, path, window, cx)
        });
        self.insert_tab(TabContent::Ssh(pane), Some(self.active), window, cx);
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
            .flat_map(|tab| &tab.sessions)
            .flat_map(|tab| std::iter::once(&tab.identity).chain(&tab.connecting))
            .filter(|id| id.source == source)
            .map(|id| id.number)
            .max()
            .unwrap_or(0)
            + 1;
        TabIdentity { source, number }
    }

    pub(super) fn pane_changed(&mut self, pane: &Entity<Pane>, window: &Window, cx: &App) {
        let source = pane.read(cx).title();
        let Some(index) = self.task_index(pane.entity_id()) else {
            return;
        };
        let group = &mut self.tabs[index];
        let pos = group.position(pane.entity_id());
        // A background connection can finish after the window crossed a breakpoint.
        // Its last rendered file visibility is not a change to the task's layout.
        if index == self.active && pos == group.focused && pane.read(cx).has_terminal() {
            group.sync_files(pane.read(cx).files_open, window);
        }
        let session = &mut group.sessions[pos];
        if session.identity.source == source {
            session.connecting = None;
            return;
        }
        let identity = session
            .connecting
            .take()
            .unwrap_or_else(|| self.next_identity(source));
        let session = &mut self.tabs[index].sessions[pos];
        if pane.read(cx).pending.is_some() {
            session.connecting = Some(identity);
        } else {
            session.identity = identity;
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
        self.hold_tab_slots = false;
        let index = after.map_or(self.tabs.len(), |i| i + 1);
        let opener = after.map(|i| self.tabs[i].current().id());
        let session = self.session(content, opener, window, cx);
        self.tabs
            .insert(index, TaskTab::new(session, self.shared.defaults.get()));
        if after.is_some_and(|source| source < self.active) {
            self.active += 1;
        }
        self.select(index, window, cx);
    }

    pub(super) fn session(
        &self,
        content: TabContent,
        opener: Option<EntityId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> SessionTab {
        let source = match &content {
            TabContent::Ssh(pane) => pane.read(cx).title(),
            TabContent::Local(tab) => Some(tab.read(cx).shell.name().into()),
        };
        let focus = cx.focus_handle();
        let bindings = content.bind(&focus, window, cx);
        SessionTab {
            content,
            focus,
            _bindings: bindings,
            identity: self.next_identity(source),
            connecting: None,
            opener,
            custom_name: None,
        }
    }

    fn local_tab(&self, shell: Shell, window: &mut Window, cx: &mut Context<Self>) -> TabContent {
        TabContent::Local(
            cx.new(|cx| LocalTab::new(shell, self.shared.runtime.clone(), window, cx)),
        )
    }

    pub(super) fn duplicate(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(content) = self.another_terminal(index, window, cx) {
            self.insert_tab(content, Some(index), window, cx);
        }
    }

    pub(super) fn another_terminal(
        &self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<TabContent> {
        Some(match &self.tabs[index].current().content {
            TabContent::Local(tab) => self.local_tab(tab.read(cx).shell, window, cx),
            TabContent::Ssh(source) => {
                let (login, connection) = source.read(cx).connection_for(Purpose::Terminal)?;
                let (login, connection) = (login.clone(), connection.clone());
                let pane = self.new_pane(Purpose::Terminal, window, cx);
                pane.update(cx, |pane, cx| {
                    pane.open_terminal(login, connection, window, cx)
                });
                TabContent::Ssh(pane)
            }
        })
    }
}

impl SessionTab {
    pub fn ssh(&self) -> Option<&Entity<Pane>> {
        match &self.content {
            TabContent::Ssh(pane) => Some(pane),
            TabContent::Local(_) => None,
        }
    }

    pub fn ready(&self, cx: &App) -> bool {
        self.ssh()
            .is_none_or(|pane| pane.read(cx).has_terminal() && !pane.read(cx).editing_connection())
    }

    pub fn transferring(&self, cx: &App) -> bool {
        self.ssh()
            .is_some_and(|pane| pane.read(cx).transferring(cx))
    }

    pub fn deactivate(&self, window: &mut Window, cx: &mut App) {
        if let Some(pane) = self.ssh() {
            pane.update(cx, |pane, cx| pane.select(false, window, cx));
        }
    }

    pub fn profile(&self, cx: &App) -> Profile {
        match &self.content {
            TabContent::Ssh(pane) if pane.read(cx).purpose == Purpose::Sftp => Profile::Sftp,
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
            TabContent::Ssh(pane) => pane.read(cx).connection_for(Purpose::Terminal).is_some(),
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

    pub fn terminal_view(&self, cx: &App) -> Option<Entity<Terminal>> {
        match &self.content {
            TabContent::Local(tab) => Some(tab.read(cx).terminal.clone()),
            TabContent::Ssh(pane) => pane.read(cx).terminal_view(),
        }
    }
}
