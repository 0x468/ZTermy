use super::toolbar::toolbar;
use super::{
    SavedConnections, SavedList, SavedView,
    access::Update,
    catalog::{Row, Scope},
    drag,
    rows::directory_rows,
};
use crate::app::{landing::LandingSection, pane::Pane};
use gpui_kit::{
    assets::IconName,
    component::{ActiveTheme, Icon, Sizable, live_region::LiveRegion},
    *,
};
use ztermy::ssh::profiles::{self, Change, Login};

#[derive(Clone, Copy, PartialEq)]
pub(in crate::app) enum Placement {
    Home,
    Compact,
    Dock,
}

pub(in crate::app) trait HostSidebar: Sized + 'static {
    const DOCK: bool;
    fn saved(&self) -> &Entity<SavedConnections>;
    fn list(&self) -> &SavedList;
    fn list_mut(&mut self) -> &mut SavedList;
    fn disabled(&self, cx: &App) -> bool;
    fn active_login(&self) -> Option<&Login> {
        None
    }
    fn directory_active(&mut self) {}
    fn browse(&mut self, _: &mut Window, _: &mut Context<Self>) {}
    fn activate_host(
        &mut self,
        login: &Login,
        alternate: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    );

    fn switch_scope(&mut self, scope: Scope, window: &mut Window, cx: &mut Context<Self>) {
        self.browse(window, cx);
        let list = self.list_mut();
        list.scope = scope;
        list.refilter(cx);
        list.focus_filter(window, cx);
        cx.notify();
    }

    fn clear_recent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.saved().update(cx, |saved, cx| {
            saved.update_access(Update::ClearRecent, cx);
        });
        self.list().focus_filter(window, cx);
    }

    fn move_host(
        &mut self,
        login: &Login,
        group: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut after = login.clone();
        after.group.clone_from(&group);
        let endpoint = login.endpoint.clone();
        let change = Change::Edit {
            before: login.clone(),
            after,
        };
        self.organize(change, window, cx, move |list, cx| {
            if list.collapsed.remove(&group) {
                list.rebuild(cx);
            }
            list.catalog.rows.iter().position(
                |row| matches!(row, Row::Host(i) if list.entries[*i].endpoint == endpoint),
            )
        });
    }

    fn rename_group(
        &mut self,
        from: String,
        to: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let change = Change::RenameGroup {
            from: from.clone(),
            to: to.clone(),
        };
        self.organize(change, window, cx, move |list, cx| {
            let folded = list.collapsed.remove(&from);
            if folded && !to.is_empty() {
                list.collapsed.insert(to.clone());
                list.rebuild(cx);
            } else if list.collapsed.remove(&to) {
                list.rebuild(cx);
            }
            list.group_position(&to)
                .or_else(|| (!list.catalog.rows.is_empty()).then_some(0))
        });
    }

    fn organize(
        &self,
        change: Change,
        window: &mut Window,
        cx: &mut Context<Self>,
        locate: impl FnOnce(&mut SavedList, &App) -> Option<usize> + 'static,
    ) {
        if self.disabled(cx) {
            return;
        }
        let work = self.saved().update(cx, |saved, cx| {
            saved.write(move |dir| profiles::write(dir, change), cx)
        });
        cx.spawn_in(window, async move |owner, cx| {
            if work.await {
                let _ = owner.update_in(cx, |owner, window, cx| {
                    let list = owner.list_mut();
                    list.selected = locate(list, cx);
                    if let Some(row) = list.selected {
                        list.rows.reveal(row);
                    } else if list.panel.contains_focused(window, cx) {
                        list.focus_filter(window, cx);
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn toggle_group(&mut self, group: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.directory_active();
        let list = self.list_mut();
        list.toggle(group, cx);
        if let Some(index) = list.selected {
            list.focus_row(index, window, cx);
        }
        cx.notify();
    }

    fn sidebar_key(
        &mut self,
        row: Option<usize>,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let list = self.list();
        let rows = &list.catalog.rows;
        if rows.is_empty() || self.disabled(cx) {
            return;
        }
        let key = &event.keystroke;
        let plain = key.modifiers == Modifiers::default();
        if row.is_none() {
            if !list.filter_focused(window, cx) || list.field.read(cx).is_composing() {
                return;
            }
            if Self::DOCK && key.key == "enter" && key.modifiers == Modifiers::alt() {
                if let Some(login) = list.first().cloned() {
                    self.activate_host(&login, true, window, cx);
                }
            } else if key.key == "down" && plain {
                self.select_row(0, window, cx);
            } else {
                return;
            }
        } else if let Some(index) = row {
            if key.key == "up" && index == 0 && plain {
                list.focus_filter(window, cx);
            } else if let Some(next) = list.rows.target(key, index, rows.len(), |_| true) {
                self.select_row(next, window, cx);
            } else {
                match &rows[index] {
                    Row::Group { name, .. }
                        if plain && matches!(key.key.as_str(), "left" | "right") =>
                    {
                        if list.collapsed.contains(name) == (key.key == "right") {
                            self.toggle_group(&name.clone(), window, cx);
                        }
                    }
                    Row::Host(i) if plain && key.key == "left" && !list.catalog.filtered => {
                        let Some(header) = list.group_position(&list.entries[*i].group) else {
                            return;
                        };
                        self.select_row(header, window, cx);
                    }
                    Row::Host(i)
                        if (!Self::DOCK && plain && key.key == "f2")
                            || (Self::DOCK
                                && key.key == "enter"
                                && key.modifiers == Modifiers::alt()) =>
                    {
                        if !event.is_held {
                            self.activate_host(&list.entries[*i].clone(), true, window, cx);
                        }
                    }
                    _ => return,
                }
            }
        }
        window.prevent_default();
        cx.stop_propagation();
    }

    fn select_row(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.browse(window, cx);
        let list = self.list_mut();
        list.selected = Some(index);
        list.focus_row(index, window, cx);
        cx.notify();
    }

    fn sidebar(&self, placement: Placement, window: &Window, cx: &mut Context<Self>) -> Div {
        let list = self.list();
        let count = list.catalog.rows.len();
        let owner = cx.entity();
        let mut body = div()
            .track_focus(&list.panel)
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap_1()
            .child(toolbar(self, placement, window, cx));
        if count == 0 {
            let message = match list.scope {
                _ if !list.field.read(cx).value().trim().is_empty() => "没有匹配的连接",
                Scope::Pinned => "暂无置顶主机",
                Scope::Recent => "暂无最近使用的主机",
                Scope::All => "没有匹配的连接",
            };
            body = body.child(
                LiveRegion::new("saved-empty", message)
                    .mx_3()
                    .mt_2()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground),
            );
        } else {
            body = body.child(
                list.rows
                    .view(
                        uniform_list(
                            "host-directory",
                            count,
                            cx.processor(|owner, range, _, cx| directory_rows(owner, range, cx)),
                        ),
                        &list.focus,
                        move |cx| owner.read(cx).list().selected,
                    )
                    .id("hosts-viewport")
                    .role(Role::List)
                    .aria_label("主机列表")
                    .on_drop(cx.listener(drag::drop_host))
                    .on_key_down(cx.listener(|owner, event: &KeyDownEvent, window, cx| {
                        let list = owner.list();
                        // An off-screen selection can resume navigation, never activate a host.
                        if list.rows.focus.is_focused(window)
                            && let Some(index) = list.selected
                            && let Some(next) = list.rows.target(
                                &event.keystroke,
                                index,
                                list.catalog.rows.len(),
                                |_| true,
                            )
                        {
                            owner.select_row(next, window, cx);
                            cx.stop_propagation();
                        }
                    }))
                    .w_full()
                    .min_h_0()
                    .flex_1(),
            );
        }
        body
    }
}

impl HostSidebar for Pane {
    const DOCK: bool = false;
    fn saved(&self) -> &Entity<SavedConnections> {
        &self.saved
    }
    fn list(&self) -> &SavedList {
        &self.saved_list
    }
    fn list_mut(&mut self) -> &mut SavedList {
        &mut self.saved_list
    }
    fn disabled(&self, cx: &App) -> bool {
        self.pending.is_some() || self.saved_busy(cx)
    }
    fn directory_active(&mut self) {
        self.landing_section = LandingSection::Saved
    }
    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.directory_active();
        self.dismiss_saved_prompt(window, cx);
    }
    fn active_login(&self) -> Option<&Login> {
        match &self.saved_view {
            SavedView::Open(login) => Some(login),
            _ => None,
        }
    }
    fn activate_host(
        &mut self,
        login: &Login,
        edit: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.choose_saved(login, edit, window, cx)
    }
}

impl Pane {
    pub(in crate::app) fn catalog(
        &self,
        wide: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        if !self.saved_list.has_entries() {
            return div()
                .flex()
                .flex_col()
                .flex_1()
                .items_center()
                .justify_center()
                .gap_2()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(Icon::new(IconName::Server).large())
                .child("暂无已保存的主机");
        }
        self.sidebar(
            if wide {
                Placement::Home
            } else {
                Placement::Compact
            },
            window,
            cx,
        )
    }
}
