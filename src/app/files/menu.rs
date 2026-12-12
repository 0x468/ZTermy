use gpui_kit::{
    component::{
        WindowExt,
        live_region::LiveRegion,
        menu::{ContextMenuExt, PopupMenu},
        notification::{Notification, NotificationType},
    },
    prelude::FluentBuilder,
    *,
};
use russh_sftp::protocol::SftpString;

use super::Files;

const ROW: &str = "RemoteFileRow";

#[derive(Clone, PartialEq, Action)]
#[action(namespace = ztermy, no_json)]
struct SaveAs;

#[derive(Clone, PartialEq, Action)]
#[action(namespace = ztermy, no_json)]
struct InsertPath;

// Resizing can unmount a row or a collapsed path before Kit can restore focus.
pub(super) fn dismiss_on_resize(
    focus: FocusHandle,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) {
    let resize = cx.observe_window_bounds(window, move |menu, window, cx| {
        if menu.focus_handle(cx).is_focused(window) {
            cx.emit(DismissEvent);
            window.focus(&focus, cx);
        }
    });
    cx.on_release(move |_, _| drop(resize)).detach();
}

#[derive(Clone, PartialEq, Action)]
#[action(namespace = ztermy, no_json)]
pub(super) enum CopyFileText {
    Path,
    ShellArgument,
    Name,
}

impl CopyFileText {
    fn write(&self, directory: &SftpString, name: &SftpString, window: &mut Window, cx: &mut App) {
        match self.text(directory, name) {
            Ok(text) => cx.write_to_clipboard(ClipboardItem::new_string(text)),
            Err(reason) => Self::warn(reason, window, cx),
        }
    }

    pub(super) fn warn(reason: &'static str, window: &mut Window, cx: &mut App) {
        window.push_notification(
            Notification::new()
                .id::<Self>()
                .with_type(NotificationType::Warning)
                .content(move |_, _, _| {
                    LiveRegion::new("path-error", reason)
                        .text_sm()
                        .into_any_element()
                }),
            cx,
        );
    }

    pub(super) fn text(
        &self,
        directory: &SftpString,
        name: &SftpString,
    ) -> Result<String, &'static str> {
        let bytes = match self {
            Self::Name => name.clone(),
            Self::Path | Self::ShellArgument => directory.join(name),
        };
        let value = bytes.into_string().map_err(|_| "路径不是 UTF-8 编码")?;
        if value.chars().any(char::is_control) {
            return Err("路径含控制字符");
        }
        Ok(match self {
            Self::ShellArgument => format!("'{}'", value.replace('\'', "'\\''")),
            _ => value,
        })
    }
}

impl Files {
    pub(in crate::app) fn bind_keys(cx: &mut App) {
        cx.bind_keys([
            KeyBinding::new("ctrl-shift-c", CopyFileText::Path, Some(ROW)),
            KeyBinding::new("ctrl-enter", InsertPath, Some("SshFileRow")),
        ]);
    }

    pub(super) fn row_menu(&self, line: Div, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let focus = self.navigation.row.clone();
        let can_save_as = self.workspace.is_some() && self.entries[index].kind.is_file();
        let attached = self.terminal.is_some();
        line.id(("file-row", index))
            .key_context(if attached {
                "RemoteFileRow SshFileRow"
            } else {
                ROW
            })
            .when_some(self.terminal.clone(), |row, target| {
                self.drag_row(row, index, target, cx).on_action(cx.listener(
                    move |files, _: &InsertPath, window, cx| {
                        let index = files.navigation.selected.unwrap_or(index);
                        files.return_to_terminal(Some(index), window, cx);
                    },
                ))
            })
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |files, _, window, cx| {
                    // Kit restores this focus on dismiss. Keep the row under the pointer.
                    files.navigation.selected = Some(index);
                    window.focus(&files.navigation.row, cx);
                    cx.notify();
                }),
            )
            .on_action(
                cx.listener(move |files, action: &CopyFileText, window, cx| {
                    action.write(&files.path, &files.entries[index].name, window, cx);
                }),
            )
            .on_action(cx.listener(move |files, _: &SaveAs, window, cx| {
                let entry = &files.entries[index];
                files.choose_download(
                    files.path.join(&entry.name),
                    &entry.name,
                    entry.size,
                    window,
                    cx,
                );
            }))
            .context_menu(move |menu, window, cx| {
                dismiss_on_resize(focus.clone(), window, cx);
                menu.action_context(focus.clone())
                    .when(can_save_as, |menu| {
                        menu.menu("另存为…", Box::new(SaveAs)).separator()
                    })
                    .menu("复制路径", Box::new(CopyFileText::Path))
                    .menu("复制为 Shell 参数", Box::new(CopyFileText::ShellArgument))
                    .menu("复制名称", Box::new(CopyFileText::Name))
                    .when(attached, |menu| {
                        menu.separator().menu("插入路径", Box::new(InsertPath))
                    })
            })
            .occlude(true)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::CopyFileText::*;

    #[test]
    fn a_shell_argument_keeps_quotes_and_metacharacters_literal() {
        let parent = "/build's/$logs".into();
        let name = "报告 $(date).txt".into();
        assert_eq!(
            ShellArgument.text(&parent, &name).unwrap(),
            r"'/build'\''s/$logs/报告 $(date).txt'"
        );
        assert_eq!(Path.text(&"/".into(), &name).unwrap(), "/报告 $(date).txt");
    }

    #[test]
    fn copying_never_substitutes_lossy_or_multiline_text() {
        let parent = b"/\xff".as_slice().into();
        let name = "ok.log".into();
        assert!(Path.text(&parent, &name).is_err());
        assert_eq!(Name.text(&parent, &name).unwrap(), "ok.log");
        assert!(ShellArgument.text(&"/".into(), &"one\ntwo".into()).is_err());
    }
}
