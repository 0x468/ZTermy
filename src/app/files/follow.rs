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
use crate::app::{dialog::dismiss_on_resize, terminal::ShellActivity};

#[derive(Clone, PartialEq, Action)]
#[action(namespace = ztermy, no_json)]
pub(super) struct ToggleFollow;

pub(super) struct Follow {
    phase: Phase,
    last_probe: Option<SftpString>,
    _reports: Subscription,
    _activity: Subscription,
}

enum Phase {
    Settled,
    Pending,
    Tentative,
    Probing { _request: Listing },
    Unavailable,
    Reading { _request: Listing },
}

impl Follow {
    fn interrupt(&mut self, next: Phase) {
        // A cancelled read hasn't shown its directory yet. A second prompt
        // in that folder must still be able to finish it.
        if matches!(self.phase, Phase::Reading { .. }) {
            self.last_probe = None;
        }
        self.phase = next;
    }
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

    pub(super) fn directory_button(&self, cx: &Context<Self>) -> DropdownButton {
        let panel = self.navigation.panel.clone();
        let following = self.follow.is_some();
        let reading = self.reading_follow();
        let directory = self.terminal_directory(cx);
        let locate = directory.is_some();
        let running = self
            .terminal
            .as_ref()
            .and_then(|t| t.target.upgrade())
            .is_some_and(|t| t.read(cx).shell_running());
        let (label, tooltip) = match directory {
            Some(path) => (
                "定位终端目录",
                format!("定位终端目录 · Ctrl+Shift+L\n{}", display_path(path)),
            ),
            None if following => ("停止跟随终端目录", "停止跟随终端目录".to_string()),
            None => (
                "开启目录跟随",
                "跟随终端目录 · 通过 SSH 查询工作目录".to_string(),
            ),
        };
        DropdownButton::new("shell-directory")
            .small()
            .ghost()
            .flex_shrink_0()
            .selected(following)
            .button(
                Button::new("locate-terminal-directory")
                    .icon(gpui_kit::assets::IconName::LocateFixed)
                    .accessibility_label(label)
                    .tooltip(tooltip)
                    .loading(reading)
                    .disabled(
                        !running
                            || self.connection.is_closed()
                            || (locate && (reading || self.busy())),
                    )
                    .on_click(cx.listener(move |files, _, window, cx| {
                        if locate {
                            files.locate_terminal_directory(window, cx);
                        } else {
                            files.toggle_follow(&ToggleFollow, window, cx);
                        }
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
        if self.follow.take().is_none() {
            self.enable_follow(cx);
        }
        self.focus_content(window, cx);
        cx.notify();
    }

    pub(super) fn enable_follow(&mut self, cx: &mut Context<Self>) {
        let Some(attached) = &self.terminal else {
            return;
        };
        let Some(terminal) = attached.target.upgrade() else {
            return;
        };
        let reports = cx.observe(&attached.directory, |files, _, cx| {
            // Losing a valid report invalidates its path, not the user's choice.
            // Resolve the current source again, cancelling any outstanding read.
            if let Some(follow) = &mut files.follow {
                follow.last_probe = None;
                follow.phase = Phase::Pending;
            }
            cx.notify();
        });
        let activity = cx.subscribe(&terminal, |files, _, event: &ShellActivity, cx| {
            if matches!(event, ShellActivity::Closed) {
                files.follow = None;
            } else if files.terminal_directory(cx).is_none()
                && let Some(follow) = &mut files.follow
            {
                follow.interrupt(match event {
                    ShellActivity::Prompt => Phase::Pending,
                    ShellActivity::Response => Phase::Tentative,
                    _ => Phase::Settled,
                });
            } else {
                return;
            }
            cx.notify();
        });
        self.follow = Some(Follow {
            phase: Phase::Pending,
            last_probe: None,
            _reports: reports,
            _activity: activity,
        });
    }

    pub(super) fn follow_error(&self) -> Option<String> {
        matches!(self.follow.as_ref()?.phase, Phase::Unavailable)
            .then(|| "无法确认终端目录，已保留当前位置".into())
    }

    // Manual navigation wins until the Shell reports a different directory.
    pub(super) fn keep_location(&mut self) {
        if let Some(follow) = &mut self.follow {
            follow.phase = Phase::Settled;
        }
    }

    pub(super) fn pause_follow(&mut self) {
        if let Some(follow) = &mut self.follow
            && matches!(follow.phase, Phase::Probing { .. } | Phase::Reading { .. })
        {
            follow.interrupt(Phase::Pending);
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
        } else if matches!(follow.phase, Phase::Pending | Phase::Tentative) {
            cx.defer_in(window, Self::start_follow);
        }
    }

    fn start_follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(follow) = &self.follow else { return };
        let tentative = match follow.phase {
            Phase::Tentative => true,
            Phase::Pending => false,
            _ => return,
        };
        if !self.ready_to_follow(window, cx) {
            return;
        }
        if let Some(path) = self.terminal_directory(cx).cloned() {
            self.follow_path(path, window, cx);
            return;
        }
        let Some(terminal) = self.terminal.as_ref().and_then(|t| t.target.upgrade()) else {
            self.follow = None;
            return;
        };
        if !terminal.read(cx).shell_running() {
            return;
        }
        let pane = terminal.read(cx).mux.as_ref().map(|e| (e.identity, e.pane));
        let connection = self.connection.clone();
        let job = self.runtime.spawn(async move {
            // Collapse rapid prompts and let a late OSC 7 supersede this lookup.
            tokio::time::sleep(crate::app::terminal::DIRECTORY_DEBOUNCE).await;
            connection.shell_directory(pane).await
        });
        let worker = job.abort_handle();
        let owner = self.owner.clone();
        let wait = cx.spawn_in(window, async move |view, cx| {
            let result = job.await.ok().flatten();
            owner.update(view, cx, |files, window, cx| {
                if files.terminal_directory(cx).is_some() {
                    return;
                }
                if !files.ready_to_follow(window, cx) {
                    files.pause_follow();
                } else if let Some(follow) = &mut files.follow {
                    match result {
                        // A command may still own the foreground. Only report
                        // failure on an explicit lookup or a real prompt.
                        None if tentative => follow.phase = Phase::Settled,
                        None => follow.phase = Phase::Unavailable,
                        Some(path) if Some(&path) == follow.last_probe.as_ref() => {
                            follow.phase = Phase::Settled;
                        }
                        Some(path) => {
                            follow.last_probe = Some(path.clone());
                            files.follow_path(path, window, cx);
                        }
                    }
                }
                cx.notify();
            });
        });
        self.follow.as_mut().unwrap().phase = Phase::Probing {
            _request: Listing {
                worker,
                _wait: wait,
            },
        };
    }

    fn follow_path(&mut self, path: SftpString, window: &mut Window, cx: &mut Context<Self>) {
        if path == self.path && self.sftp.is_some() && self.listing_error.is_none() {
            self.keep_location();
            return;
        }
        let request = self.read_target(Target::Directory(path), Read::Follow, window, cx);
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
