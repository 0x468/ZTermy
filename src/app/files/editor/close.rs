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
        if !self.dirty() && self.local.is_none() {
            return true;
        }
        self.confirm(false, window, cx);
        false
    }

    pub(super) fn confirm(&self, reload: bool, window: &mut Window, cx: &mut Context<Self>) {
        let revision = self.local.as_ref().map(|local| local.revision);
        let local = revision.is_some();
        let (title, action, preserve) = match &self.local {
            Some(copy) if copy.issue.is_some() && copy.pending.is_none() => {
                ("无法核对本机副本，保留文件并关闭？", "保留并关闭", true)
            }
            Some(copy) if copy.issue.is_some() => ("删除无法预览的本机副本？", "删除副本", false),
            Some(_) => ("结束编辑并删除本机副本？", "删除副本", false),
            None if reload => ("放弃更改并重新载入？", "放弃更改", false),
            None => ("保存对远端文件的更改？", "放弃更改", false),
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
                .child(
                    Button::new("discard")
                        .when(!preserve, |button| button.danger())
                        .label(action)
                        .on_click(move |_, window, cx| {
                            window.close_dialog(cx);
                            let _ = discard.update(cx, |editor, cx| {
                                if revision != editor.local.as_ref().map(|local| local.revision) {
                                    editor.error = Some("本机副本已变化，请核对后再关闭".into());
                                    cx.notify();
                                } else if preserve {
                                    editor.keep_copy(window, cx);
                                } else if local {
                                    editor.delete_copy(window, cx);
                                } else if reload {
                                    editor.load(window, cx);
                                } else {
                                    window.remove_window();
                                }
                            });
                        }),
                )
                .when(!local && !reload, |row| {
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
