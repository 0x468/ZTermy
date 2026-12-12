pub(super) mod split;
mod status;
mod view;

use std::sync::Arc;

use gpui_kit::{
    component::{
        WindowExt,
        dialog::DialogId,
        input::{InputEvent, InputState},
    },
    *,
};
use tokio::{runtime::Handle, sync::mpsc, task::AbortHandle};
use ztermy::{
    ssh::{Connection, HostQuestion, profiles::Login},
    terminal::GridSize,
};

use super::{
    files::Files,
    form::Form,
    identity,
    landing::LandingSection,
    saved::{SavedConnections, SavedList, SavedView},
    terminal::{Exited, ImagePasteChanged, RevealPath, ShellOpened, Terminal},
};

pub(super) struct Pending {
    name: SharedString,
    cancel: FocusHandle,
    question: Option<HostQuestion>,
    abort: AbortHandle,
    _wait: Task<()>,
    identity: Option<DialogId>,
}
impl Drop for Pending {
    fn drop(&mut self) {
        self.abort.abort();
    }
}

struct Session {
    title: SharedString,
    login: Login,
    connection: Arc<Connection>,
    terminal: Entity<Terminal>,
    files: Option<Entity<Files>>,
    shell: ShellState,
}

enum ShellState {
    Opening,
    Connected,
    Ended { message: String, view: RetryView },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RetryView {
    Screen,
    Secret,
    Settings,
}

pub(super) struct Pane {
    pub(super) active: bool,
    runtime: Handle,
    session: Option<Session>,
    file_split: split::FileSplit,
    pub form: Form,
    pub(super) saved: Entity<SavedConnections>,
    pub(super) saved_list: SavedList,
    pub(super) landing_section: LandingSection,
    pub(super) saved_view: SavedView,
    pub(super) saved_row_focus: FocusHandle,
    pub pending: Option<Pending>,
    pub error: Option<String>,
}

pub(super) struct TabChanged;
impl EventEmitter<TabChanged> for Pane {}

impl Pane {
    pub fn new(
        runtime: Handle,
        saved: Entity<SavedConnections>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let form = Self::new_form(window, cx);
        let saved_list = SavedList::new(&saved, window, cx);
        Self {
            active: false,
            runtime,
            session: None,
            file_split: split::FileSplit::new(cx),
            pending: None,
            error: None,
            form,
            saved,
            saved_list,
            landing_section: LandingSection::Saved,
            saved_view: SavedView::List(None),
            saved_row_focus: cx.focus_handle(),
        }
    }

    pub(super) fn new_form(window: &mut Window, cx: &mut Context<Self>) -> Form {
        let form = Form::new(window, cx);
        for field in [&form.host, &form.port, &form.user, &form.secret, &form.key] {
            Self::listen_enter(field, window, cx);
        }
        form
    }

    pub(super) fn activate_manual_form(&mut self) {
        if self.session.is_none() && matches!(self.saved_view, SavedView::List(_)) {
            self.landing_section = LandingSection::Manual;
            self.saved_view = SavedView::List(None);
        }
    }

    fn listen_enter(field: &Entity<InputState>, window: &mut Window, cx: &mut Context<Self>) {
        cx.subscribe_in(field, window, |this, _, event, window, cx| match event {
            InputEvent::PressEnter { .. } if matches!(this.saved_view, SavedView::Edit(_)) => {
                this.save_edited(window, cx);
            }
            InputEvent::PressEnter { .. } => this.connect(window, cx),
            InputEvent::Change => {
                this.activate_manual_form();
                if this.error.take().is_some() {
                    cx.notify();
                }
            }
            _ => {}
        })
        .detach();
    }

    pub(super) fn reset_secret(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.form.secret = Form::new_secret(window, cx);
        Self::listen_enter(&self.form.secret, window, cx);
    }

    pub(super) fn title(&self) -> Option<SharedString> {
        match &self.pending {
            Some(pending) => Some(pending.name.clone()),
            None => self.session.as_ref().map(|s| s.title.clone()),
        }
    }

    pub(super) fn active_connection(&self) -> Option<(&Login, &Arc<Connection>)> {
        let session = self.session.as_ref()?;
        (!matches!(session.shell, ShellState::Ended { .. }) && !session.connection.is_closed())
            .then_some((&session.login, &session.connection))
    }

