use gpui_kit::{component::button::Button, prelude::FluentBuilder, *};
use ztermy::terminal::path::PathHit;

use super::{Content, Pane, Purpose, Session, SessionState, TabChanged};
use crate::app::files::{DismissFiles, Files, OpenSftp};
use crate::app::terminal::Terminal;

impl Pane {
    pub(in crate::app) fn narrow(window: &Window) -> bool {
        window.viewport_size().width < px(760.)
    }

    pub(in crate::app) fn terminal_view(&self) -> Option<Entity<Terminal>> {
        self.session.as_ref()?.terminal().cloned()
    }

    pub(in crate::app) fn has_terminal(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|session| session.terminal().is_some())
    }

    pub(in crate::app) fn file_view(&self) -> Option<Entity<Files>> {
        self.session.as_ref()?.files().cloned()
    }

    pub(in crate::app) fn apply_layout(
        &mut self,
        files: bool,
        keep_open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.purpose == Purpose::Sftp {
            return;
        }
        if files {
            self.reveal_files(None, window, cx);
        } else if keep_open {
            self.files_open = false;
        } else {
            self.hide_files(cx);
        }
        cx.notify();
    }

    pub(super) fn reveal_files(
        &mut self,
        path: Option<&PathHit>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<&Entity<Files>> {
        self.files_open = true;
        let session = self.session.as_mut()?;
        let Content::Terminal { files, terminal } = &mut session.content else {
            return None;
        };
        let files = files.get_or_insert_with(|| {
            let files = cx.new(|cx| {
                let mut files =
                    Files::new(session.connection.clone(), self.runtime.clone(), window, cx);
                files.track_transfers(self.transfers.clone(), session.login.title().into(), cx);
                files
            });
            crate::app::activity::forward(&files, cx);
            cx.subscribe_in(&files, window, |pane, _, _: &DismissFiles, window, cx| {
                pane.close_files(window, cx)
            })
            .detach();
            cx.subscribe(&files, |_, _, path: &OpenSftp, cx| {
                cx.emit(OpenSftp(path.0.clone()))
            })
            .detach();
            files
        });
        files.update(cx, |files, cx| {
            files.attach(terminal, cx);
            if let Some(path) = path {
                files.locate_path(&path.path, path.location, window, cx);
            } else {
                files.reveal(window, cx);
            }
        });
        Some(files)
    }

    pub(super) fn open_files(
        &mut self,
        path: Option<&PathHit>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(files) = self.reveal_files(path, window, cx) {
            files.update(cx, |files, cx| files.focus_content(window, cx));
        }
        cx.emit(TabChanged);
        cx.notify();
    }

    fn hide_files(&mut self, cx: &mut App) {
        self.files_open = false;
        if let Some(files) = self.session.as_ref().and_then(Session::files) {
            files.update(cx, |files, _| files.cancel_read());
        }
    }

    pub(super) fn close_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.hide_files(cx);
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

    pub(in crate::app) fn chrome(
        &self,
        body: Div,
        show_status: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some(session) = self.session.as_ref().filter(|_| !self.editing_connection()) else {
            return body;
        };
        let Content::Terminal { terminal, .. } = &session.content else {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .child(body.flex_1().min_h_0())
                .child(self.session_bar(session, window, cx));
        };
        let status = show_status
            || matches!(session.state, SessionState::Ended { .. })
            || self.saved_error(cx).is_some()
            || terminal.read(cx).image_paste_status().is_some();
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(body.flex_1().min_h_0())
            .when(status, |column| {
                column.child(self.session_bar(session, window, cx))
            })
    }
}

impl Render for Pane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(session) = &self.session
            && !(self.active && self.editing_connection())
        {
            match &session.content {
                Content::Terminal { terminal, .. } => terminal.clone().into_any_element(),
                Content::Sftp { files, .. } => files.clone().into_any_element(),
            }
        } else {
            self.render_form(window, cx).into_any_element()
        }
    }
}
