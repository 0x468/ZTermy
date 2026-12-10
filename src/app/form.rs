use std::path::PathBuf;

use anyhow::{Result, ensure};
use gpui_kit::{
    component::{
        ActiveTheme, Disableable, IconName, Sizable,
        button::{Button, ButtonVariants},
        input::{Input, InputContentType, InputState},
        label::Label,
        tab::{Tab, TabBar},
    },
    *,
};
use zeroize::Zeroizing;
use ztermy::ssh::{Credentials, Endpoint};

use super::pane::Pane;

#[derive(Clone)]
pub(super) struct Login {
    pub endpoint: Endpoint,
    pub key: Option<PathBuf>,
}

impl Login {
    pub fn title(&self) -> String {
        format!("{}@{}", self.endpoint.user, self.endpoint.host)
    }

    pub fn credentials(&self, secret: Zeroizing<String>) -> Credentials {
        match &self.key {
            Some(path) => Credentials::Key {
                path: path.clone(),
                passphrase: (!secret.is_empty()).then_some(secret),
            },
            None => Credentials::Password(secret),
        }
    }
}

pub(super) struct Form {
    pub host: Entity<InputState>,
    pub port: Entity<InputState>,
    pub user: Entity<InputState>,
    pub secret: Entity<InputState>,
    pub key: Entity<InputState>,
    pub key_auth: bool,
}

impl Form {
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
        }
    }

    pub fn new_secret(window: &mut Window, cx: &mut Context<Pane>) -> Entity<InputState> {
        cx.new(|cx| InputState::new(window, cx).masked(true))
    }

    pub fn login(&self, cx: &App) -> Result<Login> {
        let endpoint = Endpoint::new(
            &self.host.read(cx).value(),
            &self.port.read(cx).value(),
            &self.user.read(cx).value(),
        )?;
        let key = if self.key_auth {
            let path = self.key.read(cx).value();
            ensure!(!path.trim().is_empty(), "请选择私钥文件");
            Some(PathBuf::from(path.trim()))
        } else {
            None
        };
        Ok(Login { endpoint, key })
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
        self.key_auth = login.key.is_some();
        if let Some(path) = &login.key {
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
    pub(super) fn render_form(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let form = &self.form;
        let busy = self.pending.is_some();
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
            .child(
                Label::new("SSH 连接")
                    .text_size(heading.size)
                    .line_height(heading.line_height)
                    .font_weight(FontWeight::SEMIBOLD),
            )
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
        body = body.child(field(
            secret_label,
            input(&form.secret, secret_label).content_type(InputContentType::Password),
        ));
        if let Some(error) = &self.error {
            body = body.child(Label::new(error.clone()).text_color(cx.theme().danger));
        }
        body =
            if busy {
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
        div()
            .id("connect-scroll")
            .size_full()
            .overflow_y_scroll()
            .child(
                div()
                    .min_h_full()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .p_6()
                    .child(body),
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
