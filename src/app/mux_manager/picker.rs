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
}

impl Picker {
    pub(super) fn sync(
        &mut self,
        rows: &[Row],
        local: &HashMap<u32, Local>,
        cx: &mut Context<Manager>,
    ) {
        let mut panes = HashMap::with_capacity(self.panes.len());
        for row in rows.iter().filter(|row| local.contains_key(&row.info.id)) {
            for pane in row.info.views.iter().flat_map(|view| &view.panes) {
                let id = (row.info.id, pane.id);
                let focus = self.panes.remove(&id).unwrap_or_else(|| cx.focus_handle());
                panes.insert(id, focus);
            }
        }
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

impl Local {
    pub(super) fn summary(&self, info: &SessionInfo) -> String {
        let open = info
            .views
            .iter()
            .filter(|view| {
                view.panes
                    .iter()
                    .any(|pane| self.visible.contains(&pane.id))
            })
            .count();
        format!(
            "本机 {open}/{} 个窗口 · {}/{} 个窗格",
            info.windows,
            self.visible.len(),
            info.panes
        )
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

    pub(super) fn restore_button(&self, info: &SessionInfo, cx: &Context<Self>) -> Button {
        let session = info.id;
        Button::new(("mux-restore", session as usize))
            .small()
            .ghost()
            .label("恢复其余")
            .accessibility_label(format!("恢复其余 {}", info.name))
            .disabled(!self.ready())
            .on_click(cx.listener(move |manager, _, _, cx| {
                manager.send(
                    Operation::Visit {
                        session,
                        pane: None,
                    },
                    cx,
                );
            }))
    }

    pub(super) fn targets(&self, query: &str) -> Vec<&FocusHandle> {
        let query = query.to_lowercase();
        let mut targets = Vec::new();
        for row in self.matches(&query) {
            let info = &row.info;
            if self.local.contains_key(&info.id) {
                let query = filter(info, &query);
                for view in &info.views {
                    for pane in matching(view, query) {
                        targets.push(&self.picker.panes[&(info.id, pane.id)]);
                    }
                }
            } else if info.attached == 0 || self.current.as_ref() == Some(&info.name) {
                targets.push(&row.primary);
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
            self.local.get(&session)?;
            row.info.views.iter().find_map(|view| {
                let pane = matching(view, &query).next()?;
                Some(Operation::Visit {
                    session,
                    pane: Some(pane.id),
                })
            })
        })
    }

    pub(super) fn list_height(&self) -> Pixels {
        let mut height = 56. * self.rows.len().max(1) as f32;
        for row in self
            .rows
            .iter()
            .filter(|row| self.local.contains_key(&row.info.id))
        {
            height += if self.list_mode {
                LINE_HEIGHT * row.info.panes as f32
            } else {
                MAP_HEIGHT * row.info.views.len() as f32
            };
        }
        px(2. + height.min(if self.local.is_empty() { 280. } else { 476. }))
    }

    pub(super) fn details(
        &self,
        row: &Row,
        query: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<(Div, bool)> {
        let mut items = Vec::new();
        let Some(local) = self.local.get(&row.info.id) else {
            return items;
        };
        let query = filter(&row.info, query);
        for view in &row.info.views {
            let tile = Tile {
                session: &row.info,
                view,
                local,
                manager: self,
            };
            let mut panes = matching(view, query);
            if self.list_mode {
                for pane in panes {
                    items.push((tile.line(pane, cx), tile.focus(pane).is_focused(window)));
                }
            } else if panes.next().is_some() {
                let focused = view
                    .panes
                    .iter()
                    .any(|pane| tile.focus(pane).is_focused(window));
                items.push((tile.map(cx), focused));
            }
        }
        items
    }
}

struct Tile<'a> {
    session: &'a SessionInfo,
    view: &'a WindowInfo,
    local: &'a Local,
    manager: &'a Manager,
}

impl Tile<'_> {
    fn focus(&self, pane: &PaneInfo) -> &FocusHandle {
        &self.manager.picker.panes[&(self.session.id, pane.id)]
    }
}
