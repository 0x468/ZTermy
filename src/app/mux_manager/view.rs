use gpui_kit::{
    assets::IconName,
    base::TestSupportExt as _,
    component::{
        Disableable, Icon, Sizable,
        button::{Button, ButtonVariant, ButtonVariants},
        input::Input,
        label::Label,
        scroll::ScrollableElement,
        spinner::Spinner,
    },
    prelude::FluentBuilder,
};

use super::*;
use crate::app::theme::text_tooltip;

impl Manager {
    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let field = self.field.read(cx);
        if field.is_composing() {
            return;
        }
        let key = &event.keystroke;
        if key.key == "f" && key.modifiers == Modifiers::control() {
            self.field.update(cx, |input, cx| {
                input.focus(window, cx);
                input.select_all(window, cx);
            });
        } else if key.modifiers == Modifiers::default() && key.key == "f5" {
            if !event.is_held {
                self.send(Operation::Refresh, cx);
            }
        } else if key.modifiers == Modifiers::default()
            && matches!(key.key.as_str(), "up" | "down")
            && self.ready()
        {
            let rows: Vec<_> = self
                .matches(&field.value())
                .filter(|row| {
                    row.info.attached == 0 || self.current.as_ref() == Some(&row.info.name)
                })
                .collect();
            let current = rows.iter().position(|row| row.focused(window));
            let target = match (current, key.key.as_str()) {
                (Some(index), "down") => rows.get(index + 1),
                (Some(index), _) => index.checked_sub(1).and_then(|i| rows.get(i)),
                (None, "down") => rows.first(),
                (None, _) => rows.last(),
            };
            if let Some(row) = target {
                window.focus(&row.primary, cx);
            } else {
                window.focus(&self.field.focus_handle(cx), cx);
            }
        } else {
            return;
        }
        window.prevent_default();
        cx.stop_propagation();
    }

    fn escape(&mut self, _: &base::actions::Cancel, window: &mut Window, cx: &mut Context<Self>) {
        let field = self.field.read(cx);
        if field.value().is_empty() {
            cx.propagate();
        } else if !field.is_composing() {
            self.field.update(cx, |input, cx| {
                input.clean(window, cx);
                input.focus(window, cx);
            });
        }
    }

    fn confirm(&mut self, action: &base::actions::Confirm, _: &mut Window, cx: &mut Context<Self>) {
        let field = self.field.read(cx);
        if !action.secondary
            && !field.is_composing()
            && let Ok(Some(request)) = self.request(&field.value())
        {
            self.send(Operation::Open(request), cx);
        }
    }

    fn confirm_end(&self, info: &SessionInfo, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ready() || info.attached != 0 {
            return;
        }
        let panel = cx.weak_entity();
        let info = info.clone();
        window.open_alert_dialog(cx, move |dialog, window, _| {
            let panel = panel.clone();
            let target = info.clone();
            dialog
                .confirm()
                .centered()
                .width(px(388.).min(window.viewport_size().width - px(40.)))
                .entrance(DialogEntrance::FadeSlide)
                .title("结束远端会话？")
                .description(format!(
                    "「{}」中的所有窗口和进程都将关闭，未保存的内容会丢失。",
                    info.name
                ))
                .cancel_text("取消")
                .ok_text("确认结束")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, _, cx| {
                    let _ = panel.update(cx, |manager, cx| {
                        manager.send(Operation::End(target.clone()), cx);
                    });
                    true
                })
        });
    }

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
                    ),
            )
    }

    fn row(&self, row: &Row, cx: &mut Context<Self>) -> Div {
        let info = &row.info;
        let id = info.id as usize;
        let name: SharedString = info.name.to_string().into();
        let detached = info.attached == 0;
        let current = !detached && self.current.as_ref() == Some(&info.name);
        let status = if current {
            "当前"
        } else if detached {
            "已分离"
        } else {
            "使用中"
        };
        let details = format!("{status} · {} 个窗口 · {} 个窗格", info.windows, info.panes);
        let muted = cx.theme().muted_foreground;
        let body = div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(56.))
            .px_3()
            .gap_1()
            .child(
                div()
                    .id(("mux-name", id))
                    .tooltip(text_tooltip(name.clone()))
                    .flex_1()
                    .min_w_0()
                    .child(
                        Label::new(name.clone())
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .text_ellipsis_middle()
                            .when(current, |text| text.text_color(cx.theme().primary)),
                    )
                    .child(Label::new(details).text_xs().text_color(muted).truncate()),
            );
        if !detached && !current {
            return body.child(
                Label::new(format!("{} 个客户端", info.attached))
                    .text_xs()
                    .text_color(muted),
            );
        }
        let label = if detached { "接回" } else { "分离" };
        let action = if detached {
            Operation::Open(Request::Attach(info.clone()))
        } else {
            Operation::Detach
        };
        let primary = Button::new(("mux-open", id))
            .small()
            .when(detached, |button| button.primary())
            .track_focus(&row.primary)
            .label(label)
            .accessibility_label(format!("{label} {name}"))
            .disabled(!self.ready())
            .on_click(cx.listener(move |manager, _, _, cx| manager.send(action.clone(), cx)));
        body.child(primary).when(detached, |body| {
            let target = info.clone();
            body.child(
                Button::new(("mux-end", id))
                    .small()
                    .ghost()
                    .track_focus(&row.end)
                    .icon(IconName::CircleStop)
                    .accessibility_label(format!("结束 {name}"))
                    .tooltip(format!("结束 {name}"))
                    .loading(matches!(self.state, State::Ending(target) if target == info.id))
                    .disabled(!self.ready())
                    .on_click(cx.listener(move |manager, _, window, cx| {
                        manager.confirm_end(&target, window, cx);
                    })),
            )
        })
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
        for row in self.matches(&query) {
            if reveal && row.focused(window) {
                self.scroll.scroll_to_item(count);
            }
            let item = self.row(row, cx).when(count > 0, |row| {
                row.border_t_1()
                    .border_color(cx.theme().border.opacity(0.65))
            });
            list = list.child(item);
            count += 1;
        }
        let error = match &self.state {
            State::Failed(reason) => Some(reason.clone()),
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
        let rows = self.rows.len().clamp(1, 5);
        let height =
            (window.viewport_size().height - px(192.)).clamp(px(58.), px(2. + 56. * rows as f32));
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
