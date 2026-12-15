#[cfg(test)]
mod tests;
mod view;

use std::{cell::Cell, collections::HashMap, sync::Arc};

use gpui_kit::{
    component::{
        ActiveTheme, WindowExt,
        dialog::DialogEntrance,
        input::{InputEvent, InputState},
    },
    *,
};
use tokio::{runtime::Handle, task::AbortHandle};
use ztermy::ssh::{
    Connection,
    mux::{Request, SessionInfo, SessionName},
};

use super::{Workspace, pane::Purpose};

const SEARCH: &str = "搜索或新建会话";

#[derive(Clone)]
enum Operation {
    Refresh,
    Open(Request),
    Detach,
    End(SessionInfo),
}

impl EventEmitter<Operation> for Manager {}

enum State {
    Loading,
    Ready,
    Ending(u32),
    Leaving,
    Failed(SharedString),
}

struct Row {
    info: SessionInfo,
    primary: FocusHandle,
    end: FocusHandle,
}

impl Row {
    fn focused(&self, window: &Window) -> bool {
        self.primary.is_focused(window) || self.end.is_focused(window)
    }
}

struct Manager {
    current: Option<SessionName>,
    field: Entity<InputState>,
    focus: FocusHandle,
    state: State,
    query: Option<AbortHandle>,
    rows: Vec<Row>,
    scroll: ScrollHandle,
    last_focus: Option<WeakFocusHandle>,
}

impl Drop for Manager {
    fn drop(&mut self) {
        if let Some(query) = &self.query {
            query.abort();
        }
    }
}

impl Workspace {
    pub(super) fn open_mux_manager(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(source) = self.tabs[self.active].current().ssh() else {
            return;
        };
        let Some((login, connection)) = source.read(cx).connection_for(Purpose::Terminal) else {
            return;
        };
        let title = login.title().into();
        let current = login.terminal.mux.clone();
        let origin = source.entity_id();
        let connection = connection.clone();
        let server = Arc::downgrade(&connection);
        let panel = cx.new(|cx| Manager::new(current, window, cx));
        cx.subscribe_in(
            &panel,
            window,
            move |workspace, panel, op: &Operation, window, cx| {
                // The shell may have exited or been replaced while the dialog was up.
                // Never forward an action (especially End) to a new login.
                let active = workspace
                    .tabs
                    .get(workspace.active)
                    .and_then(|tab| tab.current().ssh())
                    .filter(|pane| pane.entity_id() == origin)
                    .and_then(|pane| {
                        let (_, connection) = pane.read(cx).connection_for(Purpose::Terminal)?;
                        server
                            .ptr_eq(&Arc::downgrade(connection))
                            .then(|| (pane.clone(), connection.clone()))
                    });
                let Some((source, connection)) = active else {
                    panel.update(cx, |manager, cx| {
                        manager.loaded(
                            Err(anyhow::anyhow!("SSH 连接已变更，请重新打开复用会话")),
                            cx,
                        )
                    });
                    return;
                };
                match op {
                    Operation::Open(request) => {
                        window.close_dialog(cx);
                        workspace.open_mux(&source, request.clone(), window, cx);
                    }
                    Operation::Detach => {
                        window.close_dialog(cx);
                        workspace.detach_mux(&source, window, cx);
                    }
                    Operation::Refresh | Operation::End(_) => {
                        let end = match op {
                            Operation::End(info) => Some(info.clone()),
                            _ => None,
                        };
                        Manager::fetch(panel, &workspace.shared.runtime, connection, end, cx);
                    }
                }
            },
        )
        .detach();
        Manager::fetch(&panel, &self.shared.runtime, connection, None, cx);
        self.show_manager(panel, title, window, cx);
    }

    fn show_manager(
        &mut self,
        panel: Entity<Manager>,
        title: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let opening = Cell::new(true);
        self.workspace_dialog(window, cx, move |dialog, window, cx| {
            if opening.replace(false) {
                window.focus(&panel.read(cx).field.focus_handle(cx), cx);
            }
            let caption = div()
                .flex()
                .min_w_0()
                .items_center()
                .gap_3()
                .child(div().flex_none().child("复用会话"))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_ellipsis_middle()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(title.clone()),
                );
            dialog
                .title(caption)
                .centered()
                .entrance(DialogEntrance::FadeSlide)
                .w(px(560.).min(window.viewport_size().width - px(40.)))
                .child(panel.clone())
        });
    }
}

