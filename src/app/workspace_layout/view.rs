use super::{Dock, Pane, PanelLayout, Plan, Tool, Workspace, motion::Slide, resize::Resize};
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
        let tab = self.displayed_task();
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
        if Pane::narrow(window) {
            self.compact_panel(body, multiple, layout, window, cx)
        } else {
            self.wide_panels(body, multiple, layout, window, cx)
        }
    }

    fn compact_panel(
        &self,
        body: Div,
        multiple: bool,
        layout: PanelLayout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let active = self.shown_tool();
        // Switching pages within a visible tab strip must keep its hit targets fixed.
        if active.is_none() && !layout.empty() {
            return inset(
                theme::panel(cx)
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(self.panel_header(layout, None, true, cx))
                    .child(body.flex_1().min_h_0()),
                true,
            );
        }
        let task = self.displayed_task();
        let Some(slide) = Slide::sample(task.current().id(), None, layout, active, window, cx)
        else {
            return inset(body, multiple);
        };
        if !slide.closing
            && task
                .current()
                .terminal_view(cx)
                .is_some_and(|t| t.read(cx).owns_focus(window, cx))
        {
            self.focus_tool(slide.tool, window, cx);
        }
        let panel = inset(self.panel(slide.layout, slide.tool, true, cx), true);
        if !slide.moving() {
            return panel;
        }
        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .child(inset(body, multiple))
            .child(
                panel
                    .absolute()
                    .top_0()
                    .left(px(-16.) * (1. - slide.progress))
                    .opacity(slide.progress)
                    .occlude()
                    .when(slide.closing, Slide::shield),
            )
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
        let session = self.displayed_task().current().id();
        let mut visible = layout;
        let slides = Dock::ALL.map(|dock| {
            let slide = Slide::sample(
                session,
                Some(dock),
                layout,
                layout.selected(Some(dock)),
                window,
                cx,
            )?;
            if slide.closing {
                visible = visible.place(slide.tool, dock);
            }
            Some(slide)
        });
        if visible.empty() {
            return inset(body, multiple);
        }
        let previous = self.dock.bounds;
        let mut area = previous.size;
        area.width = window.viewport_size().width;
        let plan = Plan::new(visible, area);
        let mut extra = Size::<Pixels>::default();
        let [left, right, bottom] = plan.regions.map(|region| {
            region.map(|region| {
                let slide = slides[region.dock as usize].unwrap();
                if slide.moving() {
                    if region.dock.vertical() {
                        extra.height = slide.extent(region);
                    } else {
                        extra.width += slide.extent(region);
                    }
                }
                let panel = self.panel(slide.layout, region.tool, false, cx);
                slide.clip(self.resizable_panel(panel, region, window, cx), region)
            })
        });
        let has_bottom = bottom.is_some();
        let framed = slides.iter().flatten().any(|slide| !slide.moving());
        let center = if multiple || !framed {
            body
        } else {
            theme::panel(cx).child(body)
        };
        // The terminal keeps its expanded grid while the moving edge clips
        // it. Reflow and report the final PTY size just once per toggle.
        let center = div().relative().overflow_hidden().flex_1().min_h_0().child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right(-extra.width)
                .bottom(-extra.height)
                .child(center.size_full()),
        );
        let content = div()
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
            .map(|surface| crate::app::grip::track(surface, Resize::move_to))
            .on_drop(cx.listener(Self::drop_tool))
            .children(left)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(center)
                    .children(bottom),
            )
            .children(right);
        inset(content, framed || multiple)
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
            Tool::Files => self
                .displayed_task()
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

// Let the selected task tab meet its background before any nested borders.
fn inset(content: Div, framed: bool) -> Div {
    if framed {
        div().size_full().pt_1().child(content)
    } else {
        content
    }
}
