use std::rc::Rc;

use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme, Icon, Sizable,
        input::{Input, InputEvent, InputState},
        kbd::Kbd,
        label::Label,
        live_region::LiveRegion,
    },
    prelude::FluentBuilder,
    *,
};
use ztermy::ssh::profiles::Login;

use super::{SavedConnections, SavedView, rows::ROW_HEIGHT};
use crate::app::{landing::LandingSection, pane::Pane, row_list::RowList};

pub(in crate::app) struct SavedList {
    pub(super) rows: RowList,
    pub(super) field: Entity<InputState>,
    entries: Rc<[Login]>,
    matches: Option<Vec<usize>>,
}

pub(super) fn matching_rows(entries: &[Login], input: &str) -> Vec<usize> {
    let query = input.to_lowercase();
    let words: Vec<_> = query.split_whitespace().collect();
    let mut rows = Vec::new();
    let mut full_matches = 0;
    for (index, login) in entries.iter().enumerate() {
        let endpoint = &login.endpoint;
        let address = format!("{}@{}", endpoint.user, endpoint.authority()).to_lowercase();
        // Enter should prefer the actual login, including the case of the username.
        if address == query || address.strip_suffix(":22") == Some(&query) {
            let position = if input.starts_with(&endpoint.user) {
                0
            } else {
                full_matches
            };
            rows.insert(position, index);
            full_matches += 1;
            continue;
        }
        let name = login.name.to_lowercase();
        if words
            .iter()
            .all(|word| address.contains(word) || name.contains(word))
        {
            rows.push(index);
        }
    }
    rows
}

impl SavedList {
    pub(super) fn bind<V: 'static>(
        saved: &Entity<SavedConnections>,
        window: &mut Window,
        cx: &mut Context<V>,
        list: fn(&mut V) -> &mut Self,
    ) -> Self {
        let field = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("名称、账号、主机或端口")
                .clean_on_escape()
        });
        cx.observe(saved, move |owner, saved, cx| {
            let list = list(owner);
            let entries = &saved.read(cx).entries;
            if !Rc::ptr_eq(entries, &list.entries) {
                list.entries = entries.clone();
                list.filter(cx);
            }
            cx.notify();
        })
        .detach();
        Self {
            rows: RowList::new(ROW_HEIGHT, window, cx),
            field,
            entries: saved.read(cx).entries.clone(),
            matches: None,
        }
    }

    pub(in crate::app) fn new(
        saved: &Entity<SavedConnections>,
        window: &mut Window,
        cx: &mut Context<Pane>,
    ) -> Self {
        let list = Self::bind(saved, window, cx, |pane| &mut pane.saved_list);
        cx.subscribe_in(
            &list.field,
            window,
            |pane, _, event, window, cx| match event {
                InputEvent::Focus => pane.landing_section = LandingSection::Saved,
                InputEvent::Change => {
                    pane.dismiss_saved_prompt(window, cx);
                    pane.saved_list.search(cx);
                    cx.notify();
                }
                InputEvent::PressEnter { .. } if pane.pending.is_none() && !pane.saved_busy(cx) => {
                    if let Some(login) = pane.saved_list.first().cloned() {
                        pane.choose_saved(&login, false, window, cx);
                    }
                }
                _ => {}
            },
        )
        .detach();
        list
    }

    pub(in crate::app) fn move_to_window(&mut self, window: &mut Window, cx: &mut Context<Pane>) {
        self.rows.move_to_window(window, cx);
        crate::app::input::rebind_input_with(&self.field, window, cx, |input| {
            input.clean_on_escape()
        });
    }

    pub(super) fn search(&mut self, cx: &App) {
        self.filter(cx);
        self.rows.reset();
    }

    fn filter(&mut self, cx: &App) {
        let text = self.field.read(cx).value();
        let query = text.trim();
        self.matches = (!query.is_empty()).then(|| matching_rows(&self.entries, query));
    }

    pub(super) fn len(&self) -> usize {
        self.matches.as_ref().map_or(self.entries.len(), Vec::len)
    }

    pub(in crate::app) fn has_entries(&self) -> bool {
        !self.entries.is_empty()
    }

    pub(super) fn row(&self, index: usize) -> &Login {
        &self.entries[self.matches.as_ref().map_or(index, |rows| rows[index])]
    }

    pub(super) fn first(&self) -> Option<&Login> {
        (self.len() > 0).then(|| self.row(0))
    }

    pub(super) fn position(&self, login: &Login) -> Option<usize> {
        (0..self.len()).find(|&i| self.row(i).same_account(login))
    }

    pub(in crate::app) fn focus_filter(&self, window: &mut Window, cx: &mut App) -> bool {
        if self.entries.is_empty() {
            return false;
        }
        window.focus(&self.field.focus_handle(cx), cx);
        true
    }

    pub(in crate::app) fn filter_focused(&self, window: &Window, cx: &App) -> bool {
        self.field.focus_handle(cx).is_focused(window)
    }
}

