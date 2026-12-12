use gpui_kit::{
    component::{
        ActiveTheme, ElementExt, IconName, Sizable,
        button::{Button, ButtonVariants},
    },
    *,
};

use super::divider::Resize;
use crate::app::{SessionTab, Workspace, tab_order::DraggedTab, theme::text_tooltip};

impl Workspace {
    pub(in crate::app) fn workbench(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let task = &self.tabs[self.active];
        // The connection editor uses the full window's breakpoints.
        let ready = task.current().ready(cx);
        let multiple = task.sessions.len() > 1 && ready && self.shown_tool().is_none();
        let owner = cx.weak_entity();
        let surface = self.surface;
        let mut body = div()
            .relative()
            .size_full()
            .overflow_hidden()
            .on_drag_move(|ev: &DragMoveEvent<Resize>, _, cx| {
                ev.drag(cx).clone().drag_to(ev.event.position, cx);
            })
            .on_prepaint(move |bounds, window, cx| {
                if surface != bounds {
                    let _ = owner.update(cx, |this, _| this.surface = bounds);
                    if multiple {
                        window.on_next_frame(move |_, cx| {
                            let _ = owner.update(cx, |_, cx| cx.notify());
                        });
                    }
                }
            })
            .on_drop(cx.listener(Self::drop_on_surface));
        if multiple {
            body = body
                .key_context("SplitPanes")
                .on_action(cx.listener(Self::focus_neighbor))
                .bg(cx.theme().tokens.tab_bar);
            let layout = task.tree.layout(self.surface);
            for (id, rect) in layout.panes {
                let session = &task.sessions[task.position(id)];
                let origin = rect.origin - self.surface.origin;
                let active = task.current().id() == id;
                let theme = cx.theme();
                let outline = if active {
                    theme.primary.opacity(0.82)
                } else {
                    theme.border
                };
                let cell = crate::app::theme::panel(cx)
                    .id(("pane", id))
                    .absolute()
                    .left(origin.x)
                    .top(origin.y)
                    .w(rect.size.width)
                    .h(rect.size.height)
                    .flex()
                    .flex_col()
                    .border_color(outline)
                    .child(self.pane_title(session, active, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .overflow_hidden()
                            .track_focus(&session.focus)
                            .child(session.view()),
                    );
                body = body.child(cell);
            }
            for divider in layout.dividers {
                body = body.child(self.divider(divider, window, cx));
            }
        } else {
            body = body.child(task.current().view());
        }
        if ready {
            body = self.docked(body, multiple, window, cx);
        }
        if let Some(pane) = task.current().ssh() {
            pane.update(cx, |pane, cx| {
                pane.chrome(body, task.panels.status, window, cx)
            })
        } else {
            body
        }
    }

    fn pane_title(&self, session: &SessionTab, active: bool, cx: &mut Context<Self>) -> Div {
        let id = session.id();
        let label = session.numbered(&session.caption(cx));
        let title = session.details(label.clone(), " · ", cx);
        let drag = DraggedTab::new(id, true, cx);
        let handle = div()
            .id(("move-pane", id))
            .min_w_0()
            .flex_1()
            .h_full()
            .px_2()
            .flex()
            .items_center()
            .gap_1p5()
            .cursor_grab()
            .text_xs()
            .tooltip(text_tooltip(title.clone()))
            .on_click(cx.listener(move |this, _, window, cx| this.focus_pane(id, window, cx)))
            .child(session.profile(cx).icon(cx))
            .child(div().min_w_0().truncate().child(title));
        let theme = cx.theme();
        div()
            .h(px(28.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .pr_1()
            .bg(if active {
                theme.background
            } else {
                theme.tokens.tab_bar.into()
            })
            .text_color(if active {
                theme.foreground
            } else {
                theme.muted_foreground
            })
            .child(drag.attach(handle, label.clone(), self.tab_scroll.clone()))
            .child(
                Button::new(("close-pane", id))
                    .ghost()
                    .xsmall()
                    .tab_stop(false)
                    .icon(IconName::Close)
                    .accessibility_label(format!("关闭窗格 {label}"))
                    .tooltip("关闭窗格")
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.close_pane(id, window, cx)),
                    ),
            )
    }
}
