use gpui_kit::{
    component::input::{InputEvent, InputState},
    *,
};

use super::{
    DismissFiles, Files, TransferNotice,
    directory::{Directory, Target, child_toward, file_index, input_path},
    filter::NameFilter,
    history::{History, Selection},
    selection::Marks,
};
use crate::app::row_list::RowList;
use ztermy::terminal::path::SourceLocation;

pub(super) enum Address {
    Edit,
    Lookup,
}

pub(super) struct Navigation {
    pub panel: FocusHandle,
    pub location: FocusHandle,
    pub parent: FocusHandle,
    pub address_width: Pixels,
    pub row: FocusHandle,
    pub list: RowList,
    pub history: History,
    pub field: Entity<InputState>,
    pub address: Option<Address>,
    pub refresh_after_edit: bool,
    pub filter: Option<NameFilter>,
    // Explicit target only. The default highlight follows the first available row.
    pub selected: Option<usize>,
    pub marks: Marks,
    pub clicks: super::entry::Clicks<russh_sftp::protocol::SftpString>,
}

impl Navigation {
    pub fn new(window: &mut Window, cx: &mut Context<Files>) -> Self {
        let field = cx.new(|cx| InputState::new(window, cx).placeholder("远端路径"));
        cx.subscribe_in(&field, window, |files, field, event, window, cx| {
            if files.navigation.address.is_none() {
                return;
            }
            match event {
                // A Ctrl+click lookup may finish in the background without opening an editor.
                InputEvent::Blur
                    if matches!(files.navigation.address, Some(Address::Lookup))
                        && files.listing.is_some() =>
                {
                    files.navigation.address = None;
                    cx.notify();
                }
                InputEvent::Blur => {
                    files.cancel_address(window, cx);
                    cx.notify();
                }
                InputEvent::PressEnter { .. } if !files.busy() => {
                    let value = field.read(cx).value();
                    if !value.is_empty() {
                        files.navigation.address = Some(Address::Edit);
                        files.submit_address(&value, None, window, cx);
                    }
                }
                InputEvent::Change if files.listing.is_some() || files.listing_error.is_some() => {
                    files.navigation.address = Some(Address::Edit);
                    files.listing = None;
                    files.listing_error = None;
                    cx.notify();
                }
                _ => {}
            }
        })
        .detach();
        let panel = cx.focus_handle();
        Self {
            clicks: super::entry::Clicks::new(&panel, window, cx),
            panel,
            location: cx.focus_handle(),
            parent: cx.focus_handle(),
            address_width: px(0.),
            row: cx.focus_handle(),
            list: RowList::new(px(34.), window, cx),
            history: History::default(),
            field,
            address: None,
            refresh_after_edit: false,
            filter: None,
            selected: None,
            marks: Marks::default(),
        }
    }
}

impl Files {
    pub(super) fn show_parent(&self) -> bool {
        self.sftp.is_some() && self.path != "/" && self.navigation.filter.is_none()
    }

    pub(in crate::app) fn editing_field(&self) -> bool {
        self.navigation.address.is_some()
            || self.navigation.filter.is_some()
            || self.name_edit.is_some()
    }

    pub(super) fn reveal_selection(&self) {
        if let Some(row) = self.selected_row() {
            self.navigation.list.reveal(row);
        }
    }

    pub(in crate::app) fn focus_content(&self, window: &mut Window, cx: &mut App) {
        let nav = &self.navigation;
        if let Some(edit) = &self.name_edit {
            if edit.pending() {
                window.focus(&nav.panel, cx);
            } else {
                window.focus(&edit.field.focus_handle(cx), cx);
            }
            return;
        }
        if nav.address.is_some() {
            window.focus(&nav.field.focus_handle(cx), cx);
            return;
        }

        let row = self.selected_row();
        if let Some(filter) = &nav.filter
            && (!filter.in_results || row.is_none())
        {
            window.focus(&filter.field.focus_handle(cx), cx);
        } else if self.busy() {
            // Keep the row as the return target while a refresh disables the list.
            window.focus(&nav.panel, cx);
        } else if let Some(row) = row
            && self.sftp.is_some()
        {
            nav.list.reveal(row);
            window.focus(&nav.row, cx);
        } else {
            window.focus(&nav.location, cx);
        }
    }

