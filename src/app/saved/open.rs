use gpui_kit::{
    component::{
        ActiveTheme, Icon, Sizable,
        button::{Button, ButtonVariants},
        input::{Input, InputContentType},
        label::Label,
        tag::Tag,
        tooltip::Tooltip,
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
    fn saved_identity(&self, login: &Login, cx: &App) -> impl IntoElement {
        let account = login.title();
        let named = !login.name.is_empty();
        let title = if named { &login.name } else { &account };
        let heading = login_heading(self.purpose.host_icon(), title.clone(), cx).child(
            Tag::secondary().small().flex_shrink_0().child(
                Label::new(self.purpose.protocol())
                    .text_xs()
                    .line_height(rems(1.))
                    .text_color(cx.theme().primary),
            ),
        );
        let detail = login.display_title();
        div()
            .id("saved-identity")
            .flex()
            .flex_col()
            .gap_1()
            .child(heading)
            .when(named, |body| {
                body.child(
                    Label::new(account)
                        .text_sm()
                        .truncate()
                        .text_ellipsis_middle()
                        .text_color(cx.theme().muted_foreground),
                )
            })
            .tooltip(move |window, cx| Tooltip::new(detail.clone()).build(window, cx))
    }

    pub(in crate::app) fn dismiss_saved_prompt(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let SavedView::Open(login) = &self.saved_view {
            self.saved_list.select_login(Some(login));
            self.saved_view = SavedView::List;
            self.reset_secret(window, cx);
            self.error = None;
        }
    }

    pub(in crate::app) fn focus_saved(&self, window: &mut Window, cx: &mut App) -> bool {
        match &self.saved_view {
            SavedView::List if self.landing_section == LandingSection::Manual => {
                return false;
            }
            SavedView::List if let Some(index) = self.saved_list.selected => {
                self.saved_list.focus_row(index, window, cx);
            }
            SavedView::Open(login) if login.requires_secret() => {
                window.focus(&self.form.secret.focus_handle(cx), cx);
            }
            SavedView::Open(_) => window.focus(&self.prompt_focus, cx),
            SavedView::List
                if self.sectioned_landing(window) || self.saved_list.catalog.filtered =>
            {
                return self.saved_list.focus_filter(window, cx);
            }
            _ => return false,
        }
        true
    }

    pub(in crate::app) fn saved_prompt(&self, login: &Login, cx: &mut Context<Self>) -> Div {
        let busy = self.pending.is_some();
        let mut body = div()
            .w_full()
            .max_w(px(448.))
            .flex()
            .flex_col()
            .gap_4()
            .child(self.saved_identity(login, cx));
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
                            button.track_focus(&self.prompt_focus)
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
                        button.track_focus(&self.prompt_focus)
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
