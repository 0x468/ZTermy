mod address;
mod options;
mod profile;

use anyhow::{Context as _, Result, ensure};
use gpui_kit::{
    assets::IconName,
    base::TestSupportExt as _,
    component::{
        ActiveTheme, Disableable, Icon, Sizable,
        button::{Button, ButtonVariants},
        input::{InputContentType, InputState},
        label::Label,
        live_region::LiveRegion,
        tooltip::Tooltip,
    },
    prelude::FluentBuilder,
    *,
};
use ztermy::ssh::{
    Endpoint, TerminalOptions,
    profiles::{Authentication, Login},
};

use super::{
    landing::LoginLayout,
    pane::{Pane, Purpose},
    saved::SavedView,
};

pub(super) struct Form {
    pub host: Entity<InputState>,
    pub port: Entity<InputState>,
    pub user: Entity<InputState>,
    name: Entity<InputState>,
    group: Entity<InputState>,
    tags: Entity<InputState>,
    organization_open: bool,
    pub secret: Entity<InputState>,
    pub key: Entity<InputState>,
    pub key_auth: bool,
    terminal: TerminalOptions,
    options_open: bool,
}

impl Form {
    fn plain_fields(&self) -> [&Entity<InputState>; 7] {
        [
            &self.host,
            &self.port,
            &self.user,
            &self.name,
            &self.group,
            &self.tags,
            &self.key,
        ]
    }

    pub(super) fn fields(&self) -> impl Iterator<Item = &Entity<InputState>> {
        self.plain_fields().into_iter().chain([&self.secret])
    }

    pub fn contains_focus(&self, window: &Window, cx: &App) -> bool {
        self.fields()
            .any(|field| field.focus_handle(cx).is_focused(window))
    }

    pub fn new(window: &mut Window, cx: &mut Context<Pane>) -> Self {
        let key = std::env::home_dir()
            .map(|path| path.join(".ssh").join("id_ed25519"))
            .unwrap_or_default();
        Self {
            host: cx.new(|cx| InputState::new(window, cx).placeholder("粘贴 user@host")),
            port: cx.new(|cx| InputState::new(window, cx).default_value("22")),
            user: cx.new(|cx| InputState::new(window, cx)),
            name: cx.new(|cx| InputState::new(window, cx).placeholder("可选")),
            group: cx.new(|cx| InputState::new(window, cx).placeholder("未分组")),
            tags: cx.new(|cx| InputState::new(window, cx).placeholder("用逗号分隔")),
            organization_open: false,
            secret: Self::new_secret(window, cx),
            key: cx.new(|cx| {
                InputState::new(window, cx).default_value(key.to_string_lossy().into_owned())
            }),
            key_auth: false,
            terminal: TerminalOptions::default(),
            options_open: false,
        }
    }

    pub(super) fn move_to_window(&self, window: &mut Window, cx: &mut App) {
        for field in self.plain_fields() {
            super::input::rebind_input(field, window, cx);
        }
        super::input::rebind_input_with(&self.secret, window, cx, |input| input.masked(true));
    }

    pub fn new_secret(window: &mut Window, cx: &mut Context<Pane>) -> Entity<InputState> {
        cx.new(|cx| InputState::new(window, cx).masked(true))
    }

    pub(super) fn identity(
        &self,
        ask_passphrase: bool,
        cx: &App,
    ) -> Result<(Endpoint, Authentication)> {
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
        Ok((endpoint, auth))
    }

    pub fn login(&self, ask_passphrase: bool, cx: &App) -> Result<Login> {
        let (endpoint, auth) = self.identity(ask_passphrase, cx)?;
        Ok(Login {
            name: self.name.read(cx).value().trim().to_owned(),
            group: match self.group.read(cx).value().trim() {
                "未分组" => String::new(),
                group => group.to_owned(),
            },
            tags: profile::parse_tags(&self.tags.read(cx).value()),
            endpoint,
            auth,
            protected: None,
            terminal: self.terminal,
        })
    }

    pub fn load(&mut self, login: &Login, window: &mut Window, cx: &mut App) {
        let endpoint = &login.endpoint;
        for (field, value) in [
            (&self.name, login.name.clone()),
            (&self.group, login.group.clone()),
            (&self.tags, login.tags.join(", ")),
            (&self.host, endpoint.host.clone()),
            (&self.port, endpoint.port.to_string()),
            (&self.user, endpoint.user.clone()),
        ] {
            field.update(cx, |field, cx| field.set_value(value, window, cx));
        }
        self.key_auth = login.key_path().is_some();
        self.terminal = login.terminal;
        self.options_open = false;
        self.organization_open = false;
        if let Some(path) = login.key_path() {
            self.key.update(cx, |field, cx| {
                field.set_value(path.to_string_lossy().into_owned(), window, cx)
            });
        }
    }
}