    pub(super) fn edit_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let nav = &mut self.navigation;
        nav.filter = None;
        nav.field.update(cx, |field, cx| {
            if nav.address.is_none() {
                // An interrupted initial load or refresh must resume on Escape.
                nav.refresh_after_edit |= self.listing.take().is_some();
                // A relative edit also works when the path cannot fit in one text field.
                let path = self
                    .path
                    .to_str()
                    .ok()
                    .filter(|s| !s.contains(char::is_control));
                field.set_value(path.unwrap_or(".").to_owned(), window, cx);
            }
            field.focus(window, cx);
            field.select_all(window, cx);
        });
        nav.address = Some(Address::Edit);
        cx.notify();
    }

    fn submit_address(
        &mut self,
        value: &str,
        location: Option<SourceLocation>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.listing = None;
        let path = input_path(&self.path, value);
        if !self.navigation.refresh_after_edit
            && self.sftp.is_some()
            && let Some(name) = path.as_bytes().strip_prefix(self.path.join("").as_bytes())
            && let Some(index) = file_index(&self.entries, name)
        {
            self.navigation.address = None;
            self.listing_error = None;
            self.navigation.marks.clear();
            self.keep_location();
            self.focus_row(index, window, cx);
            if location.is_some() {
                self.edit_entry(index, location, window, cx);
            }
        } else {
            self.open_target(Target::Address(path, location), window, cx);
        }
    }

    pub(super) fn cancel_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.listing = None;
        self.listing_error = None;
        self.navigation.address = None;
        if self.navigation.refresh_after_edit {
            self.open_target(Target::Directory(self.path.clone()), window, cx);
        }
    }

    pub(in crate::app) fn locate_path(
        &mut self,
        value: &str,
        location: Option<SourceLocation>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.name_edit.as_ref().is_some_and(|edit| edit.pending()) {
            return;
        }
        self.name_edit = None;
        self.navigation.filter = None;
        self.navigation.address = Some(Address::Lookup);
        self.navigation.field.update(cx, |field, cx| {
            field.set_value(value.to_owned(), window, cx);
        });
        self.submit_address(value, location, window, cx);
    }

    pub(super) fn focus_row(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.navigation.selected = Some(self.entry_index(row));
        self.navigation.list.reveal(row);
        window.focus(&self.navigation.row, cx);
        cx.notify();
    }

    pub(super) fn navigate(
        &mut self,
        direction: NavigationDirection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.busy()
            && let Some(path) = self.navigation.history.destination(direction)
        {
            self.request(Target::Directory(path.clone()), Some(direction), window, cx);
        }
    }

    pub(super) fn show_directory(
        &mut self,
        dir: Directory,
        selection: Option<Selection>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let names = if self.path == dir.path && dir.file.is_none() {
            self.marked_names()
        } else {
            None
        };
        let nav = &mut self.navigation;
        // A path opened from the terminal can resolve before the panel's first paint.
        let restore_focus = nav.panel.contains_focused(window, cx)
            || (nav.address.is_some() && nav.field.focus_handle(cx).is_focused(window));
        let wanted = if let Some(previous) = &selection {
            Some(previous.name.as_bytes())
        } else if self.path == dir.path {
            nav.selected.map(|i| self.entries[i].name.as_bytes())
        } else {
            child_toward(dir.path.as_bytes(), self.path.as_bytes())
        };
        let matched = dir.file.or_else(|| {
            wanted.and_then(|name| {
                dir.entries
                    .iter()
                    .position(|e| e.name.as_bytes() == name && e.can_open())
            })
        });
        if let Some(index) = matched
            && dir.file.is_none()
            && self.path != dir.path
        {
            let top = selection.map(|row| row.top).or_else(|| {
                nav.history
                    .parent_row_top(&dir.path, &dir.entries[index].name)
            });
            if let Some(top) = top {
                nav.list.restore_row_top(index, top);
            }
        }
        nav.selected = matched;
        if self.path != dir.path || dir.file.is_some() {
            nav.filter = None;
        }
        if self.path != dir.path
            && matches!(self.transfer_message, Some(TransferNotice::Completed(..)))
        {
            self.transfer_message = None;
        }
        self.path = dir.path;
        self.entries = dir.entries;
        nav.address = None;
        nav.refresh_after_edit = false;
        self.restore_marks(names);
        self.refilter(cx);
        self.reveal_selection();
        // A save refreshes the listing. Keep keyboard actions on the surviving row.
        if restore_focus && (matched.is_none() || !self.navigation.row.is_focused(window)) {
            self.focus_content(window, cx);
        }
    }

    pub(super) fn panel_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // GPUI can still visit the first capture listener after Escape cancelled a drag.
        if window.default_prevented() {
            return;
        }
        let key = &event.keystroke;
        let filter = self.navigation.filter.as_ref().map(|filter| &filter.field);
        if self
            .name_edit
            .as_ref()
            .is_some_and(|edit| edit.field.read(cx).is_composing())
            || self.navigation.address.is_some() && self.navigation.field.read(cx).is_composing()
            || filter.is_some_and(|field| field.read(cx).is_composing())
        {
            return;
        }
        match (key.key.as_str(), key.modifiers) {
            ("e", m) if m == Modifiers::control_shift() && self.terminal.is_some() => {
                if !event.is_held {
                    self.return_to_terminal(None, window, cx);
                }
            }
            ("escape", m)
                if m == Modifiers::default()
                    && let Some(edit) = &self.name_edit =>
            {
                if !edit.pending() {
                    self.cancel_name(window, cx);
                } else if self.workspace.is_none() {
                    cx.emit(DismissFiles);
                }
            }
            _ if self.name_edit.is_some() => return,
            ("n", m) if m == Modifiers::control() && self.can_write() => {
                self.begin_file(window, cx)
            }
            ("n", m) if m == Modifiers::control_shift() && self.can_write() => {
                self.begin_folder(window, cx)
            }
            ("left" | "right", m) if m == Modifiers::alt() => {
                let direction = if key.key == "left" {
                    NavigationDirection::Back
                } else {
                    NavigationDirection::Forward
                };
                self.navigate(direction, window, cx);
            }
            ("f", m) if m == Modifiers::control() && self.can_filter() => {
                self.open_filter(window, cx)
            }
            ("down", m)
                if m == Modifiers::default()
                    && !self.busy()
                    && self.navigation.parent.is_focused(window) =>
            {
                if let Some(row) = self.entries.iter().position(|entry| entry.can_open()) {
                    self.select_remote(row, m, window, cx);
                }
            }
            ("down", m)
                if m == Modifiers::default()
                    && !self.busy()
                    && filter.is_some_and(|field| field.focus_handle(cx).is_focused(window)) =>
            {
                if let Some(row) = self.selected_row() {
                    self.focus_row(row, window, cx);
                }
            }
            ("l", m) if m == Modifiers::control() && self.can_edit_address() => {
                self.edit_address(window, cx)
            }
            ("l", m)
                if m == Modifiers::control_shift()
                    && self.navigation.address.is_none()
                    && !self.busy()
                    && !self.reading_follow()
                    && self.terminal.is_some() =>
            {
                if !event.is_held {
                    self.locate_terminal_directory(window, cx);
                }
            }
            ("escape", m) if m == Modifiers::default() => {
                if self.navigation.address.is_some() {
                    self.cancel_address(window, cx);
                    self.focus_content(window, cx);
                    cx.notify();
                } else if self.navigation.marks.active()
                    && (self.navigation.row.is_focused(window)
                        || self.navigation.list.focus.is_focused(window))
                {
                    self.navigation.marks.clear();
                    cx.notify();
                } else if let Some(field) = filter {
                    if field.focus_handle(cx).is_focused(window)
                        && !field.read(cx).value().is_empty()
                    {
                        field.update(cx, |field, cx| field.clean(window, cx));
                    } else {
                        self.close_filter(window, cx);
                    }
                } else if self.workspace.is_none() {
                    cx.emit(DismissFiles);
                }
            }
            ("up", m) if m == Modifiers::alt() && !self.busy() && self.path != "/" => {
                self.parent(window, cx)
            }
            _ => return,
        }
        window.prevent_default();
        cx.stop_propagation();
    }
}