    pub(super) fn open_terminal(
        &mut self,
        login: Login,
        connection: Arc<Connection>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let initial = GridSize::new(80, 24);
        let options = login.terminal;
        let shared = connection.clone();
        let open = async move { shared.shell(initial, options).await };
        let terminal = cx
            .new(|cx| Terminal::ssh(open, connection.clone(), &self.runtime, initial, window, cx));
        self.install_session(login, connection, terminal, window, cx);
    }

    pub(super) fn awaiting_identity(&self) -> bool {
        self.pending.as_ref().is_some_and(|p| p.question.is_some())
    }

    pub(super) fn transferring(&self, cx: &App) -> bool {
        self.session
            .as_ref()
            .and_then(|session| session.files.as_ref())
            .is_some_and(|files| files.read(cx).transferring())
    }

    pub(super) fn end_reason(&self) -> Option<&str> {
        match &self.session.as_ref()?.shell {
            ShellState::Ended { message, .. } => Some(message),
            _ => None,
        }
    }

    fn retry_view(&self) -> Option<RetryView> {
        match &self.session.as_ref()?.shell {
            ShellState::Ended { view, .. } => Some(*view),
            _ => None,
        }
    }

    pub(super) fn editing_connection(&self) -> bool {
        self.retry_view() == Some(RetryView::Settings)
    }

    pub(super) fn select(&mut self, active: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.active = active;
        if active {
            if self.session.is_none() {
                self.saved.update(cx, |saved, cx| saved.refresh(cx));
            }
            self.focus_content(window, cx);
            if let Some(pending) = &mut self.pending
                && let Some(question) = pending.question.take()
            {
                pending.identity = Some(identity::confirm(question, window, cx));
                cx.emit(TabChanged);
            }
        } else if let Some(session) = &self.session {
            session
                .terminal
                .update(cx, |term, cx| term.cancel_image_paste(cx));
        }
    }

    pub(super) fn focus_content(&self, window: &mut Window, cx: &mut App) {
        if let Some(pending) = &self.pending {
            window.focus(&pending.cancel, cx);
            return;
        }
        if self.session.is_none() && self.focus_saved(window, cx) {
            return;
        }
        if self.retry_view() == Some(RetryView::Secret) {
            window.focus(&self.form.secret.focus_handle(cx), cx);
        } else if let Some(session) = &self.session
            && !self.editing_connection()
        {
            if self.file_split.open
                && let Some(files) = &session.files
                && (Self::narrow(window)
                    || (files.read(cx).editing_field()
                        && !session.terminal.read(cx).owns_focus(window, cx)))
            {
                files.update(cx, |files, cx| files.focus_content(window, cx));
            } else {
                window.focus(&session.terminal.focus_handle(cx), cx);
            }
        } else {
            window.focus(&self.form.host.focus_handle(cx), cx);
        }
    }

    pub(super) fn focus_after_login(&self, window: &mut Window, cx: &mut App) {
        if self.error.is_some()
            && (self.session.is_none() || self.editing_connection())
            && !matches!(self.saved_view, SavedView::Open(_))
        {
            window.focus(&self.form.secret.focus_handle(cx), cx);
        } else {
            self.focus_content(window, cx);
        }
    }

    pub(super) fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(pending) = self.pending.take()
            && let Some(id) = pending.identity
        {
            window.close_dialog_by_id(id, cx);
        }
        if let Some(Session {
            shell: ShellState::Ended { view, .. },
            ..
        }) = &mut self.session
        {
            *view = RetryView::Screen;
            self.error = None;
            self.reset_secret(window, cx);
        } else {
            self.dismiss_saved_prompt(window, cx);
        }
        self.focus_content(window, cx);
        cx.emit(TabChanged);
        cx.notify();
    }

