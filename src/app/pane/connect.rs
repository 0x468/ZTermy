use std::sync::Arc;

use gpui_kit::{
    component::{WindowExt, dialog::DialogId},
    *,
};
use tokio::sync::{mpsc, oneshot};
use ztermy::{
    ssh::{
        Connection, HostQuestion,
        mux::{Occupied, Request, SessionName},
        profiles::Login,
    },
    terminal::GridSize,
};

use super::{
    Pane, Pending, Purpose, RetryView, SavedView, Session, SessionState, TabChanged, Terminal,
    identity,
};

pub(super) enum Question {
    Host(HostQuestion),
    TakeOver(SessionName, usize, oneshot::Sender<()>),
}

impl Question {
    async fn takeover(error: anyhow::Error, prompt: mpsc::Sender<Self>) -> anyhow::Result<Request> {
        let occupied = error.downcast::<Occupied>()?;
        let (answer, decision) = oneshot::channel();
        let info = &occupied.session;
        let question = Self::TakeOver(info.name.clone(), info.attached, answer);
        if prompt.send(question).await.is_err() || decision.await.is_err() {
            return Err(occupied.into());
        }
        Ok(Request::TakeOver(occupied))
    }

    pub(super) fn show(self, window: &mut Window, cx: &mut App) -> DialogId {
        match self {
            Self::Host(host) => identity::confirm(host, window, cx),
            Self::TakeOver(name, clients, answer) => {
                crate::app::mux_manager::confirm_takeover(name, clients, window, cx, move |_| {
                    let _ = answer.send(());
                })
            }
        }
    }
}

impl Pane {
    fn retry_mux(&self, login: &Login, cx: &App) -> Option<Request> {
        let name = login.terminal.mux.as_ref()?;
        let previous = self.session.as_ref()?;
        if !previous.login.same_account(login) || previous.login.terminal.mux.as_ref() != Some(name)
        {
            return None;
        }
        let last = self.mux_endpoint(cx)?;
        last.is_closed()
            .then(|| Request::Reconnect(name.clone(), last.identity, last.client))
    }

