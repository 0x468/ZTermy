//! One SSH control channel, one bounded output queue and OSC parser per remote PTY.
mod proportions;
mod recovery;
pub(in crate::app) use proportions::Proportions;
mod sink;
#[cfg(test)]
mod tests;
use recovery::Pending;
use sink::Sink;
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

use anyhow::{Result, bail, ensure};
use bytes::Bytes;
use russh::ChannelMsg;
use tokio::{
    runtime::Handle,
    sync::{mpsc, oneshot},
};
use ztermy::{
    ssh::{
        TerminalChannel,
        mux::{self, Create, Event, RemoteWindow, layout::Layout},
    },
    terminal::GridSize,
};

use super::{Channels, Command, Input, OUTPUT_CAPACITY, Output, Reports};

const MAX_QUEUED: usize = 4 * 1024 * 1024;

pub(in crate::app) struct WindowParts {
    pub info: RemoteWindow,
    pub ports: HashMap<u32, Port>,
}

pub(in crate::app) struct Port {
    pub(in crate::app::terminal) name: Option<String>,
    pub(in crate::app) endpoint: Endpoint,
    pub(in crate::app::terminal) size: GridSize,
    pub(in crate::app::terminal) channels: Channels,
}

#[derive(Clone)]
pub(in crate::app) struct Endpoint {
    pub pane: u32,
    pub identity: mux::Identity,
    pub client: mux::ClientId,
    pub proportions: Proportions,
    actual: GridSize,
    requested: Option<GridSize>,
    tx: mpsc::UnboundedSender<Action>,
}

type Reply<T> = oneshot::Sender<Result<T>>;

enum Action {
    Forward(u32, Command),
    Select(u32),
    Create(u32, Create, Reply<Port>),
    Recover(Vec<u32>, Reply<HashMap<u32, Port>>),
    Discover(Vec<mux::WindowInfo>),
    Detach,
}

impl Endpoint {
    fn new(
        pane: u32,
        identity: mux::Identity,
        client: mux::ClientId,
        proportions: Proportions,
        actual: GridSize,
        tx: mpsc::UnboundedSender<Action>,
    ) -> Self {
        Self {
            pane,
            identity,
            client,
            proportions,
            actual,
            tx,
            requested: None,
        }
    }

    pub(super) fn send(&self, command: Command) -> Result<(), ()> {
        self.tx
            .send(Action::Forward(self.pane, command))
            .map_err(|_| ())
    }

    pub(in crate::app) fn is_closed(&self) -> bool {
        self.tx.is_closed()
    }

    pub(in crate::app::terminal) fn grid(&mut self, requested: GridSize) -> GridSize {
        if self.requested.replace(requested) != Some(requested) {
            let _ = self.send(Command::Resize(requested));
        }
        self.resized(self.actual)
    }

    pub(in crate::app::terminal) fn resized(&mut self, size: GridSize) -> GridSize {
        let mut grid = self.requested.unwrap_or(size);
        grid.cols = size.cols;
        grid.rows = size.rows;
        self.actual = grid;
        grid
    }

    pub fn focus(&self) {
        let _ = self.tx.send(Action::Select(self.pane));
    }
    pub fn detach(&self) {
        let _ = self.tx.send(Action::Detach);
    }
    pub fn same_session(&self, other: &Self) -> bool {
        self.tx.same_channel(&other.tx)
    }
    pub async fn create(&self, kind: Create) -> Result<Port> {
        self.request(|reply| Action::Create(self.pane, kind, reply))
            .await
    }
    pub fn discover(&self, views: &[mux::WindowInfo]) {
        let _ = self.tx.send(Action::Discover(views.to_vec()));
    }

    pub async fn recover(&self, ids: Vec<u32>) -> Result<HashMap<u32, Port>> {
        self.request(|reply| Action::Recover(ids, reply)).await
    }
    async fn request<T>(&self, action: impl FnOnce(Reply<T>) -> Action) -> Result<T> {
        let (tx, rx) = oneshot::channel();
        if self.tx.send(action(tx)).is_err() {
            bail!("复用会话已断开")
        }
        rx.await.map_err(|_| anyhow::anyhow!("复用会话已断开"))?
    }
}

