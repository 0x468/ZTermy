mod reopen;
use std::{cell::RefCell, collections::HashMap, sync::Arc};

use gpui_kit::{component::WindowExt, *};
use ztermy::{
    ssh::{
        Connection,
        mux::{Create, Request},
        profiles::Login,
    },
    terminal::GridSize,
};

use super::{Pane, Purpose, TabContent, TaskTab, Terminal, Workspace};
use crate::app::{
    splits::{Edge, Splits},
    terminal::mux::{self, Endpoint, Port, WindowParts},
};

// The owning workspace may change while SSH is authenticating. Deliver the
// ports to the login pane's current owner, exactly once.
pub(in crate::app) struct MuxReady {
    pub(in crate::app) login: Login,
    pub(in crate::app) connection: Arc<Connection>,
    pub(in crate::app) parts: RefCell<Vec<WindowParts>>,
}
impl EventEmitter<MuxReady> for Pane {}

impl MuxReady {
    pub(in crate::app) fn new(
        login: Login,
        connection: Arc<Connection>,
        parts: Vec<WindowParts>,
    ) -> Self {
        Self {
            login,
            connection,
            parts: RefCell::new(parts),
        }
    }
}

impl Pane {
    pub(in crate::app) fn mux_endpoint(&self, cx: &App) -> Option<Endpoint> {
        self.terminal_view()?.read(cx).mux.clone()
    }
}

impl Workspace {
    pub(in crate::app) fn open_mux(
        &mut self,
        source: &Entity<Pane>,
        request: Request,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.launch_mux(source, request, false, window, cx);
    }

    pub(in crate::app) fn launch_mux(
        &mut self,
        source: &Entity<Pane>,
        request: Request,
        separate: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((login, connection)) = source.read(cx).connection_for(Purpose::Terminal) else {
            return;
        };
        let mut login = login.clone();
        login.terminal.mux = Some(request.name().clone());
        let connection = connection.clone();
        let source = source.entity_id();
        let worker = self.shared.runtime.spawn(async move {
            let shell = connection
                .open_mux(GridSize::new(80, 24), login.terminal.clone(), request)
                .await?;
            let parts = mux::start(
                shell,
                login.endpoint.host.clone(),
                &tokio::runtime::Handle::current(),
            );
            Ok::<_, anyhow::Error>(MuxReady::new(login, connection, parts))
        });
        cx.spawn_in(window, async move |workspace, cx| {
            let result = worker.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = workspace.update_in(cx, |this, window, cx| {
                let Some(after) = this.task_index(source) else {
                    return;
                };
                match result {
                    Ok(ready) => {
                        let target = this.new_pane(Purpose::Terminal, window, cx);
                        this.insert_tab(TabContent::Ssh(target.clone()), Some(after), window, cx);
                        this.mux_ready(&target, &ready, window, cx);
                        if separate {
                            this.detach_tab(this.active, window, cx);
                        }
                    }
                    Err(error) => window.push_notification(error.to_string(), cx),
                }
            });
        })
        .detach();
    }

    pub(in crate::app) fn install_mux_port(
        &self,
        pane: &Entity<Pane>,
        login: &Login,
        connection: &Arc<Connection>,
        port: Port,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let terminal = cx.new(|cx| {
            Terminal::multiplexed(port, connection.clone(), &self.shared.runtime, window, cx)
        });
        pane.update(cx, |pane, cx| {
            pane.install_terminal(login.clone(), connection.clone(), terminal, window, cx);
            cx.notify();
        });
    }

