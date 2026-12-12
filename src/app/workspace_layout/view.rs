use super::{Pane, PanelLayout, Plan, Tool, Workspace, drag::DragTool, resize::Resize};
use crate::app::theme::{self, text_tooltip};
use gpui_kit::{
    component::{
        ActiveTheme, ElementExt, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
    },
    prelude::FluentBuilder,
    *,
};

impl Tool {
    fn icon(self) -> Icon {
        use gpui_kit::assets::IconName;
        Icon::new(match self {
            Self::Hosts => IconName::Server,
            Self::Files => IconName::FolderOpen,
            Self::Transfers => IconName::ArrowUpDown,
        })
    }
}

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
        if layout.empty() {
            return body;
        }
        if Pane::narrow(window) {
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
            return self.panel(layout, active, true, cx);
        }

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

    fn select_tool(&mut self, page: Option<Tool>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tool) = page
            && !self.dock.narrow
        {
            let current = self.tabs[self.active].panels;
            self.set_layout(current.place(tool, current.position(tool)), window, cx);
            if tool == Tool::Hosts {
                self.focus_tool(tool, window, cx);
            }
        } else {
            self.show_compact(page, window, cx);
        }
    }

    fn panel_header(
        &self,
        layout: PanelLayout,
        active: Option<Tool>,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let dock = active.filter(|_| !compact).map(|t| layout.position(t));
        let tools = Tool::ALL
            .into_iter()
            .filter(move |&t| layout.visible(t) && dock.is_none_or(|d| layout.position(t) == d));
        // The terminal is the first page of the compact group only.
        let pages = compact.then_some(None).into_iter().chain(tools.map(Some));
        let count = pages.clone().count();
        let wheel = pages.clone().cycle();
        let hover = cx.theme().secondary;
        let mut header = div()
            .id((
                "panel-header",
                active.map_or(Tool::ALL.len(), |t| t as usize),
            ))
            .h(px(30.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_0p5()
            .px_1()
            .bg(cx.theme().tokens.tab_bar)
            .when(count > 1, |header| {
                header.on_scroll(cx.listener(move |this, event: &ScrollEvent, window, cx| {
                    if let ScrollDelta::Lines(delta) = event.delta
                        && delta.y != 0.
                        && event.modifiers == Modifiers::default()
                        && !cx.has_active_drag()
                    {
                        let step = if delta.y < 0. { 1 } else { count - 1 };
                        let next = wheel
                            .clone()
                            .skip_while(|&t| t != active)
                            .nth(step)
                            .unwrap();
                        this.select_tool(next, window, cx);
                        cx.stop_propagation();
                    }
                }))
            });
        for page in pages {
            let selected = page == active;
            let title = page.map_or("终端", Tool::title);
            let tab = div()
                .id(("panel-tab", page.map_or(Tool::ALL.len(), |t| t as usize)))
                .role(Role::Button)
                .aria_label(format!("{title}面板"))
                .aria_toggled(if selected {
                    Toggled::True
                } else {
                    Toggled::False
                })
                .h_full()
                .px_2()
                .flex()
                .gap_1p5()
                .items_center()
                .text_xs()
                .rounded_t(cx.theme().radius)
                .text_color(cx.theme().muted_foreground)
                .when(!selected, |tab| tab.hover(move |style| style.bg(hover)))
                .tooltip(text_tooltip(title.into()))
                .when(count < 3 || compact, |tab| {
                    let icon = page.map_or_else(|| Icon::new(IconName::SquareTerminal), Tool::icon);
                    tab.child(icon.small())
                })
                .child(title)
                .when(selected, |tab| {
                    tab.bg(cx.theme().background)
                        .text_color(cx.theme().foreground)
                })
                .on_click(
                    cx.listener(move |this, _, window, cx| this.select_tool(page, window, cx)),
                );
            header = header.child(
                if let Some(tool) = page
                    && !compact
                {
                    DragTool::attach(tool, tab.cursor_grab(), cx)
                } else {
                    tab.cursor_pointer()
                },
            );
        }
        header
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
            .size_full()
            .flex()
            .flex_col()
            .child(header.child(div().flex_1()).child(close))
            .child(div().flex_1().min_h_0().overflow_hidden().child(view))
    }
}
