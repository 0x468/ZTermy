use super::{Pane, PanelLayout, Plan, Tool, Workspace, resize::Resize};
use crate::app::{files::GoToTerminal, theme};
use gpui_kit::{
    component::{
        ActiveTheme, ElementExt, IconName, Sizable,
        button::{Button, ButtonVariants},
    },
    prelude::FluentBuilder,
    *,
};

impl Workspace {
    pub(in crate::app) fn tools(&self) -> PanelLayout {
        let tab = &self.tabs[self.active];
        tab.panels.available(tab.current().ssh().is_some())
    }

    pub(in crate::app) fn docked(
        &self,
        body: Div,
        multiple: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let layout = self.tools();
        let body = body.track_focus(&self.dock.terminals);
        if layout.empty() && !multiple {
            return body;
        }
        // Let the selected task tab meet its background before any nested borders.
        let content = if layout.empty() {
            body
        } else if Pane::narrow(window) {
            self.compact_panel(body, layout, window, cx)
        } else {
            self.wide_panels(body, multiple, layout, window, cx)
        };
        div().size_full().pt_1().child(content)
    }

    fn compact_panel(
        &self,
        body: Div,
        layout: PanelLayout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let task = &self.tabs[self.active];
        let Some(active) = self.shown_tool() else {
            return theme::panel(cx)
                .size_full()
                .flex()
                .flex_col()
                .child(self.panel_header(layout, None, true, cx))
                .child(body.flex_1().min_h_0());
        };
        if task
            .current()
            .terminal_view(cx)
            .is_some_and(|t| t.read(cx).owns_focus(window, cx))
        {
            self.focus_tool(active, window, cx);
        }
        self.panel(layout, active, true, cx)
    }

    fn wide_panels(
        &self,
        body: Div,
        multiple: bool,
        layout: PanelLayout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let owner = cx.weak_entity();
        let previous = self.dock.bounds;
        let mut area = previous.size;
        area.width = window.viewport_size().width;
        let plan = Plan::new(layout, area);
        let [left, right, bottom] = plan.regions.map(|region| {
            region.map(|region| {
                let panel = self.panel(layout, region.tool, false, cx);
                self.resizable_panel(panel, region, window, cx)
            })
        });
        let has_bottom = bottom.is_some();
        let center = if multiple {
            body
        } else {
            theme::panel(cx).child(body)
        };
        div()
            .size_full()
            .flex()
            .bg(cx.theme().tokens.tab_bar)
            .on_mouse_move(cx.listener(Self::pointer_activity))
            .on_prepaint(move |bounds, window, cx| {
                if previous != bounds {
                    let _ = owner.update(cx, |this, _| this.dock.bounds = bounds);
                }
                if area.height != bounds.size.height && has_bottom {
                    window.on_next_frame(move |_, cx| {
                        let _ = owner.update(cx, |_, cx| cx.notify());
                    });
                }
            })
            .on_drag_move(|event: &DragMoveEvent<Resize>, _, cx| {
                event.drag(cx).clone().move_to(event.event.position, cx);
            })
            .on_drop(cx.listener(Self::drop_tool))
            .children(left)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(center.flex_1().min_h_0())
                    .children(bottom),
            )
            .children(right)
    }

    pub(super) fn focus_tool(&self, tool: Tool, window: &mut Window, cx: &mut App) {
        match tool {
            Tool::Hosts => window.focus(&self.hosts.focus_handle(cx), cx),
            Tool::Files => self.tabs[self.active]
                .current()
                .ssh()
                .unwrap()
                .update(cx, |pane, cx| pane.focus_content(window, cx)),
            Tool::Transfers => window.focus(&self.dock.content[tool as usize], cx),
        }
    }

    fn return_to_terminal(
        &mut self,
        action: &GoToTerminal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let terminal = self.tabs[self.active].current().terminal_view(cx).unwrap();
        if let Some(argument) = &action.0 {
            if !terminal.update(cx, |view, cx| view.insert_path(argument, window, cx)) {
                return;
            }
        } else if !self.dock.narrow {
            window.focus(&terminal.focus_handle(cx), cx);
        }
        if self.dock.narrow {
            self.show_compact(None, window, cx);
        }
    }

    fn panel(
        &self,
        layout: PanelLayout,
        active: Tool,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let header = self.panel_header(layout, Some(active), compact, cx);
        let close = Button::new(("close-tool", active as usize))
            .ghost()
            .xsmall()
            .tab_stop(false)
            .icon(IconName::Close)
            .tooltip(format!("关闭{}", active.title()))
            .accessibility_label(format!("关闭{}面板", active.title()))
            .on_click(cx.listener(move |this, _, window, cx| {
                let layout = this.tabs[this.active].panels;
                this.set_layout(layout.toggle(active), window, cx);
            }));
        let view: AnyView = match active {
            Tool::Hosts => self.hosts.clone().into(),
            Tool::Transfers => self.shared.transfers.clone().into(),
            Tool::Files => self.tabs[self.active]
                .current()
                .ssh()
                .unwrap()
                .read(cx)
                .file_view()
                .unwrap()
                .into(),
        };
        theme::panel(cx)
            .track_focus(&self.dock.content[active as usize])
            .when(active == Tool::Files, |panel| {
                panel.on_action(cx.listener(Self::return_to_terminal))
            })
            .size_full()
            .flex()
            .flex_col()
            .child(header.child(close))
            .child(div().flex_1().min_h_0().overflow_hidden().child(view))
    }
}
