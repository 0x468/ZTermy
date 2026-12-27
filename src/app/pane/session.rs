use std::sync::Arc;

use gpui_kit::*;
use russh_sftp::protocol::SftpString;
use ztermy::{
    ssh::{Connection, profiles::Login},
    terminal::GridSize,
};

use super::{Files, Pane, RetryView, SavedView, Session, SessionState, TabChanged, Terminal};
use crate::app::activity::{self, Update};
use crate::app::terminal::{Exited, ImagePasteChanged, OpenFiles, ShellOpened};

pub(super) enum Content {
    Terminal {
        terminal: Entity<Terminal>,
        files: Option<Entity<Files>>,
    },
    Sftp {
        files: Entity<Files>,
        transfers_trigger: FocusHandle,
        _disconnect: Task<()>,
    },
}

impl Session {
    pub(super) fn terminal(&self) -> Option<&Entity<Terminal>> {
        match &self.content {
            Content::Terminal { terminal, .. } => Some(terminal),
            Content::Sftp { .. } => None,
        }
    }

    pub(super) fn files(&self) -> Option<&Entity<Files>> {
        match &self.content {
            Content::Terminal { files, .. } => files.as_ref(),
            Content::Sftp { files, .. } => Some(files),
        }
    }
}

impl Pane {
    pub(in crate::app) fn mux_login(&self) -> Option<&Login> {
        self.session.as_ref().map(|session| &session.login)
    }

    pub(in crate::app) fn rename_mux(
        &mut self,
        change: &ztermy::ssh::mux::Change,
        cx: &mut Context<Self>,
    ) {
        use ztermy::ssh::mux::Change;
        let Some(session) = &mut self.session else {
            return;
        };
        match change {
            Change::RenameSession(name) => {
                session.login.terminal.mux = Some(name.clone());
                session.title = self.purpose.title(&session.login);
            }
            Change::RenameWindow(_, name) => {
                if let Some(terminal) = session.terminal() {
                    terminal.update(cx, |view, cx| {
                        view.mux_window = Some(name.clone().into());
                        cx.notify()
                    });
                }
            }
            _ => return,
        }
        cx.emit(TabChanged);
        cx.notify();
    }

    fn imported_key(&self, login: &Login, cx: &App) -> bool {
        login.key_path().is_some()
            && (matches!(self.saved_view, SavedView::Open(_))
                || self.saved.read(cx).has_current_credentials(login))
    }

    pub(in crate::app) fn open_terminal(
        &mut self,
        login: Login,
        connection: Arc<Connection>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let initial = GridSize::new(80, 24);
        let options = login.terminal.clone();
        let shared = connection.clone();
        let open = async move { shared.shell(initial, options).await };
        let terminal = cx.new(|cx| {
            Terminal::ssh(
                open,
                &login.endpoint.host,
                connection.clone(),
                &self.runtime,
                initial,
                window,
                cx,
            )
        });
        self.install_terminal(login, connection, terminal, window, cx);
    }

    pub(in crate::app) fn install_terminal(
        &mut self,
        login: Login,
        connection: Arc<Connection>,
        terminal: Entity<Terminal>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(previous) = self.session.as_ref().and_then(Session::terminal) {
            self.files_open = false;
            let same_host = self
                .session
                .as_ref()
                .is_some_and(|old| old.login.endpoint == login.endpoint);
            terminal.update(cx, |term, cx| term.inherit_session(previous, same_host, cx));
        }
        cx.emit(Update::Reset);
        activity::forward(&terminal, cx);
        let files = self.restore_files(&login, &connection, cx);
        cx.subscribe(&terminal, |_, _, _: &ImagePasteChanged, cx| cx.notify())
            .detach();
        cx.subscribe_in(
            &terminal,
            window,
            |pane, _, path: &OpenFiles, window, cx| {
                pane.open_files(path.0.as_ref(), window, cx);
            },
        )
        .detach();
        cx.subscribe(&terminal, |pane, _, _: &ShellOpened, cx| {
            if let Some(session) = &mut pane.session {
                session.state = SessionState::Connected;
                cx.notify();
            }
        })
        .detach();
        cx.subscribe(&terminal, |pane, terminal, event: &Exited, cx| {
            pane.ended(event.message.clone(), cx);
            if event.opened {
                cx.emit(crate::app::tab::ShellEnded(terminal.clone()));
            }
        })
        .detach();
        self.restoring = None;
        self.session = Some(Session {
            title: self.purpose.title(&login),
            imported_key: self.imported_key(&login, cx),
            login,
            connection,
            forwards: None,
            content: Content::Terminal { terminal, files },
            state: SessionState::Opening,
        });
        self.saved_view = SavedView::List;
        if self.files_open {
            self.reveal_files(None, window, cx);
        }
    }

    pub(in crate::app) fn open_sftp(
        &mut self,
        login: Login,
        connection: Arc<Connection>,
        path: SftpString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.emit(Update::Reset);
        let files = self
            .restore_files(&login, &connection, cx)
            .unwrap_or_else(|| {
                let files = cx.new(|cx| {
                    let mut files =
                        Files::new(connection.clone(), self.runtime.clone(), window, cx);
                    files.track_transfers(self.transfers.clone(), login.title().into(), cx);
                    files.standalone(path, window, cx);
                    files
                });
                activity::forward(&files, cx);
                files
            });
        files.update(cx, |files, cx| files.reveal(window, cx));
        let driver = connection.clone();
        let disconnect = cx.spawn(async move |view, cx| {
            driver.closed().await;
            let _ = view.update(cx, |pane, cx| {
                cx.emit(Update::Closed { failed: true });
                pane.ended("连接已断开".into(), cx)
            });
        });
        self.restoring = None;
        self.session = Some(Session {
            title: self.purpose.title(&login),
            imported_key: self.imported_key(&login, cx),
            login,
            connection,
            forwards: None,
            content: Content::Sftp {
                files,
                transfers_trigger: cx.focus_handle(),
                _disconnect: disconnect,
            },
            state: SessionState::Connected,
        });
        self.saved_view = SavedView::List;
    }

    fn restore_files(
        &self,
        login: &Login,
        connection: &Arc<Connection>,
        cx: &mut App,
    ) -> Option<Entity<Files>> {
        let previous = self
            .session
            .as_ref()
            .filter(|s| s.login.same_account(login))?;
        let files = previous.files()?.clone();
        files.update(cx, |files, _| files.reconnect(connection.clone()));
        Some(files)
    }

    fn ended(&mut self, message: String, cx: &mut Context<Self>) {
        if let Some(session) = &mut self.session {
            if let Some(panel) = session.forwards.take() {
                panel.update(cx, |panel, cx| panel.shutdown(cx));
            }
            session.state = SessionState::Ended {
                message,
                view: RetryView::Screen,
            };
            if let Some(files) = session.files() {
                files.update(cx, |files, cx| files.disconnect(cx));
            }
            cx.emit(TabChanged);
            cx.notify();
        }
    }
}
