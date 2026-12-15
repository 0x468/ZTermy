use gpui_kit::base::Root;
use ztermy::ssh::profiles::Login;

use super::*;
use crate::app::{Pane, terminal::mux::Endpoint};

struct Location {
    pane: Entity<Pane>,
    endpoint: Endpoint,
    peer: Option<(AnyWindowHandle, Entity<Workspace>)>,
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
        for location in self.locations(login, window, cx) {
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

    fn locations(&self, login: &Login, window: &Window, cx: &App) -> Vec<Location> {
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
                    && !endpoint.is_closed()
                    && let Some((other, _)) = model.connection_for(Purpose::Terminal)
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
        for handle in cx
            .windows()
            .into_iter()
            .filter(|h| *h != window.window_handle())
        {
            if let Some(root) = handle.downcast::<Root>().and_then(|h| h.read(cx).ok())
                && let Ok(view) = root.view().clone().downcast::<Workspace>()
            {
                scan(view.read(cx), Some((handle, view.clone())));
            }
        }
        locations
    }

    pub(super) fn visit_mux(
        &mut self,
        source: &Entity<Pane>,
        info: &SessionInfo,
        target: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let login = source.read(cx).connection_for(Purpose::Terminal).unwrap().0;
        let mut found = self.locations(login, window, cx);
        found.retain(|loc| loc.endpoint.identity == info.identity());
        let Some(owner) = found
            .iter()
            .find(|loc| Some(loc.endpoint.pane) == target)
            .or_else(|| found.first())
        else {
            window.push_notification("会话已分离，请重新打开复用会话", cx);
            return;
        };
        let visible = found.iter().map(|loc| loc.endpoint.pane).collect();
        let visit = |workspace: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            if Some(owner.endpoint.pane) == target {
                workspace.focus_pane(owner.pane.entity_id(), window, cx);
            } else {
                workspace.reopen_mux(&owner.pane, info, target, visible, window, cx);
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
            visit(self, window, cx);
        }
    }
}
