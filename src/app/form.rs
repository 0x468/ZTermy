use anyhow::{Context as _, Result, ensure};
use gpui_kit::{
    component::{
        ActiveTheme, Disableable, IconName, Sizable,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        input::{Input, InputContentType, InputState},
        label::Label,
        tab::{Tab, TabBar},
    },
    prelude::FluentBuilder,
    *,
};
use ztermy::ssh::{
    Endpoint,
    profiles::{Authentication, Login},
};

use super::{pane::Pane, saved::SavedView};

pub(super) struct Form {
    pub host: Entity<InputState>,
    pub port: Entity<InputState>,
    pub user: Entity<InputState>,
    pub secret: Entity<InputState>,
    pub key: Entity<InputState>,
    pub key_auth: bool,
    sixel_terminfo: bool,
}

impl Form {
    pub fn contains_focus(&self, window: &Window, cx: &App) -> bool {
        [&self.host, &self.port, &self.user, &self.key, &self.secret]
            .iter()
            .any(|field| field.focus_handle(cx).is_focused(window))
    }

    pub fn new(window: &mut Window, cx: &mut Context<Pane>) -> Self {
        let key = std::env::home_dir()
            .map(|path| path.join(".ssh").join("id_ed25519"))
            .unwrap_or_default();
        Self {
            host: cx.new(|cx| InputState::new(window, cx).placeholder("主机名或 IP 地址")),
            port: cx.new(|cx| InputState::new(window, cx).default_value("22")),
            user: cx.new(|cx| InputState::new(window, cx)),
            secret: Self::new_secret(window, cx),
            key: cx.new(|cx| {
                InputState::new(window, cx).default_value(key.to_string_lossy().into_owned())
            }),
            key_auth: false,
            sixel_terminfo: false,
        }
    }

    pub fn new_secret(window: &mut Window, cx: &mut Context<Pane>) -> Entity<InputState> {
        cx.new(|cx| InputState::new(window, cx).masked(true))
    }

    pub fn login(&self, ask_passphrase: bool, cx: &App) -> Result<Login> {
        let endpoint = Endpoint::new(
            &self.host.read(cx).value(),
            &self.port.read(cx).value(),
            &self.user.read(cx).value(),
        )?;
        let auth = if self.key_auth {
            let path = self.key.read(cx).value();
            ensure!(!path.trim().is_empty(), "请选择私钥文件");
            let path = std::path::absolute(path.trim()).context("无法定位私钥文件")?;
            Authentication::Key {
                path,
                ask_passphrase,
            }
        } else {
            Authentication::Password
        };
        Ok(Login {
            endpoint,
            auth,
            sixel_terminfo: self.sixel_terminfo,
        })
    }

    pub fn load(&mut self, login: &Login, window: &mut Window, cx: &mut App) {
        let endpoint = &login.endpoint;
        for (field, value) in [
            (&self.host, endpoint.host.clone()),
            (&self.port, endpoint.port.to_string()),
            (&self.user, endpoint.user.clone()),
        ] {
            field.update(cx, |field, cx| field.set_value(value, window, cx));
        }
        self.key_auth = login.key_path().is_some();
        self.sixel_terminfo = login.sixel_terminfo;
        if let Some(path) = login.key_path() {
            self.key.update(cx, |field, cx| {
                field.set_value(path.to_string_lossy().into_owned(), window, cx)
            });
        }
    }
}

fn field(label: &'static str, control: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1p5()
        .child(Label::new(label))
        .child(control)
}

