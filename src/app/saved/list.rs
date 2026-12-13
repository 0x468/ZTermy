use std::{collections::HashSet, rc::Rc};

use gpui_kit::{
    component::input::{InputEvent, InputState},
    *,
};
use ztermy::ssh::profiles::Login;

use super::{
    SavedConnections,
    access::Access,
    catalog::{Catalog, Row, Scope},
    rows::ROW_HEIGHT,
    sidebar::HostSidebar,
};
use crate::app::row_list::RowList;

pub(in crate::app) struct SavedList {
    pub(in crate::app) panel: FocusHandle,
    pub(super) rows: RowList,
    pub(super) focus: FocusHandle,
    pub(super) field: Entity<InputState>,
    pub(super) entries: Rc<[Login]>,
    pub(super) access: Rc<Access>,
    pub(super) scope: Scope,
    pub(super) catalog: Catalog,
    pub(super) selected: Option<usize>,
    pub(super) collapsed: HashSet<String>,
    pub(super) has_tags: bool,
}

impl SavedList {
    pub(in crate::app) fn new<V: HostSidebar>(
        saved: &Entity<SavedConnections>,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> Self {
        let field = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("搜索主机、分组或 #标签")
                .clean_on_escape()
        });
        cx.observe(saved, |owner, saved, cx| {
            let list = owner.list_mut();
            let saved = saved.read(cx);
            let new_entries = !Rc::ptr_eq(&saved.entries, &list.entries);
            let new_access = !Rc::ptr_eq(&saved.access, &list.access);
            let reorder = new_access
                && (list.scope == Scope::Recent || list.access.pinned != saved.access.pinned);
            list.access = saved.access.clone();
            if new_entries || reorder {
                list.replace(saved.entries.clone(), cx);
            }
            cx.notify();
        })
        .detach();
        cx.subscribe_in(&field, window, |owner, _, event, window, cx| match event {
            InputEvent::Focus => owner.directory_active(),
            InputEvent::Change => {
                owner.browse(window, cx);
                owner.list_mut().refilter(cx);
                cx.notify();
            }
            InputEvent::PressEnter { .. } if !owner.disabled(cx) => {
                if let Some(login) = owner.list().first().cloned() {
                    owner.activate_host(&login, false, window, cx);
                }
            }
            _ => {}
        })
        .detach();
        let saved = saved.read(cx);
        let entries = saved.entries.clone();
        let access = saved.access.clone();
        let scope = Scope::All;
        let collapsed = HashSet::new();
        Self {
            panel: cx.focus_handle(),
            rows: RowList::new(ROW_HEIGHT, window, cx),
            focus: cx.focus_handle(),
            field,
            has_tags: entries.iter().any(|entry| !entry.tags.is_empty()),
            catalog: Catalog::new(&entries, "", &collapsed, scope, &access),
            entries,
            scope,
            access,
            collapsed,
            selected: None,
        }
    }

    pub(in crate::app) fn move_to_window<V: 'static>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<V>,
    ) {
        self.rows.move_to_window(window, cx);
        crate::app::input::rebind_input_with(&self.field, window, cx, |input| {
            input.clean_on_escape()
        });
    }

    fn replace(&mut self, entries: Rc<[Login]>, cx: &App) {
        let previous = std::mem::replace(&mut self.entries, entries);
        let selected = self.selected.take().map(|i| self.catalog.rows[i].clone());
        self.has_tags = self.entries.iter().any(|entry| !entry.tags.is_empty());
        self.rebuild(cx);
        // A save in another tab may insert or move rows before the focused account.
        self.selected = match selected {
            Some(Row::Host(i)) => self.position(&previous[i]),
            Some(Row::Group { name, .. }) => self.group_position(&name),
            None => None,
        };
    }

    pub(super) fn refilter(&mut self, cx: &App) {
        self.clear_selection();
        self.rebuild(cx);
        self.rows.reset();
    }

    pub(super) fn rebuild(&mut self, cx: &App) {
        self.catalog = Catalog::new(
            &self.entries,
            &self.field.read(cx).value(),
            &self.collapsed,
            self.scope,
            &self.access,
        );
    }

    pub(super) fn group_position(&self, group: &str) -> Option<usize> {
        self.catalog
            .rows
            .iter()
            .position(|row| matches!(row, Row::Group { name, .. } if name == group))
    }

    pub(super) fn group_at(&self, index: usize) -> Option<&str> {
        Some(match self.catalog.rows.get(index)? {
            Row::Group { name, .. } => name,
            Row::Host(i) => &self.entries[*i].group,
        })
    }

    pub(super) fn toggle(&mut self, group: &str, cx: &App) {
        if !self.collapsed.remove(group) {
            self.collapsed.insert(group.to_owned());
        }
        self.rebuild(cx);
        self.selected = self.group_position(group);
    }

    pub(super) fn toggle_all(&mut self, collapse: bool, cx: &App) {
        self.collapsed.clear();
        if collapse {
            self.collapsed
                .extend(self.catalog.rows.iter().filter_map(|row| match row {
                    Row::Group { name, .. } => Some(name.clone()),
                    Row::Host(_) => None,
                }));
        }
        self.refilter(cx);
    }

    pub(in crate::app) fn has_entries(&self) -> bool {
        !self.entries.is_empty()
    }

    pub(super) fn first(&self) -> Option<&Login> {
        self.catalog.rows.iter().find_map(|row| match row {
            Row::Host(i) => Some(&self.entries[*i]),
            Row::Group { .. } => None,
        })
    }

    fn position(&self, login: &Login) -> Option<usize> {
        self.catalog
            .rows
            .iter()
            .position(|row| matches!(row, Row::Host(i) if self.entries[*i].same_account(login)))
    }

    pub(super) fn select_login(&mut self, login: Option<&Login>) {
        self.selected = login.and_then(|login| {
            self.position(login)
                .or_else(|| self.group_position(&login.group))
        });
    }

    pub(in crate::app) fn clear_selection(&mut self) {
        self.selected = None;
    }

    pub(super) fn focus_row(&self, index: usize, window: &mut Window, cx: &mut App) {
        self.rows.reveal(index);
        window.focus(&self.focus, cx);
    }

    pub(in crate::app) fn focus_filter(&self, window: &mut Window, cx: &mut App) -> bool {
        if !self.has_entries() {
            return false;
        }
        window.focus(&self.field.focus_handle(cx), cx);
        true
    }

    pub(super) fn filter_focused(&self, window: &Window, cx: &App) -> bool {
        self.field.focus_handle(cx).is_focused(window)
    }
}
