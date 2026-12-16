use std::borrow::Cow;

use gpui_kit::{
    component::{
        ActiveTheme, Sizable,
        input::{Input, InputEvent, InputState},
        live_region::LiveRegion,
    },
    prelude::FluentBuilder,
    *,
};

use super::{
    Files,
    directory::{Entry, display_path},
    selection::Marks,
};

pub(super) trait FilterItem {
    fn filter_name(&self) -> Cow<'_, str>;
    fn openable(&self) -> bool;
}

impl FilterItem for Entry {
    fn filter_name(&self) -> Cow<'_, str> {
        display_path(&self.name)
    }

    fn openable(&self) -> bool {
        self.can_open()
    }
}

pub(super) trait FilterPanel: Sized + 'static {
    fn filter_slot(&mut self) -> &mut Option<NameFilter>;
    fn query_changed(&mut self, cx: &App);
    fn enter_result(&mut self, window: &mut Window, cx: &mut Context<Self>);
}

pub(super) struct NameFilter {
    pub field: Entity<InputState>,
    pub in_results: bool,
    results_focus: Subscription,
    matches: Option<Matches>,
    _events: Subscription,
}

impl NameFilter {
    pub(super) fn new<T: FilterPanel>(
        list: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<T>,
    ) -> Self {
        let field = cx.new(|cx| InputState::new(window, cx).placeholder("筛选文件名"));
        let events = cx.subscribe_in(&field, window, |files, _, event, window, cx| match event {
            InputEvent::Focus => files.filter_slot().as_mut().unwrap().in_results = false,
            InputEvent::Change => {
                files.query_changed(cx);
                cx.notify();
            }
            InputEvent::PressEnter { .. } => files.enter_result(window, cx),
            _ => {}
        });
        Self {
            field,
            in_results: false,
            results_focus: Self::watch_results(list, window, cx),
            matches: None,
            _events: events,
        }
    }

    pub(super) fn rebind<T: FilterPanel>(
        &mut self,
        list: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<T>,
    ) {
        crate::app::input::rebind_input(&self.field, window, cx);
        self.results_focus = Self::watch_results(list, window, cx);
    }

    fn watch_results<T: FilterPanel>(
        list: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<T>,
    ) -> Subscription {
        cx.on_focus_in(list, window, |files, _, _| {
            files.filter_slot().as_mut().unwrap().in_results = true;
        })
    }

    pub(super) fn focus(&self, window: &mut Window, cx: &mut App) {
        self.field.update(cx, |field, cx| {
            field.focus(window, cx);
            field.select_all(window, cx);
        });
    }

    pub(super) fn includes(&self, index: usize) -> bool {
        self.matches
            .as_ref()
            .is_none_or(|m| m.indices.binary_search(&index).is_ok())
    }

    pub(super) fn update(&mut self, entries: &[impl FilterItem], marks: &mut Marks, cx: &App) {
        self.matches = Matches::find(entries, &self.field.read(cx).value());
        marks.retain_visible(|i| self.includes(i));
    }

    pub(super) fn input(&self, label: &'static str, total: usize, cx: &App) -> Div {
        let count = self.matches.as_ref().map_or(total, |m| m.indices.len());
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&self.field)
                        .small()
                        .cleanable(true)
                        .aria_label(label),
                ),
            )
            .when(count > 0 && count != total, |row| {
                row.child(
                    LiveRegion::new("file-count", format!("{count} / {total}"))
                        .text_xs()
                        .text_color(cx.theme().muted_foreground),
                )
            })
    }
}

// Only views use filtered row numbers. Selection, drag sources and transfers
// retain indices into the directory snapshot, including non-UTF-8 names.
pub(super) struct VisibleRows<'a> {
    total: usize,
    matches: Option<&'a Matches>,
}

impl<'a> VisibleRows<'a> {
    pub(super) fn new(filter: Option<&'a NameFilter>, total: usize) -> Self {
        Self {
            total,
            matches: filter.and_then(|f| f.matches.as_ref()),
        }
    }

    pub(super) fn len(&self) -> usize {
        self.matches.map_or(self.total, |m| m.indices.len())
    }

    pub(super) fn index(&self, row: usize) -> usize {
        self.matches.map_or(row, |m| m.indices[row])
    }

    pub(super) fn selected(&self, index: Option<usize>) -> Option<usize> {
        self.matches.map_or(index, |m| m.selected(index))
    }
}

struct Matches {
    indices: Vec<usize>,
    first_openable: Option<usize>,
}

impl Matches {
    fn find(entries: &[impl FilterItem], query: &str) -> Option<Self> {
        let query = query.trim().to_lowercase();
        if query.is_empty() {
            return None;
        }
        let indices: Vec<_> = entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.filter_name().to_lowercase().contains(&query))
            .map(|(index, _)| index)
            .collect();
        let first_openable = indices.iter().position(|&i| entries[i].openable());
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

impl FilterPanel for Files {
    fn filter_slot(&mut self) -> &mut Option<NameFilter> {
        &mut self.navigation.filter
    }

    fn query_changed(&mut self, cx: &App) {
        self.refilter(cx);
        self.reveal_selection();
    }

    fn enter_result(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.busy() {
            self.activate_selection(window, cx);
        }
    }
}

impl Files {
    pub(super) fn can_filter(&self) -> bool {
        self.navigation.filter.is_some() || self.sftp.is_some() && !self.busy()
    }

    fn visible_rows(&self) -> VisibleRows<'_> {
        VisibleRows::new(self.navigation.filter.as_ref(), self.entries.len())
    }

    pub(super) fn row_count(&self) -> usize {
        self.visible_rows().len()
    }

    pub(super) fn entry_index(&self, row: usize) -> usize {
        self.visible_rows().index(row)
    }

    pub(super) fn selected_row(&self) -> Option<usize> {
        let rows = self.visible_rows();
        let selected = self.navigation.selected;
        if rows.matches.is_none() {
            selected.or_else(|| self.entries.iter().position(Entry::can_open))
        } else {
            rows.selected(selected)
        }
    }

    pub(super) fn refilter(&mut self, cx: &App) {
        if let Some(filter) = &mut self.navigation.filter {
            filter.update(&self.entries, &mut self.navigation.marks, cx);
        }
    }

    pub(super) fn open_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.navigation.address.is_some() {
            self.cancel_address(window, cx);
        }
        let filter = self
            .navigation
            .filter
            .get_or_insert_with(|| NameFilter::new(&self.navigation.list.focus, window, cx));
        filter.focus(window, cx);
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
