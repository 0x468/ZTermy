//! Only semantic events cross from a session to the workspace. A tab may
//! change owners or positions without changing the identity of its panes.
use std::sync::Arc;

use gpui_kit::{component::WindowExt, *};

use super::{
    Pane, SessionTab, TaskTab, Workspace,
    files::Files,
    terminal::{
        ShellDirectory, Terminal,
        program::{Program, Status, StatusChange},
    },
    workspace_layout::Tool,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Transfer {
    Conflict,
    Failed,
    Check,
}

#[derive(Clone)]
pub(super) enum Update {
    Program(StatusChange),
    Transfer(Option<Transfer>),
    Directory(Option<Arc<str>>),
    Closed { failed: bool },
    Reset,
}

impl Update {
    pub fn directory(directory: &ShellDirectory) -> Self {
        Self::Directory(
            directory
                .0
                .as_ref()
                .and_then(|p| p.to_str().ok())
                .map(Arc::from),
        )
    }
}

impl EventEmitter<Update> for Terminal {}
impl EventEmitter<Update> for Files {}
impl EventEmitter<Update> for Pane {}

pub(super) fn forward<T: EventEmitter<Update>, U: EventEmitter<Update>>(
    source: &Entity<U>,
    cx: &mut Context<T>,
) {
    cx.subscribe(source, |_, _, event: &Update, cx| cx.emit(event.clone()))
        .detach();
}

#[derive(Default)]
pub(super) struct Activity {
    pub directory: Option<Arc<str>>,
    programs: StatusChange,
    transfer: Option<Transfer>,
    seen: u64,
    new_transfer: bool,
    failed: bool,
}

impl Activity {
    fn apply(&mut self, event: &Update) -> bool {
        match event {
            Update::Program(status) => self.programs.clone_from(status),
            Update::Transfer(transfer) => {
                if self.transfer == *transfer {
                    return false;
                }
                self.transfer = *transfer;
                self.new_transfer = transfer.is_some();
            }
            Update::Directory(directory) => {
                if self.directory == *directory {
                    return false;
                }
                self.directory.clone_from(directory);
            }
            Update::Closed { failed } => {
                self.failed = *failed;
                self.directory = None;
                self.programs.live = None;
                if self.transfer == Some(Transfer::Conflict) {
                    self.transfer = None;
                    self.new_transfer = false;
                }
            }
            Update::Reset => *self = Self::default(),
        }
        true
    }

    pub fn unread(&self) -> bool {
        self.new_transfer || self.failed || self.programs.unread(self.seen).is_some()
    }

    pub fn waiting(&self) -> bool {
        self.transfer == Some(Transfer::Conflict)
            || self
                .programs
                .live
                .as_ref()
                .is_some_and(|p| p.status.waiting())
    }

    fn indicators(&self) -> (bool, bool, bool) {
        (self.unread(), self.waiting(), self.program().is_some())
    }

    fn read_terminal(&mut self) {
        if let Some(p) = self.programs.unread(self.seen) {
            self.seen = p.notice;
        }
        self.failed = false;
    }

    fn read_transfer(&mut self) {
        self.new_transfer = false;
        if self.transfer != Some(Transfer::Conflict) {
            self.transfer = None;
        }
    }

    pub fn program(&self) -> Option<&Program> {
        self.programs
            .unread(self.seen)
            .or(self.programs.live.as_deref())
    }

    pub fn summary(&self) -> Option<SharedString> {
        let label = self.label()?;
        if self.transfer.is_none()
            && !self.failed
            && let Some(progress) = self.program().and_then(|p| p.progress)
        {
            return Some(format!("{label} {progress}%").into());
        }
        Some(label.into())
    }

    pub fn detail(&self) -> Option<SharedString> {
        if self.transfer.is_some() || self.failed {
            return None;
        }
        let program = self.program()?;
        let app = program.app.as_deref();
        let title = program.title.as_deref().filter(|title| Some(*title) != app);
        let mut fields = [app, title, program.message.as_deref()]
            .into_iter()
            .flatten();
        let mut detail = fields.next()?.to_owned();
        for field in fields {
            detail.push_str(" · ");
            detail.push_str(field);
        }
        Some(detail.into())
    }

    pub fn label(&self) -> Option<&'static str> {
        if let Some(transfer) = self.transfer {
            return Some(match transfer {
                Transfer::Conflict => "待确认覆盖",
                Transfer::Failed => "传输失败",
                Transfer::Check => "待核对上传",
            });
        }
        if self.failed {
            return Some("异常退出");
        }
        Some(match self.program()?.status {
            Status::Idle => return None,
            Status::Working => "运行中",
            Status::Done => "已完成",
            Status::Error => "任务失败",
            Status::Blocked => "等待输入",
            Status::Question => "等待回答",
            Status::Permission => "等待确认",
            Status::Auth => "等待认证",
        })
    }
}

impl TaskTab {
    pub fn unread(&self) -> bool {
        self.sessions.iter().any(|s| s.activity.unread())
    }

    pub fn waiting(&self) -> bool {
        self.sessions.iter().any(|s| s.activity.waiting())
    }
}

impl Workspace {
    pub(super) fn activity_changed<T: 'static>(
        &mut self,
        source: &Entity<T>,
        event: &Update,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = source.entity_id();
        let Some(index) = self.task_index(id) else {
            return;
        };
        let task = &mut self.tabs[index];
        let pos = task.position(id);
        let activity = &mut task.sessions[pos].activity;
        let before = activity.indicators();
        if !activity.apply(event) {
            return;
        }
        // Progress and directory changes matter only in an open preview or picker.
        if activity.indicators() != before || self.peek.active() || window.has_active_dialog(cx) {
            cx.notify();
        }
        if self.active == index && task.focused == pos && activity.unread() {
            self.read_current(window, cx);
        }
    }

    pub(super) fn read_current(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !window.is_window_active() || self.preview_tab.is_some() || window.has_active_dialog(cx)
        {
            return;
        }
        let Some(task) = self.tabs.get_mut(self.active) else {
            return;
        };
        let session = &mut task.sessions[task.focused];
        if !session.activity.unread() {
            return;
        }
        if task.compact_tool.is_none() {
            session.activity.read_terminal();
        }
        // Visiting the shell does not acknowledge a hidden file panel.
        if session.activity.new_transfer
            && matches!(task.compact_tool, None | Some(Tool::Files))
            && let Some(pane) = session.ssh().map(|pane| pane.read(cx))
            && (!pane.has_terminal() || pane.files_open)
        {
            if session.activity.transfer == Some(Transfer::Conflict)
                && let Some(files) = pane.file_view()
            {
                files.update(cx, |files, cx| files.present_conflict(window, cx));
            }
            session.activity.read_transfer();
        }
        cx.notify();
    }

    pub(super) fn navigate_to(
        &mut self,
        id: EntityId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Items may disappear between drawing the picker and confirming a selection.
        let Some(index) = self.task_index(id) else {
            return;
        };
        let task = &mut self.tabs[index];
        let target = &task.sessions[task.position(id)];
        if target.has_file_alert(cx) {
            task.sync_files(true, window);
        } else {
            task.compact_tool = None;
        }
        self.activate_pane(index, id, window, cx);
    }
}

impl SessionTab {
    fn has_file_alert(&self, cx: &App) -> bool {
        self.activity.transfer.is_some()
            && self.ssh().is_some_and(|pane| pane.read(cx).has_terminal())
    }
}
