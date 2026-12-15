use gpui_kit::{
    component::{
        ActiveTheme, Icon, IconName, Selectable, Sizable,
        button::{Button, ButtonVariants},
        input::{Input, InputContentType},
        label::Label,
        live_region::LiveRegion,
        popover::Popover,
        spinner::Spinner,
        status_bar::StatusBar,
    },
    prelude::FluentBuilder,
    *,
};

use super::{Content, Pane, RetryView, Session, SessionState, TabChanged};
use crate::app::{terminal::PasteProgress, theme::text_tooltip};

impl Session {
    fn status(&self, pending: bool, paste: Option<&PasteProgress>, cx: &App) -> Div {
        let theme = cx.theme();
        let waiting = || Spinner::new().small().into_any_element();
        let (message, indicator) = match &self.state {
            _ if pending => (Some("正在连接…"), waiting()),
            SessionState::Opening => (Some("正在打开终端…"), waiting()),
            SessionState::Ended { message, .. } => (
                Some(message.as_str()),
                Icon::new(IconName::Ban)
                    .small()
                    .text_color(theme.danger)
                    .into_any_element(),
            ),
            SessionState::Connected if matches!(paste, Some(PasteProgress::Uploading { .. })) => {
                (Some("正在粘贴图片…"), waiting())
            }
            SessionState::Connected => (
                None,
                Icon::new(IconName::CircleCheck)
                    .small()
                    .text_color(theme.success)
                    .into_any_element(),
            ),
        };
        let caption: SharedString =
            format!("{} · {}", message.unwrap_or("已连接"), self.title).into();
        let identity = div()
            .id("ssh-session-status")
            .role(Role::Status)
            .aria_label(caption.clone())
            .tooltip(text_tooltip(caption))
            .flex()
            .items_center()
            .gap_2()
            .min_w_0()
            .text_sm()
            .child(indicator)
            .when_some(message, |row, text| {
                row.child(div().flex_shrink_0().child(text.to_owned()))
            })
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_ellipsis_middle()
                    .text_color(theme.foreground)
                    .child(self.title.clone()),
            );
        let row = div().min_w_0().flex().items_center().gap_2();
        let Some(PasteProgress::Failed(message)) = paste else {
            return row.child(identity);
        };
        let detail: SharedString = message.clone().into();
        row.child(identity.max_w(relative(0.5))).child(
            div()
                .id("paste-error")
                .min_w_0()
                .flex_1()
                .tooltip(text_tooltip(detail.clone()))
                .child(
                    LiveRegion::new("paste-error-message", detail)
                        .text_sm()
                        .truncate()
                        .text_color(theme.danger),
                ),
        )
    }
}

