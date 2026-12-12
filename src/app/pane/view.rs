use gpui_kit::{
    component::{
        ActiveTheme,
        button::{Button, ButtonVariants},
        input::{Input, InputContentType},
        label::Label,
    },
    prelude::FluentBuilder,
    *,
};

use super::{Pane, RetryView, Session, TabChanged};
use crate::app::files::{DismissFiles, Files};
use crate::app::saved::SavedView;
use crate::app::terminal::{PasteProgress, Terminal};

impl Pane {
    pub(in crate::app) fn narrow(window: &Window) -> bool {
        window.viewport_size().width < px(760.)
    }

    pub(in crate::app) fn visible_terminal(&self, window: &Window) -> Option<Entity<Terminal>> {
        self.session
            .as_ref()
            .filter(|s| !(self.editing_connection() || Self::narrow(window) && s.show_files))
            .map(|s| s.terminal.clone())
    }

    fn reconnect(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Session {
            login,
            ended: Some(end),
            ..
        }) = &mut self.session
        else {
            return;
        };
        if login.requires_secret() && end.view == RetryView::Screen {
            end.view = RetryView::Secret;
            self.error = None;
            self.focus_content(window, cx);
            cx.notify();
        } else {
            self.connect(window, cx);
        }
    }

    fn edit_connection(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Session {
            login,
            ended: Some(end),
            ..
        }) = &mut self.session
        else {
            return;
        };
        end.view = RetryView::Settings;
        self.form.load(login, window, cx);
        self.reset_secret(window, cx);
        self.error = None;
        self.focus_content(window, cx);
        cx.emit(TabChanged);
        cx.notify();
    }

    pub(super) fn open_files(
        &mut self,
        path: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = &mut self.session else {
            return;
        };
        session.show_files = true;
        let files = session.files.get_or_insert_with(|| {
            let files = cx
                .new(|cx| Files::new(session.connection.clone(), self.runtime.clone(), window, cx));
            cx.subscribe_in(&files, window, |pane, _, _: &DismissFiles, window, cx| {
                pane.close_files(window, cx)
            })
            .detach();
            files
        });
        files.update(cx, |files, cx| {
            if let Some(path) = path {
                files.locate_path(path, window, cx);
            } else {
                files.reveal(window, cx);
            }
            files.focus_content(window, cx);
        });
        cx.emit(TabChanged);
        cx.notify();
    }

    fn close_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = &mut self.session else {
            return;
        };
        session.show_files = false;
        if let Some(files) = &session.files {
            files.update(cx, |files, _| files.cancel_read());
        }
        self.focus_content(window, cx);
        cx.emit(TabChanged);
        cx.notify();
    }

    pub(in crate::app) fn cancel_button(&self, cx: &mut Context<Self>) -> Button {
        Button::new("cancel-connect")
            .label("取消")
            .when_some(self.pending.as_ref(), |button, pending| {
                button.track_focus(&pending.cancel)
            })
            .on_click(cx.listener(|pane, _, window, cx| pane.cancel(window, cx)))
    }

    fn session_bar(&self, session: &Session, cx: &mut Context<Self>) -> Div {
        let pending = self.pending.is_some();
        let end = session.ended.as_ref();
        let secret = !pending && end.is_some_and(|end| end.view == RetryView::Secret);
        let paste = session.terminal.read(cx).image_paste_status();
        let status = if pending {
            "正在连接…"
        } else if let Some(PasteProgress::Failed(message)) = paste {
            message
        } else if matches!(paste, Some(PasteProgress::Uploading { .. })) {
            "正在粘贴图片…"
        } else {
            self.error
                .as_deref()
                .or_else(|| end.map(|end| end.message.as_str()))
                .unwrap_or("已连接")
        };
        let mut bar = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .min_h(px(38.))
            .py_1()
            .px_3()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(Label::new(status.to_owned()).flex_1().min_w_0().text_color(
                if self.error.is_some() || matches!(paste, Some(PasteProgress::Failed(_))) {
                    cx.theme().danger
                } else {
                    cx.theme().muted_foreground
                },
            ));
        if matches!(paste, Some(PasteProgress::Uploading { .. })) {
            let terminal = session.terminal.clone();
            bar = bar.child(
                Button::new("cancel-image-paste")
                    .ghost()
                    .label("取消粘贴")
                    .on_click(move |_, window, cx| {
                        terminal.update(cx, |term, cx| {
                            term.cancel_image_paste(cx);
                            window.focus(&term.focus_handle(cx), cx);
                        });
                    }),
            );
        }
        if secret {
            let label = if session.login.key_path().is_some() {
                "私钥口令"
            } else {
                "密码"
            };
            bar = bar.child(Label::new(label)).child(
                div().w(px(160.)).child(
                    Input::new(&self.form.secret)
                        .aria_label(label)
                        .content_type(InputContentType::Password),
                ),
            );
        }
        if pending || secret {
            bar = bar.child(self.cancel_button(cx).ghost());
        }
        if !pending && end.is_some() {
            if !secret {
                bar = bar.child(
                    Button::new("edit-connection")
                        .ghost()
                        .label("编辑连接")
                        .on_click(cx.listener(Self::edit_connection)),
                );
            }
            bar = bar.child(
                Button::new("reconnect")
                    .label("重新连接")
                    .on_click(cx.listener(Self::reconnect)),
            );
        }
        if !pending && !secret && (session.files.is_some() || !session.connection.is_closed()) {
            let open = session.show_files;
            bar = bar.child(self.bookmark_button(&session.login, cx));
            bar = bar.child(
                Button::new("show-files")
                    .ghost()
                    .label(if session.show_files {
                        "收起文件"
                    } else {
                        "远端文件"
                    })
                    .when(!open, |button| {
                        button.tooltip("Ctrl+单击终端路径，或选中后按 Ctrl+Shift+E")
                    })
                    .on_click(cx.listener(move |pane, _, window, cx| {
                        if open {
                            pane.close_files(window, cx);
                        } else {
                            pane.open_files(None, window, cx);
                        }
                    })),
            );
        }
        if let Some(error) = self.saved_error(cx) {
            bar = bar.child(self.catalog_error(error, cx));
        }
        bar
    }
}

impl Render for Pane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(session) = self.session.as_ref().filter(|_| !self.editing_connection()) else {
            if let SavedView::Open(login) = &self.saved_view {
                return self.saved_prompt(login, cx).into_any_element();
            }
            return self.render_form(window, cx).into_any_element();
        };
        let narrow = Self::narrow(window);
        if narrow && session.show_files && session.terminal.read(cx).owns_focus(window, cx) {
            self.focus_content(window, cx);
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .when_some(self.visible_terminal(window), |body, terminal| {
                        body.child(div().flex_1().min_w_0().child(terminal))
                    })
                    .when(session.show_files, |body| {
                        body.when_some(session.files.clone(), |body, files| {
                            body.child(
                                div()
                                    .min_w_0()
                                    .when(narrow, |panel| panel.flex_1())
                                    .when(!narrow, |panel| panel.w(px(310.)))
                                    .border_l_1()
                                    .border_color(cx.theme().border)
                                    .child(files),
                            )
                        })
                    }),
            )
            .child(self.session_bar(session, cx))
            .into_any_element()
    }
}
