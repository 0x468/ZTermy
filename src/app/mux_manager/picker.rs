#[cfg(test)]
mod tests;
mod tile;

use gpui_kit::{
    assets::IconName,
    component::{
        Disableable, Selectable, Sizable,
        button::{Button, ButtonGroup, ButtonVariants},
        label::Label,
    },
    prelude::FluentBuilder,
};
use ztermy::ssh::mux::{PaneInfo, WindowInfo};

use super::*;

const MAP_HEIGHT: f32 = 84.;
const LINE_HEIGHT: f32 = 36.;

#[derive(Default)]
pub(super) struct Picker {
    panes: HashMap<(u32, u32), FocusHandle>,
    windows: HashMap<(u32, u32), FocusHandle>,
}

impl Picker {
    pub(super) fn sync(&mut self, rows: &[Row], cx: &mut Context<Manager>) {
        let mut panes = HashMap::with_capacity(self.panes.len());
        let mut windows = HashMap::with_capacity(self.windows.len());
        for row in rows.iter().filter(|row| row.writable()) {
            for view in &row.info.views {
                let id = (row.info.id, view.id);
                windows.insert(
                    id,
                    self.windows
                        .remove(&id)
                        .unwrap_or_else(|| cx.focus_handle()),
                );
                for pane in &view.panes {
                    let id = (row.info.id, pane.id);
                    panes.insert(
                        id,
                        self.panes.remove(&id).unwrap_or_else(|| cx.focus_handle()),
                    );
                }
            }
        }
        self.windows = windows;
        self.panes = panes;
    }
}

fn matching<'a>(view: &'a WindowInfo, query: &'a str) -> impl Iterator<Item = &'a PaneInfo> {
    let all = query.is_empty() || view.name.to_lowercase().contains(query);
    view.panes.iter().filter(move |pane| {
        all || pane.command.to_lowercase().contains(query)
            || format!("{}.{}", view.index, pane.index).contains(query)
    })
}

pub(super) fn matches(info: &SessionInfo, query: &str) -> bool {
    info.views
        .iter()
        .any(|view| matching(view, query).next().is_some())
}

fn filter<'a>(info: &SessionInfo, query: &'a str) -> &'a str {
    if query.is_empty() || info.name.as_str().to_ascii_lowercase().contains(query) {
        ""
    } else {
        query
    }
}

