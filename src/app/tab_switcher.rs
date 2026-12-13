use std::{cell::Cell, collections::HashMap, rc::Rc};

use gpui_kit::{
    component::{
        ActiveTheme, Icon, IconName, IndexPath, Sizable, TITLE_BAR_HEIGHT, WindowExt,
        command::{Command, CommandItem, CommandState},
        dialog::DialogEntrance,
        label::Label,
        live_region::LiveRegion,
    },
    prelude::FluentBuilder,
    *,
};

use super::{Pane, SessionTab, TabContent, Workspace, tab_strip::TAB_STRIP_HEIGHT};

const MAP_WIDTH: Pixels = px(24.);
const MAP_HEIGHT: Pixels = px(14.);
type PaneMap = Rc<[(EntityId, Bounds<Pixels>)]>;

fn pane_marker(layout: &PaneMap, id: EntityId, cx: &App) -> Div {
    let active = cx.theme().primary;
    let other = cx.theme().muted_foreground.opacity(0.35);
    div()
        .relative()
        .flex_shrink_0()
        .w(MAP_WIDTH)
        .h(MAP_HEIGHT)
        .children(layout.iter().map(|&(pane, area)| {
            div()
                .absolute()
                .left(area.left())
                .top(area.top())
                .w(area.size.width)
                .h(area.size.height)
                .rounded(px(1.))
                .bg(if pane == id { active } else { other })
        }))
}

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
            .source_number()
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
                .when_some(layout.as_ref(), |row, layout| {
                    row.child(pane_marker(layout, id, cx))
                        // Reserve the Kit checkmark slot so diagrams line up.
                        .when(!current, |row| row.child(div().w_3().flex_shrink_0()))
                })
        }))
    }
}

impl Workspace {
    // Project once per split task. Filtering and zooming must not remove sibling panes.
    fn pane_positions(&self, viewport: Size<Pixels>) -> HashMap<EntityId, PaneMap> {
        let mut positions = HashMap::new();
        let project = |start: Pixels, end: Pixels, span: Pixels, extent: Pixels| {
            let gap = px(1.);
            let scale = (extent + gap) / span;
            let start = (start * scale).round().min(extent - gap);
            let length = (end * scale).round() - start - gap;
            (start, length.max(gap))
        };
        for task in self.tabs.iter().filter(|task| task.sessions.len() > 1) {
            let mut panes = task
                .full_layout(Bounds::new(Point::default(), viewport))
                .panes;
            for (_, rect) in &mut panes {
                let (x, w) = project(rect.left(), rect.right(), viewport.width, MAP_WIDTH);
                let (y, h) = project(rect.top(), rect.bottom(), viewport.height, MAP_HEIGHT);
                *rect = Bounds::new(point(x, y), size(w, h));
            }
            let layout = PaneMap::from(panes);
            for session in &task.sessions {
                positions.insert(session.id(), layout.clone());
            }
        }
        positions
    }

    pub(super) fn switch_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.prepare_overlay(window, cx);
        let owner = cx.entity();
        let positions = self.pane_positions(window.viewport_size());
        let connecting = match &self.tabs[self.active].current().content {
            TabContent::Ssh(pane) if pane.read(cx).pending.is_some() => Some(pane.clone()),
            _ => None,
        };
        let state = cx.new(|cx| CommandState::new(window, cx));
        let opening = Cell::new(true);
        let filtered = Cell::new(false);
        window.open_dialog(cx, move |dialog, window, cx| {
            let first = opening.replace(false);
            if first {
                window.focus(&state.focus_handle(cx), cx);
            }
            let workspace = owner.read(cx);
            let current = workspace.tabs[workspace.active].current().id();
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
                    let id = tab.id();
                    tab.switch_item(id == current, positions.get(&id).cloned(), &words, cx)
                        .map(|item| (id, item))
                })
                .unzip();
            let cleared = filtered.replace(!words.is_empty()) && words.is_empty();
            let active_row = if first || cleared {
                indices.iter().position(|id| *id == current)
            } else {
                None
            };
            let owner = owner.clone();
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
            let list = Command::new(&state)
                .aria_label("切换标签页")
                .placeholder("搜索标签页")
                .filterable(false)
                .large()
                .bordered(false)
                .rounded(cx.theme().radius_lg)
                .max_h(px(288.).min((height - top) * 0.75))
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
            // Install the full list before selecting. The next arrow key may
            // already be dispatching during this draw.
            let list = RenderOnce::render(list, window, cx).into_any_element();
            if let Some(row) = active_row {
                state.update(cx, |state, cx| {
                    state.set_selected_index(Some(IndexPath::new(row)), window, cx)
                });
            }
            dialog
                .close_button(false)
                .entrance(DialogEntrance::FadeSlide)
                .margin_top(top)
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
