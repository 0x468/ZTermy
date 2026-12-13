use gpui_kit::{
    component::{
        ActiveTheme, ElementExt, Icon, IconName, Sizable,
        button::{Button, ButtonCustomVariant, ButtonVariants},
    },
    prelude::FluentBuilder,
    *,
};

use super::divider::Resize;
use crate::app::{SessionTab, TogglePaneZoom, Workspace, tab_order::DraggedTab, theme};

impl SessionTab {
    fn pane_caption(&self, show_name: bool, cx: &App) -> Div {
        let theme = theme::terminal(cx);
        let profile = if !self.is_offline() && self.end_reason(cx).is_some() {
            Icon::new(IconName::Ban).small().text_color(theme.danger)
        } else {
            self.profile(cx)
                .icon_on(theme::terminal_is_dark(cx), theme.muted_foreground)
        };
        let task = self.alias().filter(|_| show_name);
        div()
            .min_w_0()
            .flex_1()
            .h_full()
            .px_2()
            .flex()
            .items_center()
            .gap_1p5()
            .text_xs()
            .child(profile)
            .child(
                div()
                    .min_w_0()
                    .when(task.is_some(), |source| {
                        source.flex_shrink_0().max_w(relative(0.65))
                    })
                    .truncate()
                    .text_ellipsis_middle()
                    .child(self.source_name()),
            )
            .when_some(self.source_number(), |row, number| {
                row.child(div().flex_shrink_0().child(format!("· {number}")))
            })
            .when_some(task, |row, task| {
                row.child(
                    div()
                        .ml_1()
                        .min_w_0()
                        .truncate()
                        .text_ellipsis_middle()
                        .text_color(theme.muted_foreground)
                        .child(task.clone()),
                )
            })
    }
}

impl Workspace {
    pub(in crate::app) fn workbench(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let find = self.active_find_bar(window, cx);
        let task = self.displayed_task();
        // The connection editor uses the full window's breakpoints.
        let ready = task.current().ready(cx);
        let multiple = task.sessions.len() > 1 && ready && self.shown_tool().is_none();
        let uses_bounds = multiple || find.is_some();
        let owner = cx.weak_entity();
        let surface = self.surface;
        let mut body = div()
            .relative()
            .size_full()
            .overflow_hidden()
            .map(|surface| crate::app::grip::track(surface, Resize::drag_to))
            .on_prepaint(move |bounds, window, cx| {
                if surface != bounds {
                    let _ = owner.update(cx, |this, _| this.surface = bounds);
                    if uses_bounds {
                        window.on_next_frame(move |_, cx| {
                            let _ = owner.update(cx, |_, cx| cx.notify());
                        });
                    }
                }
            })
            .on_drop(cx.listener(Self::drop_on_surface));
        if multiple {
            body = Self::pane_navigation(body, cx).bg(cx.theme().tokens.tab_bar);
            let layout = task.visible_layout(self.surface);
            let visible = if task.zoomed {
                std::slice::from_ref(task.current())
            } else {
                &task.sessions
            };
            let distinct_names = visible.iter().any(|s| s.alias() != task.current().alias());
            let colors = theme::terminal(cx);
            let (background, ring) = (colors.background, colors.ring);
            for (session, (id, rect)) in visible.iter().zip(layout.panes) {
                let origin = rect.origin - self.surface.origin;
                let active = task.current().id() == id;
                let outline = if active { ring } else { cx.theme().border };
                let cell = theme::panel(cx)
                    .id(("pane", id))
                    .absolute()
                    .left(origin.x)
                    .top(origin.y)
                    .w(rect.size.width)
                    .h(rect.size.height)
                    .flex()
                    .flex_col()
                    .bg(background)
                    .border_color(outline)
                    .child(self.pane_title(
                        session,
                        distinct_names && rect.size.width >= px(280.),
                        active,
                        window,
                        cx,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .overflow_hidden()
                            .track_focus(&session.focus)
                            .child(session.view(window, cx)),
                    );
                body = body.child(cell);
            }
            for divider in layout.dividers {
                body = body.child(self.divider(divider, window, cx));
            }
        } else {
            body = body.child(task.current().view(window, cx));
        }
        if ready {
            body = self.docked(body.children(find), multiple, window, cx);
        }
        if let Some(pane) = task.current().ssh() {
            pane.update(cx, |pane, cx| {
                pane.chrome(body, task.panels.status, window, cx)
            })
        } else {
            body
        }
    }

    fn pane_title(
        &self,
        session: &SessionTab,
        show_name: bool,
        active: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = session.id();
        let close = window
            .use_keyed_state(("close-pane", id), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let title = session.numbered(&session.caption(cx));
        let label = session.details(title.clone(), " · ", cx);
        let theme = theme::terminal(cx);
        let button = ButtonCustomVariant::new(cx)
            .foreground(theme.tab_foreground)
            .hover_foreground(theme.foreground)
            .hover(theme.button_hover)
            .active(theme.button_active);
        let task = self.displayed_task();
        let zoom = task.zoom_label();
        let icon = if task.zoomed {
            IconName::Minimize
        } else {
            IconName::Maximize
        };
        let drag = DraggedTab::new(id, true, cx);
        let handle = session
            .pane_caption(show_name, cx)
            .id(("move-pane", id))
            .cursor_grab()
            // Keep input focus until the click or drop, just like the tab strip.
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            .tooltip(theme::text_tooltip(label.clone()))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if event.click_count() == 2 {
                    this.toggle_pane_zoom(id, window, cx);
                } else {
                    this.focus_pane(id, window, cx);
                }
            }));
        div()
            .h(px(28.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .pr_1()
            .bg(if active {
                theme.background
            } else {
                theme.tab_bar
            })
            .text_color(if active {
                theme.foreground
            } else {
                theme.muted_foreground
            })
            .child(drag.attach(handle, title, self.tab_scroll.clone()))
            .child(
                Button::new(("zoom-pane", id))
                    .custom(button)
                    .xsmall()
                    .tab_stop(false)
                    .icon(icon)
                    .accessibility_label(format!("{zoom} {label}"))
                    .tooltip_with_action(zoom, &TogglePaneZoom, Some("LayoutControls"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.toggle_pane_zoom(id, window, cx)
                    })),
            )
            .child(
                Button::new(("close-pane", id))
                    .track_focus(&close)
                    .custom(button)
                    .xsmall()
                    .tab_stop(false)
                    .icon(IconName::Close)
                    .accessibility_label(format!("关闭窗格 {label}"))
                    .tooltip("关闭窗格")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        // A UI Automation invocation can focus the button being removed.
                        if !active && close.is_focused(window) {
                            this.tabs[this.active].current().activate(window, cx);
                        }
                        this.close_pane(id, window, cx)
                    })),
            )
    }
}
