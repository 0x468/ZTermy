use super::*;
use crate::app::{Pane, tab::MuxReady, terminal::mux};
use ztermy::terminal::GridSize;

impl Workspace {
    pub(super) fn launch_mux(
        &self,
        source: &Entity<Pane>,
        request: Request,
        separate: bool,
        pending: Option<(WeakEntity<Manager>, DialogId)>,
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
            let parts = mux::start(shell, login.endpoint.host.clone(), &Handle::current());
            Ok::<_, anyhow::Error>(MuxReady::new(login, connection, parts))
        });
        cx.spawn_in(window, async move |workspace, cx| {
            let result = worker.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = workspace.update_in(cx, |this, window, cx| {
                let Some(after) = this.task_index(source) else {
                    if let Some((_, dialog)) = pending {
                        window.close_dialog_by_id(dialog, cx);
                    }
                    return;
                };
                match result {
                    Ok(ready) => {
                        if let Some((_, dialog)) = pending {
                            window.close_dialog_by_id(dialog, cx);
                        }
                        this.insert_mux_tab(after, ready, separate, window, cx);
                    }
                    Err(error) => {
                        if let Some(panel) = pending.and_then(|(panel, _)| panel.upgrade()) {
                            panel.update(cx, |manager, cx| manager.loaded(Err(error), cx));
                        } else {
                            window.push_notification(error.to_string(), cx);
                        }
                    }
                }
            });
        })
        .detach();
    }

    pub(super) fn submit_mux(
        &self,
        panel: &Entity<Manager>,
        source: &Entity<Pane>,
        info: &SessionInfo,
        change: Option<&Change>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (login, connection) = source.read(cx).connection_for(Purpose::Terminal).unwrap();
        let known = self.mux_views(login, source.entity_id(), window, cx);
        if info.attached > 0
            && !(info.attached == 1 && change.is_some() && known.contains_key(&info.identity()))
        {
            panel.update(cx, |m, cx| {
                m.loaded(Err(anyhow::anyhow!("会话占用状态已变更，请刷新")), cx)
            });
            return;
        }

        let connection = connection.clone();
        let source = source.downgrade();
        let panel = panel.downgrade();
        let info = info.clone();
        let change = change.cloned();
        // Closing the picker cancels its reads, never a confirmed remote change.
        let job = self.shared.runtime.spawn(async move {
            match &change {
                Some(change) => connection.change_mux(&info, change).await?,
                None => connection.end_mux_session(&info).await?,
            }
            Ok::<_, anyhow::Error>((connection, info, change))
        });
        cx.spawn_in(window, async move |workspace, cx| {
            let result = job
                .await
                .unwrap_or_else(|_| Err(anyhow::anyhow!("复用操作中断，请刷新")));
            let _ = workspace.update_in(cx, |workspace, window, cx| match result {
                Ok((connection, info, change)) => {
                    let Some(source) = source.upgrade() else {
                        if panel.upgrade().is_some() {
                            window.close_dialog(cx);
                        }
                        return;
                    };
                    if let Some(change) = change {
                        workspace.mux_changed(&source, &info, &change, window, cx);
                    }
                    if let Some(panel) = panel.upgrade() {
                        // Killing the origin pane can also close the SSH tab that owns this dialog.
                        let Some((login, _)) = source
                            .read(cx)
                            .connection_for(Purpose::Terminal)
                            .filter(|(_, active)| {
                                Arc::ptr_eq(active, &connection)
                                    && workspace.task_index(source.entity_id()).is_some()
                            })
                        else {
                            window.close_dialog(cx);
                            return;
                        };
                        let known = workspace.mux_views(login, source.entity_id(), window, cx);
                        panel.update(cx, |manager, _| manager.known = known);
                        Manager::fetch(&panel, &workspace.shared.runtime, connection, cx);
                    }
                }
                Err(reason) => {
                    if let Some(panel) = panel.upgrade() {
                        panel.update(cx, |manager, cx| manager.loaded(Err(reason), cx));
                    } else {
                        window.push_notification(reason.to_string(), cx);
                    }
                }
            });
        })
        .detach();
    }
}
