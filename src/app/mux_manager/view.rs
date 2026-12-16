mod session;

use gpui_kit::{
    assets::IconName,
    base::{TestSupportExt as _, Transition, transition},
    component::{
        Disableable, Icon, Sizable,
        button::{Button, ButtonVariants},
        input::Input,
        label::Label,
        scroll::ScrollableElement,
        spinner::Spinner,
    },
    prelude::FluentBuilder,
};

use super::*;

impl Workspace {
    pub(super) fn show_manager(
        &mut self,
        panel: Entity<Manager>,
        title: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let opening = Cell::new(true);
        self.workspace_dialog(window, cx, move |dialog, window, cx| {
            if opening.replace(false) {
                window.focus(&panel.read(cx).field.focus_handle(cx), cx);
            }
            let caption = div()
                .flex()
                .min_w_0()
                .items_center()
                .gap_3()
                .child(div().flex_none().child("复用会话"))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_ellipsis_middle()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(title.clone()),
                )
                .when_some(panel.read(cx).version.clone(), |caption, version| {
                    caption.child(
                        Label::new(version)
                            .flex_none()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground),
                    )
                });
            dialog
                .title(caption)
                .centered()
                .entrance(DialogEntrance::FadeSlide)
                .w(px(560.).min(window.viewport_size().width - px(40.)))
                .child(panel.clone())
        });
    }
}

impl Manager {
    fn toolbar(&self, create: bool, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .on_action(cx.listener(Self::confirm))
                    .child(
                        Input::new(&self.field)
                            .aria_label(SEARCH)
                            .prefix(Icon::new(IconName::Search).small())
                            .cleanable(true),
                    ),
            )
            .child(
                div()
                    .key_context("DialogControls")
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new("mux-create")
                            .primary()
                            .label("新建")
                            .disabled(!create)
                            .on_click(cx.listener(|manager, _, _, cx| {
                                let query = manager.field.read(cx).value();
                                if let Ok(Some(request @ Request::Create(_))) =
                                    manager.request(&query)
                                {
                                    manager.send(Operation::Open(request), cx);
                                }
                            })),
                    )
                    .child(
                        Button::new("mux-refresh")
                            .ghost()
                            .icon(IconName::RefreshCw)
                            .accessibility_label("刷新")
                            .tooltip("刷新 · F5")
                            .loading(matches!(self.state, State::Loading) && !self.rows.is_empty())
                            .disabled(self.busy())
                            .on_click(cx.listener(|manager, _, _, cx| {
                                manager.send(Operation::Refresh, cx)
                            })),
                    )
                    .when(
                        self.rows.iter().any(|row| !row.info.views.is_empty()),
                        |bar| bar.child(self.selector(cx)),
                    ),
            )
    }
}

impl Render for Manager {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let query = self.field.read(cx).value();
        let request = self.request(&query);
        let toolbar = self.toolbar(matches!(request, Ok(Some(Request::Create(_)))), cx);
        let focused = window.focused(cx).map(|handle| handle.downgrade());
        let reveal = focused != self.last_focus && window.last_input_was_keyboard();
        self.last_focus = focused;
        let mut list = div()
            .id("mux-sessions")
            .key_context("DialogControls")
            .test_support()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .size_full();
        let mut count = 0;
        let filter = query.to_lowercase();
        let mut list_height = 56. * self.rows.len().max(1) as f32;
        let detail_height = self.detail_height();
        for row in self.matches(&query) {
            let open = row.open(!query.is_empty());
            if reveal && row.focused(window) {
                self.scroll.scroll_to_item(count);
            }
            let item = self.row(row, open, cx).when(count > 0, |row| {
                row.border_t_1()
                    .border_color(cx.theme().border.opacity(0.65))
            });
            list = list.child(item);
            count += 1;
            if row.info.views.is_empty() {
                continue;
            }
            let motion = cx.theme().motion_tokens();
            let progress = transition(
                ElementId::from(("mux-reveal", row.info.id as usize)),
                f32::from(open),
                Transition::new(motion.duration_normal).easing(motion.easing_move.clone()),
                window,
                cx,
            );
            if progress <= 0. {
                continue;
            }
            let details = self.details(row, &filter, window, cx);
            let mut remaining = detail_height * details.len() as f32 * progress;
            list_height += remaining;
            for (item, focused) in details {
                if remaining <= 0. {
                    break;
                }
                if reveal && focused {
                    self.scroll.scroll_to_item(count);
                }
                list = if remaining < detail_height {
                    list.child(
                        div()
                            .flex_none()
                            .h(px(remaining))
                            .overflow_hidden()
                            .child(item),
                    )
                } else {
                    list.child(item)
                };
                remaining -= detail_height;
                count += 1;
            }
        }
        let error = match &self.state {
            State::Failed(reason) => Some(reason.clone()),
            _ if count > 0 && self.search_target(&query).is_some() => None,
            _ => request.err().map(|error| error.to_string().into()),
        };
        let message: Option<SharedString> = match &self.state {
            State::Loading if count == 0 => Some("正在读取复用会话…".into()),
            State::Ending(_) if count == 0 => Some("正在结束会话…".into()),
            _ if error.is_some() => error.clone(),
            _ if count != 0 => None,
            _ if query.is_empty() => Some("暂无复用会话".into()),
            _ => Some("没有匹配的会话".into()),
        };
        // Keep the field still while filtering, even if only one result matches.
        let height = (window.viewport_size().height - px(192.))
            .clamp(px(58.), px(2. + list_height.min(476.)));
        let theme = cx.theme();
        let mut content = div()
            .h(height)
            .relative()
            .rounded(theme.radius_lg)
            .bg(theme.popover)
            .border_1()
            .border_color(theme.border)
            .overflow_hidden();
        if count > 0 {
            content = content.child(list).vertical_scrollbar(&self.scroll);
        }
        let mut panel = div()
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .gap_3()
            .capture_key_down(cx.listener(Self::key))
            .on_action(cx.listener(Self::escape))
            .child(toolbar);
        if let Some(text) = message {
            let status = div()
                .flex()
                .items_center()
                .justify_center()
                .gap_2()
                .px_3()
                .text_sm()
                .text_color(if error.is_some() {
                    theme.danger
                } else {
                    theme.muted_foreground
                })
                .when(self.busy(), |body| body.child(Spinner::new().small()))
                .child(Label::new(text));
            if count == 0 {
                content = content.child(status.size_full());
            } else {
                panel = panel.child(status);
            }
        }
        panel.child(content)
    }
}
