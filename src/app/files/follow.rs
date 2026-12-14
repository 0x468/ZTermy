use gpui_kit::{
    component::{
        Disableable, Selectable, Sizable,
        button::{Button, ButtonVariants, DropdownButton},
    },
    *,
};
use russh_sftp::protocol::SftpString;

use super::{
    Files, Listing, Read,
    directory::{Target, display_path},
};
use crate::app::dialog::dismiss_on_resize;

#[derive(Clone, PartialEq, Action)]
#[action(namespace = ztermy, no_json)]
pub(super) struct ToggleFollow;

pub(super) struct Follow {
    phase: Phase,
    _reports: Subscription,
}

enum Phase {
    Settled,
    Pending,
    Reading { _request: Listing },
}

impl Files {
    pub(super) fn terminal_directory<'a>(&self, cx: &'a App) -> Option<&'a SftpString> {
        self.terminal.as_ref()?.directory.read(cx).0.as_ref()
    }

    pub(super) fn locate_terminal_directory(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(path) = self.terminal_directory(cx).cloned() {
            window.focus(&self.navigation.panel, cx);
            self.open_target(Target::Directory(path), window, cx);
        }
    }

    pub(super) fn reading_follow(&self) -> bool {
        self.follow
            .as_ref()
            .is_some_and(|follow| matches!(follow.phase, Phase::Reading { .. }))
    }

    pub(super) fn directory_button(
        &self,
        directory: &SftpString,
        cx: &Context<Self>,
    ) -> DropdownButton {
        let panel = self.navigation.panel.clone();
        let following = self.follow.is_some();
        let reading = self.reading_follow();
        DropdownButton::new("shell-directory")
            .small()
            .ghost()
            .flex_shrink_0()
            .selected(following)
            .button(
                Button::new("locate-terminal-directory")
                    .icon(gpui_kit::assets::IconName::LocateFixed)
                    .accessibility_label("定位终端目录")
                    .tooltip(format!(
                        "定位终端目录 · Ctrl+Shift+L\n{}",
                        display_path(directory)
                    ))
                    .loading(reading)
                    .disabled(reading || self.busy())
                    .on_click(cx.listener(|files, _, window, cx| {
                        files.locate_terminal_directory(window, cx);
                    })),
            )
            .menu_accessibility_label("终端目录选项")
            .dropdown_menu(move |menu, window, cx| {
                dismiss_on_resize(panel.clone(), window, cx);
                menu.action_context(panel.clone()).menu_with_check(
                    "跟随终端目录",
                    following,
                    Box::new(ToggleFollow),
                )
            })
    }

    pub(super) fn toggle_follow(
        &mut self,
        _: &ToggleFollow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.follow.take().is_none()
            && let Some(terminal) = &self.terminal
            && terminal.directory.read(cx).0.is_some()
        {
            let reports = cx.observe(&terminal.directory, |files, directory, cx| {
                // Replacing Reading cancels both the worker and its UI completion.
                if directory.read(cx).0.is_none() {
                    files.follow = None;
                } else if let Some(follow) = &mut files.follow {
                    follow.phase = Phase::Pending;
                }
                cx.notify();
            });
            self.follow = Some(Follow {
                phase: Phase::Pending,
                _reports: reports,
            });
        }
        self.focus_content(window, cx);
        cx.notify();
    }

    // Manual navigation wins until the Shell reports a different directory.
    pub(super) fn keep_location(&mut self) {
        if let Some(follow) = &mut self.follow {
            follow.phase = Phase::Settled;
        }
    }

    pub(super) fn pause_follow(&mut self) {
        if let Some(follow) = &mut self.follow
            && matches!(follow.phase, Phase::Reading { .. })
        {
            follow.phase = Phase::Pending;
        }
    }

    fn ready_to_follow(&self, window: &Window, cx: &App) -> bool {
        // A row context menu is a descendant of the panel. Its actions still
        // refer to the old list until focus returns to the row or the Shell.
        let nav = &self.navigation;
        !self.busy()
            && !self.editing_field()
            && !cx.has_active_drag()
            && window.is_window_active()
            && nav.panel.is_rendered(window)
            && (nav.panel.is_focused(window)
                || nav.row.is_focused(window)
                || nav.list.focus.is_focused(window)
                || nav.location.is_focused(window)
                || self
                    .terminal
                    .as_ref()
                    .and_then(|terminal| terminal.target.upgrade())
                    .is_some_and(|terminal| terminal.read(cx).owns_focus(window, cx)))
    }

    // Only the visible file panel schedules a read. Check focus after paint so
    // the list never becomes a render dependency of the live terminal.
    pub(super) fn follow_when_visible(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(follow) = &self.follow else { return };
        if self.busy() || self.editing_field() || cx.has_active_drag() {
            self.pause_follow();
        } else if matches!(follow.phase, Phase::Pending) {
            cx.defer_in(window, Self::start_follow);
        }
    }

    fn start_follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(follow) = &self.follow else { return };
        if !matches!(follow.phase, Phase::Pending) || !self.ready_to_follow(window, cx) {
            return;
        }
        let Some(path) = self.terminal_directory(cx) else {
            return;
        };
        if path == &self.path && self.sftp.is_some() && self.listing_error.is_none() {
            self.keep_location();
            return;
        }
        let target = Target::Directory(path.clone());
        let request = self.read_target(target, Read::Follow, window, cx);
        self.follow.as_mut().unwrap().phase = Phase::Reading { _request: request };
        cx.notify();
    }

    pub(super) fn finish_follow(&mut self, window: &Window, cx: &App) -> bool {
        if !self.ready_to_follow(window, cx) {
            self.pause_follow();
            return false;
        }
        self.keep_location();
        true
    }
}
