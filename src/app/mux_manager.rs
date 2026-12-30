mod actions;
mod menu;
mod navigation;
mod picker;
mod prompt;
#[cfg(test)]
mod tests;
mod view;

use std::{cell::Cell, collections::HashMap, sync::Arc};

use gpui_kit::{
    component::{
        ActiveTheme, WindowExt,
        dialog::{DialogEntrance, DialogId},
        input::{InputEvent, InputState},
    },
    *,
};
use tokio::{runtime::Handle, task::AbortHandle};
use ztermy::ssh::{
    Connection,
    mux::{Change, Identity, Request, Selection, SessionInfo, SessionName},
};

use super::{Workspace, pane::Purpose};

use navigation::Destination;
pub(super) use prompt::confirm_takeover;

const SEARCH: &str = "搜索或新建会话";

#[derive(Clone)]
enum Operation {
    Refresh,
    Visit {
        session: u32,
        target: Selection,
        destination: Destination,
    },
    Hide {
        session: u32,
        target: Selection,
    },
    Change(SessionInfo, Change),
    Open(Request),
    End(SessionInfo),
}

impl EventEmitter<Operation> for Manager {}

enum State {
    Loading,
    Ready,
    Ending(u32),
    TakingOver(u32),
    Leaving,
    Failed(SharedString),
}

struct Row {
    info: SessionInfo,
    local: Option<Local>,
    expanded: bool,
    search_open: Option<bool>,
    header: FocusHandle,
    primary: FocusHandle,
    end: FocusHandle,
}

impl Row {
    fn writable(&self) -> bool {
        self.info.attached == 0 || self.info.attached == 1 && self.local.is_some()
    }

    fn open(&self, searching: bool) -> bool {
        if searching {
            self.search_open.unwrap_or(true)
        } else {
            self.expanded
        }
    }

    fn focused(&self, window: &Window) -> bool {
        self.header.is_focused(window)
            || self.primary.is_focused(window)
            || self.end.is_focused(window)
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
    picker: picker::Picker,
    list_mode: bool,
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
        let origin = source.entity_id();
        let connection = connection.clone();
        let server = Arc::downgrade(&connection);
        let known = self.mux_views(login, origin, window, cx);
        let panel = cx.new(|cx| Manager::new(known, window, cx));
        let dialog = self.show_manager(panel.clone(), title, window, cx);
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
                    Operation::Visit {
                        session, target, ..
                    }
                    | Operation::Hide { session, target } => {
                        let info = panel
                            .read(cx)
                            .rows
                            .iter()
                            .find(|r| r.info.id == *session)
                            .unwrap()
                            .info
                            .clone();
                        window.close_dialog(cx);
                        if let Operation::Visit { destination, .. } = op {
                            workspace.visit_mux(&source, &info, *target, *destination, window, cx);
                        } else {
                            workspace.hide_mux(&source, &info, *target, window, cx);
                        }
                    }
                    Operation::Open(request) => {
                        let pending = if matches!(request, Request::TakeOver(_)) {
                            Some((panel.downgrade(), dialog))
                        } else {
                            window.close_dialog(cx);
                            None
                        };
                        workspace.launch_mux(&source, request.clone(), false, pending, window, cx);
                    }
                    Operation::Refresh => {
                        let login = source.read(cx).connection_for(Purpose::Terminal).unwrap().0;
                        let known = workspace.mux_views(login, origin, window, cx);
                        panel.update(cx, |m, _| m.known = known);
                        Manager::fetch(panel, &workspace.shared.runtime, connection, cx);
                    }
                    Operation::Change(info, change) => {
                        workspace.submit_mux(panel, &source, info, Some(change), window, cx)
                    }
                    Operation::End(info) => {
                        workspace.submit_mux(panel, &source, info, None, window, cx)
                    }
                }
            },
        )
        .detach();
        Manager::fetch(&panel, &self.shared.runtime, connection, cx);
    }
}

impl Manager {
    fn new(known: HashMap<Identity, Local>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let field = cx.new(|cx| InputState::new(window, cx).placeholder(SEARCH));
        let focus = cx.focus_handle();
        cx.on_focus(&focus, window, |manager, window, cx| {
            window.focus(&manager.field.focus_handle(cx), cx);
        })
        .detach();
        cx.subscribe(&field, |manager, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                for row in &mut manager.rows {
                    row.search_open = None;
                }
                manager.scroll.set_offset(Point::default());
                cx.notify();
            }
        })
        .detach();
        Self {
            known,
            picker: picker::Picker::default(),
            list_mode: cx.try_global::<ListMode>().is_some_and(|mode| mode.0),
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
        !matches!(self.state, State::Ready | State::Failed(_))
    }

    fn send(&mut self, op: Operation, cx: &mut Context<Self>) {
        if self.busy() || (!self.ready() && !matches!(op, Operation::Refresh)) {
            return;
        }
        self.state = match &op {
            Operation::Refresh => State::Loading,
            Operation::End(info) => State::Ending(info.id),
            Operation::Open(Request::TakeOver(busy)) => State::TakingOver(busy.session.id),
            Operation::Change(..) => State::Loading,
            Operation::Visit { .. } | Operation::Open(_) | Operation::Hide { .. } => State::Leaving,
        };
        cx.emit(op);
        cx.notify();
    }

    fn fetch(panel: &Entity<Self>, runtime: &Handle, connection: Arc<Connection>, cx: &mut App) {
        let job = runtime.spawn(async move { connection.mux_sessions().await });
        panel.update(cx, |manager, _| manager.query = Some(job.abort_handle()));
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
                    .map(|row| (row.info.identity(), row))
                    .collect();
                self.rows = sessions
                    .into_iter()
                    .map(|mut info| {
                        let local = self
                            .known
                            .remove(&info.identity())
                            .filter(|_| info.attached > 0);
                        if let Some(local) = &local {
                            local.proportions.apply(&mut info.views);
                        }
                        match previous.remove(&info.identity()) {
                            Some(row) => Row { info, local, ..row },
                            None => Row {
                                expanded: local.as_ref().is_some_and(|l| l.active.is_some()),
                                search_open: None,
                                info,
                                local,
                                header: cx.focus_handle(),
                                primary: cx.focus_handle(),
                                end: cx.focus_handle(),
                            },
                        }
                    })
                    .collect();
                State::Ready
            }
            Err(error) => {
                self.rows.clear();
                State::Failed(error.to_string().into())
            }
        };
        self.picker.sync(&self.rows, cx);
        cx.notify();
    }

    fn matches(&self, query: &str) -> impl Iterator<Item = &Row> {
        let query = query.to_lowercase();
        self.rows.iter().filter(move |row| {
            query.is_empty()
                || row.info.name.as_str().to_ascii_lowercase().contains(&query)
                || picker::matches(&row.info, &query)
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
