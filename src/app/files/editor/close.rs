use super::*;
use gpui_kit::{
    component::{
        button::{Button, ButtonVariants},
        dialog::DialogEntrance,
    },
    prelude::FluentBuilder,
};

impl RemoteEditor {
    pub(super) fn should_close(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.busy == Some(Operation::Load) && self.draft.is_none() {
            return true;
        }
        if self.busy.is_some() || window.has_active_dialog(cx) {
            return false;
        }
        if !self.dirty() {
            return true;
        }
        self.confirm(false, window, cx);
        false
    }

    pub(super) fn confirm(&self, reload: bool, window: &mut Window, cx: &mut Context<Self>) {
        let title = if reload {
            "放弃更改并重新载入？"
        } else {
            "保存对远端文件的更改？"
        };
        let owner = cx.weak_entity();
        window.open_dialog(cx, move |dialog, _, _| {
            let discard = owner.clone();
            let save = owner.clone();
            let actions = div()
                .flex()
                .justify_end()
                .gap_2()
                .child(
                    Button::new("cancel")
                        .label("取消")
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                )
                .child(Button::new("discard").danger().label("放弃更改").on_click(
                    move |_, window, cx| {
                        window.close_dialog(cx);
                        if reload {
                            let _ = discard.update(cx, |editor, cx| editor.load(window, cx));
                        } else {
                            window.remove_window();
                        }
                    },
                ))
                .when(!reload, |row| {
                    row.child(Button::new("save-close").primary().label("保存").on_click(
                        move |_, window, cx| {
                            window.close_dialog(cx);
                            let _ = save.update(cx, |editor, cx| editor.save(true, window, cx));
                        },
                    ))
                });
            dialog
                .title(title)
                .entrance(DialogEntrance::FadeSlide)
                .w(px(384.))
                .close_button(false)
                .child(actions)
        });
    }
}
