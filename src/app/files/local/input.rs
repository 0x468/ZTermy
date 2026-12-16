use std::borrow::Cow;

use gpui_kit::*;

use super::{Entry, LocalFiles, NameFilter};
use crate::app::files::filter::{FilterItem, FilterPanel, VisibleRows};

impl FilterItem for Entry {
    fn filter_name(&self) -> Cow<'_, str> {
        self.name.to_string_lossy()
    }

    fn openable(&self) -> bool {
        true
    }
}

impl FilterPanel for LocalFiles {
    fn filter_slot(&mut self) -> &mut Option<NameFilter> {
        &mut self.filter
    }

    fn query_changed(&mut self, cx: &App) {
        self.refilter(cx);
        if let Some(row) = self.selected_row() {
            self.list.reveal(row);
        }
    }

    fn enter_result(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.activate(window, cx);
    }
}

impl LocalFiles {
    pub(super) fn visible_rows(&self) -> VisibleRows<'_> {
        VisibleRows::new(self.filter.as_ref(), self.entries.len())
    }

    pub(super) fn selected_row(&self) -> Option<usize> {
        self.visible_rows().selected(self.selected)
    }

    pub(super) fn cursor(&self) -> Option<usize> {
        let rows = self.visible_rows();
        rows.selected(self.selected).map(|row| rows.index(row))
    }

    pub(super) fn refilter(&mut self, cx: &App) {
        if let Some(filter) = &mut self.filter {
            filter.update(&self.entries, &mut self.marks, cx);
        }
    }

    pub(super) fn open_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing {
            self.cancel_address(window, cx);
        }
        self.filter
            .get_or_insert_with(|| NameFilter::new(&self.list.focus, window, cx))
            .focus(window, cx);
        if let Some(row) = self.selected_row() {
            self.list.reveal(row);
        }
        cx.notify();
    }

    pub(super) fn close_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.filter = None;
        self.focus(window, cx);
        cx.notify();
    }

    pub(super) fn edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    pub(super) fn cancel_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pending = None;
        self.editing = false;
        self.error = None;
        if self.refresh_after_edit {
            self.refresh(window, cx);
        }
    }

    pub(super) fn key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.default_prevented()
            || self.editing && self.field.read(cx).is_composing()
            || self
                .filter
                .as_ref()
                .is_some_and(|f| f.field.read(cx).is_composing())
        {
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
                self.cancel_address(window, cx);
                self.focus(window, cx);
                cx.notify();
            }
            ("f", m) if m == Modifiers::control() && self.pending.is_none() => {
                self.open_filter(window, cx);
            }
            ("down", m)
                if m == Modifiers::default()
                    && self.directory().is_some()
                    && self
                        .filter
                        .as_ref()
                        .is_some_and(|f| f.field.focus_handle(cx).is_focused(window)) =>
            {
                if self.visible_rows().len() > 0 {
                    self.focus_row(self.selected_row().unwrap_or(0), window, cx);
                }
            }
            ("escape", m)
                if m == Modifiers::default()
                    && let Some(filter) = &self.filter =>
            {
                if self.marks.active() && self.list.focus.contains_focused(window, cx) {
                    self.marks.clear();
                    cx.notify();
                } else if filter.field.focus_handle(cx).is_focused(window)
                    && !filter.field.read(cx).value().is_empty()
                {
                    filter.field.update(cx, |field, cx| field.clean(window, cx));
                } else {
                    self.close_filter(window, cx);
                }
            }
            _ if self.list.focus.is_focused(window) => {
                return self.row_key(self.selected_row(), event, window, cx);
            }
            _ => return,
        }
        window.prevent_default();
        cx.stop_propagation();
    }
}
