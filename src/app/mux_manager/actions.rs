use super::*;
use crate::app::Pane;

impl Workspace {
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
