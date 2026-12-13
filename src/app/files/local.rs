mod selection;
mod view;

use std::{
    ffi::OsString,
    fs, io,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
};

use gpui_kit::{
    component::input::{InputEvent, InputState},
    *,
};

use super::{
    FileWindow, Files,
    columns::Columns,
    selection::Marks,
    sort::{Key, Order},
};
use crate::app::{input::rebind_input, row_list::RowList};

pub(super) struct Upload(pub Vec<PathBuf>);
impl EventEmitter<Upload> for LocalFiles {}

struct Entry {
    name: OsString,
    size: Option<u64>,
    modified: u64,
}

impl Entry {
    fn key(&self) -> Key<'_> {
        Key {
            name: self.name.as_encoded_bytes(),
            directory: self.size.is_none(),
            size: self.size,
            modified: Some(self.modified),
        }
    }
}

fn read_directory(path: Option<PathBuf>, order: Order) -> io::Result<(PathBuf, Vec<Entry>)> {
    let path = path
        .or_else(std::env::home_dir)
        .ok_or_else(|| io::Error::other("找不到用户目录"))?;
    let path = std::path::absolute(path)?;
    let mut entries = Vec::new();
    for entry in fs::read_dir(&path)? {
        let entry = entry?;
        let meta = entry.metadata()?;
        if meta.is_dir() || meta.is_file() {
            entries.push(Entry {
                name: entry.file_name(),
                size: meta.is_file().then_some(meta.len()),
                modified: meta.last_write_time(),
            });
        }
    }
    order.apply(&mut entries, Entry::key);
    Ok((path, entries))
}

pub(super) struct LocalFiles {
    owner: FileWindow,
    path: Option<PathBuf>,
    entries: Vec<Entry>,
    columns: Columns,
    selected: Option<usize>,
    marks: Marks,
    clicks: super::entry::Clicks<PathBuf>,
    pub(super) list: RowList,
    pub(super) panel: FocusHandle,
    up: FocusHandle,
    row: FocusHandle,
    field: Entity<InputState>,
    editing: bool,
    refresh_after_edit: bool,
    pending: Option<Task<()>>,
    error: Option<String>,
    upload_target: Option<WeakEntity<Files>>,
}

impl LocalFiles {
    pub(super) fn new(owner: FileWindow, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let field = cx.new(|cx| InputState::new(window, cx).placeholder("本机路径"));
        cx.subscribe_in(&field, window, |files, field, event, window, cx| {
            if !files.editing {
                return;
            }
            match event {
                InputEvent::PressEnter { .. } if files.pending.is_none() => {
                    let path = PathBuf::from(field.read(cx).value().as_ref());
                    if path.is_absolute() {
                        files.load(Some(path), window, cx);
                    } else {
                        files.error = Some("请输入完整目录路径".into());
                        cx.notify();
                    }
                }
                InputEvent::Change if files.pending.is_some() || files.error.is_some() => {
                    files.pending = None;
                    files.error = None;
                    cx.notify();
                }
                _ => {}
            }
        })
        .detach();
        Self {
            owner,
            path: None,
            entries: Vec::new(),
            columns: Columns::default(),
            selected: None,
            marks: Marks::default(),
            clicks: Default::default(),
            list: RowList::new(px(34.), window, cx),
            panel: cx.focus_handle(),
            up: cx.focus_handle(),
            row: cx.focus_handle(),
            field,
            editing: false,
            refresh_after_edit: false,
            pending: None,
            error: None,
            upload_target: None,
        }
    }

