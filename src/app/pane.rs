mod connect;
mod forward;
mod session;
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
use tokio::{runtime::Handle, task::AbortHandle};
use ztermy::ssh::{Connection, HostQuestion, profiles::Login};

use session::Content;

use super::{
    files::{Files, OpenSftp, TransferCenter},
    form::Form,
    identity,
    landing::LandingSection,
    saved::{SavedConnections, SavedList, SavedView},
    terminal::Terminal,
};

pub(super) struct Pending {
    title: SharedString,
    connection_name: String,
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
    imported_key: bool,
    connection: Arc<Connection>,
    forwards: Option<Entity<forward::Forwards>>,
    content: Content,
    state: SessionState,
}

enum SessionState {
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

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Purpose {
    Terminal,
    Sftp,
}

impl Purpose {
    pub(super) fn labels(
        self,
        login: &Login,
        title: SharedString,
        window: Option<&str>,
    ) -> (Option<SharedString>, Option<SharedString>) {
        if self == Self::Terminal
            && let Some(mux) = &login.terminal.mux
        {
            if let Some(window) = window {
                return (
                    Some(format!("{window} · {title}").into()),
                    Some(format!("{window} · {mux}").into()),
                );
            }
            if !login.name.is_empty() {
                return (Some(title), Some(format!("{mux} · {}", login.name).into()));
            }
        }
        (
            Some(title),
            (!login.name.is_empty()).then(|| login.name.clone().into()),
        )
    }

    pub(super) fn title(self, login: &Login) -> SharedString {
        match self {
            Self::Terminal => match &login.terminal.mux {
                Some(name) => format!("{name} · {}", login.title()).into(),
                None => login.title().into(),
            },
            Self::Sftp => format!("SFTP · {}", login.title()).into(),
        }
    }
}

pub(super) struct Pane {
    pub(super) purpose: Purpose,
    pub(super) active: bool,
    pub(super) resume_terminal: bool,
    runtime: Handle,
    session: Option<Session>,
    pub(super) restoring: Option<Box<super::history::Remote>>,
    pub(super) files_open: bool,
    transfers: Entity<TransferCenter>,
    pub form: Form,
    pub(super) saved: Entity<SavedConnections>,
    pub(super) saved_list: SavedList,
    pub(super) landing_section: LandingSection,
    pub(super) saved_view: SavedView,
    pub(super) prompt_focus: FocusHandle,
    pub pending: Option<Pending>,
    pub error: Option<String>,
}

pub(super) struct TabChanged;
impl EventEmitter<TabChanged> for Pane {}
impl EventEmitter<OpenSftp> for Pane {}

impl Pane {
    pub fn new(
        purpose: Purpose,
        runtime: Handle,
        saved: Entity<SavedConnections>,
        transfers: Entity<TransferCenter>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let form = Self::new_form(window, cx);
        let saved_list = SavedList::new(&saved, window, cx);
        Self {
            active: false,
            resume_terminal: false,
            purpose,
            runtime,
            session: None,
            restoring: None,
            files_open: false,
            transfers,
            pending: None,
            error: None,
            form,
            saved,
            saved_list,
            landing_section: LandingSection::Saved,
            saved_view: SavedView::List,
            prompt_focus: cx.focus_handle(),
        }
    }

    pub(super) fn movable(&self, cx: &App) -> bool {
        self.pending.is_none()
            && !(matches!(self.saved_view, SavedView::Edit(_)) && self.saved_busy(cx))
    }

    pub(super) fn move_to_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.form.move_to_window(window, cx);
        match &self.session {
            Some(session) => {
                if let Some(panel) = &session.forwards {
                    panel.update(cx, |panel, cx| panel.move_to_window(window, cx));
                }
            }
            None => self.saved_list.move_to_window(window, cx),
        }
        if let SavedView::Edit(edit) = &self.saved_view {
            edit.draft.move_to_window(window, cx);
        }
    }

    pub(super) fn new_form(window: &mut Window, cx: &mut Context<Self>) -> Form {
        let form = Form::new(window, cx);
        for field in form.fields() {
            Self::listen_enter(field, window, cx);
        }
        form
    }

    pub(super) fn activate_manual_form(&mut self) {
        if self.session.is_none() && matches!(self.saved_view, SavedView::List) {
            self.landing_section = LandingSection::Manual;
            self.saved_list.clear_selection();
        }
    }

