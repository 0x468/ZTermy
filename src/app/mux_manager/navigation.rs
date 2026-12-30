use super::*;
use crate::app::{Pane, TaskTab, terminal::mux::Endpoint};
use ztermy::ssh::mux::{Change, Selection};
use ztermy::ssh::profiles::Login;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Destination {
    Here,
    Tab,
    Window,
}

fn includes(info: &SessionInfo, target: Selection, id: u32) -> bool {
    match target {
        Selection::All => true,
        Selection::Pane(p) => p == id,
        Selection::Window(win, _) => info
            .views
            .iter()
            .any(|v| v.id == win && v.layout.size(id).is_some()),
    }
}

pub(in crate::app) struct Location {
    pub(in crate::app) pane: Entity<Pane>,
    pub(in crate::app) endpoint: Endpoint,
    pub(in crate::app) peer: Option<(AnyWindowHandle, Entity<Workspace>)>,
}

impl Workspace {
    // Retain only IDs in the dialog. Keeping an Endpoint there would stop a
    // closed tab from releasing its last control client.
    pub(super) fn mux_views(
        &self,
        login: &Login,
        origin: EntityId,
        window: &Window,
        cx: &App,
    ) -> HashMap<Identity, Local> {
        let mut views = HashMap::<Identity, Local>::new();
        for location in self.locations(login, false, window, cx) {
            let endpoint = location.endpoint;
            let view = views.entry(endpoint.identity).or_insert_with(|| Local {
                proportions: endpoint.proportions,
                active: None,
                visible: Default::default(),
            });
            view.visible.insert(endpoint.pane);
            if location.pane.entity_id() == origin {
                view.active = Some(endpoint.pane);
            }
        }
        views
    }

    pub(in crate::app) fn locations(
        &self,
        login: &Login,
        include_ended: bool,
        window: &Window,
        cx: &App,
    ) -> Vec<Location> {
        let mut locations = Vec::new();
        let mut scan = |workspace: &Workspace,
                        peer: Option<(AnyWindowHandle, Entity<Workspace>)>| {
            for pane in workspace
                .tabs
                .iter()
                .flat_map(|t| &t.sessions)
                .filter_map(|s| s.ssh())
            {
                let model = pane.read(cx);
                if let Some(endpoint) = model.mux_endpoint(cx)
                    && (include_ended
                        || (!endpoint.is_closed()
                            && model.connection_for(Purpose::Terminal).is_some()))
                    && let Some(other) = model.mux_login()
                    && other.same_account(login)
                {
                    locations.push(Location {
                        pane: pane.clone(),
                        endpoint,
                        peer: peer.clone(),
                    });
                }
            }
        };
        scan(self, None);
        for (handle, view) in Self::peer_workspaces(window, cx) {
            scan(view.read(cx), Some((handle, view.clone())));
        }
        locations
    }

