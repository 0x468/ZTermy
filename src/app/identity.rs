use gpui_kit::{
    component::{
        ActiveTheme, WindowExt,
        button::{Button, ButtonVariants},
        dialog::{DialogEntrance, DialogId},
        label::Label,
    },
    *,
};
use std::{cell::RefCell, rc::Rc};
use ztermy::ssh::HostQuestion;

pub(super) fn confirm(question: HostQuestion, window: &mut Window, cx: &mut App) -> DialogId {
    let answer = Rc::new(RefCell::new(Some(question.decision)));
    window.open_dialog(cx, move |dialog, _, cx| {
        let trust = answer.clone();
        let reject = answer.clone();
        dialog
            .title("确认主机身份")
            .close_button(false)
            .w(px(480.))
            .entrance(DialogEntrance::FadeSlide)
            .child(Label::new(format!(
                "首次连接 {}，请核对服务器指纹。",
                question.host
            )))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .py_2()
                    .child(
                        Label::new(question.algorithm.clone())
                            .text_color(cx.theme().muted_foreground),
                    )
                    .child(
                        Label::new(question.fingerprint.clone())
                            .font_family(cx.theme().mono_font_family.clone()),
                    ),
            )
            .on_close(move |_, _, _| {
                if let Some(answer) = reject.borrow_mut().take() {
                    let _ = answer.send(false);
                }
            })
            .footer(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        Button::new("decline-host")
                            .label("取消")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("trust-host")
                            .primary()
                            .label("信任并连接")
                            .on_click(move |_, window, cx| {
                                if let Some(answer) = trust.borrow_mut().take() {
                                    let _ = answer.send(true);
                                }
                                window.close_dialog(cx);
                            }),
                    ),
            )
    })
}