    fn listen_enter(field: &Entity<InputState>, window: &mut Window, cx: &mut Context<Self>) {
        cx.subscribe_in(
            field,
            window,
            |this, field, event, window, cx| match event {
                InputEvent::PressEnter { .. } if matches!(this.saved_view, SavedView::Edit(_)) => {
                    this.save_form(window, cx);
                }
                InputEvent::PressEnter { .. } => {
                    if !this.advance_login(field, window, cx) {
                        this.connect(window, cx);
                    }
                }
                InputEvent::Change => {
                    this.activate_manual_form();
                    let form = &this.form;
                    if [&form.host, &form.port, &form.user].contains(&field)
                        && form.secret.read(cx).text().len() != 0
                    {
                        form.secret
                            .update(cx, |input, cx| input.set_value("", window, cx));
                    }
                    if this.error.take().is_some() || field == &form.mux {
                        cx.notify();
                    }
                }
                _ => {}
            },
        )
        .detach();
    }

    pub(super) fn reset_secret(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.form.secret = Form::new_secret(window, cx);
        Self::listen_enter(&self.form.secret, window, cx);
    }

    pub(super) fn tab_labels(&self, cx: &App) -> (Option<SharedString>, Option<SharedString>) {
        if let Some(pending) = &self.pending {
            (
                Some(pending.title.clone()),
                (!pending.connection_name.is_empty())
                    .then(|| pending.connection_name.clone().into()),
            )
        } else if let Some(session) = &self.session {
            let window = session
                .terminal()
                .and_then(|t| t.read(cx).mux_window.as_deref());
            self.purpose
                .labels(&session.login, session.title.clone(), window)
        } else {
            let source = (self.purpose == Purpose::Sftp).then(|| "SFTP 连接".into());
            (source, None)
        }
    }

    pub(super) fn session_login(&self) -> Option<&Login> {
        self.session.as_ref().map(|session| &session.login)
    }

    pub(super) fn connection_for(&self, purpose: Purpose) -> Option<(&Login, &Arc<Connection>)> {
        let session = self.session.as_ref()?;
        // An exited shell can still have a live SFTP sidebar.
        let available = match purpose {
            Purpose::Sftp => true,
            Purpose::Terminal => {
                session.terminal().is_some() && !matches!(session.state, SessionState::Ended { .. })
            }
        };
        (available && !session.connection.is_closed())
            .then_some((&session.login, &session.connection))
    }

    pub(super) fn awaiting_identity(&self) -> bool {
        self.pending.as_ref().is_some_and(|p| p.question.is_some())
    }

    pub(super) fn external_count(&self, cx: &App) -> usize {
        self.session
            .as_ref()
            .and_then(Session::files)
            .map_or(0, |files| files.read(cx).external_count())
    }

    pub(super) fn transferring(&self, cx: &App) -> bool {
        self.session
            .as_ref()
            .and_then(Session::files)
            .is_some_and(|files| files.read(cx).transferring())
    }

    pub(super) fn end_reason(&self) -> Option<&str> {
        match &self.session.as_ref()?.state {
            SessionState::Ended { message, .. } => Some(message),
            _ => None,
        }
    }

    fn retry_view(&self) -> Option<RetryView> {
        match &self.session.as_ref()?.state {
            SessionState::Ended { view, .. } => Some(*view),
            _ => None,
        }
    }

    pub(super) fn is_login_form(&self) -> bool {
        self.session.is_none()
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
                && !window.has_active_dialog(cx)
                && let Some(question) = pending.question.take()
            {
                pending.identity = Some(identity::confirm(question, window, cx));
                cx.emit(TabChanged);
            }
        } else if let Some(terminal) = self.session.as_ref().and_then(Session::terminal) {
            terminal.update(cx, |term, cx| term.cancel_image_paste(cx));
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
            match &session.content {
                Content::Sftp { files, .. } => {
                    files.update(cx, |files, cx| files.resume_workspace(window, cx))
                }
                Content::Terminal { terminal, files } => {
                    if self.files_open
                        && let Some(files) = files
                        && (Self::narrow(window)
                            || (!self.resume_terminal
                                && files.read(cx).editing_field()
                                && !terminal.read(cx).owns_focus(window, cx)))
                    {
                        files.update(cx, |files, cx| files.focus_content(window, cx));
                    } else {
                        window.focus(&terminal.focus_handle(cx), cx);
                    }
                }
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
            state: SessionState::Ended { view, .. },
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
}
