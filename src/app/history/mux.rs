use std::{collections::HashMap, sync::Arc};

use anyhow::Context as _;
use gpui_kit::{component::WindowExt, *};
use serde::{Deserialize, Serialize};
use ztermy::{
    ssh::{
        Connection, TerminalChannel,
        mux::{Identity, Request, SessionInfo},
        profiles::Login,
    },
    terminal::GridSize,
};

use super::{Remote, Target, Workspace};
use crate::app::{
    pane::{Pane, Purpose},
    tab::{MuxReady, TabContent},
    terminal::mux::Port,
};

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(in crate::app) struct SavedPane {
    identity: Identity,
    pane: u32,
    pub window: Option<String>,
    // Recompute the batch at click time. Offline tabs may have been closed or moved.
    #[serde(skip)]
    peers: Vec<u32>,
}

impl SavedPane {
    pub(super) fn new(identity: Identity, pane: u32, window: Option<String>) -> Self {
        Self {
            identity,
            pane,
            window,
            peers: Vec::new(),
        }
    }

    fn request(self, sessions: Vec<SessionInfo>) -> anyhow::Result<Request> {
        let info = sessions
            .into_iter()
            .find(|info| info.identity() == self.identity)
            .context("原 tmux 会话已结束，请重新选择会话")?;
        Ok(Request::Restore(info, self.pane, self.peers))
    }

    pub async fn attach(
        self,
        connection: &Connection,
        login: &mut Login,
        initial: GridSize,
    ) -> anyhow::Result<TerminalChannel> {
        let request = self.request(connection.mux_catalog().await?.sessions)?;
        login.terminal.mux = Some(request.name().clone());
        connection
            .open_mux(initial, login.terminal.clone(), request)
            .await
    }
}

impl Remote {
    pub(super) fn saved_id(&self, login: &Login, identity: Identity) -> Option<u32> {
        let saved = self.mux.as_deref()?;
        (identity == saved.identity && login.same_account(&self.form())).then_some(saved.pane)
    }
}