    pub(super) fn connect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending.is_some() {
            return;
        }
        self.activate_manual_form();
        let secret: zeroize::Zeroizing<String> =
            self.form.secret.read(cx).text().to_string().into();
        let login = match (&self.saved_view, &self.session) {
            (SavedView::Open(login), _) => Ok(login.clone()),
            (_, Some(session)) if !self.editing_connection() => Ok(session.login.clone()),
            _ => self.form.login(!secret.is_empty(), cx),
        };
        let (login, pins) = match login
            .and_then(|login| Ok((login, self.saved.read(cx).directory()?.join("hosts"))))
        {
            Ok(fields) => fields,
            Err(error) => {
                self.error = Some(error.to_string());
                cx.notify();
                return;
            }
        };
        self.error = None;
        let credentials = login.credentials(secret);
        self.reset_secret(window, cx);
        let (ask, mut questions) = mpsc::channel::<HostQuestion>(1);
        let initial = GridSize::new(80, 24);
        let name = login.title().into();
        let endpoint = login.endpoint.clone();
        let options = login.terminal;
        let mut worker = self.runtime.spawn(async move {
            let connection = Connection::connect(&endpoint, credentials, pins, ask).await?;
            let shell = connection.shell(initial, options).await?;
            Ok::<_, anyhow::Error>((Arc::new(connection), shell))
        });
        let abort = worker.abort_handle();
        let wait = cx.spawn_in(window, async move |view, cx| {
            let result = loop {
                tokio::select! {
                    result = &mut worker => break result,
                    Some(question) = questions.recv() => {
                        if view.update_in(cx, |pane, window, cx| {
                            if let Some(pending) = &mut pane.pending {
                                if pane.active {
                                    pending.identity = Some(identity::confirm(question, window, cx));
                                } else {
                                    pending.question = Some(question);
                                    cx.emit(TabChanged);
                                }
                            }
                        }).is_err() { return; }
                    }
                }
            };
            let _ = view.update_in(cx, |pane, window, cx| {
                pane.pending = None;
                match result.map_err(anyhow::Error::from).and_then(|r| r) {
                    Ok((connection, shell)) => {
                        let terminal = cx.new(|cx| Terminal::ssh(std::future::ready(Ok(shell)), connection.clone(), &pane.runtime, initial, window, cx));
                        pane.install_session(login, connection, terminal, window, cx);
                    }
                    Err(error) => pane.error = Some(format!("{error:#}")),
                }
                if pane.active && !window.has_active_dialog(cx) {
                    pane.focus_after_login(window, cx);
                }
                cx.emit(TabChanged);
                cx.notify();
            });
        });
        self.pending = Some(Pending {
            name,
            cancel: cx.focus_handle(),
            question: None,
            abort,
            _wait: wait,
            identity: None,
        });
        if self.active {
            self.focus_content(window, cx);
        }
        cx.emit(TabChanged);
        cx.notify();
    }

    fn install_session(
        &mut self,
        login: Login,
        connection: Arc<Connection>,
        terminal: Entity<Terminal>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(previous) = &self.session {
            self.file_split.open = false;
            let font_size = previous.terminal.read(cx).font_size;
            terminal.update(cx, |term, _| term.font_size = font_size);
        }
        let files = self
            .session
            .take()
            .filter(|session| session.login.same_account(&login))
            .and_then(|session| session.files);
        if let Some(files) = &files {
            files.update(cx, |files, _| files.reconnect(connection.clone()));
        }
        cx.subscribe(&terminal, |_, _, _: &ImagePasteChanged, cx| cx.notify())
            .detach();
        cx.subscribe_in(
            &terminal,
            window,
            |pane, _, path: &RevealPath, window, cx| {
                pane.open_files(Some(&path.0), window, cx);
            },
        )
        .detach();
        cx.subscribe(&terminal, |pane, _, _: &ShellOpened, cx| {
            if let Some(session) = &mut pane.session {
                session.shell = ShellState::Connected;
                cx.notify();
            }
        })
        .detach();
        cx.subscribe(&terminal, |pane, _, event: &Exited, cx| {
            if let Some(session) = &mut pane.session {
                session.shell = ShellState::Ended {
                    message: event.0.clone(),
                    view: RetryView::Screen,
                };
                if let Some(files) = &session.files {
                    files.update(cx, |_, cx| cx.notify());
                }
                cx.emit(TabChanged);
            }
            cx.notify();
        })
        .detach();
        self.saved_view = SavedView::List(None);
        self.session = Some(Session {
            title: login.title().into(),
            login,
            connection,
            terminal,
            files,
            shell: ShellState::Opening,
        });
        if self.file_split.open {
            self.reveal_files(None, window, cx);
        }
    }
}
