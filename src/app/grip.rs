use std::{
    rc::Rc,
    time::{Duration, Instant},
};

use gpui_kit::{
    base::{Transition, transition},
    component::{
        ActiveTheme,
        resizable::{self, ResizeHandle},
    },
    prelude::FluentBuilder,
    *,
};

use super::Workspace;

const IDLE: Duration = Duration::from_secs(2);
const DWELL: Duration = Duration::from_millis(300);

#[derive(Default)]
pub(super) struct Activity {
    position: Option<Point<Pixels>>,
    dots: Hint,
}

impl Activity {
    pub fn showing(&self) -> bool {
        self.dots.visible()
    }
}

impl Workspace {
    pub(super) fn pointer_activity(
        &mut self,
        event: &MouseMoveEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let activity = &mut self.dock.activity;
        if activity.position.replace(event.position) == Some(event.position) {
            return;
        }
        if Hint::show(self, cx, IDLE, |workspace| {
            &mut workspace.dock.activity.dots
        }) {
            cx.notify();
        }
    }
}

#[derive(Default)]
pub(super) struct Hint(Option<Instant>);

impl Hint {
    pub(super) fn visible(&self) -> bool {
        self.0.is_some()
    }

    pub(super) fn show<T: 'static>(
        this: &mut T,
        cx: &mut Context<T>,
        idle: Duration,
        hint: fn(&mut T) -> &mut Self,
    ) -> bool {
        if hint(this).0.replace(Instant::now()).is_some() {
            return false;
        }
        // One timer per burst, independent of pointer frequency.
        cx.spawn(async move |owner, cx| {
            let mut delay = idle;
            loop {
                cx.background_executor().timer(delay).await;
                let next = owner.update(cx, |this, cx| {
                    let state = hint(this);
                    let remaining = idle.saturating_sub(state.0?.elapsed());
                    if remaining.is_zero() {
                        state.0 = None;
                        cx.notify();
                        return None;
                    }
                    Some(remaining)
                });
                let Ok(Some(next)) = next else { break };
                delay = next;
            }
        })
        .detach();
        true
    }
}

// Mouse moves can be coalesced. The release still carries the final position,
// which may be outside the handle's narrow hit band.
pub(super) fn track<T: Clone + 'static>(
    surface: Div,
    resize: fn(&T, Point<Pixels>, &mut App),
) -> Div {
    surface
        .on_drag_move(move |event: &DragMoveEvent<T>, _, cx| {
            resize(&event.drag(cx).clone(), event.event.position, cx);
        })
        .on_drop(move |drag: &T, window, cx| resize(drag, window.mouse_position(), cx))
}

// Retain Kit's hit band, cursors, pointer capture and keyboard semantics.
// The adjacent panels already paint their own borders.
pub(super) fn handle<T: 'static, E: Render + 'static>(
    id: impl Into<ElementId>,
    axis: Axis,
    dots: bool,
    window: &mut Window,
    cx: &mut App,
) -> ResizeHandle<T, E> {
    // GPUI rechecks hover after layout changes and on window exit. Kit owns the drag.
    let id = id.into();
    let hover = window.use_keyed_state(id.clone(), cx, |_, _| false);
    let hovered = *hover.read(cx);
    resizable::resize_handle(id, axis)
        .on_hover(move |inside, _, cx| hover.write(cx, *inside))
        .with_appearance(Rc::new(move |handle, window, cx| {
            let motion = cx.theme().motion_tokens();
            let fade =
                Transition::new(Duration::from_millis(100)).easing(motion.easing_move.clone());
            let dot_fade = Transition::new(Duration::from_millis(if dots { 150 } else { 300 }))
                .easing(motion.easing_move.clone());
            let policy = if handle.is_active() {
                Transition::new(Duration::ZERO)
            } else if hovered {
                fade.delay(DWELL)
            } else {
                fade
            };
            let highlight = transition(
                "grip-highlight",
                f32::from(hovered || handle.is_active()),
                policy,
                window,
                cx,
            )
            .clamp(0., 1.);
            let hint = transition("grip-hint", f32::from(dots), dot_fade, window, cx).clamp(0., 1.)
                * (1. - highlight);

            let vertical = axis == Axis::Horizontal;
            // A full-height accent needs less contrast than a small control.
            let opacity = if cx.theme().is_dark() { 0.5 } else { 0.75 };
            let mut track = div()
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(cx.theme().primary.opacity(opacity * highlight))
                .gap(px(3.))
                .map(|el| {
                    if vertical {
                        el.flex_col().h_full().w(px(4.))
                    } else {
                        el.w_full().h(px(4.))
                    }
                });
            if hint > 0. {
                let color = cx.theme().foreground.opacity(hint * 0.4);
                track = track.children(
                    (0..3).map(|_| div().flex_none().size(px(2.)).rounded_full().bg(color)),
                );
            }
            Some(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .map(|el| {
                        if vertical {
                            el.h_full().w(px(1.))
                        } else {
                            el.w_full().h(px(1.))
                        }
                    })
                    .child(track)
                    .into_any_element(),
            )
        }))
}
