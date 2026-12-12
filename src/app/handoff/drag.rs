use gpui_kit::{base::Root, component::WindowExt, *};
use winsafe::{GetCursorPos, HWND, co};

use super::{Landing, Source, TaskTab, Workspace};
use crate::app::tab_order::{DraggedTab, Marker, drop_slot};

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

    fn landing(
        &self,
        drag: &DraggedTab,
        task: &TaskTab,
        cx: &mut App,
    ) -> Option<(Landing, Marker)> {
        self.handle
            .update(cx, |_, window, cx| {
                if window.has_active_dialog(cx) {
                    return None;
                }
                let to = self.view.read(cx);
                if let Some(dest) = to.incoming(drag, task, None, self.mouse, cx) {
                    return Some((Landing::Split(dest), Marker::Merge(dest.preview)));
                }
                let (slot, marker) = drop_slot(&to.tab_scroll, self.mouse)?;
                Some((Landing::Tab(slot), marker))
            })
            .ok()
            .flatten()
    }

    fn receive(self, source: Source, landing: Landing, cx: &mut App) {
        let _ = self.handle.update(cx, |_, window, cx| {
            if window.has_active_dialog(cx) {
                return;
            }
            if let Some(task) = source.take(cx, false) {
                self.view
                    .update(cx, |to, cx| to.receive_task(task, landing, window, cx));
                window.activate_window();
            }
        });
    }
}

impl Workspace {
    pub(in crate::app) fn drag_across(
        &mut self,
        event: &DragMoveEvent<DraggedTab>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(preview) = self.outgoing.as_ref().and_then(WeakEntity::upgrade) else {
            return;
        };
        let outside = !event.bounds.contains(&event.event.position);
        let next = if outside && let Some(peer) = Peer::under_cursor(window, cx) {
            let drag = event.drag(cx).clone();
            self.movable_task(&drag, cx).and_then(|index| {
                let (_, marker) = peer.landing(&drag, &self.tabs[index], cx)?;
                Some((peer.handle, peer.mouse, marker))
            })
        } else {
            None
        };
        let old = preview.read(cx).peer;
        if old == next {
            return;
        }
        preview.update(cx, |preview, _| preview.peer = next);
        if let Some((previous, ..)) = old
            && next.is_none_or(|(h, ..)| previous != h)
        {
            let _ = previous.update(cx, |_, w, _| w.refresh());
        }
        if let Some((handle, ..)) = next {
            let _ = handle.update(cx, |_, w, _| w.refresh());
        }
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
            if let Some((landing, _)) = peer.landing(&drag, &self.tabs[index], cx) {
                let source = Source {
                    handle: window.window_handle(),
                    drag,
                };
                cx.defer(move |cx| peer.receive(source, landing, cx));
            }
        } else {
            self.open_detached(drag, event.position, window, cx);
        }
    }
}
