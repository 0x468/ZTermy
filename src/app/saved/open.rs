use gpui_kit::{
    component::{
        ActiveTheme, Icon, Sizable,
        button::{Button, ButtonVariants},
        input::{Input, InputContentType},
        label::Label,
    },
    prelude::FluentBuilder,
    *,
};
use ztermy::ssh::profiles::Login;

use super::SavedView;
use crate::app::{
    form::{login_error, login_heading},
    landing::LandingSection,
    pane::Pane,
};

impl Pane {
    pub(in crate::app) fn dismiss_saved_prompt(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let SavedView::Open(login) = &self.saved_view {
            self.saved_view = SavedView::List(Some(login.clone()));
            self.reset_secret(window, cx);
            self.error = None;
        }
    }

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
            SavedView::Open(login) if login.requires_secret() => {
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
        self.saved_list.rows.reveal(index);
        window.focus(&self.saved_row_focus, cx);
    }

    pub(super) fn navigate_saved(
        &mut self,
        index: usize,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(next) =
            self.saved_list
                .rows
                .target(&event.keystroke, index, self.saved_list.len(), |_| true)
        else {
            return;
        };
        self.dismiss_saved_prompt(window, cx);
        self.saved_view = SavedView::List(Some(self.saved_list.row(next).clone()));
        self.focus_saved_row(next, window, cx);
        cx.stop_propagation();
        cx.notify();
    }

    pub(in crate::app) fn saved_prompt(&self, login: &Login, cx: &mut Context<Self>) -> Div {
        let busy = self.pending.is_some();
        let mut body = div()
            .w_full()
            .max_w(px(448.))
            .flex()
            .flex_col()
            .gap_4()
            .child(login_heading(login.title(), cx));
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
                            .prefix(
                                Icon::new(gpui_kit::assets::IconName::LockKeyhole)
                                    .small()
                                    .text_color(cx.theme().muted_foreground),
                            )
                            .content_type(InputContentType::Password),
                    ),
            );
        }
        if let Some(error) = &self.error {
            body = body.child(login_error(error, cx));
        }
        let mut actions =
            div()
                .flex()
                .justify_end()
                .gap_2()
                .child(self.cancel_button(cx).ghost().when(!busy, |button| {
                    button
                        .label("返回")
                        .when(login.requires_secret(), |button| {
                            button.track_focus(&self.saved_row_focus)
                        })
                }));
        if !busy {
            actions = actions.child(
                Button::new("open-saved-login")
                    .primary()
                    .min_w_24()
                    .icon(gpui_kit::assets::IconName::ArrowRight)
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
            .flex_1()
            .min_w_0()
            .h_full()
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
