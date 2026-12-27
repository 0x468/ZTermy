mod bindings;
mod label;
mod local;
mod mux;
pub(super) use mux::MuxReady;
mod restore;
use gpui_kit::*;
use local::LocalTab;
use ztermy::ssh::profiles::Login;

use super::{
    TaskTab, Workspace,
    history::Offline,
    pane::{Pane, Purpose},
    profile_menu::Profile,
    saved::{HostAction, OpenHost},
    terminal::{Shell, Terminal},
};

pub(super) struct SessionTab {
    pub content: TabContent,
    pub activity: super::activity::Activity,
    pub custom_name: Option<SharedString>,
    connection_name: Option<SharedString>,
    opener: Option<Opener>,
    pub focus: FocusHandle,
    _bindings: Vec<Subscription>,
    identity: TabIdentity,
    connecting: Option<TabIdentity>,
}

#[derive(Clone, Copy)]
enum Opener {
    Session(EntityId),
    LoginForm(EntityId),
}

struct TabIdentity {
    source: Option<SharedString>,
    number: usize,
}

pub(super) enum TabContent {
    Ssh(Entity<Pane>),
    Local(Entity<LocalTab>),
    Offline(Entity<Offline>),
}

pub(super) struct ShellEnded(pub Entity<Terminal>);
impl EventEmitter<ShellEnded> for LocalTab {}
impl EventEmitter<super::activity::Update> for LocalTab {}
impl EventEmitter<ShellEnded> for Pane {}

fn independent_terminal_login(source: &Login) -> Login {
    let mut login = source.clone();
    login.terminal.mux = None;
    login
}

impl Workspace {
    pub(super) fn new_pane(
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
        open: &OpenHost,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let purpose = match open.1 {
            HostAction::Connect(purpose) => purpose,
            HostAction::Edit => Purpose::Terminal,
        };
        let pane = self.new_pane(purpose, window, cx);
        self.insert_tab(TabContent::Ssh(pane.clone()), Some(self.active), window, cx);
        pane.update(cx, |pane, cx| {
            pane.choose_saved(&open.0, matches!(open.1, HostAction::Edit), window, cx)
        });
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

    pub(super) fn pane_changed(&mut self, pane: &Entity<Pane>, window: &Window, cx: &App) {
        let (source, connection_name) = pane.read(cx).tab_labels(cx);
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
        session.connection_name = connection_name;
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
        let opener = match (opener, &content) {
            (Some(id), _) => Some(Opener::Session(id)),
            (None, TabContent::Ssh(_)) => self
                .tabs
                .get(self.active)
                .map(|task| Opener::LoginForm(task.current().id())),
            (None, TabContent::Local(_) | TabContent::Offline(_)) => None,
        };
        SessionTab::new(
            content,
            opener,
            |source| self.next_identity(source),
            window,
            cx,
        )
    }

    fn local_tab(&self, shell: Shell, window: &mut Window, cx: &mut Context<Self>) -> TabContent {
        TabContent::Local(
            cx.new(|cx| LocalTab::new(shell, self.shared.runtime.clone(), window, cx)),
        )
    }

    pub(super) fn duplicate(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.create_mux_pane(index, None, window, cx) {
            return;
        }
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
            TabContent::Offline(_) => return None,
            TabContent::Local(tab) => self.local_tab(tab.read(cx).shell, window, cx),
            TabContent::Ssh(source) => {
                let (login, connection) = source.read(cx).connection_for(Purpose::Terminal)?;
                let login = independent_terminal_login(login);
                let connection = connection.clone();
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
    pub fn opener(&self, cx: &App) -> Option<EntityId> {
        match self.opener? {
            Opener::Session(id) => Some(id),
            Opener::LoginForm(id) => self.ssh()?.read(cx).is_login_form().then_some(id),
        }
    }

    pub fn ssh(&self) -> Option<&Entity<Pane>> {
        match &self.content {
            TabContent::Ssh(pane) => Some(pane),
            TabContent::Local(_) | TabContent::Offline(_) => None,
        }
    }

    pub fn ready(&self, cx: &App) -> bool {
        match &self.content {
            TabContent::Offline(page) => !matches!(page.read(cx).profile(), Profile::Sftp),
            TabContent::Local(_) => true,
            TabContent::Ssh(pane) => {
                pane.read(cx).has_terminal() && !pane.read(cx).editing_connection()
            }
        }
    }

    pub fn external_count(&self, cx: &App) -> usize {
        self.ssh()
            .map_or(0, |pane| pane.read(cx).external_count(cx))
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
            TabContent::Offline(page) => page.read(cx).profile(),
        }
    }

    pub fn id(&self) -> EntityId {
        match &self.content {
            TabContent::Ssh(pane) => pane.entity_id(),
            TabContent::Local(tab) => tab.entity_id(),
            TabContent::Offline(page) => page.entity_id(),
        }
    }

    pub fn can_duplicate(&self, cx: &App) -> bool {
        match &self.content {
            TabContent::Offline(_) => false,
            TabContent::Local(_) => true,
            TabContent::Ssh(pane) => pane.read(cx).connection_for(Purpose::Terminal).is_some(),
        }
    }

    pub fn is_offline(&self) -> bool {
        matches!(self.content, TabContent::Offline(_))
    }

    pub fn end_reason<'a>(&self, cx: &'a App) -> Option<&'a str> {
        match &self.content {
            TabContent::Ssh(pane) => pane.read(cx).end_reason(),
            TabContent::Local(tab) => tab.read(cx).ended.as_deref(),
            TabContent::Offline(page) => Some(page.read(cx).state()),
        }
    }

    pub fn activate(&self, window: &mut Window, cx: &mut App) {
        match &self.content {
            TabContent::Ssh(pane) => pane.update(cx, |pane, cx| pane.select(true, window, cx)),
            TabContent::Local(tab) => window.focus(&tab.focus_handle(cx), cx),
            TabContent::Offline(page) => window.focus(&page.read(cx).focus.clone(), cx),
        }
    }

    pub fn view(&self, window: &Window, cx: &App) -> AnyElement {
        match &self.content {
            TabContent::Ssh(pane) => pane.clone().into_any_element(),
            TabContent::Local(tab) => tab.clone().into_any_element(),
            TabContent::Offline(page) => Offline::view(page, self, window, cx).into_any_element(),
        }
    }

    pub fn terminal_view(&self, cx: &App) -> Option<Entity<Terminal>> {
        match &self.content {
            TabContent::Local(tab) => Some(tab.read(cx).terminal.clone()),
            TabContent::Offline(_) => None,
            TabContent::Ssh(pane) => pane.read(cx).terminal_view(),
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_split_or_duplicate_gets_an_independent_shell_with_the_same_terminal_settings() {
        let mut source = crate::app::saved::test_account("ops");
        source.terminal.utf8_locale = true;
        source.terminal.mux = Some("build".parse().unwrap());
        let next = super::independent_terminal_login(&source);
        assert!(next.terminal.mux.is_none());
        assert!(next.terminal.utf8_locale);
        assert_eq!(next.endpoint, source.endpoint);
    }
}
