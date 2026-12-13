use gpui_kit::{component::ActiveTheme, prelude::FluentBuilder, *};

use super::{Workspace, edge_scroll::EdgeScroll};

pub(super) fn cancel_drag_on_escape(cx: &mut App) -> Subscription {
    cx.intercept_keystrokes(|event, window, cx| {
        if event.keystroke.key == "escape" {
            cx.stop_active_drag(window);
            window.prevent_default();
            cx.stop_propagation();
        }
    })
}

#[derive(Clone)]
pub(super) struct DraggedTab {
    pub id: EntityId,
    pub single: bool,
    pub(super) owner: WeakEntity<Workspace>,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Marker {
    Insert(Bounds<Pixels>),
    Merge(Bounds<Pixels>),
}

impl Marker {
    pub(super) fn view(self, origin: Point<Pixels>, cx: &App) -> Div {
        let theme = cx.theme();
        let (rect, fill) = match self {
            Self::Insert(rect) => (rect, div().rounded_full().bg(theme.drag_border)),
            Self::Merge(rect) => (
                rect,
                div()
                    .rounded(theme.radius)
                    .bg(theme.primary.opacity(0.18))
                    .border_2()
                    .border_color(theme.primary),
            ),
        };
        fill.absolute()
            .left(rect.left() - origin.x)
            .top(rect.top() - origin.y)
            .w(rect.size.width)
            .h(rect.size.height)
    }
}

pub(super) enum PeerMarker {
    Tabs(WeakEntity<Workspace>),
    Pane(Bounds<Pixels>),
}

pub(super) fn drag_label(
    origin: Point<Pixels>,
    mouse: Point<Pixels>,
    width: Pixels,
    window: &Window,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let bounds = window.viewport_size();
    div()
        .relative()
        .left(mouse.x.min(bounds.width - width) - origin.x)
        .top((mouse.y + px(12.)).min(bounds.height - px(38.)) - origin.y)
        .max_w(width)
        .px_3()
        .py_1()
        .rounded(theme.radius)
        .border_1()
        .border_color(theme.border)
        .bg(theme.tokens.tab_active)
        .text_color(theme.tab_foreground)
        .shadow_md()
}

pub(super) struct PeerPreview {
    pub handle: AnyWindowHandle,
    pub mouse: Point<Pixels>,
    pub marker: PeerMarker,
}

pub(super) struct Preview {
    pub(super) drag: DraggedTab,
    source: AnyWindowHandle,
    pub(super) peer: Option<PeerPreview>,
    title: SharedString,
    offset: Point<Pixels>,
    scroll: ScrollHandle,
    pub(super) edge: EdgeScroll,
    _cancel: Subscription,
}

impl DraggedTab {
    pub(super) fn new(id: EntityId, single: bool, cx: &Context<Workspace>) -> Self {
        Self {
            id,
            single,
            owner: cx.weak_entity(),
        }
    }