    pub(super) fn visit_mux(
        &mut self,
        source: &Entity<Pane>,
        info: &SessionInfo,
        target: Selection,
        dest: Destination,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if info.attached == 0 {
            self.launch_mux(
                source,
                Request::Open(info.clone(), target),
                dest == Destination::Window,
                None,
                window,
                cx,
            );
            return;
        }
        let Some(login) = source.read(cx).mux_login() else {
            return;
        };
        let mut found = self.locations(login, false, window, cx);
        found.retain(|loc| loc.endpoint.identity == info.identity());
        let focused = match target {
            Selection::Window(_, p) | Selection::Pane(p) => Some(p),
            Selection::All => None,
        };
        // Prefer a sibling in the same native window for a partial restore.
        let Some(owner) = found
            .iter()
            .find(|loc| Some(loc.endpoint.pane) == focused)
            .or_else(|| {
                found
                    .iter()
                    .find(|loc| includes(info, target, loc.endpoint.pane))
            })
            .or_else(|| found.first())
        else {
            window.push_notification("会话已分离，请刷新列表", cx);
            return;
        };
        let visible = found.iter().map(|loc| loc.endpoint.pane).collect();
        let visit = |workspace: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            if Some(owner.endpoint.pane) == focused {
                workspace.show_mux_pane(owner, info, target, dest, window, cx);
            } else {
                workspace.reopen_mux(
                    &owner.pane,
                    info,
                    target,
                    (visible, dest == Destination::Window),
                    window,
                    cx,
                );
            }
        };
        if let Some((handle, view)) = &owner.peer {
            let _ = handle.update(cx, |_, window, cx| {
                window.activate_window();
                if !window.has_active_dialog(cx) {
                    view.update(cx, |this, cx| visit(this, window, cx));
                }
            });
        } else {
            visit(self, window, cx)
        }
    }

    fn show_mux_pane(
        &mut self,
        owner: &Location,
        info: &SessionInfo,
        target: Selection,
        dest: Destination,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = owner.pane.entity_id();
        self.focus_pane(id, window, cx);
        if dest == Destination::Here {
            return;
        }
        let task = &self.tabs[self.active];
        let mixed = task.sessions.iter().any(|s| {
            !s.ssh()
                .and_then(|p| p.read(cx).mux_endpoint(cx))
                .is_some_and(|e| e.same_session(&owner.endpoint) && includes(info, target, e.pane))
        });
        if mixed && task.sessions.len() > 1 {
            let panels = task.panels;
            let session = self.take_pane(id, window, cx);
            let pos = self.active + 1;
            self.tabs.insert(pos, TaskTab::new(session, panels));
            self.select(pos, window, cx);
        }
        if dest == Destination::Window {
            let index = self.active;
            if self.tabs.len() == 1 {
                self.add(window, cx);
            }
            self.detach_tab(index, window, cx);
        }
    }

    pub(super) fn hide_mux(
        &mut self,
        source: &Entity<Pane>,
        info: &SessionInfo,
        target: Selection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.update_matching_mux(source, info, target, None, window, cx);
    }

    pub(super) fn mux_changed(
        &mut self,
        source: &Entity<Pane>,
        info: &SessionInfo,
        change: &Change,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = match change {
            Change::RenameSession(_) => Selection::All,
            Change::RenameWindow(id, _) | Change::KillWindow(id) => Selection::Window(*id, 0),
            Change::KillPane(id) => Selection::Pane(*id),
            Change::NewWindow | Change::Split(..) => return,
        };
        self.update_matching_mux(source, info, target, Some(change), window, cx);
    }

    fn update_matching_mux(
        &mut self,
        source: &Entity<Pane>,
        info: &SessionInfo,
        target: Selection,
        change: Option<&Change>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(login) = source.read(cx).mux_login() else {
            return;
        };
        let mut targets = self.locations(login, change.is_some(), window, cx);
        targets.retain(|loc| {
            loc.endpoint.identity == info.identity() && includes(info, target, loc.endpoint.pane)
        });
        let rename = matches!(
            change,
            Some(Change::RenameSession(_) | Change::RenameWindow(..))
        );
        if change.is_some() && !rename {
            let login = login.clone();
            let ids: Vec<_> = info
                .views
                .iter()
                .flat_map(|v| v.layout.panes())
                .filter(|id| includes(info, target, *id))
                .collect();
            self.clear_mux_history(&login, info.identity(), &ids, window, cx);
        }
        if change.is_none()
            && target == Selection::All
            && let Some(first) = targets.first()
        {
            first.endpoint.detach();
        }
        for loc in targets {
            let apply = |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                if rename && let Some(change) = change {
                    loc.pane
                        .update(cx, |model, cx| model.rename_mux(change, cx));
                    return;
                }
                let id = loc.pane.entity_id();
                let Some(index) = this.task_index(id) else {
                    return;
                };
                let tab = &this.tabs[index];
                if tab.sessions[tab.position(id)].transferring(cx) {
                    window.push_notification("文件传输中的窗格已保留", cx);
                    return;
                }
                if this.tabs.len() == 1 && tab.sessions.len() == 1 {
                    this.add(window, cx)
                }
                this.remove_session(index, id, window, cx);
            };
            if let Some((handle, view)) = &loc.peer {
                let _ = handle.update(cx, |_, window, cx| {
                    view.update(cx, |this, cx| apply(this, window, cx))
                });
            } else {
                apply(self, window, cx)
            }
        }
    }
}
