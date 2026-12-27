mod picker;

use std::cell::Cell;

use gpui_kit::{
    component::{
        ActiveTheme, Icon, IconName, IndexPath, Sizable, TITLE_BAR_HEIGHT, WindowExt,
        command::{Command, CommandItem},
        dialog::DialogEntrance,
        label::Label,
        live_region::LiveRegion,
    },
    prelude::FluentBuilder,
    *,
};

use super::{
    Pane, SessionTab, Workspace,
    pane_map::{PaneMap, pane_marker},
    tab_strip::TAB_STRIP_HEIGHT,
};
use picker::{Mode, Picker};

struct SearchLabel {
    text: SharedString,
    highlight: SharedString,
}

impl SearchLabel {
    fn new(text: SharedString, words: &[SharedString]) -> Self {
        // Kit highlights one substring per label. Prefer the longest visible match.
        let highlight = match words {
            [] => SharedString::default(),
            [word] => word.clone(),
            _ => {
                let lower = text.to_lowercase();
                words
                    .iter()
                    .filter(|word| lower.contains(word.as_str()))
                    .max_by_key(|word| word.len())
                    .cloned()
                    .unwrap_or_default()
            }
        };
        Self { text, highlight }
    }

    fn label(&self, id: &'static str) -> Label {
        Label::new(self.text.clone())
            .id(id)
            .highlights(self.highlight.clone())
    }
}

impl SessionTab {
    fn switch_item(
        &self,
        current: bool,
        layout: Option<PaneMap>,
        words: &[SharedString],
        cx: &App,
    ) -> Option<CommandItem> {
        let title = self.caption(cx);
        let mut label = self.details(self.numbered(&title), " · ", cx).to_string();
        let path = self.navigation_path(cx);
        let status = self.activity.summary();
        let message = self.activity.detail();
        for extra in [path.as_ref(), status.as_ref(), message.as_ref()]
            .into_iter()
            .flatten()
        {
            label.push_str(" · ");
            label.push_str(extra);
        }
        let profile = self.profile(cx);
        if !words.is_empty() {
            let lower = label.to_lowercase();
            if !words.iter().all(|word| {
                lower.contains(word.as_str()) || profile.keyword().contains(word.as_str())
            }) {
                return None;
            }
        }
        let title = SearchLabel::new(title, words);
        let matched_message = !words.is_empty()
            && message.as_ref().is_some_and(|text| {
                let lower = text.to_lowercase();
                words.iter().any(|word| lower.contains(word.as_str()))
            });
        let hint = if matched_message {
            message
        } else {
            path.or(message)
        }
        .map(|text| SearchLabel::new(text, words));
        let status = status.map(|text| SearchLabel::new(text, words));
        let unread = self.activity.unread();
        let waiting = self.activity.waiting();
        let number = self
            .source_number()
            .map(|n| SearchLabel::new(format!("· {n}").into(), words));
        let source = self
            .source_detail()
            .map(|text| SearchLabel::new(text, words));
        let reason = self
            .end_reason(cx)
            .map(|text| SearchLabel::new(text.to_owned().into(), words));
        let detail_width = relative(match (source.is_some(), reason.is_some(), hint.is_some()) {
            (true, true, true) => 0.18,
            (true, true, _) | (_, _, true) => 0.27,
            _ => 0.46,
        });
        let item = CommandItem::new().label(label).checked(current);
        let id = self.id();
        Some(item.child(move |_, cx| {
            let muted = cx.theme().muted_foreground;
            div()
                .flex()
                .items_center()
                .flex_1()
                .min_w_0()
                .gap_2()
                .child(profile.icon(cx))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .flex_1()
                        .min_w_0()
                        .child(
                            title
                                .label("title")
                                .min_w_0()
                                .truncate()
                                .text_ellipsis_middle(),
                        )
                        .when_some(number.as_ref(), |row, number| {
                            row.child(number.label("number").flex_shrink_0())
                        }),
                )
                .when_some(hint.as_ref(), |row, hint| {
                    row.child(
                        hint.label("path")
                            .text_xs()
                            .text_color(muted)
                            .max_w(relative(0.27))
                            .truncate()
                            .text_ellipsis_middle(),
                    )
                })
                .when_some(source.as_ref(), |row, source| {
                    row.child(
                        source
                            .label("source")
                            .text_xs()
                            .text_color(muted)
                            .max_w(detail_width)
                            .truncate()
                            .text_ellipsis_middle(),
                    )
                })
                .when_some(reason.as_ref(), |row, reason| {
                    row.child(Icon::new(IconName::Ban).small().text_color(muted))
                        .child(
                            reason
                                .label("reason")
                                .text_xs()
                                .text_color(muted)
                                .max_w(detail_width)
                                .truncate(),
                        )
                })
                .when_some(status.as_ref(), |row, status| {
                    row.child(
                        status
                            .label("activity")
                            .text_xs()
                            .text_color(if waiting {
                                cx.theme().warning
                            } else if unread {
                                cx.theme().primary
                            } else {
                                muted
                            })
                            .flex_shrink_0(),
                    )
                })
                .when_some(layout.as_ref(), |row, layout| {
                    row.child(pane_marker(layout, id, cx))
                        // Reserve the Kit checkmark slot so diagrams line up.
                        .when(!current, |row| row.child(div().w_3().flex_shrink_0()))
                })
        }))
    }
}

