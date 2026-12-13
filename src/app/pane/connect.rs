use std::sync::Arc;

use gpui_kit::{component::WindowExt, *};
use tokio::sync::mpsc;
use ztermy::{
    ssh::{Connection, HostQuestion},
    terminal::GridSize,
};

use super::{Pane, Pending, Purpose, SavedView, TabChanged, Terminal, identity};

impl Pane {
    pub(in crate::app) fn connect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
        let credentials = login.credentials(secret);
        self.reset_secret(window, cx);
        let (ask, mut questions) = mpsc::channel::<HostQuestion>(1);
        let initial = GridSize::new(80, 24);
        let name = self.purpose.title(&login);
        let purpose = self.purpose;
        let endpoint = login.endpoint.clone();
        let options = login.terminal;
        let mut worker = self.runtime.spawn(async move {
            let connection = Connection::connect(&endpoint, credentials, pins, ask).await?;
            let shell = match purpose {
                Purpose::Terminal => Some(connection.shell(initial, options).await?),
                Purpose::Sftp => None,
            };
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
                    Ok((connection, None)) => pane.open_sftp(login, connection, ".".into(), window, cx),
                    Ok((connection, Some(shell))) => {
                        let terminal = cx.new(|cx| Terminal::ssh(
                            std::future::ready(Ok(shell)), &login.endpoint.host, connection.clone(),
                            &pane.runtime, initial, window, cx,
                        ));
                        pane.install_terminal(login, connection, terminal, window, cx);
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
}
