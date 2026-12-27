use gpui_kit::{
    base::TestSupportExt as _,
    component::{ActiveTheme, ThemeStyled},
    prelude::FluentBuilder,
    *,
};

use super::{Target, Workspace};
use crate::app::{
    SessionTab,
    pane_map::{PaneMap, pane_marker, position_name},
};

impl Workspace {
    pub(in crate::app) fn pane_peek(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let target = self.peek.target?;
        if !self.peek_allowed(window, cx) {
            self.peek = Default::default();
            return None;
        }
        let strip = self.tab_scroll.bounds();
        let viewport = window.viewport_size();
        let mut rows = Vec::new();
        let (anchor, origin, header) = match target {
            Target::Panes(id) => {
                let Some(index) = self.task_index(id).filter(|&i| self.tabs[i].has_peek()) else {
                    self.peek = Default::default();
                    return None;
                };
                let task = &self.tabs[index];
                let tab = self.tab_scroll.bounds_for_item(index)?;
                let x = tab.left() + self.tab_scroll.offset().x;
                let single_host = task
                    .sessions
                    .iter()
                    .all(|s| s.source() == task.current().source() && s.alias().is_some());
                let header = if single_host && task.sessions.len() > 1 {
                    Some(task.current().source_name())
                } else {
                    None
                };
                let map = (task.sessions.len() > 1).then(|| task.pane_map(viewport));
                for tab in &task.sessions {
                    rows.push(self.peek_row(
                        tab,
                        map.as_ref(),
                        task.current().id() == tab.id(),
                        header.is_some(),
                        cx,
                    ));
                }
                (
                    Anchor::TopLeft,
                    point(x.max(strip.left()), strip.bottom()),
                    header,
                )
            }
            Target::Attention => {
                for task in &self.tabs {
                    let mut map = None;
                    for tab in &task.sessions {
                        if !tab.activity.unread() && !tab.activity.waiting() {
                            continue;
                        }
                        if task.sessions.len() > 1 {
                            map.get_or_insert_with(|| task.pane_map(viewport));
                        }
                        rows.push(self.peek_row(tab, map.as_ref(), false, false, cx));
                    }
                }
                if rows.is_empty() {
                    self.peek = Default::default();
                    return None;
                }
                (
                    Anchor::TopRight,
                    point(strip.right() + px(32.), strip.bottom()),
                    Some("待处理任务".into()),
                )
            }
        };
        let height = (viewport.height - origin.y - px(60.)).max(px(64.));
        let card = div()
            .id("pane-peek")
            .test_support()
            .occlude()
            .popover_style(cx)
            .flex()
            .flex_col()
            .w(px(338.).min(viewport.width - px(16.)))
            .p_1()
            .on_hover(cx.listener(Self::peek_hover))
            // The trigger also toggles on click. Closing on left press would
            // rebuild it as an unopened button before the release.
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.dismiss_peek(cx)),
            )
            .on_mouse_down_out(cx.listener(|this, event: &MouseDownEvent, _, cx| {
                if event.button != MouseButton::Left {
                    this.dismiss_peek(cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.dismiss_peek(cx);
                }),
            )
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            .when_some(header, |card, header| {
                card.child(
                    div()
                        .px_2()
                        .py_1p5()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .truncate()
                        .text_ellipsis_middle()
                        .child(header),
                )
            })
            .child(
                div()
                    .id("pane-list")
                    .max_h(height)
                    .overflow_y_scroll()
                    .children(rows),
            );
        let duration = cx.theme().motion_tokens().duration_normal;
        let enter = card.with_animation("pane-peek-in", Animation::new(duration), |card, t| {
            card.relative().top(px(3. * (1. - (1. - t).powi(3))))
        });
        Some(
            deferred(
                anchored()
                    .position(origin)
                    .anchor(anchor)
                    .snap_to_window_with_margin(px(6.))
                    .child(enter),
            )
            .with_priority(gpui_kit::base::POPUP_PRIORITY)
            .into_any_element(),
        )
    }

    fn peek_row(
        &self,
        session: &SessionTab,
        map: Option<&PaneMap>,
        selected: bool,
        shared_host: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = session.id();
        let title = session.numbered(&session.caption(cx));
        let muted = cx.theme().muted_foreground;
        let path = session.navigation_path(cx);
        let source = (!shared_host).then(|| session.source_detail()).flatten();
        let subtitle = match (source, path) {
            (Some(host), Some(path)) => Some(format!("{host} · {path}").into()),
            (host, path) => host.or(path),
        };
        let activity = &session.activity;
        let status = activity.summary();
        let detail = activity
            .detail()
            .or_else(|| session.end_reason(cx).map(|s| s.to_owned().into()));
        let position = map.and_then(|map| position_name(map, id));
        let color = if activity.waiting() {
            cx.theme().warning
        } else if activity.unread() {
            cx.theme().primary
        } else {
            muted
        };
        let mut aria = format!("转到 {title}");
        for text in [subtitle.as_ref(), status.as_ref(), detail.as_ref()]
            .into_iter()
            .flatten()
        {
            aria.push_str(" · ");
            aria.push_str(text);
        }
        div()
            .id(("pane-choice", id))
            .test_support()
            .role(Role::Button)
            .aria_label(aria)
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py_1p5()
            .min_h(px(34.))
            .rounded(cx.theme().radius)
            .cursor_pointer()
            .when(selected, |row| row.bg(cx.theme().list_active))
            .hover(|row| row.bg(cx.theme().list_hover))
            .when_some(map, |row, map| row.child(pane_marker(map, id, cx)))
            .when(map.is_none(), |row| row.child(session.profile(cx).icon(cx)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_sm()
                            .truncate()
                            .text_ellipsis_middle()
                            .child(title),
                    )
                    .when_some(subtitle, |body, text| {
                        body.child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .truncate()
                                .text_ellipsis_middle()
                                .child(text),
                        )
                    })
                    .when_some(detail, |body, text| {
                        body.child(div().text_xs().text_color(muted).truncate().child(text))
                    }),
            )
            .when_some(status.or_else(|| position.map(Into::into)), |row, text| {
                row.child(
                    div()
                        .flex()
                        .items_center()
                        .flex_shrink_0()
                        .gap_1p5()
                        .when(activity.unread(), |badge| {
                            badge.child(div().size(px(6.)).rounded_full().bg(color))
                        })
                        .text_xs()
                        .text_color(color)
                        .child(text),
                )
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.navigate_to(id, window, cx);
            }))
    }
}
