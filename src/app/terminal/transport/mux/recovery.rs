use super::{
    Action, Bytes, Endpoint, HashMap, HashSet, MAX_QUEUED, Port, Reply, Router, Sink, mpsc,
};

pub(super) enum Pending {
    Create(Reply<Port>),
    Recover {
        requested: HashSet<u32>,
        ports: HashMap<u32, Port>,
        reply: Reply<HashMap<u32, Port>>,
    },
}

const CHANGED: &str = "tmux 窗格已变化，请刷新后重试";

impl Pending {
    // These ports hold the control sender, and nobody can read their queues
    // until RecoveryDone. Don't let a canceled or flooded batch block its own
    // final reply and every other terminal on the connection.
    pub(super) async fn release_unread(
        pending: &mut Option<Self>,
        panes: &HashMap<u32, Sink>,
        queued: usize,
    ) {
        if let Some(Self::Recover { ports, reply, .. }) = pending
            && !ports.is_empty()
        {
            if queued < MAX_QUEUED
                || ports
                    .keys()
                    .filter_map(|id| panes.get(id))
                    .map(|s| s.pending)
                    .sum::<usize>()
                    < MAX_QUEUED
            {
                reply.closed().await;
            }
            ports.clear();
        } else {
            std::future::pending().await
        }
    }
}

impl Router {
    pub(super) fn visible(&self, id: u32) -> bool {
        self.panes.get(&id).is_some_and(|s| !s.is_closed())
    }

    // A management command may have added a detached window since the handshake.
    // Prefer current resize events over the (potentially older) manager snapshot.
    pub(super) fn discover(&mut self, views: Vec<super::mux::WindowInfo>) {
        for view in views {
            if !view.automatic && !view.name.is_empty() {
                self.names.insert(view.id, view.name);
            }
            let layout = self
                .windows
                .entry(view.id)
                .or_insert_with(|| view.layout.clone());
            if view.panes.iter().any(|p| layout.size(p.id).is_none()) {
                *layout = view.layout;
            }
        }
    }

    fn hidden(&self, id: u32) -> Option<(u32, super::GridSize, Option<String>)> {
        if let Some(sink) = self.panes.get(&id) {
            return sink.is_closed().then(|| {
                (
                    sink.window,
                    sink.size,
                    self.names
                        .get(&sink.window)
                        .cloned()
                        .or_else(|| sink.name.clone()),
                )
            });
        }
        self.windows
            .iter()
            .find_map(|(&win, layout)| Some((win, layout.size(id)?, self.names.get(&win).cloned())))
    }

    pub(super) fn begin_recovery(&mut self, ids: &[u32], reply: Reply<HashMap<u32, Port>>) -> bool {
        if self.pending.is_some() {
            let _ = reply.send(Err(anyhow::anyhow!("正在创建或恢复窗格")));
            return false;
        }
        if ids.is_empty() || !ids.iter().all(|id| self.hidden(*id).is_some()) {
            let _ = reply.send(Err(anyhow::anyhow!(CHANGED)));
            return false;
        }
        self.pending = Some(Pending::Recover {
            requested: ids.iter().copied().collect(),
            ports: HashMap::new(),
            reply,
        });
        true
    }

    pub(super) fn recovered(
        &mut self,
        id: u32,
        screen: Bytes,
        tx: &mpsc::WeakUnboundedSender<Action>,
    ) {
        let Some((window, size, name)) = self.hidden(id) else {
            return;
        };
        // Bind at the snapshot boundary. Live output may precede the next pane's reply.
        if let Some(Pending::Recover {
            requested,
            ports,
            reply,
        }) = &mut self.pending
            && !reply.is_closed()
            && requested.contains(&id)
            && let Some(tx) = tx.upgrade()
        {
            let endpoint = Endpoint::new(
                id,
                self.identity,
                self.client,
                self.proportions.clone(),
                size,
                tx,
            );
            let (fresh, port) = Sink::open(window, name, endpoint, screen);
            self.panes.insert(id, fresh);
            ports.insert(id, port);
        }
    }

    pub(super) fn finish_recovery(&mut self) {
        if let Some(Pending::Recover {
            requested,
            ports,
            reply,
        }) = self
            .pending
            .take_if(|p| matches!(p, Pending::Recover { .. }))
        {
            let result = if requested.len() == ports.len()
                && ports.keys().all(|id| self.panes.contains_key(id))
            {
                Ok(ports)
            } else {
                Err(anyhow::anyhow!(CHANGED))
            };
            let _ = reply.send(result);
        }
    }
}
