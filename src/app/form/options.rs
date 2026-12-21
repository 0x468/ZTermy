use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme, Disableable, Icon, Sizable,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        input::InputContentType,
        label::Label,
        tab::{Tab, TabBar},
        tooltip::Tooltip,
    },
    prelude::FluentBuilder,
    *,
};

use super::{LoginLayout, Pane, SavedView};

impl Pane {
    pub(super) fn authentication_fields(
        &self,
        layout: LoginLayout,
        busy: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let stacked = layout == LoginLayout::Stacked;
        let choice = |label: &'static str, icon: IconName| {
            Tab::new()
                .aria_label(label)
                .when(stacked, |tab| tab.child(Icon::new(icon).small().mr_1p5()))
                .child(label)
                .disabled(busy)
        };
        let auth = TabBar::new("authentication")
            .segmented()
            .when(!stacked, |auth| auth.small())
            .selected_index(usize::from(self.form.key_auth))
            .child(choice("密码登录", IconName::LockKeyhole))
            .child(choice("私钥登录", IconName::KeyRound))
            .on_click(cx.listener(|pane, index: &usize, window, cx| {
                let key = *index == 1;
                if pane.form.key_auth != key {
                    pane.activate_manual_form();
                    pane.form.key_auth = key;
                    pane.reset_secret(window, cx);
                    pane.error = None;
                    cx.notify();
                }
            }));
        let row = |auth: Div| {
            if stacked {
                auth
            } else {
                layout.field("认证方式", auth)
            }
        };
        let auth = div().flex().items_center().justify_between().child(auth);
        if self.purpose == crate::app::pane::Purpose::Sftp {
            return row(auth);
        }
        let open = self.form.options_open;
        let trigger = Button::new("terminal-options")
            .ghost()
            .small()
            .label("终端选项")
            .icon(if open {
                IconName::ChevronUp
            } else {
                IconName::ChevronDown
            })
            .toggled(open)
            .disabled(busy)
            .on_click(cx.listener(|pane, _, _, cx| {
                pane.activate_manual_form();
                pane.form.options_open = !pane.form.options_open;
                cx.notify();
            }));
        layout.disclosure(
            row(auth.child(trigger)),
            "terminal-options-reveal",
            open,
            window,
            cx,
            |revealed, cx| {
                // UI Automation invokes a checkbox through its visible hitbox.
                // MotionReveal measures it before that hitbox can be reached.
                let option = |id: &'static str| {
                    Checkbox::new(id)
                        .disabled(busy)
                        .tab_stop(open)
                        .when(!revealed, |item| item.role(None))
                };
                let compact = layout == LoginLayout::Compact;
                let named = !self.form.mux.read(cx).value().trim().is_empty();
                let checks = div()
                    .flex()
                    .when_else(
                        compact,
                        |row| row.flex_col().gap_1(),
                        |row| row.flex_wrap().gap_x_4().gap_y_2(),
                    )
                    .child(
                        option("utf8-locale")
                            .label("请求 UTF-8 字符环境")
                            .tooltip("远端输入中文丢字或退格异常时启用")
                            .checked(self.form.terminal.utf8_locale)
                            .on_click(cx.listener(|pane, checked: &bool, _, cx| {
                                pane.activate_manual_form();
                                pane.form.terminal.utf8_locale = *checked;
                                cx.notify();
                            })),
                    )
                    .child(
                        option("sixel-terminfo")
                            .label("使用 ztermy-sixel 终端描述")
                            .tooltip(if named {
                                "复用会话使用 tmux 的终端描述"
                            } else {
                                "用于显示终端图片，需先在远端安装对应的终端描述"
                            })
                            .disabled(busy || named)
                            .checked(!named && self.form.terminal.sixel_terminfo)
                            .on_click(cx.listener(|pane, checked: &bool, _, cx| {
                                pane.activate_manual_form();
                                pane.form.terminal.sixel_terminfo = *checked;
                                cx.notify();
                            })),
                    );
                let label = "tmux 会话";
                let mux = layout.input(&self.form.mux, label, busy || !open);
                if compact {
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(checks)
                        .child(Label::new(label).text_sm())
                        .child(div().flex_1().min_w_0().child(mux))
                } else {
                    layout
                        .column()
                        .child(checks)
                        .child(layout.field(label, mux))
                }
            },
        )
    }

    pub(super) fn credential_fields(
        &self,
        layout: LoginLayout,
        busy: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let form = &self.form;
        let progress = base::spring(
            "key-credential",
            f32::from(form.key_auth),
            cx.theme().motion_tokens().spring_control,
            window,
            cx,
        );
        let mut body = div().flex().flex_col();
        if form.key_auth || progress != 0. {
            let busy = busy || !form.key_auth;
            let key = form.key.clone();
            let key_field = layout
                .field(
                    "私钥文件",
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .id("key-path")
                                .flex_1()
                                .min_w_0()
                                .child(layout.input(&form.key, "私钥文件", busy))
                                .tooltip(move |window, cx| {
                                    Tooltip::new(key.read(cx).value()).build(window, cx)
                                }),
                        )
                        .child(
                            Button::new("choose-key")
                                .label("浏览")
                                .when(layout == LoginLayout::Compact, |button| button.small())
                                .disabled(busy)
                                .on_click(cx.listener(Self::browse_key)),
                        ),
                )
                .when_else(
                    layout == LoginLayout::Compact,
                    |el| el.pb_2(),
                    |el| el.pb_3(),
                );
            body = body.child(base::MotionReveal::new(
                "key-credential-row",
                progress,
                key_field.into_any_element(),
            ));
        }
        let secret = if form.key_auth {
            "私钥口令（可选）"
        } else {
            "密码"
        };
        let label = match &self.saved_view {
            SavedView::Edit(edit) => edit.secret_label(form, cx).unwrap_or(secret),
            _ => secret,
        };
        let secret = layout
            .input(&form.secret, secret, busy)
            .content_type(InputContentType::Password);
        if layout == LoginLayout::Stacked {
            let muted = cx.theme().muted_foreground;
            let user = layout
                .input(&form.user, "用户名", busy)
                .content_type(InputContentType::Username)
                .prefix(Icon::new(IconName::UserRound).small().text_color(muted));
            let secret = secret.prefix(Icon::new(IconName::LockKeyhole).small().text_color(muted));
            body.child(layout.pair(("用户名", user), (label, secret)))
        } else {
            body.child(layout.field(label, secret))
        }
    }

    fn browse_key(&mut self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        let choice = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("选择 SSH 私钥".into()),
        });
        cx.spawn(async move |view, cx| {
            if let Ok(Ok(Some(paths))) = choice.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = view.update_in(cx, |pane, window, cx| {
                    pane.form.key.update(cx, |input, cx| {
                        input.set_value(path.to_string_lossy().into_owned(), window, cx)
                    });
                });
            }
        })
        .detach();
    }
}
