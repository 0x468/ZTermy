use std::ffi::OsString;

use gpui_kit::*;

use super::{super::selection::SavedMarks, LocalFiles, Upload};

impl LocalFiles {
    pub(super) fn marked_names(&self) -> Option<SavedMarks> {
        self.marks.save(|i| self.entries[i].name.as_encoded_bytes())
    }

    pub(super) fn restore_marks(&mut self, saved: Option<SavedMarks>) {
        let entries = self
            .entries
            .iter()
            .map(|entry| (entry.name.as_encoded_bytes(), entry.size.is_some()));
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
        let has_file = if self.marks.active() {
            self.marks.len() != 0
        } else {
            self.selected
                .is_some_and(|i| self.entries[i].size.is_some())
        };
        has_file && self.upload_target.is_some() && self.directory().is_some()
    }

    pub(super) fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(base) = self.directory() else { return };
        if self.marks.active() {
            if self.can_upload() {
                let paths = self
                    .marks
                    .indices()
                    .map(|i| base.join(&self.entries[i].name))
                    .collect();
                cx.emit(Upload(paths));
            }
        } else if let Some(index) = self.selected {
            let entry = &self.entries[index];
            if entry.size.is_none() {
                self.load(Some(base.join(&entry.name)), window, cx);
            } else if self.upload_target.is_some() {
                cx.emit(Upload(vec![base.join(&entry.name)]));
            }
        }
    }

    pub(super) fn select_row(
        &mut self,
        index: usize,
        modifiers: Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marks.click(index, self.selected, modifiers, |i| {
            self.entries[i].size.is_some()
        });
        self.selected = Some(index);
        self.focus(window, cx);
        cx.notify();
    }

    pub(super) fn row_key(
        &mut self,
        row: Option<usize>,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.directory().is_none() || self.entries.is_empty() {
            return;
        }
        let key = &event.keystroke;
        let row = if self.row.is_focused(window) {
            self.selected
        } else {
            row
        };
        match (key.key.as_str(), key.modifiers) {
            ("up", m)
                if row == Some(0)
                    && m == Modifiers::default()
                    && self.path.as_ref().and_then(|path| path.parent()).is_some() =>
            {
                window.focus(&self.up, cx);
            }
            ("a", m) if m == Modifiers::control() => {
                let files = self
                    .entries
                    .iter()
                    .enumerate()
                    .filter_map(|(i, entry)| entry.size.map(|_| i));
                self.marks.replace(files, row);
                self.selected = row
                    .filter(|&i| self.marks.contains(i))
                    .or_else(|| self.marks.indices().next());
                self.focus(window, cx);
                cx.notify();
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
                    self.selected = row;
                    self.activate(window, cx);
                    cx.notify();
                }
            }
            (_, m)
                if m == Modifiers::default()
                    || m == Modifiers::shift()
                    || m == Modifiers::control_shift() =>
            {
                let eligible = |i: usize| !m.shift || self.entries[i].size.is_some();
                let index = match row {
                    Some(i) => self
                        .list
                        .movement(&key.key, i, self.entries.len(), eligible),
                    None => match key.key.as_str() {
                        "home" | "down" | "pagedown" => {
                            (0..self.entries.len()).find(|&i| eligible(i))
                        }
                        "end" | "up" | "pageup" => (0..self.entries.len()).rfind(|&i| eligible(i)),
                        _ => None,
                    },
                };
                let Some(index) = index else { return };
                self.select_row(index, m, window, cx);
            }
            _ => return,
        }
        window.prevent_default();
        cx.stop_propagation();
    }
}