    pub(super) fn attach<T: StatefulInteractiveElement>(
        self,
        tab: T,
        title: SharedString,
        scroll: ScrollHandle,
    ) -> T {
        tab.on_drag(self, move |drag, offset, window, cx| {
            let preview = cx.new(|cx| {
                cx.on_release(|preview: &mut Preview, cx| {
                    preview.edge.restore();
                    if let Some(peer) = &preview.peer {
                        let _ = peer.handle.update(cx, |_, window, _| window.refresh());
                    }
                })
                .detach();
                Preview {
                    source: window.window_handle(),
                    peer: None,
                    drag: drag.clone(),
                    title: title.clone(),
                    offset,
                    scroll: scroll.clone(),
                    edge: EdgeScroll::default(),
                    _cancel: cancel_drag_on_escape(cx),
                }
            });
            let _ = drag
                .owner
                .update(cx, |owner, _| owner.outgoing = Some(preview.downgrade()));
            preview
        })
    }
}

// Kit lays out the tabs before applying the scroll offset. Use the same
// insertion boundary for the preview and the final mouse-up.
pub(super) fn drop_slot(scroll: &ScrollHandle, mouse: Point<Pixels>) -> Option<(usize, Marker)> {
    let viewport = scroll.bounds();
    if !viewport.contains(&mouse) {
        return None;
    }
    let x = mouse.x - scroll.offset().x;
    let mut slot = 0;
    let mut edge = viewport.left();
    while let Some(tab) = scroll.bounds_for_item(slot) {
        if x < tab.center().x {
            edge = tab.left();
            break;
        }
        edge = tab.right();
        slot += 1;
    }
    let marker =
        (edge + scroll.offset().x).clamp(viewport.left() + px(1.), viewport.right() - px(1.));
    let rect = Bounds::new(
        point(marker - px(1.), viewport.top() + px(5.)),
        size(px(2.), viewport.size.height - px(10.)),
    );
    Some((slot, Marker::Insert(rect)))
}

impl Render for Preview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // GPUI places the same drag view in every window, relative to that
        // window's last local pointer position. Only the source has capture.
        let origin = window.mouse_position() - self.offset;
        let handle = window.window_handle();
        let (mouse, preview) = if self.source == handle {
            let mouse = window.mouse_position();
            if !Bounds::new(Point::default(), window.viewport_size()).contains(&mouse) {
                return div().into_any_element();
            }
            let preview = self
                .drag
                .owner
                .upgrade()
                .and_then(|owner| owner.read(cx).destination(&self.drag, mouse, cx))
                .map(|d| Marker::Merge(d.preview))
                .or_else(|| drop_slot(&self.scroll, mouse).map(|(_, marker)| marker));
            (mouse, preview)
        } else if let Some((mouse, marker)) = self.peer_marker(window, cx) {
            (mouse, Some(marker))
        } else {
            return div().into_any_element();
        };
        div()
            .relative()
            .when_some(preview, |layer, marker| {
                layer.child(marker.view(origin, cx))
            })
            .child(
                drag_label(origin, mouse, px(210.), window, cx).child(
                    div()
                        .truncate()
                        .text_ellipsis_middle()
                        .child(self.title.clone()),
                ),
            )
            .into_any_element()
    }
}

impl Workspace {
    pub(super) fn wheel_index(current: usize, count: usize, previous: bool) -> Option<usize> {
        (count > 1).then(|| (current + if previous { count - 1 } else { 1 }) % count)
    }

    // Register before Kit's horizontal scroll mask. Precise swipes still pan the tab strip.
    pub(super) fn wheel_switch<T: 'static>(
        target: impl Fn(&Self, bool) -> Option<T> + 'static,
        select: impl Fn(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let owner = cx.weak_entity();
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hitbox, window, _| {
                window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                    if !phase.capture()
                        || !hitbox.should_handle_scroll(window)
                        || event.modifiers != Modifiers::default()
                        || cx.has_active_drag()
                    {
                        return;
                    }
                    let ScrollDelta::Lines(delta) = event.delta else {
                        return;
                    };
                    if delta.y == 0. {
                        return;
                    }
                    let _ = owner.update(cx, |this, cx| {
                        // Several wheel events can arrive between frames.
                        if let Some(next) = target(this, delta.y > 0.) {
                            select(this, next, window, cx);
                            cx.stop_propagation();
                        }
                    });
                });
            },
        )
        .absolute()
        .size_full()
    }

    pub(super) fn drop_tab(
        &mut self,
        drag: &DraggedTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(preview) = self.outgoing.take().and_then(|p| p.upgrade()) {
            preview.update(cx, |preview, _| preview.edge.keep());
        }
        if let Some(dest) = self.destination(drag, window.mouse_position(), cx) {
            self.merge(drag, dest, window, cx);
        } else if let Some((slot, _)) = drop_slot(&self.tab_scroll, window.mouse_position())
            && let Some(from) = self.task_index(drag.id)
        {
            if drag.single {
                self.separate(drag.id, slot, window, cx);
            } else {
                let to = slot - usize::from(slot > from);
                self.move_tab(from, to, cx);
            }
        }
    }

    pub(super) fn shift_tab(&mut self, from: usize, delta: isize, cx: &mut Context<Self>) {
        let to = from.saturating_add_signed(delta).min(self.tabs.len() - 1);
        self.move_tab(from, to, cx);
    }

    fn move_tab(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        if from == to {
            return;
        }
        let moved = self.tabs.remove(from);
        self.tabs.insert(to, moved);
        let new_index = |index| {
            if index == from {
                to
            } else if (from..=to).contains(&index) {
                index - 1
            } else if (to..from).contains(&index) {
                index + 1
            } else {
                index
            }
        };
        self.active = new_index(self.active);
        if let Some(edit) = &mut self.editing_name {
            edit.index = new_index(edit.index);
        }
        self.hovered_tab = None;
        self.tab_scroll.scroll_to_item(to);
        cx.notify();
    }
}
