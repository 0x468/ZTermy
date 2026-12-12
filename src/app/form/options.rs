use gpui_kit::{
    base::{MotionReveal, spring},
    component::{
        ActiveTheme, Disableable, IconName, Sizable,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        label::Label,
        tab::{Tab, TabBar},
    },
    prelude::FluentBuilder,
    *,
};

use super::{Pane, field};

impl Pane {
    pub(super) fn authentication_fields(
        &self,
        busy: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let auth = TabBar::new("authentication")
            .segmented()
            .small()
            .selected_index(usize::from(self.form.key_auth))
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
            }));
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
                div()
                    .flex()
                    .items_end()
                    .justify_between()
                    .child(field(Label::new("认证方式"), auth))
                    .child(trigger),
            )
            .when(open || progress > 0., |body| {
                let disabled = busy || !open || progress < 1.;
                let options = div()
                    .pt_3()
                    .flex()
                    .flex_wrap()
                    .gap_x_4()
                    .gap_y_2()
                    .child(
                        Checkbox::new("utf8-locale")
                            .label("请求 UTF-8 字符环境")
                            .tooltip("远端输入中文丢字或退格异常时启用")
                            .checked(self.form.terminal.utf8_locale)
                            .disabled(disabled)
                            .on_click(cx.listener(|pane, checked: &bool, _, cx| {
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
}