impl Workspace {
    pub(super) fn switch_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pick_session(Mode::Tabs, window, cx);
    }

    pub(super) fn quick_connect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pick_session(Mode::Hosts, window, cx);
    }

    fn pick_session(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_active_drag(window);
        let picker = Picker::new(cx.entity(), mode, window, cx);
        let opening = Cell::new(true);
        self.workspace_dialog(window, cx, move |dialog, window, cx| {
            let first = opening.replace(false);
            if first {
                picker.focus(window, cx);
            }
            // The exiting dialog still catches clicks. A narrow destination can
            // bring back a second row of tabs even if the source has none.
            let rows = if Pane::narrow(window) { 2. } else { 1. };
            let height = window.viewport_size().height;
            let slide = cx
                .theme()
                .motion_tokens()
                .distance_short
                .to_pixels(window.rem_size());
            let top = (height * 0.1).max(TITLE_BAR_HEIGHT + TAB_STRIP_HEIGHT * rows + slide);
            let body = picker.header(cx);
            let content = if let Some(hosts) = picker.hosts() {
                hosts.into_any_element()
            } else {
                picker.tab_results((height - top - px(44.)) * 0.75, window, cx)
            };
            dialog
                .close_button(false)
                .entrance(DialogEntrance::FadeSlide)
                .margin_top(top)
                .w(px(540.))
                .p_0()
                .child(body.child(content))
        });
    }
}

impl Picker {
    fn tab_results(&self, available: Pixels, window: &mut Window, cx: &mut App) -> AnyElement {
        let workspace = self.owner.read(cx);
        let state = &self.tabs;
        let current = workspace.tabs[workspace.active].current().id();
        let query = state.read(cx).query(cx).to_lowercase();
        let words = query
            .split_whitespace()
            .map(|word| SharedString::from(word.to_owned()))
            .collect::<Vec<_>>();
        let mut indices = Vec::new();
        let mut items = Vec::new();
        for task in &workspace.tabs {
            // A pane can exit while the picker is open. Project the current split
            // once per group, before filtering out any of its siblings.
            let layout = (task.sessions.len() > 1).then(|| task.pane_map(window.viewport_size()));
            for tab in &task.sessions {
                let id = tab.id();
                if let Some(item) = tab.switch_item(id == current, layout.clone(), &words, cx) {
                    indices.push(id);
                    items.push(item);
                }
            }
        }
        let select_current = self.select_current.replace(!words.is_empty());
        let active_row = if words.is_empty() && select_current {
            indices.iter().position(|id| *id == current)
        } else {
            None
        };
        let owner = self.owner.clone();
        let list = Command::new(state)
            .aria_label("切换标签页")
            .placeholder("搜索标签页")
            .filterable(false)
            .large()
            .bordered(false)
            .rounded(cx.theme().radius_lg)
            .max_h(px(288.).min(available))
            .items(items)
            .empty(|_, _, cx| {
                LiveRegion::new("no-matching-tabs", "没有匹配的标签页")
                    .w_full()
                    .py_4()
                    .text_sm()
                    .text_center()
                    .text_color(cx.theme().muted_foreground)
            })
            .on_confirm(move |path, window, cx| {
                window.close_dialog(cx);
                owner.update(cx, |this, cx| {
                    this.navigate_to(indices[path.row], window, cx)
                });
            });
        // Install the full list before selecting. The next arrow key may
        // already be dispatching during this draw.
        let list = RenderOnce::render(list, window, cx).into_any_element();
        if let Some(row) = active_row {
            state.update(cx, |state, cx| {
                state.set_selected_index(Some(IndexPath::new(row)), window, cx)
            });
        }
        list
    }
}