    pub(super) fn mux_ready(
        &mut self,
        source: &Entity<Pane>,
        ready: &MuxReady,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.resume_mux_history(source, ready, window, cx) {
            return;
        }
        let id = source.entity_id();
        if let Some(previous) = source.read(cx).mux_endpoint(cx)
            && previous.is_closed()
        {
            self.remove_mux_peers(&previous, Some(id), window, cx);
        }
        let Some(index) = self.task_index(id) else {
            return;
        };
        let mut parts = ready.parts.take();
        let active = parts.iter().position(|w| w.info.active).unwrap();
        let selected = &mut parts[active];
        let port = selected.ports.remove(&selected.info.focused).unwrap();
        let identity = port.endpoint.identity;
        let ids = std::iter::once(port.endpoint.pane)
            .chain(parts.iter().flat_map(|w| w.ports.keys().copied()))
            .collect::<Vec<_>>();
        self.install_mux_port(source, &ready.login, &ready.connection, port, window, cx);
        self.pane_changed(source, window, cx);
        let panels = self.tabs[index].panels;
        for (position, WindowParts { info, mut ports }) in (index..).zip(parts) {
            // A single-pane attachment has no local siblings to split around it.
            if info.active && ports.is_empty() {
                continue;
            }
            let panes = info.layout.panes();
            let mut ids = HashMap::new();
            let mut sessions = Vec::with_capacity(panes.len());
            for &remote in &panes {
                if info.active && info.focused == remote {
                    ids.insert(remote, id);
                    continue;
                }
                let pane = self.new_pane(Purpose::Terminal, window, cx);
                self.install_mux_port(
                    &pane,
                    &ready.login,
                    &ready.connection,
                    ports.remove(&remote).unwrap(),
                    window,
                    cx,
                );
                ids.insert(remote, pane.entity_id());
                sessions.push(self.session(TabContent::Ssh(pane), Some(id), window, cx));
            }
            self.assign_numbers(&mut sessions);
            let focused = panes.iter().position(|&p| p == info.focused).unwrap();
            let tree = Splits::from_mux(&info.layout, &ids);
            if info.active {
                self.tabs[position].expand(id, tree, sessions, focused);
            } else {
                let task = TaskTab::restored(sessions, focused, tree, panels);
                self.tabs.insert(position, task);
                if position <= self.active {
                    self.active += 1;
                }
            }
        }
        self.clear_mux_history(&ready.login, identity, &ids, window, cx);
        if source.read(cx).active && !window.has_active_dialog(cx) {
            self.select(self.active, window, cx);
        }
        cx.notify();
    }

    pub(in crate::app) fn create_mux_pane(
        &mut self,
        index: usize,
        edge: Option<Edge>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(pane) = self.tabs[index].current().ssh() else {
            return false;
        };
        let Some(endpoint) = pane.read(cx).mux_endpoint(cx) else {
            return false;
        };
        let source = pane.entity_id();
        let kind = edge.map_or(Create::Window, |edge| Create::Split {
            horizontal: matches!(edge, Edge::Left | Edge::Right),
            before: !edge.after_target(),
        });
        cx.spawn_in(window, async move |workspace, cx| {
            let result = endpoint.create(kind).await;
            let _ = workspace.update_in(cx, |this, window, cx| {
                let Some(index) = this.task_index(source) else {
                    return;
                };
                let group = &this.tabs[index];
                let source_pane = group.sessions[group.position(source)]
                    .ssh()
                    .unwrap()
                    .read(cx);
                if !source_pane
                    .mux_endpoint(cx)
                    .is_some_and(|current| current.same_session(&endpoint))
                {
                    return;
                }
                let Some((login, connection)) = source_pane.connection_for(Purpose::Terminal)
                else {
                    return;
                };
                let (login, connection) = (login.clone(), connection.clone());
                let port = match result {
                    Ok(port) => port,
                    Err(error) => {
                        window.push_notification(error.to_string(), cx);
                        return;
                    }
                };
                let pane = this.new_pane(Purpose::Terminal, window, cx);
                this.install_mux_port(&pane, &login, &connection, port, window, cx);
                let content = TabContent::Ssh(pane);
                if let Some(edge) = edge {
                    this.focus_pane(source, window, cx);
                    let group = &this.tabs[index];
                    group.current().deactivate(window, cx);
                    let session = this.session(content, Some(source), window, cx);
                    this.attach(
                        TaskTab::new(session, group.panels),
                        source,
                        edge,
                        window,
                        cx,
                    );
                } else {
                    this.insert_tab(content, Some(index), window, cx);
                }
            });
        })
        .detach();
        true
    }

    fn remove_mux_peers(
        &mut self,
        endpoint: &Endpoint,
        keep: Option<EntityId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ids = self
            .tabs
            .iter()
            .flat_map(|task| &task.sessions)
            .filter(|s| {
                Some(s.id()) != keep
                    && !s.transferring(cx)
                    && s.ssh()
                        .and_then(|p| p.read(cx).mux_endpoint(cx))
                        .is_some_and(|e| e.same_session(endpoint))
            })
            .map(|s| s.id())
            .collect::<Vec<_>>();
        for id in ids {
            let index = self.task_index(id).unwrap();
            if self.tabs.len() == 1 && self.tabs[index].sessions.len() == 1 {
                self.add(window, cx);
            }
            self.remove_session(index, id, window, cx);
        }
    }
}
