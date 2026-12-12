use std::{ops::Range, rc::Rc};

use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme, Disableable, Icon, Sizable,
        button::{Button, ButtonVariants},
        input::{Input, InputEvent, InputState},
        label::Label,
        live_region::LiveRegion,
    },
    prelude::FluentBuilder,
    *,
};
use ztermy::ssh::profiles::Login;

use super::{SavedConnections, SavedView};
use crate::app::{landing::LandingSection, pane::Pane, row_list::RowList};

const ROW_HEIGHT: Pixels = px(48.);

pub(in crate::app) struct SavedList {
    pub(super) rows: RowList,
    field: Entity<InputState>,
    entries: Rc<[Login]>,
    matches: Option<Vec<usize>>,
}

impl SavedList {
    pub(in crate::app) fn new(
        saved: &Entity<SavedConnections>,
        window: &mut Window,
        cx: &mut Context<Pane>,
    ) -> Self {
        let field = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("账号、主机或端口")
                .clean_on_escape()
        });
        cx.observe(saved, |pane, saved, cx| {
            let entries = &saved.read(cx).entries;
            if !Rc::ptr_eq(entries, &pane.saved_list.entries) {
                pane.saved_list.entries = entries.clone();
                pane.saved_list.filter(cx);
            }
            cx.notify();
        })
        .detach();
        cx.subscribe_in(&field, window, |pane, _, event, window, cx| match event {
            InputEvent::Focus => pane.landing_section = LandingSection::Saved,
            InputEvent::Change => {
                pane.saved_list.filter(cx);
                pane.saved_list.rows.reset();
                cx.notify();
            }
            InputEvent::PressEnter { .. } if pane.pending.is_none() && !pane.saved_busy(cx) => {
                if let Some(login) = pane.saved_list.first().cloned() {
                    pane.choose_saved(&login, false, window, cx);
                }
            }
            _ => {}
        })
        .detach();
        Self {
            rows: RowList::new(ROW_HEIGHT, window, cx),
            field,
            entries: saved.read(cx).entries.clone(),
            matches: None,
        }
    }

    fn filter(&mut self, cx: &App) {
        let text = self.field.read(cx).value().to_lowercase();
        let words: Vec<_> = text.split_whitespace().collect();
        self.matches = (!words.is_empty()).then(|| {
            self.entries
                .iter()
                .enumerate()
                .filter_map(|(index, login)| {
                    let endpoint = &login.endpoint;
                    let address =
                        format!("{}@{}", endpoint.user, endpoint.authority()).to_lowercase();
                    words
                        .iter()
                        .all(|word| address.contains(word))
                        .then_some(index)
                })
                .collect()
        });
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
        self.saved_view = SavedView::List(Some(login));
        self.focus_saved_row(0, window, cx);
        cx.notify();
        window.prevent_default();
        cx.stop_propagation();
    }

    fn saved_rows(&self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<Div> {
        let disabled = self.pending.is_some() || self.saved_busy(cx);
        let muted = cx.theme().muted_foreground;
        range
            .map(|index| {
                let entry = self.saved_list.row(index);
                let login = entry.clone();
                let edit = entry.clone();
                let title = entry.title();
                let edit_label = format!("编辑 {title}");
                let (icon, method) = if entry.key_path().is_some() {
                    (IconName::KeyRound, "私钥登录")
                } else {
                    (IconName::LockKeyhole, "密码登录")
                };
                let selected = matches!(
                    &self.saved_view,
                    SavedView::List(Some(current)) if current.same_account(entry)
                );
                let identity = div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .items_start()
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .font_weight(FontWeight::MEDIUM)
                            .child(div().min_w_0().truncate().child(entry.host_label()))
                            .when(entry.endpoint.port != 22, |host| {
                                host.child(
                                    div()
                                        .flex_shrink_0()
                                        .text_color(muted)
                                        .child(format!(":{}", entry.endpoint.port)),
                                )
                            }),
                    )
                    .child(
                        div()
                            .w_full()
                            .truncate()
                            .text_xs()
                            .text_color(muted)
                            .child(entry.endpoint.user.clone()),
                    );
                let open = Button::new(("open-saved", index))
                    .ghost()
                    .w_full()
                    .h(ROW_HEIGHT - px(6.))
                    .when(selected, |button| button.track_focus(&self.saved_row_focus))
                    .icon(Icon::new(icon).text_color(muted))
                    .tooltip(format!("{title} · {method}"))
                    .accessibility_label(title)
                    .child(identity)
                    .disabled(disabled)
                    .on_click(cx.listener(move |pane, _, window, cx| {
                        pane.choose_saved(&login, false, window, cx)
                    }));
                let settings = Button::new(("edit-saved", index))
                    .ghost()
                    .small()
                    .flex_shrink_0()
                    .when(!selected, |button| {
                        button
                            .opacity(0.)
                            .group_hover("saved-row", |style| style.opacity(1.))
                            .focus(|style| style.opacity(1.))
                    })
                    .icon(Icon::new(IconName::Pencil).text_color(muted))
                    .tooltip(format!("{edit_label} · F2"))
                    .accessibility_label(edit_label)
                    .disabled(disabled)
                    .on_click(cx.listener(move |pane, _, window, cx| {
                        pane.choose_saved(&edit, true, window, cx)
                    }));
                div()
                    .group("saved-row")
                    .h(ROW_HEIGHT)
                    .w_full()
                    .pl_1()
                    .pr_4()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_1()
                    .on_key_down(cx.listener(move |pane, event: &KeyDownEvent, window, cx| {
                        let key = &event.keystroke;
                        if !disabled && key.key == "f2" && key.modifiers == Modifiers::default() {
                            let login = pane.saved_list.row(index).clone();
                            pane.choose_saved(&login, true, window, cx);
                            cx.stop_propagation();
                        } else {
                            pane.navigate_saved(index, event, window, cx)
                        }
                    }))
                    .child(div().flex_1().min_w_0().child(open))
                    .child(settings)
            })
            .collect()
    }

    pub(in crate::app) fn catalog(&self, wide: bool, cx: &mut Context<Self>) -> Div {
        let total = self.saved_list.entries.len();
        let count = self.saved_list.len();
        let muted = cx.theme().muted_foreground;
        let filtered = self.saved_list.matches.is_some() && count > 0;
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
