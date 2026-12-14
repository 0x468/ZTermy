use gpui_kit::{
    component::input::{InputEvent, InputState},
    *,
};

use super::{
    Files,
    directory::{Entry, display_path},
};

pub(super) struct NameFilter {
    pub field: Entity<InputState>,
    pub in_results: bool,
    pub results_focus: Subscription,
    matches: Option<Matches>,
    _events: Subscription,
}

// Only the list uses filtered positions. Navigation and SFTP keep the original
// entry index, including when different byte names have the same display text.
struct Matches {
    indices: Vec<usize>,
    first_openable: Option<usize>,
}

impl NameFilter {
    pub(super) fn watch_results(
        list: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Files>,
    ) -> Subscription {
        cx.on_focus_in(list, window, |files, _, _| {
            files.navigation.filter.as_mut().unwrap().in_results = true;
        })
    }

    pub(super) fn includes(&self, index: usize) -> bool {
        self.matches
            .as_ref()
            .is_none_or(|m| m.indices.binary_search(&index).is_ok())
    }
}

impl Matches {
    fn find(entries: &[Entry], query: &str) -> Option<Self> {
        let query = query.trim().to_lowercase();
        if query.is_empty() {
            return None;
        }
        let indices: Vec<_> = entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| display_path(&entry.name).to_lowercase().contains(&query))
            .map(|(index, _)| index)
            .collect();
        let first_openable = indices.iter().position(|&i| entries[i].can_open());
        Some(Self {
            indices,
            first_openable,
        })
    }

    fn selected(&self, index: Option<usize>) -> Option<usize> {
        index
            .and_then(|i| self.indices.binary_search(&i).ok())
            .or(self.first_openable)
    }
}

impl Files {
    pub(super) fn can_filter(&self) -> bool {
        self.navigation.filter.is_some() || self.sftp.is_some() && !self.busy()
    }

    fn matches(&self) -> Option<&Matches> {
        self.navigation.filter.as_ref()?.matches.as_ref()
    }

    pub(super) fn row_count(&self) -> usize {
        self.matches()
            .map_or(self.entries.len(), |m| m.indices.len())
    }

    pub(super) fn entry_index(&self, row: usize) -> usize {
        self.matches().map_or(row, |m| m.indices[row])
    }

    pub(super) fn selected_row(&self) -> Option<usize> {
        let selected = self.navigation.selected;
        match self.matches() {
            Some(matches) => matches.selected(selected),
            None => selected.or_else(|| self.entries.iter().position(Entry::can_open)),
        }
    }

    pub(super) fn refilter(&mut self, cx: &App) {
        if let Some(filter) = &mut self.navigation.filter {
            filter.matches = Matches::find(&self.entries, &filter.field.read(cx).value());
            self.navigation.marks.retain_visible(|i| filter.includes(i));
        }
    }

    pub(super) fn open_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.navigation.editing {
            self.cancel_address(window, cx);
        }
        let filter = self.navigation.filter.get_or_insert_with(|| {
            let field = cx.new(|cx| InputState::new(window, cx).placeholder("筛选文件名"));
            let events =
                cx.subscribe_in(&field, window, |files, _, event, window, cx| match event {
                    InputEvent::Focus => {
                        files.navigation.filter.as_mut().unwrap().in_results = false;
                    }
                    InputEvent::Change => {
                        files.refilter(cx);
                        files.reveal_selection();
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } if !files.busy() => {
                        files.activate_selection(window, cx);
                    }
                    _ => {}
                });
            NameFilter {
                field,
                in_results: false,
                results_focus: NameFilter::watch_results(&self.navigation.list.focus, window, cx),
                matches: None,
                _events: events,
            }
        });
        filter.field.update(cx, |field, cx| {
            field.focus(window, cx);
            field.select_all(window, cx);
        });
        self.reveal_selection();
        cx.notify();
    }

    pub(super) fn close_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.navigation.filter = None;
        self.focus_content(window, cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{Entry, Matches};
    use russh_sftp::protocol::FileType;

    #[test]
    fn filtering_preserves_distinct_remote_bytes_and_skips_special_files() {
        let entry = |name: &[u8], kind| Entry {
            name: name.into(),
            kind,
            size: None,
            modified: None,
        };
        let files = [
            entry(b"events.log", FileType::Other),
            entry(b"events.txt", FileType::File),
            entry(b"events-\xfe.log", FileType::File),
            entry(b"events-\xff.log", FileType::File),
            entry(b"line\nfeed", FileType::File),
        ];
        assert_eq!(Matches::find(&files, r"\n").unwrap().indices, [4]);
        let hits = Matches::find(&files, ".LOG").unwrap();
        let selected = |index| hits.selected(Some(index)).map(|row| hits.indices[row]);
        assert_eq!(selected(1), Some(2));
        assert_eq!(selected(3), Some(3));
        assert!(
            Matches::find(&files, "events.log")
                .unwrap()
                .selected(Some(1))
                .is_none()
        );
    }
}