impl Pane {
    fn reconnect(&mut self, event: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Session {
            login,
            imported_key,
            state: SessionState::Ended { view, .. },
            ..
        }) = &mut self.session
        else {
            return;
        };
        let saved = self.saved.read(cx);
        if *view == RetryView::Screen && saved.key_changed(login, *imported_key) {
            self.edit_connection(event, window, cx);
        } else if *view == RetryView::Screen && saved.retry_login(login).requires_secret() {
            *view = RetryView::Secret;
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
            state: SessionState::Ended { view, .. },
            ..
        }) = &mut self.session
        else {
            return;
        };
        *view = RetryView::Settings;
        self.form.load(login, window, cx);
        self.reset_secret(window, cx);
        self.error = None;
        self.focus_content(window, cx);
        cx.emit(TabChanged);
        cx.notify();
    }

    fn file_toggle(open: bool, cx: &mut Context<Self>) -> Button {
        Button::new("show-files")
            .ghost()
            .icon(IconName::FolderOpen)
            .selected(open)
            .label(if open { "收起文件" } else { "远端文件" })
            .when(!open, |button| {
                button.tooltip("Ctrl+Shift+E 切换焦点，Ctrl+单击定位路径")
            })
            .on_click(cx.listener(move |pane, _, window, cx| {
                if open {
                    pane.close_files(window, cx);
                } else {
                    pane.open_files(None, window, cx);
                }
            }))
    }

    fn transfer_popover(&self, trigger: &FocusHandle) -> Popover {
        let transfers = self.transfers.clone();
        let open = trigger.clone();
        Popover::new("sftp-transfers")
            .anchor(Anchor::BottomRight)
            .p_0()
            .trigger(
                Button::new("show-transfers")
                    .ghost()
                    .icon(gpui_kit::assets::IconName::ArrowUpDown)
                    .label("文件传输")
                    .track_focus(trigger)
                    .on_click(move |event, window, cx| {
                        if !matches!(event, ClickEvent::Mouse(_)) {
                            open.dispatch_action(
                                &base::actions::Confirm { secondary: false },
                                window,
                                cx,
                            );
                        }
                    }),
            )
            .content(move |_, window, _| {
                let size = window.viewport_size();
                div()
                    .flex()
                    .flex_col()
                    .w(px(380.).min(size.width - px(32.)))
                    .max_h(px(308.).min(size.height - px(80.)))
                    .child(transfers.clone())
            })
    }

    pub(super) fn session_bar(
        &self,
        session: &Session,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let pending = self.pending.is_some();
        let ended = matches!(session.state, SessionState::Ended { .. });
        let secret = !pending && self.retry_view() == Some(RetryView::Secret);
        let paste = session
            .terminal()
            .and_then(|term| term.read(cx).image_paste_status());
        let status = session.status(pending, paste, cx);
        let mut actions = div().flex().flex_shrink_0().items_center().gap_2();
        if matches!(paste, Some(PasteProgress::Uploading { .. }))
            && let Some(terminal) = session.terminal().cloned()
        {
            actions = actions.child(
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
            actions = actions.child(Label::new(label)).child(
                div().w(px(160.)).child(
                    Input::new(&self.form.secret)
                        .aria_label(label)
                        .content_type(InputContentType::Password),
                ),
            );
        }
        if pending || secret {
            actions = actions.child(self.cancel_button(cx).ghost());
        }
        if !pending && ended {
            if !secret {
                actions = actions.child(
                    Button::new("edit-connection")
                        .ghost()
                        .label("编辑连接")
                        .on_click(cx.listener(Self::edit_connection)),
                );
            }
            actions = actions.child(
                Button::new("reconnect")
                    .label("重新连接")
                    .on_click(cx.listener(Self::reconnect)),
            );
        }
        if !pending && !secret && (session.files().is_some() || !session.connection.is_closed()) {
            actions = actions.child(self.bookmark_button(&session.login, cx).on_click(
                cx.listener(|pane, _, window, cx| {
                    let login = &pane.session.as_ref().unwrap().login;
                    let change = pane.saved.read(cx).bookmark_change(login);
                    pane.write_saved(change, None, window, cx);
                }),
            ));
            actions = match &session.content {
                Content::Terminal { terminal, .. } => actions
                    .when(!ended, |row| {
                        let focus = terminal.focus_handle(cx);
                        row.child(
                            Button::new("show-mux")
                                .ghost()
                                .tab_stop(false)
                                .icon(gpui_kit::assets::IconName::PanelsTopLeft)
                                .selected(session.login.terminal.mux.is_some())
                                .accessibility_label("复用会话")
                                .tooltip("复用会话 · Ctrl+Shift+U")
                                .on_click(move |_, window, cx| {
                                    focus.focus(window, cx);
                                    focus.dispatch_action(&crate::app::OpenMux, window, cx);
                                }),
                        )
                    })
                    .when(self.can_forward(), |row| {
                        row.child(session.forward_button(
                            terminal.focus_handle(cx),
                            Self::narrow(window),
                            cx,
                        ))
                    })
                    .child(Self::file_toggle(self.files_open, cx)),
                Content::Sftp {
                    transfers_trigger, ..
                } => actions.child(self.transfer_popover(transfers_trigger)),
            };
        }
        let stack = ended && !pending && Self::narrow(window);
        let row = div()
            .w_full()
            .min_w_0()
            .flex()
            .gap_2()
            .map(|row| {
                if stack {
                    row.flex_col()
                } else {
                    row.items_center()
                }
            })
            .child(status.when(!stack, |left| left.flex_1()))
            .child(actions.when(stack, |buttons| buttons.justify_end()));
        StatusBar::new()
            .bg(cx.theme().tokens.tab_bar)
            .border_t_0()
            .min_h(px(36.))
            .py_0p5()
            .px_3()
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .child(row)
                    .when_some(self.error.clone(), |body, error| {
                        body.child(
                            LiveRegion::new("ssh-session-error", error)
                                .text_sm()
                                .text_color(cx.theme().danger),
                        )
                    })
                    .when_some(self.saved_error(cx), |body, error| {
                        body.child(self.catalog_error(error, cx))
                    }),
            )
    }
}
