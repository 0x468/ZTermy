use gpui_kit::{
    component::{ActiveTheme, button::Button},
    prelude::FluentBuilder,
    *,
};

use super::{Content, Pane, Purpose, Session, SessionState, TabChanged};
use crate::app::files::{DismissFiles, Files, OpenSftp};
use crate::app::terminal::Terminal;

impl Pane {
    pub(in crate::app) fn narrow(window: &Window) -> bool {
        window.viewport_size().width < px(760.)
    }

    pub(in crate::app) fn visible_terminal(&self, window: &Window) -> Option<Entity<Terminal>> {
        self.session
            .as_ref()
            .filter(|_| {
                !(self.editing_connection() || Self::narrow(window) && self.file_split.open)
            })
            .and_then(Session::terminal)
            .cloned()
    }

    pub(in crate::app) fn has_terminal(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|session| session.terminal().is_some())
    }

    pub(in crate::app) fn layout(&self) -> (bool, Pixels) {
        (self.file_split.open, self.file_split.preferred)
    }

    pub(in crate::app) fn apply_layout(
        &mut self,
        files: bool,
        width: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.purpose == Purpose::Sftp || self.layout() == (files, width) {
            return;
        }
        self.file_split.preferred = width;
        if files != self.file_split.open {
            if files {
                self.reveal_files(None, window, cx);
            } else {
                self.hide_files(cx);
            }
        }
        cx.notify();
    }

    pub(super) fn reveal_files(
        &mut self,
        path: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<&Entity<Files>> {
        self.file_split.open = true;
        let session = self.session.as_mut()?;
        let Content::Terminal { files, .. } = &mut session.content else {
            return None;
        };
        let files = files.get_or_insert_with(|| {
            let files = cx
                .new(|cx| Files::new(session.connection.clone(), self.runtime.clone(), window, cx));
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
            if let Some(path) = path {
                files.locate_path(path, window, cx);
            } else {
                files.reveal(window, cx);
            }
        });
        Some(files)
    }

    pub(super) fn open_files(
        &mut self,
        path: Option<&str>,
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
        self.file_split.open = false;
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
        multiple: bool,
        show_status: bool,
        default_width: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some(session) = self.session.as_ref().filter(|_| !self.editing_connection()) else {
            return body;
        };
        let Content::Terminal { terminal, files } = &session.content else {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .child(body.flex_1().min_h_0())
                .child(self.session_bar(session, window, cx));
        };
        let files = files.as_ref().filter(|_| self.file_split.open);
        let files_only = Self::narrow(window) && files.is_some();
        if files_only
            && (terminal.read(cx).owns_focus(window, cx)
                || self.file_split.focus.is_focused(window))
        {
            self.focus_content(window, cx);
        }
        let status = show_status
            || matches!(session.state, SessionState::Ended { .. })
            || self.saved_error(cx).is_some()
            || terminal.read(cx).image_paste_status().is_some();
        let body = if !multiple && files.is_some() && !files_only {
            crate::app::theme::panel(cx).child(body)
        } else {
            body
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .bg(cx.theme().tokens.tab_bar)
                    .when(!files_only, |row| row.child(body.flex_1().min_w_0()))
                    .when_some(files, |row, files| {
                        row.child(self.file_panel(files.clone(), default_width, window, cx))
                    }),
            )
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
