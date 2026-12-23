use gpui_kit::*;
use russh_sftp::protocol::FileType;

use super::{
    Files,
    directory::{Entry, RemoteItem},
    selection::SavedMarks,
};

impl Entry {
    pub(super) fn can_transfer(&self) -> bool {
        self.kind.is_file() || self.kind.is_dir()
    }

    fn selection_key(&self) -> (&[u8], FileType) {
        (self.name.as_bytes(), self.kind)
    }
}

impl Files {
    pub(super) fn marked_names(&self) -> Option<SavedMarks<FileType>> {
        self.navigation
            .marks
            .save(|i| self.entries[i].selection_key())
    }

    pub(super) fn restore_marks(&mut self, saved: Option<SavedMarks<FileType>>) {
        let entries = self.entries.iter().map(Entry::selection_key);
        let nav = &mut self.navigation;
        nav.marks.restore(saved, entries, &mut nav.selected);
    }

    pub(super) fn download_count(&self) -> usize {
        let marks = &self.navigation.marks;
        if marks.active() {
            marks.len()
        } else {
            usize::from(
                self.selected_row()
                    .is_some_and(|row| self.entries[self.entry_index(row)].can_transfer()),
            )
        }
    }

    pub(super) fn file_info(&self, index: usize) -> RemoteItem {
        let entry = &self.entries[index];
        RemoteItem {
            name: entry.name.clone(),
            size: entry.size.filter(|_| entry.kind.is_file()),
            is_dir: entry.kind.is_dir(),
        }
    }

    pub(super) fn selected_indices(&self) -> impl Iterator<Item = usize> + '_ {
        self.navigation
            .marks
            .selected(self.selected_row().map(|row| self.entry_index(row)))
    }

    pub(super) fn single_selection(&self) -> Option<usize> {
        let mut selected = self.selected_indices();
        let index = selected.next()?;
        selected.next().is_none().then_some(index)
    }

    fn selected_items(&self) -> Vec<RemoteItem> {
        self.selected_indices().map(|i| self.file_info(i)).collect()
    }

    pub(super) fn dragged_files(&self, index: usize) -> Vec<RemoteItem> {
        if self.navigation.marks.contains(index) {
            self.selected_items()
        } else {
            vec![self.file_info(index)]
        }
    }

    pub(super) fn download_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.download_files(self.selected_items(), None, window, cx);
    }

    pub(super) fn activate_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.navigation.marks.active() {
            if self.local_directory(cx).is_some() {
                self.download_selection(window, cx);
            }
        } else if let Some(row) = self.selected_row() {
            self.open(self.entry_index(row), window, cx);
        }
    }

    pub(super) fn select_remote(
        &mut self,
        row: usize,
        modifiers: Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let index = self.entry_index(row);
        let previous = self.selected_row().map(|r| self.entry_index(r));
        self.navigation
            .marks
            .click(index, previous, modifiers, |i| {
                self.entries[i].can_transfer()
                    && self
                        .navigation
                        .filter
                        .as_ref()
                        .is_none_or(|filter| filter.includes(i))
            });
        self.focus_row(row, window, cx);
    }

    pub(super) fn row_key(
        &mut self,
        row: usize,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy() {
            return;
        }
        // Several keys can arrive before the selected row is painted again.
        let row = if self.navigation.row.is_focused(window) {
            self.selected_row().unwrap_or(row)
        } else {
            row
        };
        let key = &event.keystroke;
        let standalone = self.workspace.is_some();
        match (key.key.as_str(), key.modifiers) {
            ("up", m)
                if m == Modifiers::default()
                    && self.show_parent()
                    && !self.entries[..row]
                        .iter()
                        .rev()
                        .any(|entry| entry.can_open()) =>
            {
                window.focus(&self.navigation.parent, cx);
            }
            ("a", m) if standalone && m == Modifiers::control() => {
                let filter = self.navigation.filter.as_ref();
                let files = self.entries.iter().enumerate().filter_map(|(i, entry)| {
                    (entry.can_transfer() && filter.is_none_or(|f| f.includes(i))).then_some(i)
                });
                let cursor = self.entry_index(row);
                self.navigation.marks.replace(files, Some(cursor));
                self.focus_row(row, window, cx);
            }
            ("space", m) if standalone && m == Modifiers::control() => {
                if !event.is_held {
                    self.select_remote(row, m, window, cx);
                }
            }
            ("enter" | "f4", m)
                if m == Modifiers::default() && !self.navigation.list.focus.is_focused(window) =>
            {
                if !event.is_held {
                    if key.key == "f4" {
                        self.edit_selection(window, cx);
                    } else if self.navigation.marks.active() {
                        self.activate_selection(window, cx);
                    } else {
                        self.open(self.entry_index(row), window, cx);
                    }
                }
            }
            (_, m)
                if m == Modifiers::default()
                    || (standalone
                        && (m == Modifiers::shift() || m == Modifiers::control_shift())) =>
            {
                let Some(target) =
                    self.navigation
                        .list
                        .movement(&key.key, row, self.row_count(), |i| {
                            let entry = &self.entries[self.entry_index(i)];
                            if m.shift {
                                entry.can_transfer()
                            } else {
                                entry.can_open()
                            }
                        })
                else {
                    return;
                };
                self.select_remote(target, m, window, cx);
            }
            _ => return,
        }
        window.prevent_default();
        cx.stop_propagation();
    }
}
