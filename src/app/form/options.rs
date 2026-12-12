use gpui_kit::{
    assets::IconName,
    base::{MotionReveal, spring},
    component::{
        ActiveTheme, Disableable, Icon, Sizable,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        tab::{Tab, TabBar},
    },
    prelude::FluentBuilder,
    *,
};

use super::{LoginLayout, Pane};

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
        if self.purpose == crate::app::pane::Purpose::Sftp {
            return layout.field("认证方式", auth);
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
        let progress = spring(
            "terminal-options",
            f32::from(open),
            cx.theme().motion_tokens().spring_control,
            window,
            cx,
        );
        div()
            .flex()
            .flex_col()
            .child(
                layout.field(
                    "认证方式",
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(auth)
                        .child(trigger),
                ),
            )
            .when(open || progress > 0., |body| {
                let disabled = busy || !open || progress < 1.;
                let options = div()
                    .flex()
                    .flex_wrap()
                    .when_else(
                        layout == LoginLayout::Compact,
                        |row| row.pt_2().gap_x_2(),
                        |row| row.pt_3().gap_x_4(),
                    )
                    .gap_y_2()
                    .child(
                        Checkbox::new("utf8-locale")
                            .label("请求 UTF-8 字符环境")
                            .tooltip("远端输入中文丢字或退格异常时启用")
                            .checked(self.form.terminal.utf8_locale)
                            .disabled(disabled)
                            .on_click(cx.listener(|pane, checked: &bool, _, cx| {
                                pane.activate_manual_form();
                                pane.form.terminal.utf8_locale = *checked;
                                cx.notify();
                            })),
                    )
                    .child(
                        Checkbox::new("sixel-terminfo")
                            .label("使用 ztermy-sixel 终端描述")
                            .tooltip("用于显示终端图片，需先在远端安装对应的终端描述")
                            .checked(self.form.terminal.sixel_terminfo)
                            .disabled(disabled)
                            .on_click(cx.listener(|pane, checked: &bool, _, cx| {
                                pane.activate_manual_form();
                                pane.form.terminal.sixel_terminfo = *checked;
                                cx.notify();
                            })),
                    );
                body.child(MotionReveal::new(
                    "terminal-options-reveal",
                    progress,
                    options.into_any_element(),
                ))
            })
    }

    pub(super) fn browse_key(&mut self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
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
