use std::{cell::Cell, rc::Rc};

use gpui_kit::{
    component::{
        ActiveTheme, WindowExt,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        dialog::{DialogEntrance, DialogId},
    },
    prelude::FluentBuilder,
    *,
};

use super::{
    directory::display_path,
    job::{Conflict, Decision, Direction},
};
use crate::app::{
    settings::{self, ConflictPolicy},
    theme::text_tooltip,
};

#[derive(Clone, Copy, PartialEq)]
enum Scope {
    Once,
    Batch,
    Always,
}

fn destination(label: &'static str, path: SharedString, cx: &App) -> Div {
    div()
        .flex()
        .gap_3()
        .text_sm()
        .child(
            div()
                .flex_shrink_0()
                .text_color(cx.theme().muted_foreground)
                .child(label),
        )
        .child(
            div()
                .id(label)
                .min_w_0()
                .flex_1()
                .whitespace_nowrap()
                .text_ellipsis_middle()
                .child(path.clone())
                .tooltip(text_tooltip(path)),
        )
}

pub(super) enum Prompt {
    Waiting(Conflict),
    Open(DialogId),
}

impl super::Files {
    pub(in crate::app) fn present_conflict(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.prompt = self.prompt.take().map(|prompt| match prompt {
            Prompt::Waiting(request) => Prompt::Open(show(
                request,
                self.host.clone(),
                self.transfer.as_ref().unwrap().downgrade(),
                window,
                cx,
            )),
            Prompt::Open(_) => prompt,
        });
    }

    pub(in crate::app) fn disconnect(&mut self, cx: &mut Context<Self>) {
        // The worker may be awaiting an answer instead of network I/O.
        // Its completion closes the matching dialog, including an already visible one.
        if self.prompt.is_some() {
            self.transfer
                .as_ref()
                .unwrap()
                .update(cx, |job, cx| job.cancel(cx));
        }
        cx.notify();
    }
}

fn show(
    conflict: Conflict,
    host: SharedString,
    active: WeakEntity<super::progress::ActiveTransfer>,
    window: &mut Window,
    cx: &mut Context<super::Files>,
) -> DialogId {
    let files = cx.weak_entity();
    let upload = matches!(conflict.direction, Direction::Upload);
    let (title, remember) = if upload {
        ("远端已有同名文件", "记住上传时的选择，可在文件管理中更改")
    } else {
        ("本机已有同名文件", "记住下载时的选择，可在文件管理中更改")
    };
    let local: SharedString = conflict.paths.local.to_string_lossy().into_owned().into();
    let remote: SharedString = format!("{host} · {}", display_path(&conflict.paths.remote)).into();
    let (source, target) = if upload {
        (local, remote)
    } else {
        (remote, local)
    };
    let answer = Rc::new(Cell::new(Some(conflict.answer)));
    let scope = Rc::new(Cell::new(Scope::Once));

    window.open_dialog(cx, move |dialog, _, cx| {
        let option = |id: &'static str, label: &'static str, value: Scope| {
            let scope = scope.clone();
            Checkbox::new(id)
                .label(label)
                .checked(scope.get() == value)
                .on_click(move |checked, window, _| {
                    scope.set(if *checked { value } else { Scope::Once });
                    window.refresh();
                })
        };
        let choose = |overwrite| {
            let answer = answer.clone();
            let scope = scope.clone();
            let files = files.clone();
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                if let Some(reply) = answer.take() {
                    let _ = files.update(cx, |files, cx| {
                        files.prompt = None;
                        cx.emit(crate::app::activity::Update::Transfer(None))
                    });
                    let decision = Decision {
                        overwrite,
                        apply_to_rest: scope.get() != Scope::Once,
                    };
                    if reply.send(decision).is_ok() && scope.get() == Scope::Always {
                        let policy = if overwrite {
                            ConflictPolicy::Overwrite
                        } else {
                            ConflictPolicy::Skip
                        };
                        settings::remember_conflict(upload, policy, window, cx);
                    }
                }
                window.close_dialog(cx);
            }
        };
        let cancel = || {
            let answer = answer.clone();
            let active = active.clone();
            move |cx: &mut App| {
                if answer.take().is_some() {
                    let _ = active.update(cx, |transfer, cx| transfer.cancel(cx));
                }
            }
        };
        let dismiss = cancel();
        let cancel = cancel();
        dialog
            .title(title)
            .entrance(DialogEntrance::FadeSlide)
            .w(px(460.))
            .close_button(false)
            .on_close(move |_, _, cx| dismiss(cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .min_w_0()
                    .child(destination("来源", source.clone(), cx))
                    .child(destination("目标", target.clone(), cx)),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_4()
                    .mt_2()
                    .when(conflict.batch, |row| {
                        row.child(option("batch", "应用于本批次", Scope::Batch))
                    })
                    .child(option("remember", "不再询问", Scope::Always).tooltip(remember)),
            )
            .footer(
                div()
                    .key_context("DialogControls")
                    .flex()
                    .gap_2()
                    .child(
                        Button::new("cancel")
                            .label("取消")
                            .on_click(move |_, window, cx| {
                                cancel(cx);
                                window.close_dialog(cx);
                            }),
                    )
                    .child(Button::new("skip").label("跳过").on_click(choose(false)))
                    .child(
                        Button::new("overwrite")
                            .primary()
                            .label("覆盖")
                            .on_click(choose(true)),
                    ),
            )
    })
}