#[derive(Default)]
struct Router {
    identity: mux::Identity,
    client: mux::ClientId,
    proportions: Proportions,
    panes: HashMap<u32, Sink>,
    windows: HashMap<u32, Layout>,
    names: HashMap<u32, String>,
    sizes: HashMap<u32, GridSize>,
    dirty: HashSet<u32>,
    pending: Option<Pending>,
}

impl Router {
    fn port(
        &mut self,
        info: &RemoteWindow,
        pane: u32,
        tx: &mpsc::UnboundedSender<Action>,
        screen: Bytes,
    ) -> Port {
        let size = info.layout.size(pane).unwrap();
        let endpoint = Endpoint::new(
            pane,
            self.identity,
            self.client,
            self.proportions.clone(),
            size,
            tx.clone(),
        );
        let (sink, port) = Sink::open(info.id, info.name.clone(), endpoint, screen);
        self.panes.insert(pane, sink);
        port
    }

    fn layout(&mut self, window: u32, layout: Option<Layout>, host: &str) {
        if let Some(old) = self.windows.remove(&window) {
            for id in old.panes() {
                if let Some(size) = layout.as_ref().and_then(|new| new.size(id)) {
                    if let Some(sink) = self.panes.get_mut(&id) {
                        sink.resize(size);
                    }
                } else if let Some(pane) = self.panes.remove(&id) {
                    self.sizes.remove(&id);
                    pane.finish(host, "tmux 窗格已退出".into());
                }
            }
        }
        if let Some(layout) = layout {
            self.windows.insert(window, layout);
        } else {
            self.names.remove(&window);
            self.proportions.forget(window);
        }
    }

    fn event(
        &mut self,
        event: Event,
        host: &str,
        tx: &mpsc::WeakUnboundedSender<Action>,
    ) -> Result<()> {
        match event {
            Event::Data(id, data) => {
                if let Some(sink) = self.panes.get_mut(&id) {
                    sink.data(host, data);
                }
            }
            Event::Added(info) => {
                if let Some(Pending::Create(pending)) =
                    self.pending.take_if(|p| matches!(p, Pending::Create(_)))
                    && let Some(tx) = tx.upgrade()
                {
                    ensure!(
                        !self.panes.contains_key(&info.focused),
                        "tmux 返回了已存在的窗格"
                    );
                    let port = self.port(&info, info.focused, &tx, Bytes::new());
                    self.layout(info.id, Some(info.layout), host);
                    let _ = pending.send(Ok(port));
                }
            }
            Event::Layout(id, layout) => {
                if self.windows.get(&id) != Some(&layout) {
                    self.layout(id, Some(layout), host);
                }
            }
            Event::Removed(id) => self.layout(id, None, host),
            Event::Recovered(id, screen) => self.recovered(id, screen, tx),
            Event::RecoveryDone => self.finish_recovery(),
            Event::Rejected => match self.pending.take() {
                Some(Pending::Create(reply)) => {
                    let _ = reply.send(Err(anyhow::anyhow!("无法创建 tmux 窗格，请检查可用空间")));
                }
                Some(Pending::Recover { reply, .. }) => {
                    let _ = reply.send(Err(anyhow::anyhow!("无法恢复 tmux 窗格，请刷新后重试")));
                }
                None => bail!("tmux 拒绝了终端操作"),
            },
        }
        Ok(())
    }

    fn resize(&mut self) -> String {
        let mut commands = String::new();
        for id in self.dirty.drain() {
            if let Some(layout) = self.windows.get(&id) {
                self.proportions.before_resize(id, layout, &self.panes);
                commands.push_str(&layout.resize_commands(id, &self.sizes));
            }
        }
        commands
    }
}

