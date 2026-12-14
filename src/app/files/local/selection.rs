use std::{ffi::OsString, path::Path};

use gpui_kit::*;

use super::{Entry, LocalFiles, Upload};
use crate::app::files::{filter::VisibleRows, selection::SavedMarks};

impl Entry {
    fn selection_key(&self) -> (&[u8], bool) {
        (self.name.as_encoded_bytes(), self.size.is_none())
    }
}

impl LocalFiles {
    pub(super) fn restore_row(&mut self, path: &Path, entries: &[Entry]) -> Option<usize> {
        let old = self.path.as_deref()?;
        if path == old {
            let name = &self.entries[self.selected?].name;
            return entries.iter().position(|entry| &entry.name == name);
        }

        // Only keep offsets along the current descent. A path jump breaks that chain.
        let child = old
            .strip_prefix(path)
            .ok()
            .and_then(|tail| tail.iter().next());
        let row = child.and_then(|name| entries.iter().position(|entry| entry.name == name));
        if old.parent() == Some(path) {
            if let (Some(index), Some(top)) = (row, self.parent_tops.pop()) {
                self.list.restore_row_top(index, top);
                return row;
            }
        } else if path.parent() == Some(old)
            && let Some(row) = self.selected_row()
            && path.file_name() == Some(&self.entries[self.visible_rows().index(row)].name)
        {
            self.parent_tops.push(self.list.row_top(row));
        } else {
            self.parent_tops.clear();
        }
        self.list.reset();
        row
    }

    pub(super) fn marked_names(&self) -> Option<SavedMarks<bool>> {
        self.marks.save(|i| self.entries[i].selection_key())
    }

    pub(super) fn restore_marks(&mut self, saved: Option<SavedMarks<bool>>) {
        let entries = self.entries.iter().map(Entry::selection_key);
        self.marks.restore(saved, entries, &mut self.selected);
    }

    pub(super) fn dragged_names(&self, index: usize) -> Vec<OsString> {
        if self.marks.contains(index) {
            self.marks
                .indices()
                .map(|i| self.entries[i].name.clone())
                .collect()
        } else {
            vec![self.entries[index].name.clone()]
        }
    }

    pub(super) fn can_upload(&self) -> bool {
        self.upload_target.is_some()
            && self.directory().is_some()
            && self.marks.selected(self.cursor()).next().is_some()
    }

    pub(super) fn upload_selection(&self, cx: &mut Context<Self>) {
        let base = self.directory().unwrap();
        let paths = self
            .marks
            .selected(self.cursor())
            .map(|i| base.join(&self.entries[i].name))
            .collect();
        cx.emit(Upload(paths));
    }

    pub(super) fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.marks.active()
            && let Some(index) = self.cursor()
            && self.entries[index].size.is_none()
            && let Some(base) = self.directory()
        {
            self.load(Some(base.join(&self.entries[index].name)), window, cx);
        } else if self.can_upload() {
            self.upload_selection(cx);
        }
    }

    pub(super) fn focus_row(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = Some(self.visible_rows().index(row));
        self.list.reveal(row);
        window.focus(&self.row, cx);
        cx.notify();
    }

    pub(super) fn select_row(
        &mut self,
        row: usize,
        modifiers: Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let index = self.visible_rows().index(row);
        self.marks.click(index, self.cursor(), modifiers, |i| {
            self.filter.as_ref().is_none_or(|filter| filter.includes(i))
        });
        self.focus_row(row, window, cx);
    }

    pub(super) fn row_key(
        &mut self,
        row: Option<usize>,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let count = self.visible_rows().len();
        if self.directory().is_none() || count == 0 {
            return;
        }
        let key = &event.keystroke;
        let row = if self.row.is_focused(window) {
            self.selected_row()
        } else {
            row
        };
        match (key.key.as_str(), key.modifiers) {
            ("up", m)
                if row == Some(0)
                    && self.filter.is_none()
                    && m == Modifiers::default()
                    && self.path.as_ref().and_then(|path| path.parent()).is_some() =>
            {
                window.focus(&self.up, cx);
            }
            ("a", m) if m == Modifiers::control() => {
                let rows = VisibleRows::new(self.filter.as_ref(), self.entries.len());
                self.marks.replace(
                    (0..count).map(|r| rows.index(r)),
                    row.map(|r| rows.index(r)),
                );
                self.focus_row(row.unwrap_or(0), window, cx);
            }
            ("space", m) if m == Modifiers::control() => {
                if !event.is_held
                    && let Some(i) = row
                {
                    self.select_row(i, m, window, cx);
                }
            }
            ("escape", m) if m == Modifiers::default() && self.marks.active() => {
                self.marks.clear();
                cx.notify();
            }
            ("enter", m) if m == Modifiers::default() && !self.list.focus.is_focused(window) => {
                if !event.is_held {
                    self.selected = row.map(|r| self.visible_rows().index(r));
                    self.activate(window, cx);
                    cx.notify();
                }
            }
            (_, m)
                if m == Modifiers::default()
                    || m == Modifiers::shift()
                    || m == Modifiers::control_shift() =>
            {
                let next = match row {
                    Some(i) => self.list.movement(&key.key, i, count, |_| true),
                    None => match key.key.as_str() {
                        "home" | "down" | "pagedown" => Some(0),
                        "end" | "up" | "pageup" => Some(count - 1),
                        _ => None,
                    },
                };
                let Some(next) = next else { return };
                self.select_row(next, m, window, cx);
            }
            _ => return,
        }
        window.prevent_default();
        cx.stop_propagation();
    }
}
