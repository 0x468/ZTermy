mod model;
mod mux;
mod offline;
mod placement;
mod startup;

use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use gpui_kit::*;

use super::{Workspace, preferences, settings::Startup, theme};
use model::FILE;
pub(super) use model::{Frame, Leaf, Remote, Target, load};
pub(super) use offline::{Decision, Offline};
use placement::WindowTracker;
pub(super) use placement::{Placement, WINDOW_FILE};

struct Tracked {
    owner: Option<WeakEntity<Workspace>>,
    placement: Placement,
    last: Option<Frame>,
}

// A single ordered writer serves all windows, including the last window after
// its view is released. No worker owns a terminal or a connection.
pub(super) struct Journal {
    _lease: fs::File,
    directory: PathBuf,
    enabled: bool,
    paused: bool,
    windows: Vec<Tracked>,
    last_closed: Option<Placement>,
    timer: Option<Task<()>>,
    writer: Option<Task<()>>,
    retry: bool,
    last: Arc<[Frame]>,
}
impl Global for Journal {}

pub(super) fn install(
    lease: fs::File,
    directory: &Path,
    mode: Startup,
    last: Vec<Frame>,
    cx: &mut App,
) {
    cx.set_global(Journal {
        _lease: lease,
        directory: directory.to_owned(),
        enabled: mode != Startup::Off,
        paused: !last.is_empty(),
        windows: Vec::new(),
        last_closed: None,
        timer: None,
        writer: None,
        retry: false,
        last: last.into(),
    });
    cx.on_app_quit(|cx| {
        cx.update_global::<Journal, _>(|journal, cx| {
            journal.timer = None;
            journal.flush(None, cx);
            journal.paused = true;
            let placement = journal
                .windows
                .iter()
                .find(|slot| slot.owner.is_some())
                .map(|slot| slot.placement)
                .or(journal.last_closed);
            let directory = journal.directory.clone();
            let writer = journal.writer.take();
            cx.background_executor().spawn(async move {
                if let Some(placement) = placement
                    && preferences::write(&directory, WINDOW_FILE, &placement).is_err()
                {
                    eprintln!("无法保存窗口位置");
                }
                if let Some(writer) = writer {
                    writer.await;
                }
            })
        })
    })
    .detach();
}

pub(super) fn mode_changed(mode: Startup, cx: &mut App) {
    cx.update_global::<Journal, _>(|journal, cx| {
        journal.enabled = mode != Startup::Off;
        if journal.enabled {
            journal.schedule(cx);
        } else {
            journal.timer = None;
            journal.windows.retain(|slot| slot.owner.is_some());
            for slot in &mut journal.windows {
                slot.last = None;
            }
            journal.write(Vec::new(), cx);
        }
    });
}

pub(super) fn track(window: &mut Window, cx: &mut Context<Workspace>) {
    if !cx.has_global::<Journal>() {
        return;
    }
    let owner = cx.weak_entity();
    let id = owner.entity_id();
    let mut tracker = WindowTracker::new(window);
    let placement = tracker.capture(window, cx);
    cx.global_mut::<Journal>().windows.push(Tracked {
        owner: Some(owner),
        placement,
        last: None,
    });
    cx.observe_self(|_, cx| cx.update_global::<Journal, _>(|journal, cx| journal.schedule(cx)))
        .detach();
    cx.observe_window_bounds(window, move |_, window, cx| {
        // WM_MOVE also fires on minimize, when GPUI reports a windowed state.
        if tracker.minimized() {
            return;
        }
        cx.update_global::<Journal, _>(|journal, cx| {
            let slot = journal.slot(id);
            slot.placement = tracker.capture(window, cx);
            journal.schedule(cx);
        });
    })
    .detach();
    cx.on_release(move |view, cx| {
        cx.update_global::<Journal, _>(|journal, cx| {
            journal.last_closed = Some(journal.slot(id).placement);
            if !journal.enabled || journal.paused {
                journal.windows.retain(|s| !s.matches(id));
                return;
            }
            journal.flush(Some((id, view)), cx);
        });
    })
    .detach();
}

impl Tracked {
    fn matches(&self, id: EntityId) -> bool {
        self.owner
            .as_ref()
            .is_some_and(|view| view.entity_id() == id)
    }
}

impl Journal {
    fn slot(&mut self, id: EntityId) -> &mut Tracked {
        self.windows
            .iter_mut()
            .find(|slot| slot.matches(id))
            .unwrap()
    }

    fn schedule(&mut self, cx: &mut App) {
        if !self.enabled || self.paused || self.timer.is_some() {
            return;
        }
        let delay = cx.background_executor().timer(Duration::from_millis(400));
        self.timer = Some(cx.spawn(async move |cx| {
            delay.await;
            cx.update(|cx| {
                cx.update_global::<Journal, _>(|journal, cx| {
                    journal.timer = None;
                    journal.flush(None, cx);
                });
            });
        }));
    }

    fn flush(&mut self, closing: Option<(EntityId, &Workspace)>, cx: &mut App) {
        if self.paused {
            return;
        }
        if !self.enabled {
            if self.retry {
                self.write(vec![], cx);
            }
            return;
        }
        // Keep windows closed in succession together. A further edit in a
        // surviving window starts the next layout without its closed siblings.
        let mut edited = false;
        for slot in &mut self.windows {
            if let Some(view) = slot.owner.as_ref().and_then(WeakEntity::upgrade) {
                let next = Frame::capture(view.read(cx), slot.placement, cx);
                edited |= next != slot.last;
                slot.last = next;
            }
        }
        if edited {
            self.windows.retain(|slot| slot.owner.is_some());
        }
        if let Some((id, view)) = closing {
            let slot = self.slot(id);
            slot.owner = None;
            slot.last = Frame::capture(view, slot.placement, cx);
            self.windows
                .retain(|slot| slot.owner.is_some() || slot.last.is_some());
        }
        let frames = self.windows.iter().filter_map(|slot| slot.last.as_ref());
        if self.retry || !frames.clone().eq(self.last.iter()) {
            self.write(frames.cloned().collect(), cx);
        }
    }

    fn write(&mut self, frames: Vec<Frame>, cx: &mut App) {
        self.last = frames.into();
        let frames = self.last.clone();
        let directory = self.directory.clone();
        let previous = self.writer.take();
        self.retry = false;
        self.writer = Some(preferences::enqueue(
            previous,
            move || store(&directory, &frames),
            |cx| {
                cx.global_mut::<Journal>().retry = true;
                if let Some(window) = cx.active_window() {
                    let _ = window.update(cx, |_, window, cx| {
                        theme::warn::<Journal>("无法更新工作区记录，请检查数据目录", window, cx)
                    });
                }
            },
            cx,
        ));
    }
}

fn store(directory: &Path, frames: &[Frame]) -> anyhow::Result<()> {
    if frames.is_empty() {
        match fs::remove_file(directory.join(FILE)) {
            Err(err) if err.kind() != ErrorKind::NotFound => Err(err.into()),
            _ => Ok(()),
        }
    } else {
        preferences::write(directory, FILE, &frames)
    }
}
