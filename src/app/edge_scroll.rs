use std::{cell::Cell, rc::Rc, time::Instant};

use gpui_kit::*;

#[derive(Default)]
pub(super) struct EdgeScroll(Option<Rc<Motion>>);

struct Motion {
    window: AnyWindowHandle,
    scroll: ScrollHandle,
    axis: Axis,
    start: Point<Pixels>,
    speed: Cell<Pixels>,
    pending: Cell<bool>,
}

impl EdgeScroll {
    pub fn restore(&mut self) {
        if let Some(edge) = self.0.take() {
            edge.scroll.set_offset(edge.start);
        }
    }

    pub fn keep(&mut self) {
        self.0 = None;
    }

    pub fn track(
        &mut self,
        mouse: Point<Pixels>,
        scroll: &ScrollHandle,
        axis: Axis,
        window: &Window,
    ) {
        let area = scroll.bounds();
        let handle = window.window_handle();
        let inside = area.contains(&mouse);
        if !inside || self.0.as_ref().is_some_and(|s| s.window != handle) {
            self.restore();
        }
        if !inside {
            return;
        }

        let span = area.size.along(axis);
        let position = (mouse - area.origin).along(axis);
        let margin = match axis {
            Axis::Horizontal => px(36.),
            Axis::Vertical => px(22.).min(span / 4.),
        };
        let start = (margin - position).max(px(0.));
        let end = (position + margin - span).max(px(0.));
        let speed = (start - end) * 18.;
        let offset = scroll.offset().along(axis);
        let can_scroll = if speed > px(0.) {
            offset < px(0.)
        } else {
            speed < px(0.) && offset > -scroll.max_offset().along(axis)
        };
        if !can_scroll {
            if let Some(edge) = &self.0 {
                edge.speed.set(px(0.));
            }
            return;
        }
        let edge = self.0.get_or_insert_with(|| {
            Rc::new(Motion {
                window: handle,
                scroll: scroll.clone(),
                axis,
                start: scroll.offset(),
                speed: Cell::default(),
                pending: Cell::default(),
            })
        });
        edge.speed.set(speed);
        if !edge.pending.replace(true) {
            edge.schedule(window, Instant::now());
        }
    }
}

impl Motion {
    // Advance before layout so the painted rows, preview and release agree.
    fn schedule(self: &Rc<Self>, window: &Window, last: Instant) {
        let weak = Rc::downgrade(self);
        window.on_next_frame(move |window, _| {
            let Some(edge) = weak.upgrade() else { return };
            let now = Instant::now();
            let offset = edge.scroll.offset();
            let next = offset.apply_along(edge.axis, |pos| {
                (pos + edge.speed.get() * (now - last).as_secs_f32())
                    .clamp(-edge.scroll.max_offset().along(edge.axis), px(0.))
            });
            if next == offset {
                edge.pending.set(false);
                return;
            }
            edge.scroll.set_offset(next);
            window.refresh();
            edge.schedule(window, now);
        });
    }
}