pub(super) fn login_error(message: &str, cx: &App) -> impl IntoElement {
    let text = SharedString::from(message.to_owned());
    div()
        .id("login-error")
        .test_support()
        .child(
            LiveRegion::new("login-alert", text.clone())
                .assertive()
                .text_sm()
                .text_color(cx.theme().danger)
                .line_clamp(2),
        )
        .tooltip(move |window, cx| Tooltip::new(text.clone()).build(window, cx))
}

pub(super) fn login_heading(icon: IconName, title: impl Into<SharedString>, cx: &App) -> Div {
    let heading = cx.theme().typography_tokens().xl;
    div()
        .flex()
        .items_center()
        .gap_3()
        .child(
            Icon::new(icon)
                .size(heading.size)
                .text_color(cx.theme().primary),
        )
        .child(
            Label::new(title)
                .min_w_0()
                .text_size(heading.size)
                .line_height(heading.line_height)
                .font_weight(FontWeight::SEMIBOLD),
        )
}

impl Pane {
    pub(super) fn form_fields(
        &self,
        layout: LoginLayout,
        show_heading: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let form = &self.form;
        let editing = matches!(self.saved_view, SavedView::Edit(_));
        let busy = self.pending.is_some() || editing && self.saved_busy(cx);
        let compact = layout == LoginLayout::Compact;
        let stacked = layout == LoginLayout::Stacked;
        let muted = cx.theme().muted_foreground;
        let mut body = layout
            .column()
            .when(show_heading, |body| {
                let (icon, title) = if editing {
                    (IconName::Pencil, "编辑已保存的连接")
                } else {
                    let title = match self.purpose {
                        Purpose::Terminal => "SSH 连接",
                        Purpose::Sftp => "SFTP 连接",
                    };
                    (self.purpose.host_icon(), title)
                };
                body.child(login_heading(icon, title, cx))
            })
            .child(self.profile_fields(layout, busy, window, cx))
            .child(self.authentication_fields(layout, busy, window, cx));
        if form.key_auth {
            let key = form.key.clone();
            body = body.child(
                layout.field(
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
                                .when(compact, |button| button.small())
                                .disabled(busy)
                                .on_click(cx.listener(Self::browse_key)),
                        ),
                ),
            );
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
        body = body.child(
            layout.field(
                label,
                layout
                    .input(&form.secret, secret, busy)
                    .content_type(InputContentType::Password)
                    .when(stacked, |field| {
                        field.prefix(Icon::new(IconName::LockKeyhole).small().text_color(muted))
                    }),
            ),
        );
        if let Some(error) = &self.error {
            body = body.child(login_error(error, cx));
        }
        if editing {
            return body.child(self.saved_edit_actions(cx));
        }
        if busy {
            return body.child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .child(Label::new("正在连接…"))
                    .child(self.cancel_button(cx)),
            );
        }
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
                    .child(
                        Button::new("back-to-terminal")
                            .label(if self.purpose == Purpose::Sftp {
                                "返回文件"
                            } else {
                                "返回终端"
                            })
                            .on_click(cx.listener(|pane, _, window, cx| pane.cancel(window, cx))),
                    )
                    .child(connect),
            )
        } else {
            body.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new("save-login")
                            .icon(IconName::Star)
                            .label("保存连接")
                            .tooltip("保存到当前 Windows 账户，包括已填写的凭据")
                            .disabled(self.saved_busy(cx))
                            .on_click(
                                cx.listener(|pane, _, window, cx| pane.save_form(window, cx)),
                            ),
                    )
                    .child(connect.flex_1()),
            )
        }
    }

    pub(super) fn render_form(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let layout = LoginLayout::for_window(window);
        div()
            .size_full()
            .flex()
            .flex_col()
            .on_key_down(cx.listener(|pane, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape"
                    && matches!(pane.saved_view, SavedView::Edit(_))
                    && !pane.saved_busy(cx)
                {
                    pane.cancel_saved_edit(window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(self.landing_content(layout, window, cx))
            .when_some(self.saved_error(cx), |body, error| {
                body.child(self.catalog_error(error, cx).px_6().pb_2())
            })
    }
}
