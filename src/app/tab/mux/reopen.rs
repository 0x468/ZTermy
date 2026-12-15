use std::collections::HashSet;
use ztermy::ssh::mux::{Selection, SessionInfo, WindowInfo};

use super::*;
use crate::app::{PanelLayout, SessionTab};

impl Workspace {
    pub(in crate::app) fn reopen_mux(
        &mut self,
        owner: &Entity<Pane>,
        info: &SessionInfo,
        target: Selection,
        placement: (HashSet<u32>, bool),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (visible, separate) = placement;
        let endpoint = owner.read(cx).mux_endpoint(cx).unwrap();
        let mut views = Vec::new();
        let mut ids = Vec::new();
        for view in &info.views {
            if matches!(target, Selection::Window(win, _) if win != view.id) {
                continue;
            }
            let missing: Vec<_> = view
                .layout
                .panes()
                .into_iter()
                .filter(|id| {
                    !visible.contains(id) && !matches!(target, Selection::Pane(pane) if *id != pane)
                })
                .collect();
            if !missing.is_empty() {
                ids.extend(missing);
                views.push(view.clone());
            }
        }
        if ids.is_empty() {
            return;
        }
        endpoint.discover(&views);
        let owner = owner.downgrade();
        cx.spawn_in(window, async move |workspace, cx| {
            let result = endpoint.recover(ids.clone()).await;
            let _ = workspace.update_in(cx, |this, window, cx| {
                let Some(source) = owner.upgrade() else {
                    return;
                };
                let Some(index) = this.task_index(source.entity_id()) else {
                    return;
                };
                let model = source.read(cx);
                if !model
                    .mux_endpoint(cx)
                    .is_some_and(|current| current.same_session(&endpoint))
                {
                    return;
                }
                let Some((login, connection)) = model.connection_for(Purpose::Terminal) else {
                    return;
                };
                let (login, connection) = (login.clone(), connection.clone());
                let mut ports = match result {
                    Ok(ports) => ports,
                    Err(error) => {
                        window.push_notification(error.to_string(), cx);
                        return;
                    }
                };
                let panels = this.tabs[index].panels;
                let mut select = None;
                for view in views {
                    let mut incoming = Vec::new();
                    for id in view.layout.panes() {
                        if let Some(port) = ports.remove(&id) {
                            let pane = this.new_pane(Purpose::Terminal, window, cx);
                            this.install_mux_port(&pane, &login, &connection, port, window, cx);
                            if select.is_none()
                                || match target {
                                    Selection::All => id == view.focused,
                                    Selection::Window(_, p) | Selection::Pane(p) => id == p,
                                }
                            {
                                select = Some(pane.entity_id());
                            }
                            let session = this.session(
                                TabContent::Ssh(pane),
                                Some(source.entity_id()),
                                window,
                                cx,
                            );
                            incoming.push(session);
                        }
                    }
                    if matches!(target, Selection::Pane(_)) {
                        this.assign_numbers(&mut incoming);
                        this.tabs
                            .extend(incoming.into_iter().map(|s| TaskTab::new(s, panels)));
                    } else {
                        this.rebuild_window(&endpoint, view, incoming, panels, cx);
                    }
                }
                this.clear_mux_history(&login, endpoint.identity, &ids, window, cx);
                if let Some(id) = select
                    && !window.has_active_dialog(cx)
                {
                    this.focus_pane(id, window, cx);
                    if separate {
                        this.detach_tab(this.active, window, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn rebuild_window(
        &mut self,
        endpoint: &Endpoint,
        view: WindowInfo,
        mut incoming: Vec<SessionTab>,
        panels: PanelLayout,
        cx: &App,
    ) {
        let order = view.layout.panes();
        self.assign_numbers(&mut incoming);
        let remote = |s: &SessionTab| {
            s.ssh()?
                .read(cx)
                .mux_endpoint(cx)
                .filter(|e| e.same_session(endpoint) && order.contains(&e.pane))
                .map(|e| e.pane)
        };
        let existing = self.tabs.iter().position(|tab| {
            tab.sessions.len() + incoming.len() == order.len()
                && tab.sessions.iter().all(|s| remote(s).is_some())
        });
        if existing.is_none() && incoming.len() != order.len() {
            // Don't overwrite a user layout mixing sessions or spanning native windows.
            self.tabs
                .extend(incoming.into_iter().map(|s| TaskTab::new(s, panels)));
            return;
        }
        let previous = existing.map(|index| {
            let tab = &mut self.tabs[index];
            let focused = tab.current().id();
            incoming.append(&mut tab.sessions);
            (index, focused)
        });
        // Keep the original entities, input focus and subscriptions of surviving PTYs.
        let mut mapped: HashMap<_, _> = incoming
            .into_iter()
            .map(|s| (remote(&s).unwrap(), s))
            .collect();
        let ids = mapped.iter().map(|(&id, s)| (id, s.id())).collect();
        let sessions = order.iter().map(|id| mapped.remove(id).unwrap()).collect();
        let tree = Splits::from_mux(&view.layout, &ids);
        if let Some((index, focused)) = previous {
            let tab = &mut self.tabs[index];
            let mut restored = TaskTab::restored(sessions, 0, tree, tab.panels);
            restored.focused = restored.position(focused);
            restored.restore = tab.restore;
            restored.compact_tool = tab.compact_tool;
            *tab = restored;
        } else {
            let focused = order.iter().position(|&id| id == view.focused).unwrap();
            self.tabs
                .push(TaskTab::restored(sessions, focused, tree, panels));
        }
    }
}
