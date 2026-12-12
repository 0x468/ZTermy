use gpui_kit::{component::Sizable, prelude::FluentBuilder, *};

use super::{Dock, Pane, PanelLayout, Plan, Tool, Workspace};
use crate::app::tab_order::{Marker, drag_label, drop_slot};

#[derive(Clone)]
pub(super) struct DragTool {
    owner: WeakEntity<Workspace>,
    tool: Tool,
}

struct Preview {
    drag: DragTool,
    source: AnyWindowHandle,
    offset: Point<Pixels>,
    _cancel: Subscription,
}

impl DragTool {
    pub fn attach<T: StatefulInteractiveElement>(tool: Tool, tab: T, cx: &Context<Workspace>) -> T {
        tab.on_drag(
            Self {
                owner: cx.weak_entity(),
                tool,
            },
            |drag, offset, window, cx| {
                cx.new(|cx| Preview {
                    drag: drag.clone(),
                    source: window.window_handle(),
                    offset,
                    _cancel: cx.intercept_keystrokes(|event, window, cx| {
                        if event.keystroke.key == "escape" {
                            cx.stop_active_drag(window);
                            window.prevent_default();
                            cx.stop_propagation();
                        }
                    }),
                })
            },
        )
    }
}

fn target(layout: PanelLayout, area: Bounds<Pixels>, mouse: Point<Pixels>) -> Option<Dock> {
    if !area.contains(&mouse) {
        return None;
    }
    let edge = px(32.);
    if mouse.x < area.left() + edge {
        return Some(Dock::Left);
    }
    if mouse.x > area.right() - edge {
        return Some(Dock::Right);
    }
    if mouse.y > area.bottom() - edge {
        return Some(Dock::Bottom);
    }
    let plan = Plan::new(layout, area.size);
    Dock::ALL.into_iter().find(|&dock| {
        plan.rect(dock, area)
            .is_some_and(|rect| rect.contains(&mouse))
    })
}

impl Workspace {
    fn destination_for_tool(&self, tool: Tool, window: &Window) -> Option<(PanelLayout, Marker)> {
        if Pane::narrow(window) {
            return None;
        }
        let area = self.dock.bounds;
        let task = &self.tabs[self.active];
        let ssh = task.current().ssh().is_some();
        let layout = task.panels;
        let visible = layout.available(ssh);
        let mouse = window.mouse_position();
        for dock in Dock::ALL {
            if visible.dock_open(dock)
                && let Some((slot, marker)) = drop_slot(&self.dock.tabs[dock as usize], mouse)
            {
                return Some((layout.insert(tool, dock, slot, ssh)?, marker));
            }
        }
        let dest = target(visible, area, mouse)?;
        if layout.position(tool) == dest {
            return None;
        }
        let next = layout.insert(tool, dest, visible.tabs(Some(dest)).count(), ssh)?;
        let rect = Plan::new(next.available(ssh), area.size).rect(dest, area)?;
        Some((next, Marker::Merge(rect)))
    }

    pub(super) fn drop_tool(
        &mut self,
        drag: &DragTool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if drag.owner == cx.weak_entity()
            && let Some((next, _)) = self.destination_for_tool(drag.tool, window)
        {
            self.set_layout(next, window, cx);
        }
    }
}

impl Render for Preview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mouse = window.mouse_position();
        if window.window_handle() != self.source
            || !Bounds::new(Point::default(), window.viewport_size()).contains(&mouse)
        {
            return div();
        }
        let origin = mouse - self.offset;
        let tool = self.drag.tool;
        let preview = self
            .drag
            .owner
            .upgrade()
            .and_then(|owner| owner.read(cx).destination_for_tool(tool, window));
        div()
            .relative()
            .when_some(preview, |layer, (_, marker)| {
                layer.child(marker.view(origin, cx))
            })
            .child(
                drag_label(origin, mouse, px(104.), window, cx)
                    .flex()
                    .gap_1p5()
                    .items_center()
                    .text_xs()
                    .child(tool.icon().small())
                    .child(tool.title()),
            )
    }
}