impl Manager {
    pub(super) fn key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let field = self.field.read(cx);
        if field.is_composing() {
            return;
        }
        let key = &event.keystroke;
        if key.key == "f" && key.modifiers == Modifiers::control() {
            self.field.update(cx, |input, cx| {
                input.focus(window, cx);
                input.select_all(window, cx);
            });
        } else if key.modifiers == Modifiers::default() && key.key == "f5" {
            if !event.is_held {
                self.send(Operation::Refresh, cx);
            }
        } else if key.modifiers == Modifiers::default()
            && matches!(key.key.as_str(), "up" | "down")
            && self.ready()
        {
            let rows = self.targets(&field.value());
            let current = rows.iter().position(|target| target.is_focused(window));
            let target = match (current, key.key.as_str()) {
                (Some(index), "down") => rows.get(index + 1),
                (Some(index), _) => index.checked_sub(1).and_then(|i| rows.get(i)),
                (None, "down") => rows.first(),
                (None, _) => rows.last(),
            };
            if let Some(focus) = target {
                window.focus(focus, cx);
            } else {
                window.focus(&self.field.focus_handle(cx), cx);
            }
        } else {
            return;
        }
        window.prevent_default();
        cx.stop_propagation();
    }

    pub(super) fn escape(
        &mut self,
        _: &base::actions::Cancel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let field = self.field.read(cx);
        if field.value().is_empty() {
            cx.propagate();
        } else if !field.is_composing() {
            self.field.update(cx, |input, cx| {
                input.clean(window, cx);
                input.focus(window, cx);
            });
        }
    }

    pub(super) fn confirm(
        &mut self,
        action: &base::actions::Confirm,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let field = self.field.read(cx);
        if action.secondary || field.is_composing() {
            return;
        }
        let query = field.value();
        if let Some(op) = self.search_target(&query) {
            self.send(op, cx);
        } else if let Ok(Some(request)) = self.request(&query) {
            self.send(Operation::Open(request), cx);
        }
    }

    pub(super) fn selector(&self, cx: &mut Context<Self>) -> ButtonGroup {
        ButtonGroup::new("mux-view").small().children(
            [
                (false, "mux-map", "窗口布局图", IconName::LayoutGrid),
                (true, "mux-list", "窗格列表", IconName::List),
            ]
            .map(|(list_mode, id, label, icon)| {
                Button::new(id)
                    .icon(icon)
                    .selected(self.list_mode == list_mode)
                    .accessibility_label(label)
                    .tooltip(label)
                    .on_click(cx.listener(move |manager, _, _, cx| {
                        if list_mode != manager.list_mode {
                            manager.toggle_view(cx);
                        }
                    }))
            }),
        )
    }

    pub(super) fn targets(&self, query: &str) -> Vec<&FocusHandle> {
        let query = query.to_lowercase();
        let mut targets = Vec::new();
        for row in self.matches(&query) {
            let info = &row.info;
            if !row.writable() {
                continue;
            }
            if info.views.is_empty() {
                targets.push(&row.primary);
            } else if row.open(!query.is_empty()) {
                let query = filter(info, &query);
                for view in &info.views {
                    if !self.list_mode && query.is_empty() {
                        targets.push(&self.picker.windows[&(info.id, view.id)]);
                        continue;
                    }
                    for pane in matching(view, query) {
                        targets.push(&self.picker.panes[&(info.id, pane.id)]);
                    }
                }
            } else {
                targets.push(&row.header);
            }
        }
        targets
    }

    pub(super) fn search_target(&self, query: &str) -> Option<Operation> {
        if query.is_empty() || self.rows.iter().any(|row| row.info.name.as_str() == query) {
            return None;
        }
        let query = query.to_lowercase();
        self.rows.iter().find_map(|row| {
            let session = row.info.id;
            if !row.writable() {
                return None;
            }
            row.info.views.iter().find_map(|view| {
                let pane = matching(view, &query).next()?;
                Some(Operation::Visit {
                    session,
                    target: Selection::Window(view.id, pane.id),
                    destination: Destination::Here,
                })
            })
        })
    }

    pub(super) fn detail_height(&self) -> f32 {
        if self.list_mode {
            LINE_HEIGHT
        } else {
            MAP_HEIGHT
        }
    }

    pub(super) fn details(
        &self,
        row: &Row,
        query: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<(Div, bool)> {
        let mut items = Vec::new();
        let local = row.local.as_ref();
        let query = filter(&row.info, query);
        for view in &row.info.views {
            let tile = Tile {
                row,
                view,
                window,
                local,
                manager: self,
            };
            let mut panes = matching(view, query);
            if self.list_mode {
                for pane in panes {
                    items.push((
                        tile.line(pane, cx),
                        tile.focus(pane)
                            .is_some_and(|focus| focus.is_focused(window)),
                    ));
                }
            } else if panes.next().is_some() {
                let focused = tile
                    .window_focus()
                    .is_some_and(|focus| focus.is_focused(window))
                    || view.panes.iter().any(|pane| {
                        tile.focus(pane)
                            .is_some_and(|focus| focus.is_focused(window))
                    });
                items.push((tile.map(cx), focused));
            }
        }
        items
    }
}

struct Tile<'a> {
    row: &'a Row,
    view: &'a WindowInfo,
    window: &'a Window,
    local: Option<&'a Local>,
    manager: &'a Manager,
}

impl Tile<'_> {
    fn focus(&self, pane: &PaneInfo) -> Option<&FocusHandle> {
        self.manager.picker.panes.get(&(self.row.info.id, pane.id))
    }
    fn window_focus(&self) -> Option<&FocusHandle> {
        self.manager
            .picker
            .windows
            .get(&(self.row.info.id, self.view.id))
    }
}
