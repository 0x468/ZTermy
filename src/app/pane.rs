use gpui_kit::prelude::FluentBuilder;
use std::{path::PathBuf, sync::Arc};

use anyhow::{Context as _, Result};
use gpui_kit::{
    component::{
        ActiveTheme, WindowExt,
        button::{Button, ButtonVariants},
        dialog::DialogId,
        input::{InputEvent, InputState},
        label::Label,
    },
    *,
};
use tokio::{runtime::Handle, sync::mpsc, task::AbortHandle};
use ztermy::{
    ssh::{Connection, HostQuestion},
    terminal::GridSize,
};

use super::{
    files::Files,
    form::Form,
    identity,
    terminal::{Exited, Terminal},
};

pub(super) struct Pending {
    name: String,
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
    name: String,
    connection: Arc<Connection>,
    terminal: Entity<Terminal>,
    files: Option<Entity<Files>>,
    show_files: bool,
    ended: Option<String>,
}

pub(super) struct Pane {
    active: bool,
    runtime: Handle,
    session: Option<Session>,
    pub form: Form,
    pub pending: Option<Pending>,
    pub error: Option<String>,
}

pub(super) struct Renamed;
impl EventEmitter<Renamed> for Pane {}

impl Pane {
    pub fn new(runtime: Handle, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let form = Form::new(window, cx);
        for field in [&form.host, &form.port, &form.user, &form.secret, &form.key] {
            Self::listen_enter(field, window, cx);
        }
        Self {
            active: false,
            runtime,
            session: None,
            pending: None,
            error: None,
            form,
        }
    }

    fn listen_enter(field: &Entity<InputState>, window: &mut Window, cx: &mut Context<Self>) {
        cx.subscribe_in(field, window, |this, _, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) && this.pending.is_none() {
                this.connect(window, cx);
            }
        })
        .detach();
    }

    pub(super) fn reset_secret(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.form.secret = Form::new_secret(window, cx);
        Self::listen_enter(&self.form.secret, window, cx);
    }

    pub(super) fn title(&self) -> String {
        if let Some(session) = &self.session {
            return session.name.clone();
        }
        match &self.pending {
            Some(pending) if pending.question.is_some() => format!("待确认 · {}", pending.name),
            Some(pending) => pending.name.clone(),
            None => "新建连接".into(),
        }
    }

    pub(super) fn select(&mut self, active: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.active = active;
        if active {
            self.focus_content(window, cx);
            if let Some(pending) = &mut self.pending
                && let Some(question) = pending.question.take()
            {
                pending.identity = Some(identity::confirm(question, window, cx));
                cx.emit(Renamed);
            }
        }
    }

    pub(super) fn focus_content(&self, window: &mut Window, cx: &mut App) {
        if let Some(session) = &self.session {
            window.focus(&session.terminal.focus_handle(cx), cx);
        } else {
            window.focus(&self.form.host.focus_handle(cx), cx);
        }
    }

    pub(super) fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(pending) = self.pending.take()
            && let Some(id) = pending.identity
        {
            window.close_dialog_by_id(id, cx);
        }
        self.focus_content(window, cx);
        cx.emit(Renamed);
        cx.notify();
    }

    pub(super) fn connect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let request = self
            .form
            .request(cx)
            .and_then(|(endpoint, credentials)| Ok((endpoint, credentials, host_directory()?)));
        let (endpoint, credentials, pins) = match request {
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
        let initial = GridSize::new(80, 24);
        let name = format!("{}@{}", endpoint.user, endpoint.host);
        let mut worker = self.runtime.spawn(async move {
            let connection = Connection::connect(&endpoint, credentials, pins, ask).await?;
            let shell = connection.shell(initial.cols, initial.rows).await?;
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
                                    cx.emit(Renamed);
                                }
                            }
                        }).is_err() { return; }
                    }
                }
            };
            let _ = view.update_in(cx, |pane, window, cx| {
                let Some(pending) = pane.pending.take() else { return; };
                match result.map_err(anyhow::Error::from).and_then(|r| r) {
                    Ok((connection, shell)) => {
                        let terminal = cx.new(|cx| Terminal::new(shell, &pane.runtime, initial, window, cx));
                        cx.subscribe_in(&terminal, window, |pane, _, event: &Exited, _, cx| {
                            if let Some(session) = &mut pane.session { session.ended = Some(event.0.clone()); }
                            cx.notify();
                        }).detach();
                        pane.session = Some(Session {
                            name: pending.name.clone(), connection, terminal,
                            files: None, show_files: false, ended: None,
                        });
                        if pane.active { pane.focus_content(window, cx); }
                    }
                    Err(error) => {
                        pane.error = Some(format!("{error:#}"));
                        if pane.active { window.focus(&pane.form.secret.focus_handle(cx), cx); }
                    }
                }
                cx.emit(Renamed);
                cx.notify();
            });
        });
        self.pending = Some(Pending {
            name,
            question: None,
            abort,
            _wait: wait,
            identity: None,
        });
        cx.emit(Renamed);
        cx.notify();
    }

    fn toggle_files(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = &mut self.session else {
            return;
        };
        if session.files.is_none() {
            session.files = Some(cx.new(|cx| {
                Files::new(session.connection.clone(), self.runtime.clone(), window, cx)
            }));
        }
        session.show_files = !session.show_files;
        if !session.show_files {
            self.focus_content(window, cx);
        }
        cx.notify();
    }
}

fn host_directory() -> Result<PathBuf> {
    if let Some(directory) = std::env::var_os("ZTERMY_DATA_DIR") {
        let path = PathBuf::from(directory);
        anyhow::ensure!(path.is_absolute(), "ZTERMY_DATA_DIR 需要绝对路径");
        return Ok(path.join("hosts"));
    }
    Ok(
        PathBuf::from(std::env::var_os("LOCALAPPDATA").context("找不到 Windows 本地数据目录")?)
            .join("ztermy")
            .join("hosts"),
    )
}

impl Render for Pane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(session) = &self.session else {
            return self.render_form(cx).into_any_element();
        };
        let narrow = window.viewport_size().width < px(760.);
        let toggle = if session.show_files {
            "收起文件"
        } else {
            "远端文件"
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .when(!narrow || !session.show_files, |body| {
                        body.child(div().flex_1().min_w_0().child(session.terminal.clone()))
                    })
                    .when(session.show_files, |body| {
                        body.when_some(session.files.clone(), |body, files| {
                            body.child(
                                div()
                                    .when(narrow, |panel| panel.flex_1())
                                    .when(!narrow, |panel| panel.w(px(310.)))
                                    .border_l_1()
                                    .border_color(cx.theme().border)
                                    .child(files),
                            )
                        })
                    }),
            )
            .child(
                div()
                    .flex()
                    .h(px(38.))
                    .px_3()
                    .items_center()
                    .justify_between()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(
                        Label::new(session.ended.clone().unwrap_or_else(|| "已连接".into()))
                            .text_color(cx.theme().muted_foreground),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .when(session.ended.is_some(), |row| {
                                row.child(Button::new("reconnect").label("重新连接").on_click(
                                    cx.listener(|pane, _, window, cx| {
                                        pane.session = None;
                                        pane.error = None;
                                        window.focus(&pane.form.secret.focus_handle(cx), cx);
                                        cx.emit(Renamed);
                                        cx.notify();
                                    }),
                                ))
                            })
                            .child(
                                Button::new("show-files")
                                    .ghost()
                                    .label(toggle)
                                    .on_click(cx.listener(Self::toggle_files)),
                            ),
                    ),
            )
            .into_any_element()
    }
}
