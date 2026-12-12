use gpui_kit::{base::InteractiveElementExt, *};

use crate::app::{Workspace, splits::Divider};

#[derive(Clone)]
pub(super) struct Resize {
    owner: WeakEntity<Workspace>,
    divider: Divider,
}

impl Resize {
    pub(super) fn drag_to(&self, position: Point<Pixels>, cx: &mut App) {
        let _ = self.owner.update(cx, |this, cx| {
            this.tabs[this.active]
                .tree
                .resize(self.divider.id, self.divider.ratio_at(position));
            cx.notify();
        });
    }
}

impl Workspace {
    pub(super) fn divider(&self, d: Divider, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let drag = Resize {
            owner: cx.weak_entity(),
            divider: d,
        };
        let divider = crate::app::grip::handle(("split", d.id), d.axis, false, window, cx)
            .on_double_click(cx.listener(move |this, _, _, cx| {
                this.tabs[this.active].tree.resize(d.id, 0.5);
                cx.notify();
            }))
            .on_drag(drag, |drag, _, window, cx| {
                drag.drag_to(window.mouse_position(), cx);
                cx.new(|_| Empty)
            });
        let start = d.bounds.origin - self.surface.origin;
        let anchor = start.apply_along(d.axis, |v| v + d.bounds.size.along(d.axis) * 0.5);
        div()
            .absolute()
            .left(anchor.x)
            .top(anchor.y)
            .w(d.bounds.size.width)
            .h(d.bounds.size.height)
            .child(divider)
    }
}