impl Pane {
    pub(super) fn form_fields(&self, show_heading: bool, cx: &mut Context<Self>) -> Div {
        let form = &self.form;
        let editing = matches!(self.saved_view, SavedView::Edit(_));
        let busy = self.pending.is_some() || editing && self.saved_busy(cx);
        let input =
            |state: &Entity<InputState>, label| Input::new(state).aria_label(label).disabled(busy);
        let theme = cx.theme();
        let heading = theme.typography_tokens().xl;
        let secret_label = if form.key_auth {
            "私钥口令（可选）"
        } else {
            "密码"
        };
        let mut body = div()
            .w_full()
            .max_w(px(448.))
            .flex()
            .flex_col()
            .gap_4()
            .when(show_heading, |body| {
                body.child(
                    Label::new(if editing {
                        "编辑已保存的连接"
                    } else {
                        "SSH 连接"
                    })
                    .text_size(heading.size)
                    .line_height(heading.line_height)
                    .font_weight(FontWeight::SEMIBOLD),
                )
            })
            .child(
                div()
                    .flex()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(field("主机", input(&form.host, "主机"))),
                    )
                    .child(
                        div()
                            .w(px(84.))
                            .child(field("端口", input(&form.port, "端口"))),
                    ),
            )
            .child(field(
                "用户名",
                input(&form.user, "用户名").content_type(InputContentType::Username),
            ))
            .child(field(
                "认证方式",
                TabBar::new("authentication")
                    .segmented()
                    .small()
                    .selected_index(usize::from(form.key_auth))
                    .child(Tab::new().label("密码登录").disabled(busy))
                    .child(Tab::new().label("私钥登录").disabled(busy))
                    .on_click(cx.listener(|pane, index: &usize, window, cx| {
                        let key = *index == 1;
                        if pane.form.key_auth != key {
                            pane.form.key_auth = key;
                            pane.reset_secret(window, cx);
                            pane.error = None;
                            cx.notify();
                        }
                    })),
            ));
        if form.key_auth {
            body = body.child(field(
                "私钥文件",
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(input(&form.key, "私钥文件")))
                    .child(
                        Button::new("choose-key")
                            .label("浏览")
                            .disabled(busy)
                            .on_click(cx.listener(Self::browse_key)),
                    ),
            ));
        }
        if !editing {
            body = body.child(field(
                secret_label,
                input(&form.secret, secret_label).content_type(InputContentType::Password),
            ));
        }
        if editing || self.editing_connection() {
            let mut options = div().flex().flex_wrap().gap_x_4().gap_y_2();
            if let SavedView::Edit(edit) = &self.saved_view
                && form.key_auth
            {
                options = options.child(
                    Checkbox::new("prompt-for-passphrase")
                        .label("连接时询问私钥口令")
                        .checked(edit.ask_passphrase)
                        .disabled(busy)
                        .on_click(cx.listener(|pane, checked: &bool, _, cx| {
                            if let SavedView::Edit(edit) = &mut pane.saved_view {
                                edit.ask_passphrase = *checked;
                                cx.notify();
                            }
                        })),
                );
            }
            body = body.child(
                options.child(
                    Checkbox::new("sixel-terminfo")
                        .label("使用 ztermy-sixel 终端描述")
                        .checked(form.sixel_terminfo)
                        .disabled(busy)
                        .on_click(cx.listener(|pane, checked: &bool, _, cx| {
                            pane.form.sixel_terminfo = *checked;
                            cx.notify();
                        })),
                ),
            );
        }
        if let Some(error) = &self.error {
            body = body.child(Label::new(error.clone()).text_color(cx.theme().danger));
        }
        body =
            if editing {
                body.child(self.saved_edit_actions(cx))
            } else if busy {
                body.child(
                    div()
                        .flex()
                        .justify_between()
                        .items_center()
                        .child(Label::new("正在连接…"))
                        .child(
                            Button::new("cancel-connect").label("取消").on_click(
                                cx.listener(|this, _, window, cx| this.cancel(window, cx)),
                            ),
                        ),
                )
            } else {
                let connect = Button::new("connect")
                    .primary()
                    .icon(IconName::ArrowRight)
                    .label("连接")
                    .on_click(cx.listener(|pane, _, window, cx| pane.connect(window, cx)));
                if self.editing_connection() {
                    body.child(
                        div()
                            .flex()
                            .gap_2()
                            .justify_end()
                            .child(Button::new("back-to-terminal").label("返回终端").on_click(
                                cx.listener(|pane, _, window, cx| pane.cancel(window, cx)),
                            ))
                            .child(connect),
                    )
                } else {
                    body.child(connect)
                }
            };
        body
    }

    pub(super) fn render_form(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let content = self
            .landing_content(window, cx)
            .when_some(self.saved_error(cx), |body, error| {
                body.child(self.catalog_error(error, cx))
            });
        div()
            .id("connect-scroll")
            .size_full()
            .overflow_y_scroll()
            .on_key_down(cx.listener(|pane, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape"
                    && matches!(pane.saved_view, SavedView::Edit(_))
                    && !pane.saved_busy(cx)
                {
                    pane.cancel_saved_edit(window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .min_h_full()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .when(
                        !matches!(self.saved_view, SavedView::List(_)) || self.editing_connection(),
                        |page| page.justify_center(),
                    )
                    .p_6()
                    .child(content),
            )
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