    pub(in crate::app) fn connect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending.is_some() {
            return;
        }
        if let SavedView::Open(login) = &self.saved_view
            && !self.saved.read(cx).has_current_credentials(login)
        {
            self.cancel(window, cx);
            return;
        }
        if (self.session.is_none() || self.editing_connection())
            && matches!(self.saved_view, SavedView::List)
            && self.resolve_typed_address(window, cx)
        {
            return;
        }
        self.activate_manual_form();
        let secret: zeroize::Zeroizing<String> =
            self.form.secret.read(cx).text().to_string().into();
        let login = match (&self.saved_view, &self.session) {
            (SavedView::Open(login), _) => Ok(login.clone()),
            (_, Some(session)) if !self.editing_connection() => {
                Ok(self.saved.read(cx).retry_login(&session.login))
            }
            _ => self.form.login(!secret.is_empty(), self.purpose, cx),
        };
        let (login, pins) = match login.and_then(|login| {
            if let Some(session) = &self.session
                && self.transferring(cx)
                && !session.login.same_account(&login)
            {
                anyhow::bail!("请先完成或取消文件传输，再更换连接");
            }
            Ok((login, self.saved.read(cx).directory()?.join("hosts")))
        }) {
            Ok(fields) => fields,
            Err(error) => {
                self.error = Some(error.to_string());
                cx.notify();
                return;
            }
        };
        self.error = None;
        self.reset_secret(window, cx);
        let (ask, mut questions) = mpsc::channel::<HostQuestion>(1);
        let (ask_mux, mut mux_questions) = mpsc::channel(1);
        let initial = GridSize::new(80, 24);
        let title = self.purpose.title(&login);
        let connection_name = login.name.clone();
        let purpose = self.purpose;
        let retry = self.retry_mux(&login, cx);
        let restore = self
            .restoring
            .as_deref()
            .and_then(|remote| remote.resume_target(&login));
        let (check, previous) =
            if matches!(self.saved_view, SavedView::Open(_)) || login.protected.is_some() {
                let check = self
                    .saved
                    .update(cx, |saved, cx| saved.verify_login(&login, cx));
                (Some(check), None)
            } else {
                let previous = self
                    .saved
                    .read(cx)
                    .account(&login)
                    .and_then(|old| old.protected.clone());
                (None, previous)
            };
        let mut worker = self.runtime.spawn(async move {
            if let Some(current) = check
                && !current.await?
            {
                return Ok(None);
            }
            let (mut login, credentials) = tokio::task::spawn_blocking(move || {
                let mut login = login;
                login
                    .prepare(secret, previous.as_ref())
                    .map(|credentials| (login, credentials))
            })
            .await??;
            let connection = Connection::connect(&login.endpoint, credentials, pins, ask).await?;
            let shell = match purpose {
                Purpose::Terminal => {
                    let result = match (restore, retry) {
                        (Some(target), _) => target.attach(&connection, &mut login, initial).await,
                        (_, Some(request)) => {
                            connection
                                .open_mux(initial, login.terminal.clone(), request)
                                .await
                        }
                        _ => connection.shell(initial, login.terminal.clone()).await,
                    };
                    Some(match result {
                        Ok(shell) => shell,
                        Err(error) => {
                            let request = Question::takeover(error, ask_mux).await?;
                            connection
                                .open_mux(initial, login.terminal.clone(), request)
                                .await?
                        }
                    })
                }
                Purpose::Sftp => None,
            };
            Ok::<_, anyhow::Error>(Some((login, Arc::new(connection), shell)))
        });
        let abort = worker.abort_handle();
        let wait = cx.spawn_in(window, async move |view, cx| {
            let result = loop {
                let question = tokio::select! {
                    result = &mut worker => break result,
                    Some(host) = questions.recv() => Question::Host(host),
                    Some(question) = mux_questions.recv() => question,
                };
                if view
                    .update_in(cx, |pane, window, cx| {
                        if let Some(pending) = &mut pane.pending {
                            if pane.active {
                                pending.dialog = Some(question.show(window, cx));
                            } else {
                                pending.question = Some(question);
                                cx.emit(TabChanged);
                            }
                        }
                    })
                    .is_err()
                {
                    return;
                }
            };
            let _ = view.update_in(cx, |pane, window, cx| {
                pane.pending = None;
                match result.map_err(anyhow::Error::from).and_then(|r| r) {
                    Ok(Some((login, connection, shell))) => {
                        pane.saved.update(cx, |saved, cx| saved.visited(&login, cx));
                        if let Some(shell) = shell {
                            if shell.control.is_some() {
                                let parts = crate::app::terminal::mux::start(
                                    shell,
                                    login.endpoint.host.clone(),
                                    &pane.runtime,
                                );
                                cx.emit(crate::app::tab::MuxReady::new(login, connection, parts));
                                return;
                            }
                            let terminal = cx.new(|cx| {
                                Terminal::ssh(
                                    std::future::ready(Ok(shell)),
                                    &login.endpoint.host,
                                    connection.clone(),
                                    &pane.runtime,
                                    initial,
                                    window,
                                    cx,
                                )
                            });
                            pane.install_terminal(login, connection, terminal, window, cx);
                        } else {
                            pane.open_sftp(login, connection, ".".into(), window, cx);
                        }
                    }
                    Ok(None) => pane.login_changed(window, cx),
                    Err(error) if error.is::<Occupied>() => return pane.cancel(window, cx),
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
            title,
            connection_name,
            cancel: cx.focus_handle(),
            question: None,
            abort,
            _wait: wait,
            dialog: None,
        });
        if self.active {
            self.focus_content(window, cx);
        }
        cx.emit(TabChanged);
        cx.notify();
    }

    fn login_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dismiss_saved_prompt(window, cx);
        if self.saved.read(cx).catalog_failed() {
            return;
        }
        if let Some(Session {
            login,
            state: SessionState::Ended { view, .. },
            ..
        }) = &mut self.session
        {
            if login.key_path().is_none() {
                *view = RetryView::Secret;
            } else {
                self.form.load(login, window, cx);
                *view = RetryView::Settings;
            }
            self.error = Some("登录凭据已更改，请重新填写".into());
        } else {
            window.push_notification("连接已更改，请重新选择", cx);
        }
    }
}