impl Workspace {
    fn offline_mux_panes<'a>(
        &'a self,
        login: &'a Login,
        identity: Identity,
        cx: &'a App,
    ) -> impl Iterator<Item = (EntityId, u32)> + 'a {
        self.tabs
            .iter()
            .flat_map(|task| &task.sessions)
            .filter_map(move |session| {
                let TabContent::Offline(page) = &session.content else {
                    return None;
                };
                let Target::Remote(remote) = &page.read(cx).target else {
                    return None;
                };
                Some((session.id(), remote.saved_id(login, identity)?))
            })
    }

    pub(in crate::app) fn prepare_mux_history(
        &mut self,
        login: &Login,
        target: &mut SavedPane,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(owner) = self
            .locations(login, false, window, cx)
            .into_iter()
            .filter(|loc| loc.endpoint.identity == target.identity)
            .min_by_key(|loc| loc.endpoint.pane != target.pane)
        {
            if owner.endpoint.pane == target.pane {
                let id = owner.pane.entity_id();
                if let Some((handle, peer)) = owner.peer {
                    let _ = handle.update(cx, |_, window, cx| {
                        window.activate_window();
                        peer.update(cx, |peer, cx| peer.focus_pane(id, window, cx));
                    });
                } else {
                    self.focus_pane(id, window, cx);
                }
                return true;
            }
            let (login, connection) = owner
                .pane
                .read(cx)
                .connection_for(Purpose::Terminal)
                .unwrap();
            let (login, connection) = (login.clone(), connection.clone());
            let id = target.pane;
            cx.spawn_in(window, async move |workspace, cx| {
                let result = owner.endpoint.recover(vec![id]).await;
                let _ = workspace.update_in(cx, |this, window, cx| match result {
                    Ok(ports) => this.fill_offline_mux(
                        login,
                        connection,
                        owner.endpoint.identity,
                        ports,
                        window,
                        cx,
                    ),
                    Err(error) => window.push_notification(error.to_string(), cx),
                });
            })
            .detach();
            return true;
        }

        let peers = Self::peer_workspaces(window, cx);
        let pending = std::iter::once(&*self)
            .chain(peers.iter().map(|(_, w)| w.read(cx)))
            .any(|view| {
                target.peers.extend(
                    view.offline_mux_panes(login, target.identity, cx)
                        .map(|(_, pane)| pane),
                );
                view.tabs
                    .iter()
                    .flat_map(|task| &task.sessions)
                    .filter_map(|s| s.ssh())
                    .any(|pane| {
                        let model = pane.read(cx);
                        model.pending.is_some()
                            && model
                                .restoring
                                .as_deref()
                                .is_some_and(|r| r.saved_id(login, target.identity).is_some())
                    })
            });
        if pending {
            window.push_notification("正在接回复用会话", cx);
        }
        pending
    }

    pub(in crate::app) fn resume_mux_history(
        &mut self,
        source: &Entity<Pane>,
        ready: &MuxReady,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(remote) = source.read(cx).restoring.as_deref() else {
            return false;
        };
        let Some(saved) = remote.mux.as_ref() else {
            return false;
        };
        let identity = saved.identity;
        let id = saved.pane;
        if !ready.login.same_account(&remote.form())
            || !ready.parts.borrow().iter().any(|part| {
                part.ports
                    .get(&id)
                    .is_some_and(|port| port.endpoint.identity == identity)
            })
        {
            return false;
        }
        let mut ports: HashMap<_, _> = ready
            .parts
            .take()
            .into_iter()
            .flat_map(|part| part.ports)
            .collect();
        let port = ports.remove(&id).unwrap();
        self.install_mux_port(source, &ready.login, &ready.connection, port, window, cx);
        self.pane_changed(source, window, cx);
        if !ports.is_empty() {
            self.fill_offline_mux(
                ready.login.clone(),
                ready.connection.clone(),
                identity,
                ports,
                window,
                cx,
            );
        }
        if source.read(cx).active && !window.has_active_dialog(cx) {
            self.select(self.active, window, cx);
        }
        cx.notify();
        true
    }

    fn fill_offline_mux(
        &mut self,
        login: Login,
        connection: Arc<Connection>,
        identity: Identity,
        mut ports: HashMap<u32, Port>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Rescan on completion so moving a placeholder during authentication is safe.
        self.update_history_windows(window, cx, |workspace, window, cx| {
            let pages: Vec<_> = workspace.offline_mux_panes(&login, identity, cx).collect();
            for (page, id) in pages {
                let Some(port) = ports.remove(&id) else {
                    continue;
                };
                let pane = workspace.new_pane(Purpose::Terminal, window, cx);
                workspace.install_mux_port(&pane, &login, &connection, port, window, cx);
                let selected = workspace.tabs[workspace.active].current();
                let active = selected.id() == page;
                let focused = active && selected.focus.contains_focused(window, cx);
                workspace.replace_offline(page, TabContent::Ssh(pane.clone()), window, cx);
                if active {
                    // Apply the saved panel state before the new terminal reports its defaults.
                    workspace.tabs[workspace.active].sync_panel(window, cx);
                    pane.update(cx, |pane, cx| {
                        pane.active = true;
                        if focused && !window.has_active_dialog(cx) {
                            pane.focus_content(window, cx);
                        }
                    });
                }
                workspace.pane_changed(&pane, window, cx);
                cx.notify();
            }
        });
    }

    pub(in crate::app) fn clear_mux_history(
        &mut self,
        login: &Login,
        identity: Identity,
        ids: &[u32],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.update_history_windows(window, cx, |workspace, window, cx| {
            let pages: Vec<_> = workspace
                .offline_mux_panes(login, identity, cx)
                .filter_map(|(page, id)| ids.contains(&id).then_some(page))
                .collect();
            for page in pages {
                let index = workspace.task_index(page).unwrap();
                if workspace.tabs.len() == 1 && workspace.tabs[index].sessions.len() == 1 {
                    workspace.add(window, cx);
                }
                workspace.remove_session(index, page, window, cx);
            }
        });
    }

    fn update_history_windows(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        mut update: impl FnMut(&mut Self, &mut Window, &mut Context<Self>),
    ) {
        update(self, window, cx);
        for (handle, peer) in Self::peer_workspaces(window, cx) {
            let _ = handle.update(cx, |_, window, cx| {
                peer.update(cx, |peer, cx| update(peer, window, cx))
            });
        }
    }
}

#[cfg(test)]
mod tests;
