use super::{Dock, Pane, PanelLayout, Plan, Tool, Workspace, drag::DragTool, resize::Resize};
use crate::app::{files::GoToTerminal, theme};
use gpui_kit::{
    component::{
        ActiveTheme, ElementExt, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        tab::{Tab, TabBar},
    },
    prelude::FluentBuilder,
    *,
};

impl Tool {
    pub(super) fn icon(self) -> Icon {
        use gpui_kit::assets::IconName;
        Icon::new(match self {
            Self::Hosts => IconName::Server,
            Self::Files => IconName::FolderOpen,
            Self::Transfers => IconName::ArrowUpDown,
        })
    }
}

impl PanelLayout {
    fn pages(self, dock: Option<Dock>) -> impl Iterator<Item = Option<Tool>> + Clone {
        dock.is_none()
            .then_some(None)
            .into_iter()
            .chain(self.tabs(dock).map(Some))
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

    fn adjacent_page(&self, dock: Option<Dock>, previous: bool) -> Option<Option<Tool>> {
        let layout = self.tools();
        let current = match dock {
            Some(_) => layout.selected(dock),
            None => self.shown_tool(),
        };
        let mut pages = layout.pages(dock);
        let index = pages.clone().position(|page| page == current)?;
        let next = Self::wheel_index(index, pages.clone().count(), previous)?;
        pages.nth(next)
    }

    fn panel_header(
        &self,
        layout: PanelLayout,
        active: Option<Tool>,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let dock = active.filter(|_| !compact).map(|t| layout.position(t));
        let pages = layout.pages(dock);
        let count = pages.clone().count();
        let selected = pages.clone().position(|page| page == active).unwrap();
        let mut tabs = TabBar::new(("panel-tabs", dock.map_or(3, |d| d as usize)))
            .folder()
            .small()
            .w_full()
            .selected_index(selected)
            .when_some(dock, |bar, d| bar.track_scroll(&self.dock.tabs[d as usize]));
        for page in pages {
            let title = page.map_or("终端", Tool::title);
            let tab = Tab::new()
                .aria_label(format!("{title}面板"))
                .when(count < 3 || compact, |tab| {
                    let icon = page.map_or_else(|| Icon::new(IconName::SquareTerminal), Tool::icon);
                    tab.prefix(icon.small())
                })
                .child(div().text_xs().child(title))
                .capture_any_mouse_down(|_, window, _| window.prevent_default())
                .on_click(
                    cx.listener(move |this, _, window, cx| this.select_tool(page, window, cx)),
                );
            tabs = tabs.child(
                if let Some(tool) = page
                    && !compact
                {
                    DragTool::attach(tool, tab.cursor_grab(), cx)
                } else {
                    tab
                },
            );
        }
        div()
            .h(px(30.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .pr_1()
            .bg(cx.theme().tokens.tab_bar)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_end()
                    .when(count > 1, |header| {
                        header.child(Self::wheel_switch(
                            move |this, previous| this.adjacent_page(dock, previous),
                            Self::select_tool,
                            cx,
                        ))
                    })
                    .child(tabs),
            )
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
