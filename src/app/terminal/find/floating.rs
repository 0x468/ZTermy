use std::time::Duration;

use gpui_kit::{
    assets::IconName,
    base::{Transition, transition},
    component::{ActiveTheme, Icon, Sizable},
    *,
};

use super::{FindChanged, Options, Terminal};
use crate::app::tab_order::cancel_drag_on_escape;

#[derive(Default)]
pub(super) struct Floating {
    pressed: Point<Pixels>,
    grab: Option<Point<Pixels>>,
    hovered: bool,
    pub(super) menu_open: bool,
    timer: Option<Task<()>>,
    faded: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Placement {
    area: Bounds<Pixels>,
    pub size: Size<Pixels>,
    pub stacked: bool,
}

impl Placement {
    pub fn new(area: Bounds<Pixels>) -> Self {
        let width = (area.size.width - px(24.)).min(px(438.));
        let stacked = width < px(380.);
        let size = size(width, px(if stacked { 76. } else { 42. }));
        Self {
            area,
            size,
            stacked,
        }
    }

    pub fn location(&self, position: Option<Point<Pixels>>) -> Point<Pixels> {
        let top_left = point(px(8.), px(8.));
        let right = (self.area.size.width - self.size.width - px(16.)).max(top_left.x);
        let bottom = (self.area.size.height - self.size.height - px(8.)).max(top_left.y);
        let position = position.unwrap_or(point(right, top_left.y));
        point(
            position.x.clamp(top_left.x, right),
            position.y.clamp(top_left.y, bottom),
        )
    }
}

#[derive(Clone)]
struct Drag;
struct Preview {
    _cancel: Subscription,
}

impl Render for Preview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

impl Floating {
    pub fn position(&self, layout: Placement, options: Options, window: &Window) -> Point<Pixels> {
        let drag = self
            .grab
            .map(|offset| window.mouse_position() - layout.area.origin - offset);
        layout.location(drag.or(options.position))
    }

    pub fn grip(layout: Placement, cx: &Context<Terminal>) -> impl IntoElement {
        let owner = cx.weak_entity();
        let finish = move |view: &mut Terminal,
                           event: &MouseUpEvent,
                           _: &mut Window,
                           cx: &mut Context<Terminal>| {
            if event.button == MouseButton::Left
                && let Some(offset) = view.find.as_mut().and_then(|f| f.floating.grab.take())
            {
                let at = event.position - layout.area.origin - offset;
                view.find_options.position = Some(layout.location(Some(at)));
                cx.emit(FindChanged);
                cx.notify();
            }
        };
        div()
            .id("find-grip")
            .role(Role::Label)
            .aria_value("移动查找栏")
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .w(px(16.))
            .h(px(32.))
            .cursor(CursorStyle::OpenHand)
            .text_color(cx.theme().muted_foreground)
            .child(Icon::new(IconName::GripVertical).small())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |view, event: &MouseDownEvent, window, _| {
                    window.prevent_default();
                    // GPUI's drag offset starts at the threshold-crossing move, not the press.
                    let origin = layout.location(view.find_options.position);
                    view.find.as_mut().unwrap().floating.pressed =
                        event.position - layout.area.origin - origin;
                }),
            )
            .on_drag(Drag, move |_, _, _, cx| {
                let owner = owner.clone();
                let _ = owner.update(cx, |view, cx| {
                    let find = view.find.as_mut().unwrap();
                    find.floating.grab = Some(find.floating.pressed);
                    cx.notify();
                });
                cx.new(|cx| {
                    cx.on_release(move |_, cx| {
                        let _ = owner.update(cx, |view, cx| {
                            if let Some(find) = &mut view.find
                                && find.floating.grab.take().is_some()
                            {
                                cx.emit(FindChanged);
                                cx.notify();
                            }
                        });
                    })
                    .detach();
                    Preview {
                        _cancel: cancel_drag_on_escape(cx),
                    }
                })
            })
            .on_drag_move(cx.listener(|_, _: &DragMoveEvent<Drag>, _, cx| {
                cx.emit(FindChanged);
                cx.notify();
            }))
            .capture_any_mouse_up(cx.listener(finish))
            .on_mouse_up_out(MouseButton::Left, cx.listener(finish))
    }

    pub fn opacity(
        &mut self,
        options: Options,
        focused: bool,
        window: &mut Window,
        cx: &mut Context<Terminal>,
    ) -> f32 {
        if !options.fade || focused || self.hovered || self.menu_open || self.grab.is_some() {
            self.timer = None;
            self.faded = false;
        } else if self.timer.is_none() && !self.faded {
            let timer = cx.background_executor().timer(options.delay);
            self.timer = Some(cx.spawn(async move |owner, cx| {
                timer.await;
                let _ = owner.update(cx, |view, cx| {
                    let floating = &mut view.find.as_mut().unwrap().floating;
                    floating.faded = true;
                    floating.timer = None;
                    cx.emit(FindChanged);
                    cx.notify();
                });
            }));
        }
        if !options.fade {
            return 1.;
        }
        transition(
            ElementId::from(("find-opacity", cx.entity_id())),
            if self.faded { 0.35f32 } else { 1.0 },
            Transition::new(Duration::from_millis(if self.faded { 180 } else { 75 }))
                .easing(cx.theme().motion_tokens().easing_move.clone()),
            window,
            cx,
        )
    }

    pub fn hover(
        terminal: &mut Terminal,
        hovered: &bool,
        _: &mut Window,
        cx: &mut Context<Terminal>,
    ) {
        if let Some(find) = &mut terminal.find {
            find.floating.hovered = *hovered;
            cx.emit(FindChanged);
            cx.notify();
        }
    }
}
