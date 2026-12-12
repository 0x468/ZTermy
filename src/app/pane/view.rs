use gpui_kit::{component::button::Button, prelude::FluentBuilder, *};

use super::{Pane, TabChanged};
use crate::app::files::{DismissFiles, Files};
use crate::app::saved::SavedView;
use crate::app::terminal::Terminal;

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

    pub(super) fn close_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
}

impl Render for Pane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(session) = self.session.as_ref().filter(|_| !self.editing_connection()) else {
            if let SavedView::Open(login) = &self.saved_view {
                return self.saved_prompt(login, cx).into_any_element();
            }
            return self.render_form(window, cx).into_any_element();
        };
        let files = session.files.as_ref().filter(|_| session.show_files);
        if Self::narrow(window)
            && files.is_some()
            && (session.terminal.read(cx).owns_focus(window, cx)
                || self.file_split.focus.is_focused(window))
        {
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
                    .when_some(files, |body, files| {
                        body.child(self.file_panel(files.clone(), window, cx))
                    }),
            )
            .child(self.session_bar(session, window, cx))
            .into_any_element()
    }
}