pub(in crate::app) fn start(
    open: TerminalChannel,
    host: String,
    runtime: &Handle,
) -> Vec<WindowParts> {
    let mut control = open.control.unwrap();
    let (tx, mut actions) = mpsc::unbounded_channel();
    let mut router = Router {
        identity: control.identity,
        client: control.client,
        ..Router::default()
    };
    let mut parts = Vec::new();
    for info in std::mem::take(&mut control.windows) {
        let mut ports = HashMap::new();
        for pane in info.layout.panes() {
            if let Some(screen) = control.take_screen(pane) {
                let port = router.port(&info, pane, &tx, screen);
                ports.insert(pane, port);
            }
        }
        router.windows.insert(info.id, info.layout.clone());
        if let Some(name) = info.name.clone() {
            router.names.insert(info.id, name);
        }
        if !ports.is_empty() {
            parts.push(WindowParts { info, ports });
        }
    }
    // Holding a live sender here would keep detached sessions connected forever.
    let sender = tx.downgrade();
    runtime.spawn(async move {
        let (mut read, write) = open.channel.split();
        let pump = async {
            for event in control.receive_for(&[], |id| router.visible(id))? {
                router.event(event, &host, &sender)?;
            }
            let resize = tokio::time::sleep(Duration::ZERO);
            tokio::pin!(resize);
            let mut flush = tokio::time::interval(Duration::from_millis(4));
            flush.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                let queued: usize = router.panes.values().map(|s| s.pending).sum();
                tokio::select! {
                    msg = read.wait(), if queued < MAX_QUEUED => match msg {
                        Some(ChannelMsg::Data { data }) => {
                            for event in control.receive_for(&data, |id| router.visible(id))? {
                                router.event(event, &host, &sender)?;
                            }
                        }
                        Some(ChannelMsg::ExitStatus { .. }) => break Ok("tmux 连接已结束"),
                        Some(ChannelMsg::Close) | None => break Ok("连接已断开"),
                        _ => {}
                    },
                    _ = Pending::release_unread(&mut router.pending, &router.panes, queued), if router.pending.is_some() => {},
                    _ = flush.tick(), if queued > 0 => {
                        for sink in router.panes.values_mut() {
                            if sink.pending > 0 { sink.flush(&host); }
                        }
                    },
                    _ = &mut resize, if !router.dirty.is_empty() => {
                        let commands = router.resize();
                        if !commands.is_empty() { write.data_bytes(commands).await?; }
                    },
                    action = actions.recv() => match action {
                        None | Some(Action::Detach) => break Ok("复用会话已分离"),
                        Some(Action::Select(pane)) => {
                            if let Some(sink) = router.panes.get(&pane) {
                                write.data_bytes(format!("select-window -t @{}\nselect-pane -t %{pane}\n", sink.window)).await?;
                            }
                        }
                        Some(Action::Create(pane, kind, callback)) => {
                            if router.pending.is_some() {
                                let _ = callback.send(Err(anyhow::anyhow!("正在创建或恢复窗格")));
                            } else if router.windows.values().map(|w| w.panes().len()).sum::<usize>() >= mux::MAX_PANES {
                                let _ = callback.send(Err(anyhow::anyhow!("复用会话最多支持 {} 个窗格", mux::MAX_PANES)));
                            } else {
                                router.pending = Some(Pending::Create(callback));
                                write.data_bytes(kind.command(pane)).await?;
                            }
                        }
                        Some(Action::Discover(views)) => router.discover(views),
                        Some(Action::Recover(ids, callback)) => {
                            if router.begin_recovery(&ids, callback) {
                                write.data_bytes(control.restore(ids)).await?;
                            }
                        }
                        Some(Action::Forward(id, command)) => {
                            let Some(sink) = router.panes.get(&id) else { continue };
                            match command {
                                Command::Input(bytes) => for chunk in bytes.chunks(512) {
                                    write.data_bytes(mux::input(id, chunk)).await?;
                                },
                                Command::Paste(text) => for chunk in mux::paste(id, &text) {
                                    write.data_bytes(chunk).await?;
                                },
                                Command::Resize(size) => {
                                    if router.dirty.is_empty() {
                                        resize.as_mut().reset(tokio::time::Instant::now() + Duration::from_millis(16));
                                    }
                                    router.sizes.insert(id, size);
                                    router.dirty.insert(sink.window);
                                }
                            }
                        }
                    }
                }
            }
        };
        let result: Result<&str> = pump.await;
        let reason = result.map(str::to_owned).unwrap_or_else(|e| e.to_string());
        drop(read);
        let _ = write.close().await;
        for (_,sink) in router.panes {
            sink.finish(&host,reason.clone());
        }
    });
    parts
}
