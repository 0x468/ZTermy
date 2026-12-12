use std::time::Instant;

use gpui_kit::{component::ActiveTheme, prelude::FluentBuilder, *};

use super::{Workspace, tab_strip::MAX_TAB_WIDTH};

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

pub(super) struct Preview {
    pub(super) drag: DraggedTab,
    source: AnyWindowHandle,
    pub(super) peer: Option<(AnyWindowHandle, Point<Pixels>, Marker)>,
    title: SharedString,
    offset: Point<Pixels>,
    scroll: ScrollHandle,
    start: Point<Pixels>,
    last_frame: Instant,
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
                    if let Some((handle, ..)) = preview.peer {
                        let _ = handle.update(cx, |_, window, _| window.refresh());
                    }
                })
                .detach();
                Preview {
                    source: window.window_handle(),
                    peer: None,
                    drag: drag.clone(),
                    title: title.clone(),
                    offset,
                    start: scroll.offset(),
                    scroll: scroll.clone(),
                    last_frame: Instant::now(),
                    _cancel: cx.intercept_keystrokes(|event, window, cx| {
                        if event.keystroke.key == "escape" {
                            cx.stop_active_drag(window);
                            window.prevent_default();
                            cx.stop_propagation();
                        }
                    }),
                }
            });
            let _ = drag
                .owner
                .update(cx, |owner, _| owner.outgoing = Some(preview.downgrade()));
            preview
        })
    }
}

impl Preview {
    fn scroll_at_edge(&mut self, mouse: Point<Pixels>, window: &Window) {
        let now = Instant::now();
        let seconds = (now - self.last_frame).as_secs_f32();
        self.last_frame = now;
        let area = self.scroll.bounds();
        if !area.contains(&mouse) {
            return;
        }
        let left = (area.left() + px(36.) - mouse.x).max(px(0.));
        let right = (mouse.x + px(36.) - area.right()).max(px(0.));
        let offset = self.scroll.offset();
        let x = (offset.x + (left - right) * (seconds * 18.))
            .clamp(-self.scroll.max_offset().x, px(0.));
        if x != offset.x {
            self.scroll.set_offset(point(x, offset.y));
            window.request_animation_frame();
        }
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        // Edge scrolling is temporary. A successful move requests its own reveal.
        self.scroll.set_offset(self.start);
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
    let marker = (edge + scroll.offset().x).clamp(viewport.left(), viewport.right());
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
            self.scroll_at_edge(mouse, window);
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
        } else if let Some((_, mouse, marker)) = self.peer.filter(|(peer, ..)| *peer == handle) {
            (mouse, Some(marker))
        } else {
            return div().into_any_element();
        };
        let offset = mouse - origin;
        let theme = cx.theme();
        div()
            .relative()
            .when_some(preview, |layer, marker| {
                let (rect, fill) = match marker {
                    Marker::Insert(rect) => (rect, div().rounded_full().bg(theme.drag_border)),
                    Marker::Merge(rect) => (
                        rect,
                        div()
                            .rounded(theme.radius)
                            .bg(theme.primary.opacity(0.18))
                            .border_2()
                            .border_color(theme.primary),
                    ),
                };
                layer.child(
                    fill.absolute()
                        .left(rect.left() - origin.x)
                        .top(rect.top() - origin.y)
                        .w(rect.size.width)
                        .h(rect.size.height),
                )
            })
            .child(
                div()
                    .relative()
                    .left(
                        offset
                            .x
                            .min(window.viewport_size().width - origin.x - MAX_TAB_WIDTH),
                    )
                    .top(
                        (offset.y + px(12.))
                            .min(window.viewport_size().height - origin.y - px(38.)),
                    )
                    .max_w(MAX_TAB_WIDTH)
                    .px_3()
                    .py_1()
                    .rounded(theme.radius)
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.tokens.tab_active)
                    .text_color(theme.tab_foreground)
                    .shadow_md()
                    .child(div().truncate().child(self.title.clone())),
            )
            .into_any_element()
    }
}

impl Workspace {
    // Register before Kit's horizontal scroll mask. Precise swipes still pan the tab strip.
    pub(super) fn wheel_switch(cx: &Context<Self>) -> impl IntoElement {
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
                        let len = this.tabs.len();
                        let next = (this.active + if delta.y > 0. { len - 1 } else { 1 }) % len;
                        if next != this.active {
                            this.select(next, window, cx);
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
