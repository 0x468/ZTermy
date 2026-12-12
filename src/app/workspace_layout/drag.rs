use gpui_kit::{component::ActiveTheme, prelude::FluentBuilder, *};

use super::{Dock, Pane, PanelLayout, Plan, Tool, Workspace};

#[derive(Clone)]
pub(super) struct DragTool {
    owner: WeakEntity<Workspace>,
    tool: Tool,
}

struct Preview {
    drag: DragTool,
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
            |drag, offset, _, cx| {
                cx.new(|cx| Preview {
                    drag: drag.clone(),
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
    fn destination_for_tool(
        &self,
        tool: Tool,
        window: &Window,
    ) -> Option<(PanelLayout, Bounds<Pixels>)> {
        if Pane::narrow(window) {
            return None;
        }
        let area = self.dock.bounds;
        let ssh = self.tabs[self.active].current().ssh().is_some();
        let layout = self.tabs[self.active].panels;
        let dest = target(layout.available(ssh), area, window.mouse_position())?;
        let next = layout.place(tool, dest);
        let rect = Plan::new(next.available(ssh), area.size).rect(dest, area)?;
        Some((next, rect))
    }

    pub(super) fn drop_tool(
        &mut self,
        drag: &DragTool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((next, _)) = self.destination_for_tool(drag.tool, window) {
            self.set_layout(next, window, cx);
        }
    }
}

impl Render for Preview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let origin = window.mouse_position() - self.offset;
        let tool = self.drag.tool;
        let preview = self
            .drag
            .owner
            .upgrade()
            .and_then(|owner| owner.read(cx).destination_for_tool(tool, window));
        let theme = cx.theme();
        div()
            .relative()
            .when_some(preview, |layer, (_, rect)| {
                layer.child(
                    div()
                        .absolute()
                        .left(rect.left() - origin.x)
                        .top(rect.top() - origin.y)
                        .w(rect.size.width)
                        .h(rect.size.height)
                        .rounded(theme.radius)
                        .bg(theme.primary.opacity(0.18))
                        .border_2()
                        .border_color(theme.primary),
                )
            })
            .child(
                div()
                    .rounded(theme.radius)
                    .shadow_md()
                    .bg(theme.background)
                    .text_color(theme.foreground)
                    .text_xs()
                    .px_3()
                    .py_1p5()
                    .child(tool.title()),
            )
    }
}