impl Pane {
    fn selected_saved_row(&self) -> Option<usize> {
        let SavedView::List(Some(selected)) = &self.saved_view else {
            return None;
        };
        self.saved_list.position(selected)
    }

    fn filter_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        if key.key != "down"
            || key.modifiers != Modifiers::default()
            || self.saved_list.field.read(cx).is_composing()
        {
            return;
        }
        let Some(login) = self.saved_list.first().cloned() else {
            return;
        };
        self.dismiss_saved_prompt(window, cx);
        self.saved_view = SavedView::List(Some(login));
        self.focus_saved_row(0, window, cx);
        cx.notify();
        window.prevent_default();
        cx.stop_propagation();
    }

    pub(in crate::app) fn catalog(
        &self,
        wide: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let total = self.saved_list.entries.len();
        let count = self.saved_list.len();
        let muted = cx.theme().muted_foreground;
        let filtered = self.saved_list.matches.is_some() && count > 0;
        let shortcut =
            if self.pending.is_none() && self.saved_list.field.read(cx).value().is_empty() {
                Kbd::binding_for_action(
                    &crate::app::FilterConnections,
                    Some("ConnectionLanding"),
                    window,
                )
            } else {
                None
            };
        let result_count = || {
            LiveRegion::new("saved-count", format!("{count} / {total}"))
                .flex_shrink_0()
                .text_xs()
                .text_color(muted)
        };
        let search = div()
            .flex_1()
            .min_w_0()
            .capture_key_down(cx.listener(Self::filter_key))
            .child(
                Input::new(&self.saved_list.field)
                    .aria_label("筛选已保存的连接")
                    .prefix(Icon::new(IconName::Search).small())
                    .when_some(shortcut, |input, key| input.suffix(key.outline()))
                    .cleanable(true)
                    .disabled(self.pending.is_some()),
            );
        let mut list = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap_2()
            .when(wide, |list| {
                list.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            Label::new("已保存的连接")
                                .text_sm()
                                .text_color(muted)
                                .font_weight(FontWeight::MEDIUM),
                        )
                        .when_else(
                            filtered,
                            |row| row.child(result_count()),
                            |row| {
                                row.child(Label::new(total.to_string()).text_xs().text_color(muted))
                            },
                        ),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(search)
                    .when(!wide && filtered, |bar| bar.child(result_count())),
            );
        if count == 0 {
            list = list.child(
                LiveRegion::new("saved-empty", "没有匹配的连接")
                    .text_sm()
                    .text_color(muted),
            );
        } else {
            let pane = cx.entity();
            list = list.child(
                self.saved_list
                    .rows
                    .view(
                        uniform_list(
                            "saved-connections",
                            count,
                            cx.processor(|pane, range, _, cx| pane.saved_rows(range, cx)),
                        ),
                        &self.saved_row_focus,
                        move |cx| pane.read(cx).selected_saved_row(),
                    )
                    .on_key_down(cx.listener(|pane, event, window, cx| {
                        if pane.saved_list.rows.focus.is_focused(window)
                            && let Some(index) = pane.selected_saved_row()
                        {
                            pane.navigate_saved(index, event, window, cx);
                        }
                    }))
                    .w_full()
                    .flex_1()
                    .min_h_0(),
            );
        }
        list
    }
}