    pub(super) fn move_to_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.list.move_to_window(window, cx);
        rebind_input(&self.field, window, cx);
        cx.notify();
    }

    pub(super) fn directory(&self) -> Option<&Path> {
        self.path
            .as_deref()
            .filter(|_| !self.editing && self.pending.is_none())
    }

    pub(super) fn set_upload_target(
        &mut self,
        target: Option<WeakEntity<Files>>,
        cx: &mut Context<Self>,
    ) {
        if self.upload_target != target {
            self.upload_target = target;
            cx.notify();
        }
    }

    pub(super) fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.load(self.path.clone(), window, cx);
    }

    pub(super) fn after_download(
        &mut self,
        directory: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.path.as_deref() == Some(directory) {
            if self.editing {
                self.refresh_after_edit = true;
            } else if self.pending.is_none() {
                self.refresh(window, cx);
            }
        }
    }

    fn load(&mut self, path: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        self.error = None;
        let order = self.columns.order;
        let job = cx
            .background_executor()
            .spawn(async move { read_directory(path, order) });
        let owner = self.owner.clone();
        self.pending = Some(cx.spawn_in(window, async move |view, cx| {
            let result = job.await;
            owner.update(view, cx, |files, window, cx| {
                files.pending = None;
                match result {
                    Ok((path, entries)) => {
                        let same = files.path.as_ref() == Some(&path);
                        let marks = if same { files.marked_names() } else { None };
                        let wanted = if same {
                            files.selected.map(|i| files.entries[i].name.as_os_str())
                        } else {
                            files.list.reset();
                            files
                                .path
                                .as_ref()
                                .and_then(|old| old.strip_prefix(&path).ok()?.iter().next())
                        };
                        files.selected =
                            wanted.and_then(|name| entries.iter().position(|e| e.name == name));
                        files.path = Some(path);
                        files.entries = entries;
                        files.restore_marks(marks);
                        files.editing = false;
                        files.refresh_after_edit = false;
                        if files.panel.contains_focused(window, cx) {
                            files.focus(window, cx);
                        }
                    }
                    Err(error) => files.error = Some(error.to_string()),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn focus(&self, window: &mut Window, cx: &mut App) {
        if self.editing {
            window.focus(&self.field.focus_handle(cx), cx);
        } else if let Some(row) = self.selected {
            self.list.reveal(row);
            window.focus(&self.row, cx);
        } else {
            window.focus(&self.list.focus, cx);
        }
    }

    fn edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.field.update(cx, |field, cx| {
            if !self.editing {
                let value = self
                    .path
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default();
                field.set_value(value, window, cx);
            }
            field.focus(window, cx);
            field.select_all(window, cx);
        });
        self.editing = true;
        cx.notify();
    }

    fn parent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(parent) = self.directory().and_then(Path::parent) {
            self.load(Some(parent.to_owned()), window, cx);
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if window.default_prevented() || self.editing && self.field.read(cx).is_composing() {
            return;
        }
        let key = &event.keystroke;
        match (key.key.as_str(), key.modifiers) {
            ("l", m) if m == Modifiers::control() && self.pending.is_none() => {
                self.edit(window, cx)
            }
            ("up", m) if m == Modifiers::alt() => self.parent(window, cx),
            ("down", m) if m == Modifiers::default() && self.up.is_focused(window) => {
                return self.row_key(None, event, window, cx);
            }
            ("escape", m) if m == Modifiers::default() && self.editing => {
                self.pending = None;
                self.editing = false;
                self.error = None;
                if self.refresh_after_edit {
                    self.refresh(window, cx);
                }
                self.focus(window, cx);
                cx.notify();
            }
            _ if self.list.focus.is_focused(window) => {
                return self.row_key(self.selected, event, window, cx);
            }
            _ => return,
        }
        window.prevent_default();
        cx.stop_propagation();
    }
}

#[cfg(test)]
mod tests {
    use super::{FileWindow, LocalFiles, fs, read_directory};
    use gpui_kit::{AppContext, TestAppContext};

    #[gpui_kit::test]
    fn refresh_keeps_mixed_marks_but_drops_entries_that_changed_type(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("folder")).unwrap();
        fs::create_dir(dir.path().join("g")).unwrap();
        for name in ["a", "b", "c", "d", "e"] {
            fs::write(dir.path().join(name), name).unwrap();
        }
        let (path, entries) =
            read_directory(Some(dir.path().to_owned()), Default::default()).unwrap();
        fs::rename(path.join("b"), path.join("x")).unwrap();
        fs::create_dir(path.join("b")).unwrap();
        fs::rename(path.join("c"), path.join("y")).unwrap();
        fs::remove_dir(path.join("g")).unwrap();
        fs::write(path.join("g"), b"new file").unwrap();

        cx.update(crate::app::theme::init);
        let files = cx.add_empty_window().update(|window, cx| {
            cx.new(|cx| {
                let mut files = LocalFiles::new(FileWindow::new(window), window, cx);
                files.path = Some(path);
                files.entries = entries;
                files.selected = Some(4);
                files.marks.replace([0, 1, 2, 3, 4, 6], files.selected);
                files.refresh(window, cx);
                files
            })
        });
        cx.run_until_parked();
        files.read_with(cx, |files, _| {
            let focused = files.selected.unwrap();
            assert_eq!(files.entries[focused].name, "folder");
            assert_eq!(files.dragged_names(focused), ["folder", "a", "e"]);
            assert_eq!(files.dragged_names(3), ["d"]);
        });
    }

    #[gpui_kit::test]
    fn pending_directory_load_finishes_before_the_moved_panel_is_shown(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("report"), b"data").unwrap();
        cx.update(crate::app::theme::init);
        let target = cx
            .add_empty_window()
            .update(|window, _| window.window_handle());
        let source = cx.add_empty_window();
        let (owner, files) = source.update(|window, cx| {
            let owner = FileWindow::new(window);
            let files = cx.new(|cx| {
                let mut files = LocalFiles::new(owner.clone(), window, cx);
                files.load(Some(dir.path().to_owned()), window, cx);
                files
            });
            (owner, files)
        });
        target
            .update(source, |_, window, cx| {
                owner.0.set(window.window_handle());
                files.update(cx, |files, cx| files.move_to_window(window, cx));
            })
            .unwrap();
        source.update(|window, _| window.remove_window());
        cx.run_until_parked();
        files.read_with(cx, |files, _| {
            assert_eq!(files.directory(), Some(dir.path()));
            assert_eq!(files.entries[0].name, "report");
        });
    }
}
