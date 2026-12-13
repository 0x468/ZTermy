use gpui_kit::{base::Root, component::WindowExt, *};
use winsafe::{GetCursorPos, HWND, co};

use super::{Landing, Source, TaskTab, Workspace};
use crate::app::tab_order::{DraggedTab, Marker, PeerMarker, PeerPreview, Preview, drop_slot};

struct Peer {
    handle: AnyWindowHandle,
    view: Entity<Workspace>,
    mouse: Point<Pixels>,
}

impl Peer {
    // The source HWND owns mouse capture. The window under the cursor can be
    // obscured by another process or use a different display scale.
    fn under_cursor(window: &Window, cx: &App) -> Option<Self> {
        let screen = GetCursorPos().ok()?;
        let hwnd = HWND::WindowFromPoint(screen)?.GetAncestor(co::GA::ROOT)?;
        let id = hwnd.ptr() as isize;
        cx.windows()
            .into_iter()
            .filter(|h| *h != window.window_handle())
            .find_map(|handle| {
                let root = handle.downcast::<Root>()?.read(cx).ok()?;
                let view = root.view().clone().downcast::<Workspace>().ok()?;
                if view.read(cx).native != Some(id) {
                    return None;
                }
                let local = hwnd.ScreenToClient(screen).ok()?;
                let scale = hwnd.GetDpiForWindow() as f32 / 96.;
                Some(Self {
                    handle,
                    view,
                    mouse: point(px(local.x as f32 / scale), px(local.y as f32 / scale)),
                })
            })
    }

    fn track(self, preview: &mut Preview, task: &TaskTab, cx: &mut App) -> Option<PeerPreview> {
        self.handle
            .update(cx, |_, window, cx| {
                if window.has_active_dialog(cx) {
                    return None;
                }
                let to = self.view.read(cx);
                let marker = if to.tab_scroll.bounds().contains(&self.mouse) {
                    PeerMarker::Tabs(self.view.downgrade())
                } else {
                    // Avoid rebuilding both split trees on every terminal repaint.
                    let dest = to.incoming(&preview.drag, task, None, self.mouse, cx)?;
                    PeerMarker::Pane(dest.preview)
                };
                preview
                    .edge
                    .track(self.mouse, &to.tab_scroll, Axis::Horizontal, window);
                window.refresh();
                Some(PeerPreview {
                    handle: self.handle,
                    mouse: self.mouse,
                    marker,
                })
            })
            .ok()
            .flatten()
    }

    fn receive(self, source: Source, landing: Landing, preview: Entity<Preview>, cx: &mut App) {
        let _ = self.handle.update(cx, |_, window, cx| {
            if window.has_active_dialog(cx) {
                return;
            }
            if let Some(task) = source.take(cx, false) {
                preview.update(cx, |preview, _| preview.edge.keep());
                self.view
                    .update(cx, |to, cx| to.receive_task(task, landing, window, cx));
                window.activate_window();
            }
        });
    }
}

impl Preview {
    // A stationary pointer can target a different tab on every frame.
    pub(in crate::app) fn peer_marker(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(Point<Pixels>, Marker)> {
        let peer = self.peer.as_ref()?;
        if peer.handle != window.window_handle() || window.has_active_dialog(cx) {
            return None;
        }
        let marker = match &peer.marker {
            PeerMarker::Pane(bounds) => Marker::Merge(*bounds),
            PeerMarker::Tabs(target) => {
                let source = self.drag.owner.upgrade()?;
                let from = source.read(cx);
                let task = &from.tabs[from.movable_task(&self.drag, cx)?];
                let (landing, marker) = target
                    .upgrade()?
                    .read(cx)
                    .landing(&self.drag, task, peer.mouse, cx)?;
                let hover = match landing {
                    Landing::Split(dest) => Some((target.clone(), dest.target)),
                    Landing::Tab(_) => None,
                };
                self.hover.track(hover, cx);
                marker
            }
        };
        Some((peer.mouse, marker))
    }
}

impl Workspace {
    fn landing(
        &self,
        drag: &DraggedTab,
        task: &TaskTab,
        mouse: Point<Pixels>,
        cx: &App,
    ) -> Option<(Landing, Marker)> {
        if let Some(dest) = self.incoming(drag, task, None, mouse, cx) {
            return Some((Landing::Split(dest), Marker::Merge(dest.preview)));
        }
        let (slot, marker) = drop_slot(&self.tab_scroll, mouse)?;
        Some((Landing::Tab(slot), marker))
    }

    pub(in crate::app) fn drag_across(
        &mut self,
        event: &DragMoveEvent<DraggedTab>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(preview) = self.outgoing.as_ref().and_then(WeakEntity::upgrade) else {
            return;
        };
        let mouse = event.event.position;
        preview.update(cx, |preview, cx| {
            let old = preview.peer.as_ref().map(|p| p.handle);
            preview.peer = if !event.bounds.contains(&mouse)
                && let Some(index) = self.movable_task(&preview.drag, cx)
                && let Some(peer) = Peer::under_cursor(window, cx)
            {
                if preview
                    .peer
                    .as_ref()
                    .is_some_and(|p| p.handle == peer.handle && p.mouse == peer.mouse)
                {
                    return;
                }
                peer.track(preview, &self.tabs[index], cx)
            } else {
                None
            };
            if preview.peer.is_none() {
                preview
                    .edge
                    .track(mouse, &self.tab_scroll, Axis::Horizontal, window);
            }
            let over_tabs = match &preview.peer {
                Some(peer) => matches!(peer.marker, PeerMarker::Tabs(_)),
                None => self.tab_scroll.bounds().contains(&mouse),
            };
            let changed_window = old != preview.peer.as_ref().map(|p| p.handle);
            if changed_window || !over_tabs {
                preview.hover.track(None, cx);
            }
            if changed_window && let Some(previous) = old {
                let _ = previous.update(cx, |_, w, _| w.refresh());
            }
        });
    }

    pub(in crate::app) fn release_outside(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !cx.has_active_drag()
            || Bounds::new(Point::default(), window.viewport_size()).contains(&event.position)
        {
            return;
        }
        let Some(preview) = self.outgoing.take().and_then(|p| p.upgrade()) else {
            return;
        };
        let drag = preview.read(cx).drag.clone();
        let Some(index) = self.movable_task(&drag, cx) else {
            return;
        };
        if let Some(peer) = Peer::under_cursor(window, cx) {
            if let Some((landing, _)) =
                peer.view
                    .read(cx)
                    .landing(&drag, &self.tabs[index], peer.mouse, cx)
            {
                let source = Source {
                    handle: window.window_handle(),
                    drag,
                };
                cx.defer(move |cx| peer.receive(source, landing, preview, cx));
            }
        } else {
            self.open_detached(drag, event.position, window, cx);
        }
    }
}
