mod close;
mod divider;
mod drop_target;
mod surface;

use gpui_kit::*;

use super::{
    SessionTab, Workspace,
    splits::{Edge, Splits},
    tab_order::DraggedTab,
    workspace_layout::PanelLayout,
};
use drop_target::Destination;

pub(super) struct TaskTab {
    pub sessions: Vec<SessionTab>,
    pub focused: usize,
    tree: Splits,
    panels: PanelLayout,
    pub restore: Option<PanelLayout>,
}

impl TaskTab {
    pub fn new(session: SessionTab, panels: PanelLayout) -> Self {
        Self {
            tree: Splits::new(session.id()),
            sessions: vec![session],
            focused: 0,
            panels,
            restore: None,
        }
    }

    pub fn current(&self) -> &SessionTab {
        &self.sessions[self.focused]
    }
    pub fn current_mut(&mut self) -> &mut SessionTab {
        &mut self.sessions[self.focused]
    }

    pub fn position(&self, id: EntityId) -> usize {
        self.sessions.iter().position(|s| s.id() == id).unwrap()
    }

    pub fn layout(&self, cx: &App) -> PanelLayout {
        let mut prefs = self.panels;
        if let Some(pane) = self.current().ssh() {
            let (files, width) = pane.read(cx).layout();
            prefs.files = files;
            prefs.width = width.into();
        }
        prefs
    }

    pub fn apply(&mut self, prefs: PanelLayout, window: &mut Window, cx: &mut App) {
        self.panels = prefs;
        if let Some(pane) = self.current().ssh() {
            prefs.apply(pane, window, cx);
        }
    }

    fn take(&mut self, id: EntityId) -> SessionTab {
        self.tree.remove(id);
        let index = self.position(id);
        let removed = self.sessions.remove(index);
        if self.focused > index {
            self.focused -= 1;
        } else if self.focused == index {
            self.focused = index.min(self.sessions.len() - 1);
        }
        removed
    }
}

impl Workspace {
    pub(super) fn task_index(&self, id: EntityId) -> Option<usize> {
        self.tabs
            .iter()
            .position(|task| task.sessions.iter().any(|s| s.id() == id))
    }

    pub(super) fn focus_pane(&mut self, id: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        let index = self.task_index(id).unwrap();
        let task = &mut self.tabs[index];
        if task.current().id() != id {
            let layout = task.layout(cx);
            if index == self.active {
                task.current().deactivate(window, cx);
            }
            task.focused = task.position(id);
            task.apply(layout, window, cx);
        }
        self.select(index, window, cx);
    }

    pub(super) fn merge(
        &mut self,
        drag: &DraggedTab,
        destination: Destination,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Destination {
            source,
            dest,
            target,
            edge,
            ..
        } = destination;
        self.commit_tab_name(window, cx);
        let layout = self.tabs[dest].layout(cx);
        self.tabs[self.active].current().deactivate(window, cx);
        let moved = if drag.single {
            let src = &mut self.tabs[source];
            let prefs = src.layout(cx);
            let leaf = src.take(drag.id);
            src.apply(prefs, window, cx);
            TaskTab::new(leaf, prefs)
        } else {
            self.tabs.remove(source)
        };
        self.active = dest - usize::from(!drag.single && source < dest);
        self.attach(moved, target, edge, layout, window, cx);
    }

    pub(super) fn split_current(
        &mut self,
        edge: Edge,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(content) = self.another_terminal(self.active, window, cx) else {
            return;
        };
        self.commit_tab_name(window, cx);
        let task = &self.tabs[self.active];
        let target = task.current().id();
        let layout = task.layout(cx);
        task.current().deactivate(window, cx);
        let session = self.session(content, Some(target), window, cx);
        self.attach(
            TaskTab::new(session, layout),
            target,
            edge,
            layout,
            window,
            cx,
        );
    }

    fn attach(
        &mut self,
        moved: TaskTab,
        target: EntityId,
        edge: Edge,
        layout: PanelLayout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let task = &mut self.tabs[self.active];
        task.tree.insert(target, moved.tree, edge);
        task.focused = task.sessions.len() + moved.focused;
        task.sessions.extend(moved.sessions);
        task.apply(layout, window, cx);
        self.finish_move(window, cx);
    }

    fn finish_move(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.hovered_tab = None;
        self.held_tab_width = None;
        self.select(self.active, window, cx);
    }

    pub(super) fn separate_current(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs[self.active].sessions.len() > 1 {
            self.separate(
                self.tabs[self.active].current().id(),
                self.active + 1,
                window,
                cx,
            );
        }
    }

    pub(super) fn separate(
        &mut self,
        id: EntityId,
        slot: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_tab_name(window, cx);
        self.tabs[self.active].current().deactivate(window, cx);
        let index = self.task_index(id).unwrap();
        let src = &mut self.tabs[index];
        let layout = src.layout(cx);
        let leaf = src.take(id);
        src.apply(layout, window, cx);
        let mut new = TaskTab::new(leaf, self.defaults);
        new.apply(self.defaults, window, cx);
        self.tabs.insert(slot, new);
        self.active = slot;
        self.finish_move(window, cx);
    }
}
