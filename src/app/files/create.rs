use gpui_kit::{
    component::{
        Disableable, IconName, Sizable,
        button::{Button, ButtonVariants},
        input::{Input, InputEvent, InputState},
    },
    *,
};
use russh_sftp::{
    client::{SftpSession, error::Error},
    protocol::{SftpString, StatusCode},
};

use super::{Files, directory::Directory, sort::Order};

pub(super) struct NewFolder {
    pub field: Entity<InputState>,
    _events: Subscription,
    pending: Option<Task<()>>,
}

enum Creation {
    Opened(Directory),
    Rejected(String),
    Unreadable,
    Unconfirmed,
}

async fn create(sftp: &SftpSession, path: SftpString, order: Order) -> Creation {
    match sftp.create_dir(&path).await {
        Ok(()) => match Directory::read(sftp, path, order).await {
            Ok(dir) => Creation::Opened(dir),
            Err(_) => Creation::Unreadable,
        },
        Err(Error::Status(status)) => match status.status_code {
            StatusCode::PermissionDenied => Creation::Rejected("没有权限创建文件夹".into()),
            StatusCode::NoSuchFile => Creation::Rejected("上级目录不存在".into()),
            // OpenSSH uses the generic v3 failure for EEXIST. Only probe on failure.
            StatusCode::Failure if sftp.symlink_metadata(&path).await.is_ok() => {
                Creation::Rejected("名称已存在".into())
            }
            _ => Creation::Rejected(format!("无法创建文件夹 · {}", status.error_message)),
        },
        Err(_) => Creation::Unconfirmed,
    }
}

fn name_error(name: &str) -> Option<&'static str> {
    if name.trim().is_empty() {
        Some("请输入文件夹名称")
    } else if matches!(name, "." | "..") || name.contains(['/', '\\']) {
        Some("请输入名称，不能使用路径")
    } else if name.contains(char::is_control) {
        Some("名称不能包含控制字符")
    } else {
        None
    }
}

impl NewFolder {
    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }

    fn submission(&self, connected: bool, cx: &App) -> Option<SharedString> {
        let name = self.field.read(cx).value();
        (connected && !self.pending() && name_error(&name).is_none()).then_some(name)
    }

    pub fn editor(&self, connected: bool, cx: &Context<Files>) -> Div {
        let pending = self.pending();
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&self.field)
                        .small()
                        .aria_label("文件夹名称")
                        .disabled(pending),
                ),
            )
            .child(
                Button::new("create-folder")
                    .small()
                    .primary()
                    .label("创建并打开")
                    .loading(pending)
                    .disabled(self.submission(connected, cx).is_none())
                    .on_click(cx.listener(|files, _, window, cx| files.submit_folder(window, cx))),
            )
            .child(
                Button::new("cancel-folder")
                    .small()
                    .ghost()
                    .icon(IconName::Close)
                    .accessibility_label("取消新建文件夹")
                    .tooltip("取消 · Esc")
                    .disabled(pending)
                    .on_click(cx.listener(|files, _, window, cx| files.cancel_folder(window, cx))),
            )
    }
}

impl Files {
    pub(super) fn begin_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = cx.new(|cx| InputState::new(window, cx).placeholder("文件夹名称"));
        let events = cx.subscribe_in(
            &field,
            window,
            |files, field, event, window, cx| match event {
                InputEvent::PressEnter { .. } => files.submit_folder(window, cx),
                InputEvent::Change => {
                    let value = field.read(cx).value();
                    files.listing_error = name_error(&value)
                        .filter(|_| !value.is_empty())
                        .map(str::to_owned);
                    cx.notify();
                }
                _ => {}
            },
        );
        self.listing_error = None;
        self.new_folder = Some(NewFolder {
            field,
            _events: events,
            pending: None,
        });
        self.focus_content(window, cx);
        cx.notify();
    }

    pub(super) fn cancel_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.new_folder = None;
        self.listing_error = None;
        self.focus_content(window, cx);
        cx.notify();
    }

    fn submit_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((folder, sftp)) = self.new_folder.as_mut().zip(self.sftp.clone()) else {
            return;
        };
        let Some(name) = folder.submission(!self.connection.is_closed(), cx) else {
            return;
        };
        let path = self.path.join(name.as_bytes());
        self.listing_error = None;
        window.focus(&self.navigation.panel, cx);
        let order = self.columns.order;
        let job = self
            .runtime
            .spawn(async move { create(&sftp, path, order).await });
        // Hiding the panel cancels directory reads, never a submitted write.
        let owner = self.owner.clone();
        folder.pending = Some(cx.spawn_in(window, async move |view, cx| {
            let result = job.await.unwrap_or(Creation::Unconfirmed);
            owner.update(view, cx, |files, window, cx| {
                let mut draft = files.new_folder.take().expect("the draft owns this task");
                cx.notify();
                let message = match result {
                    Creation::Opened(dir) => {
                        files.keep_location();
                        let selection = files.leave_directory(&dir.path, None);
                        files.show_directory(dir, selection, window, cx);
                        return;
                    }
                    Creation::Rejected(message) => {
                        draft.pending = None;
                        files.new_folder = Some(draft);
                        message
                    }
                    Creation::Unreadable => format!("{name} · 已创建，无法打开"),
                    Creation::Unconfirmed => format!("{name} · 未确认创建结果，请刷新"),
                };
                files.listing_error = Some(message);
                if files.navigation.panel.is_focused(window) {
                    files.focus_content(window, cx);
                }
            });
        }));
        cx.notify();
    }
}
