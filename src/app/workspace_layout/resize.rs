use gpui_kit::{base::InteractiveElementExt, component::ActiveTheme, prelude::FluentBuilder, *};

use super::{Dock, Region, Workspace};
use crate::app::splits::GAP;

const STEP: Pixels = px(20.);

#[derive(Clone)]
pub(super) struct Resize {
    owner: WeakEntity<Workspace>,
    region: Region,
}

impl Resize {
    pub fn move_to(&self, mouse: Point<Pixels>, cx: &mut App) {
        let _ = self.owner.update(cx, |this, cx| {
            let size = this.dock.anchor + self.region.offset(mouse);
            this.resize(size, self.region, cx);
        });
    }
}

impl Region {
    fn offset(self, mouse: Point<Pixels>) -> Pixels {
        match self.dock {
            Dock::Left => mouse.x,
            Dock::Right => -mouse.x,
            Dock::Bottom => -mouse.y,
        }
    }
}

impl Workspace {
    fn set_extent(&mut self, dock: Dock, size: Pixels, cx: &mut Context<Self>) {
        self.tabs[self.active].panels.resize(dock, size);
        cx.notify();
    }

    fn resize(&mut self, size: Pixels, region: Region, cx: &mut Context<Self>) {
        let size = size.round().clamp(region.dock.min_size(), region.max);
        if size != self.tabs[self.active].panels.size(region.dock) {
            self.set_extent(region.dock, size, cx);
        }
    }

    fn divider_key(
        &mut self,
        event: &KeyDownEvent,
        region: Region,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = &event.keystroke;
        if key.modifiers != Modifiers::default() {
            return;
        }
        let dock = region.dock;
        let delta = if dock == Dock::Left { STEP } else { -STEP };
        match key.key.as_str() {
            "left" if !dock.vertical() => self.resize(region.size - delta, region, cx),
            "right" if !dock.vertical() => self.resize(region.size + delta, region, cx),
            "up" if dock.vertical() => self.resize(region.size + STEP, region, cx),
            "down" if dock.vertical() => self.resize(region.size - STEP, region, cx),
            "home" => self.resize(dock.min_size(), region, cx),
            "end" => self.resize(region.max, region, cx),
            "enter" => self.set_extent(dock, self.shared.defaults.get().size(dock), cx),
            "escape" => self.tabs[self.active].current().activate(window, cx),
            _ => return,
        }
        window.prevent_default();
        cx.stop_propagation();
    }

    pub(super) fn resizable_panel(
        &self,
        panel: Div,
        region: Region,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let dock = region.dock;
        let owner = cx.weak_entity();
        let ring = cx.theme().ring;
        let (axis, orientation, dimension) = if dock.vertical() {
            (Axis::Vertical, Orientation::Vertical, "高度")
        } else {
            (Axis::Horizontal, Orientation::Horizontal, "宽度")
        };
        let divider = crate::app::grip::handle(
            ("dock-resize", dock as usize),
            axis,
            self.dock.activity.showing(),
            window,
            cx,
        )
        .track_focus(&self.dock.grips[dock as usize])
        .focus_visible(move |style| style.bg(ring.opacity(0.35)))
        .role(Role::Slider)
        .aria_label(format!("{}面板{dimension}", region.tool.title()))
        .aria_orientation(orientation)
        .aria_min_numeric_value(f32::from(dock.min_size()) as f64)
        .aria_max_numeric_value(f32::from(region.max) as f64)
        .aria_numeric_value(f32::from(region.size) as f64)
        .aria_numeric_value_step(f32::from(STEP) as f64)
        .on_a11y_action(AccessibleAction::SetValue, move |data, _, cx| {
            if let Some(accesskit::ActionData::NumericValue(value)) = data {
                let _ = owner.update(cx, |this, cx| this.resize(px(*value as f32), region, cx));
            }
        })
        .on_key_down(
            cx.listener(move |this, event, window, cx| this.divider_key(event, region, window, cx)),
        )
        .on_double_click(cx.listener(move |this, _, _, cx| {
            this.set_extent(dock, this.shared.defaults.get().size(dock), cx)
        }))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseDownEvent, _, _| {
                this.dock.anchor = region.size - region.offset(event.position);
            }),
        )
        .on_drag(
            Resize {
                owner: cx.weak_entity(),
                region,
            },
            |drag, _, window, cx| {
                drag.move_to(window.mouse_position(), cx);
                cx.new(|_| Empty)
            },
        );

        let gap = GAP * 0.5;
        let anchor = if dock == Dock::Left {
            region.size - gap
        } else {
            gap
        };
        div()
            .relative()
            .flex_shrink_0()
            .map(|element| match dock {
                Dock::Left => element.w(region.size).pr(GAP),
                Dock::Right => element.w(region.size).pl(GAP),
                Dock::Bottom => element.h(region.size).pt(GAP),
            })
            .child(panel)
            .child(
                div()
                    .absolute()
                    .map(|element| {
                        if dock.vertical() {
                            element.left_0().top(anchor).w_full()
                        } else {
                            element.top_0().left(anchor).h_full()
                        }
                    })
                    .child(divider),
            )
    }
}
