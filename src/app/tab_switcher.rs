use std::cell::Cell;

use gpui_kit::{
    component::{
        ActiveTheme, Icon, IconName, IndexPath, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        command::{Command, CommandItem, CommandState},
        dialog::DialogEntrance,
        label::Label,
        live_region::LiveRegion,
    },
    prelude::FluentBuilder,
    *,
};

use super::{SessionTab, TabContent, Workspace};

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
    fn switch_item(&self, current: bool, words: &[SharedString], cx: &App) -> Option<CommandItem> {
        let title = self.caption(cx);
        let label = self.details(self.numbered(&title), " · ", cx);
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
        let number = self
            .number()
            .map(|n| SearchLabel::new(format!("· {n}").into(), words));
        let source = self
            .custom_name
            .as_ref()
            .and(self.source())
            .map(|text| SearchLabel::new(text.clone(), words));
        let reason = self
            .end_reason(cx)
            .map(|text| SearchLabel::new(text.to_owned().into(), words));
        let detail_width = relative(if source.is_some() && reason.is_some() {
            0.32
        } else {
            0.46
        });
        let item = CommandItem::new().label(label).checked(current);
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
                        .child(title.label("title").min_w_0().truncate())
                        .when_some(number.as_ref(), |row, number| {
                            row.child(number.label("number").flex_shrink_0())
                        }),
                )
                .when_some(source.as_ref(), |row, source| {
                    row.child(
                        source
                            .label("source")
                            .text_xs()
                            .text_color(muted)
                            .max_w(detail_width)
                            .truncate(),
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
        }))
    }
}

impl Workspace {
    pub(super) fn switch_button(cx: &mut Context<Self>) -> Button {
        Button::new("switch-tab")
            .ghost()
            .small()
            .icon(IconName::LayoutDashboard)
            .accessibility_label("切换标签页")
            .tooltip("切换标签页 · Ctrl+Shift+P")
            // An exiting dialog can take focus before Button's bubble handler.
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            .on_click(cx.listener(|this, _, window, cx| this.switch_tabs(window, cx)))
    }

    pub(super) fn switch_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing_name.is_some() {
            self.commit_tab_name(window, cx);
            self.tabs[self.active].current().activate(window, cx);
        }
        let owner = cx.entity();
        let connecting = match &self.tabs[self.active].current().content {
            TabContent::Ssh(pane) if pane.read(cx).pending.is_some() => Some(pane.clone()),
            _ => None,
        };
        let state = cx.new(|cx| CommandState::new(window, cx));
        let opening = Cell::new(true);
        window.open_dialog(cx, move |dialog, window, cx| {
            if opening.replace(false) {
                let workspace = owner.read(cx);
                let selected = IndexPath::new(
                    workspace.tabs[..workspace.active]
                        .iter()
                        .map(|task| task.sessions.len())
                        .sum::<usize>()
                        + workspace.tabs[workspace.active].focused,
                );
                window.focus(&state.focus_handle(cx), cx);
                let state = state.clone();
                window.defer(cx, move |window, cx| {
                    state.update(cx, |state, cx| {
                        state.set_selected_index(Some(selected), window, cx)
                    });
                });
            }
            let workspace = owner.read(cx);
            let query = state.read(cx).query(cx).to_lowercase();
            let words = query
                .split_whitespace()
                .map(|word| SharedString::from(word.to_owned()))
                .collect::<Vec<_>>();
            let (indices, items): (Vec<_>, Vec<_>) = workspace
                .tabs
                .iter()
                .flat_map(|task| &task.sessions)
                .filter_map(|tab| {
                    tab.switch_item(
                        tab.id() == workspace.tabs[workspace.active].current().id(),
                        &words,
                        cx,
                    )
                    .map(|item| (tab.id(), item))
                })
                .unzip();
            let owner = owner.clone();
            let list = Command::new(&state)
                .aria_label("切换标签页")
                .placeholder("搜索标签页")
                .filterable(false)
                .large()
                .bordered(false)
                .rounded(cx.theme().radius_lg)
                .max_h(px(288.).min(window.viewport_size().height * 0.68))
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
                        this.focus_pane(indices[path.row], window, cx)
                    });
                });
            dialog
                .close_button(false)
                .entrance(DialogEntrance::FadeSlide)
                .when_some(connecting.clone(), |dialog, pane| {
                    dialog.on_close(move |_, window, cx| {
                        // The login can replace the control that opened this dialog.
                        if pane.read(cx).pending.is_none() {
                            let pane = pane.clone();
                            window.defer(cx, move |window, cx| {
                                pane.update(cx, |pane, cx| pane.focus_after_login(window, cx));
                            });
                        }
                    })
                })
                .w(px(540.))
                .p_0()
                .child(list)
        });
    }
}