impl Manager {
    fn new(current: Option<SessionName>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let field = cx.new(|cx| InputState::new(window, cx).placeholder(SEARCH));
        let focus = cx.focus_handle();
        cx.on_focus(&focus, window, |manager, window, cx| {
            window.focus(&manager.field.focus_handle(cx), cx);
        })
        .detach();
        cx.subscribe(&field, |manager, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                manager.scroll.set_offset(Point::default());
                cx.notify();
            }
        })
        .detach();
        Self {
            current,
            field,
            focus,
            state: State::Loading,
            query: None,
            rows: Vec::new(),
            scroll: ScrollHandle::new(),
            last_focus: None,
        }
    }

    fn ready(&self) -> bool {
        matches!(self.state, State::Ready)
    }

    fn busy(&self) -> bool {
        matches!(
            self.state,
            State::Loading | State::Ending(_) | State::Leaving
        )
    }

    fn send(&mut self, op: Operation, cx: &mut Context<Self>) {
        if self.busy() || (!self.ready() && !matches!(op, Operation::Refresh)) {
            return;
        }
        self.state = match &op {
            Operation::Refresh => State::Loading,
            Operation::End(info) => State::Ending(info.id),
            Operation::Open(_) | Operation::Detach => State::Leaving,
        };
        cx.emit(op);
        cx.notify();
    }

    fn fetch(
        panel: &Entity<Self>,
        runtime: &Handle,
        connection: Arc<Connection>,
        end: Option<SessionInfo>,
        cx: &mut App,
    ) {
        let listing = end.is_none();
        let job = runtime.spawn(async move {
            if let Some(target) = end {
                connection.end_mux_session(&target).await?;
            }
            connection.mux_sessions().await
        });
        // Cancel a read when the dialog goes away. A confirmed End still runs to completion.
        if listing {
            panel.update(cx, |manager, _| manager.query = Some(job.abort_handle()));
        }
        let panel = panel.downgrade();
        cx.spawn(async move |cx| {
            let result = job
                .await
                .unwrap_or_else(|_| Err(anyhow::anyhow!("复用会话请求中断，请刷新")));
            let _ = panel.update(cx, |manager, cx| manager.loaded(result, cx));
        })
        .detach();
    }

    fn loaded(&mut self, result: anyhow::Result<Vec<SessionInfo>>, cx: &mut Context<Self>) {
        self.query = None;
        self.state = match result {
            Ok(sessions) => {
                let mut previous: HashMap<_, _> = self
                    .rows
                    .drain(..)
                    .map(|row| ((row.info.id, row.info.created), row))
                    .collect();
                self.rows = sessions
                    .into_iter()
                    .map(|info| match previous.remove(&(info.id, info.created)) {
                        Some(row) if row.info.name == info.name => Row { info, ..row },
                        _ => Row {
                            info,
                            primary: cx.focus_handle(),
                            end: cx.focus_handle(),
                        },
                    })
                    .collect();
                State::Ready
            }
            Err(error) => {
                self.rows.clear();
                State::Failed(error.to_string().into())
            }
        };
        cx.notify();
    }

    fn matches(&self, query: &str) -> impl Iterator<Item = &Row> {
        let query = query.to_ascii_lowercase();
        self.rows.iter().filter(move |row| {
            query.is_empty() || row.info.name.as_str().to_ascii_lowercase().contains(&query)
        })
    }

    fn request(&self, query: &str) -> anyhow::Result<Option<Request>> {
        if query.is_empty() || !self.ready() {
            return Ok(None);
        }
        let name = query.parse::<SessionName>()?;
        Ok(match self.rows.iter().find(|row| row.info.name == name) {
            Some(row) if row.info.attached == 0 => Some(Request::Attach(row.info.clone())),
            Some(_) => None,
            None => Some(Request::Create(name)),
        })
    }
}
