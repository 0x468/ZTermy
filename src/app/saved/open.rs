use gpui_kit::{
    component::{
        ActiveTheme,
        button::{Button, ButtonVariants},
        input::{Input, InputContentType},
        label::Label,
    },
    prelude::FluentBuilder,
    *,
};
use ztermy::ssh::profiles::Login;

use super::SavedView;
use crate::app::{landing::LandingSection, pane::Pane};

impl Pane {
    pub(in crate::app) fn focus_saved(&self, window: &mut Window, cx: &mut App) -> bool {
        match &self.saved_view {
            SavedView::List(_)
                if self.sectioned_landing(window)
                    && self.landing_section == LandingSection::Manual =>
            {
                return false;
            }
            SavedView::List(Some(selected)) => {
                if let Some(index) = self.saved_list.position(selected) {
                    self.focus_saved_row(index, window, cx);
                } else {
                    return self.saved_list.focus_filter(window, cx);
                }
            }
            SavedView::Open(login) if self.pending.is_none() && login.requires_secret() => {
                window.focus(&self.form.secret.focus_handle(cx), cx);
            }
            SavedView::Open(_) => window.focus(&self.saved_row_focus, cx),
            SavedView::List(None) if self.sectioned_landing(window) => {
                return self.saved_list.focus_filter(window, cx);
            }
            _ => return false,
        }
        true
    }

    pub(super) fn focus_saved_row(&self, index: usize, window: &mut Window, cx: &mut App) {
        self.saved_scroll
            .scroll_to_item(index, ScrollStrategy::Center);
        window.focus(&self.saved_row_focus, cx);
    }

    pub(super) fn navigate_saved(
        &mut self,
        index: usize,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = &event.keystroke;
        if key.modifiers != Modifiers::default() {
            return;
        }
        let Some(last) = self.saved_list.len().checked_sub(1) else {
            return;
        };
        let next = match key.key.as_str() {
            "home" => 0,
            "end" => last,
            "up" => index.saturating_sub(1).min(last),
            "down" => (index + 1).min(last),
            _ => return,
        };
        self.saved_view = SavedView::List(Some(self.saved_list.row(next).clone()));
        self.focus_saved_row(next, window, cx);
        cx.stop_propagation();
        cx.notify();
    }

    pub(in crate::app) fn saved_prompt(&self, login: &Login, cx: &mut Context<Self>) -> Div {
        let busy = self.pending.is_some();
        let heading = cx.theme().typography_tokens().xl;
        let mut body = div()
            .w_full()
            .max_w(px(400.))
            .flex()
            .flex_col()
            .gap_4()
            .child(
                Label::new(login.title())
                    .text_size(heading.size)
                    .line_height(heading.line_height)
                    .font_weight(FontWeight::SEMIBOLD),
            );
        if busy {
            body = body.child(Label::new("正在连接…").text_color(cx.theme().muted_foreground));
        } else if login.requires_secret() {
            let label = if login.key_path().is_some() {
                "私钥口令"
            } else {
                "密码"
            };
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(Label::new(label))
                    .child(
                        Input::new(&self.form.secret)
                            .aria_label(label)
                            .content_type(InputContentType::Password),
                    ),
            );
        }
        if let Some(error) = &self.error {
            body = body.child(Label::new(error.clone()).text_color(cx.theme().danger));
        }
        let mut actions = div().flex().justify_end().gap_2().child(
            Button::new("back-to-saved")
                .ghost()
                .label(if busy { "取消" } else { "返回" })
                .when(busy || login.requires_secret(), |button| {
                    button.track_focus(&self.saved_row_focus)
                })
                .on_click(cx.listener(|pane, _, window, cx| pane.cancel(window, cx))),
        );
        if !busy {
            actions = actions.child(
                Button::new("open-saved-login")
                    .primary()
                    .label(if login.requires_secret() {
                        "连接"
                    } else {
                        "重试"
                    })
                    .when(!login.requires_secret(), |button| {
                        button.track_focus(&self.saved_row_focus)
                    })
                    .on_click(cx.listener(|pane, _, window, cx| pane.connect(window, cx))),
            );
        }
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p_6()
            .on_key_down(cx.listener(|pane, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    pane.cancel(window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(body.child(actions))
    }
}
