use gpui_kit::{component::menu::ContextMenuExt, prelude::FluentBuilder, *};
use russh_sftp::protocol::SftpString;

use super::Files;
use crate::app::dialog::dismiss_on_resize;

const ROW: &str = "RemoteFileRow";

#[derive(Clone, PartialEq, Action)]
#[action(namespace = ztermy, no_json)]
struct SaveAs;

#[derive(Clone, PartialEq, Action)]
#[action(namespace = ztermy, no_json)]
struct DownloadFolder;

#[derive(Clone, PartialEq, Action)]
#[action(namespace = ztermy, no_json)]
struct RenameFile;

#[derive(Clone, PartialEq, Action)]
#[action(namespace = ztermy, no_json)]
struct InsertPath;

#[derive(Clone, PartialEq, Action)]
#[action(namespace = ztermy, no_json)]
pub(super) enum CopyFileText {
    Path,
    ShellArgument,
    Name,
}

impl CopyFileText {
    fn write(&self, files: &Files, window: &mut Window, cx: &mut App) {
        let names = files.selected_indices().map(|i| &files.entries[i].name);
        match self.selection_text(&files.path, names) {
            Ok(Some(text)) => cx.write_to_clipboard(ClipboardItem::new_string(text)),
            Ok(None) => {}
            Err(reason) => crate::app::theme::warn::<Self>(reason, window, cx),
        }
    }

    fn selection_text<'a>(
        &self,
        directory: &SftpString,
        names: impl Iterator<Item = &'a SftpString>,
    ) -> Result<Option<String>, &'static str> {
        let mut values = names.map(|name| self.text(directory, name));
        let Some(mut result) = values.next().transpose()? else {
            return Ok(None);
        };
        let separator = match self {
            Self::Path | Self::Name => "\r\n",
            Self::ShellArgument => " ",
        };
        for value in values {
            result.push_str(separator);
            result.push_str(&value?);
        }
        Ok(Some(result))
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
        self.format(bytes)
    }

    pub(super) fn format(&self, bytes: SftpString) -> Result<String, &'static str> {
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
        super::editor::init(cx);
        cx.bind_keys([
            KeyBinding::new("ctrl-shift-c", CopyFileText::Path, Some(ROW)),
            KeyBinding::new("f2", RenameFile, Some(ROW)),
            KeyBinding::new("ctrl-enter", InsertPath, Some("SshFileRow")),
        ]);
    }

    pub(super) fn row_menu(&self, line: Div, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let focus = self.navigation.row.clone();
        let files = cx.weak_entity();
        let attached = self.terminal.is_some();
        line.id(("file-row", index))
            .key_context(if attached {
                "RemoteFileRow SshFileRow"
            } else {
                ROW
            })
            .when_some(self.terminal.as_ref(), |row, terminal| {
                self.drag_row(row, index, terminal.target.clone(), cx)
                    .on_action(cx.listener(move |files, _: &InsertPath, window, cx| {
                        let selected = files.selected_row().map(|row| files.entry_index(row));
                        files.return_to_terminal(selected.map(|i| files.argument(i)), window, cx);
                    }))
            })
            .when(
                self.workspace.is_some()
                    && self.entries[index].can_transfer()
                    && self.can_write()
                    && self.local_directory(cx).is_some(),
                |row| super::drag::download(row, index, cx),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |files, _, window, cx| {
                    // Kit restores this focus on dismiss. Keep the row under the pointer.
                    if !files.navigation.marks.contains(index) {
                        files.navigation.marks.clear();
                    }
                    files.navigation.selected = Some(index);
                    window.focus(&files.navigation.row, cx);
                    cx.notify();
                }),
            )
            .on_action(cx.listener(|files, action: &CopyFileText, window, cx| {
                action.write(files, window, cx);
            }))
            .on_action(cx.listener(|files, _: &SaveAs, window, cx| {
                let Some(index) = files.single_selection() else {
                    return;
                };
                let entry = &files.entries[index];
                files.choose_download(
                    files.path.join(&entry.name),
                    &entry.name,
                    entry.size,
                    window,
                    cx,
                );
            }))
            .on_action(cx.listener(|files, _: &DownloadFolder, window, cx| {
                if let Some(index) = files.single_selection() {
                    files.download_folder(files.entries[index].name.clone(), window, cx);
                }
            }))
            .on_action(cx.listener(|files, _: &RenameFile, window, cx| {
                files.begin_rename(window, cx);
            }))
            .context_menu(move |menu, window, cx| {
                let Some(view) = files.upgrade() else {
                    return menu;
                };
                let files = view.read(cx);
                let mut menu = menu.action_context(focus.clone());
                if let Some(target) = files.single_selection() {
                    let kind = files.entries[target].kind;
                    let can_save_as = files.workspace.is_some() && kind.is_file();
                    let can_write = files.can_write();
                    menu = super::editor::menu(menu, &view, target, window, cx)
                        .when(can_save_as, |menu| {
                            menu.menu("另存为…", Box::new(SaveAs)).separator()
                        })
                        .when(attached && kind.is_dir() && can_write, |menu| {
                            menu.menu("下载文件夹…", Box::new(DownloadFolder))
                                .separator()
                        })
                        .when(can_write, |menu| {
                            menu.menu("重命名", Box::new(RenameFile)).separator()
                        });
                } else if files.navigation.marks.len() == 0 {
                    return menu;
                }
                dismiss_on_resize(focus.clone(), window, cx);
                menu.menu("复制路径", Box::new(CopyFileText::Path))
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
    use crate::app::files::selection::Marks;
    use gpui_kit::Modifiers;

    #[test]
    fn copying_a_range_excludes_the_deselected_cursor_and_quotes_each_argument() {
        let parent = "/etc".into();
        let names = ["one file".into(), "two".into(), "3's".into()];
        let mut marks = Marks::default();
        marks.click(2, Some(0), Modifiers::shift(), |_| true);
        marks.click(1, Some(2), Modifiers::control(), |_| true);
        let selected = || marks.selected(Some(1)).map(|i| &names[i]);
        assert_eq!(
            Path.selection_text(&parent, selected()).unwrap().as_deref(),
            Some("/etc/one file\r\n/etc/3's")
        );
        assert_eq!(
            Name.selection_text(&parent, selected()).unwrap().as_deref(),
            Some("one file\r\n3's")
        );
        assert_eq!(
            ShellArgument
                .selection_text(&parent, selected())
                .unwrap()
                .as_deref(),
            Some(r"'/etc/one file' '/etc/3'\''s'")
        );
    }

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
        let names = [name, "bad\nname".into()];
        assert!(Path.selection_text(&"/".into(), names.iter()).is_err());
        assert_eq!(Path.selection_text(&parent, std::iter::empty()), Ok(None));
    }
}
