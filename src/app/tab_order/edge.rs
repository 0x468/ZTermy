use std::{cell::Cell, rc::Rc, time::Instant};

use gpui_kit::*;

use super::Preview;

pub(super) struct EdgeScroll {
    window: AnyWindowHandle,
    strip: ScrollHandle,
    start: Point<Pixels>,
    speed: Cell<Pixels>,
    pending: Cell<bool>,
}

impl Preview {
    pub(super) fn restore_edge(&mut self) {
        if let Some(edge) = self.edge.take() {
            edge.strip.set_offset(edge.start);
        }
    }

    pub(in crate::app) fn keep_edge(&mut self) {
        self.edge = None;
    }

    pub(in crate::app) fn track_edge(
        &mut self,
        mouse: Point<Pixels>,
        strip: &ScrollHandle,
        window: &Window,
    ) {
        let area = strip.bounds();
        let handle = window.window_handle();
        let inside = area.contains(&mouse);
        if !inside || self.edge.as_ref().is_some_and(|s| s.window != handle) {
            self.restore_edge();
        }
        if !inside {
            return;
        }

        let left = (area.left() + px(36.) - mouse.x).max(px(0.));
        let right = (mouse.x + px(36.) - area.right()).max(px(0.));
        let speed = (left - right) * 18.;
        let can_scroll = if speed > px(0.) {
            strip.offset().x < px(0.)
        } else {
            speed < px(0.) && strip.offset().x > -strip.max_offset().x
        };
        if !can_scroll {
            if let Some(edge) = &self.edge {
                edge.speed.set(px(0.));
            }
            return;
        }
        let edge = self.edge.get_or_insert_with(|| {
            Rc::new(EdgeScroll {
                window: handle,
                strip: strip.clone(),
                start: strip.offset(),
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

impl EdgeScroll {
    // The drag overlay renders after the strip. Advance before the next layout so
    // the painted tabs, preview and release all use the same offset.
    fn schedule(self: &Rc<Self>, window: &Window, last: Instant) {
        let weak = Rc::downgrade(self);
        window.on_next_frame(move |window, _| {
            let Some(edge) = weak.upgrade() else { return };
            let now = Instant::now();
            let offset = edge.strip.offset();
            let x = (offset.x + edge.speed.get() * (now - last).as_secs_f32())
                .clamp(-edge.strip.max_offset().x, px(0.));
            if x == offset.x {
                edge.pending.set(false);
                return;
            }
            edge.strip.set_offset(point(x, offset.y));
            window.refresh();
            edge.schedule(window, now);
        });
    }
}
