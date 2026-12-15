mod navigation;
mod picker;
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
    mux::{Identity, Request, SessionInfo, SessionName},
};

use super::{Workspace, pane::Purpose};

const SEARCH: &str = "搜索或新建会话";

#[derive(Clone)]
enum Operation {
    Refresh,
    Visit { session: u32, pane: Option<u32> },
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

struct Local {
    proportions: super::terminal::mux::Proportions,
    visible: std::collections::HashSet<u32>,
    active: Option<u32>,
}

struct ListMode(bool);
impl Global for ListMode {}

struct Manager {
    known: HashMap<Identity, Local>,
    local: HashMap<u32, Local>,
    picker: picker::Picker,
    list_mode: bool,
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
        let known = self.mux_views(login, origin, window, cx);
        let panel = cx.new(|cx| Manager::new(current, known, window, cx));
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
                    Operation::Visit { session, pane } => {
                        let info = panel
                            .read(cx)
                            .rows
                            .iter()
                            .find(|r| r.info.id == *session)
                            .unwrap()
                            .info
                            .clone();
                        window.close_dialog(cx);
                        workspace.visit_mux(&source, &info, *pane, window, cx);
                    }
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
                        let login = source.read(cx).connection_for(Purpose::Terminal).unwrap().0;
                        let known = workspace.mux_views(login, origin, window, cx);
                        panel.update(cx, |m, _| m.known = known);
                        Manager::fetch(panel, &workspace.shared.runtime, connection, end, cx);
                    }
                }
            },
        )
        .detach();
        Manager::fetch(&panel, &self.shared.runtime, connection, None, cx);
        self.show_manager(panel, title, window, cx);
    }
}

impl Manager {
    fn new(
        current: Option<SessionName>,
        known: HashMap<Identity, Local>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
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
            known,
            local: HashMap::new(),
            picker: picker::Picker::default(),
            list_mode: cx.try_global::<ListMode>().is_some_and(|mode| mode.0),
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

    fn toggle_view(&mut self, cx: &mut Context<Self>) {
        self.list_mode = !self.list_mode;
        cx.set_global(ListMode(self.list_mode));
        self.scroll.set_offset(Point::default());
        cx.notify();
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
            Operation::Visit { .. } | Operation::Open(_) | Operation::Detach => State::Leaving,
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
            Ok(mut sessions) => {
                self.local = sessions
                    .iter_mut()
                    .filter(|info| info.attached > 0)
                    .filter_map(|info| {
                        let local = self.known.remove(&info.identity())?;
                        local.proportions.apply(&mut info.views);
                        Some((info.id, local))
                    })
                    .collect();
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
                self.local.clear();
                self.rows.clear();
                State::Failed(error.to_string().into())
            }
        };
        self.picker.sync(&self.rows, &self.local, cx);
        cx.notify();
    }

    fn matches(&self, query: &str) -> impl Iterator<Item = &Row> {
        let query = query.to_lowercase();
        self.rows.iter().filter(move |row| {
            query.is_empty()
                || row.info.name.as_str().to_ascii_lowercase().contains(&query)
                || self.local.contains_key(&row.info.id) && picker::matches(&row.info, &query)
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
