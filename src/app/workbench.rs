mod close;
mod divider;
mod drop_target;
mod surface;

use gpui_kit::*;

use super::{
    SessionTab, TogglePaneZoom, Workspace,
    splits::{Edge, Layout, SavedTree, Splits},
    tab_order::DraggedTab,
    workspace_layout::{PanelLayout, Tool},
};
pub(super) use drop_target::Destination;

#[derive(Clone, PartialEq, Action)]
#[action(namespace = workspace, no_json)]
pub(super) struct SplitPane(pub Edge);

#[derive(Clone, PartialEq, Action)]
#[action(namespace = workspace, no_json)]
struct FocusPane(Edge);

pub(super) struct TaskTab {
    // Leaf order is shared by the switcher and the split view.
    pub sessions: Vec<SessionTab>,
    pub focused: usize,
    previous: Option<EntityId>,
    tree: Splits,
    zoomed: bool,
    pub(super) panels: PanelLayout,
    pub(super) compact_tool: Option<Tool>,
    pub restore: Option<PanelLayout>,
}

impl TaskTab {
    pub fn new(session: SessionTab, panels: PanelLayout) -> Self {
        let tree = Splits::new(session.id());
        Self::restored(vec![session], 0, tree, panels)
    }

    pub fn restored(
        sessions: Vec<SessionTab>,
        focused: usize,
        tree: Splits,
        panels: PanelLayout,
    ) -> Self {
        Self {
            tree,
            zoomed: false,
            sessions,
            focused,
            previous: None,
            panels,
            compact_tool: None,
            restore: None,
        }
    }

    pub fn snapshot<T>(&self, mut save: impl FnMut(EntityId) -> Option<T>) -> Option<SavedTree<T>> {
        self.tree.snapshot(&mut save)
    }

    pub fn expand(
        &mut self,
        source: EntityId,
        tree: Splits,
        mut peers: Vec<SessionTab>,
        slot: usize,
    ) {
        let pos = self.position(source);
        let focused = self.current().id();
        self.tree.expand(source, tree);
        // Keep the login pane's subscriptions, opener and user-assigned name.
        peers.insert(slot, self.sessions.remove(pos));
        self.sessions.splice(pos..pos, peers);
        self.focused = self.position(focused);
        self.zoomed = false;
    }

    pub fn replace_id(&mut self, old: EntityId, new: EntityId) {
        self.tree.replace_id(old, new);
        if self.previous == Some(old) {
            self.previous = Some(new);
        }
    }

    pub(super) fn movable(&self, cx: &App) -> bool {
        self.sessions
            .iter()
            .all(|s| s.ssh().is_none_or(|pane| pane.read(cx).movable(cx)))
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

    pub(super) fn zoom_label(&self) -> &'static str {
        if self.zoomed {
            "还原窗格"
        } else {
            "放大窗格"
        }
    }

    pub(super) fn full_layout(&self, bounds: Bounds<Pixels>) -> Layout {
        self.tree.layout(bounds)
    }

    // Rendering and drop hit tests see only the expanded pane. Navigation uses the full tree.
    fn visible_layout(&self, bounds: Bounds<Pixels>) -> Layout {
        if self.zoomed {
            Splits::new(self.current().id()).layout(bounds)
        } else {
            self.full_layout(bounds)
        }
    }

    fn take(&mut self, id: EntityId) -> SessionTab {
        if self.sessions.len() == 2 || self.current().id() == id {
            self.zoomed = false;
        }
        let successor = self.tree.remove(id, self.previous);
        let index = self.position(id);
        let removed = self.sessions.remove(index);
        if self.focused > index {
            self.focused -= 1;
        } else if self.focused == index {
            self.focused = self.position(successor);
        }
        removed
    }
}

impl Workspace {
    pub(super) fn bind_pane_keys(cx: &mut App) {
        // Resolve shifted punctuation with the platform's keyboard mapper.
        let terminal = KeyBindingContextPredicate::parse("Terminal || LayoutControls").unwrap();
        let split = |keys, edge| {
            KeyBinding::load(
                keys,
                Box::new(SplitPane(edge)),
                Some(terminal.clone().into()),
                false,
                None,
                cx,
            )
            .unwrap()
            .without_repeat()
        };
        let panes = Some("SplitPanes > (Terminal || TerminalFind || OfflinePane)");
        cx.bind_keys([
            split("alt-shift-=", Edge::Right),
            split("alt-shift--", Edge::Bottom),
            KeyBinding::new(
                "ctrl-shift-enter",
                TogglePaneZoom,
                Some("Terminal || TerminalFind || OfflinePane || LayoutControls"),
            )
            .without_repeat(),
            KeyBinding::new("ctrl-alt-left", FocusPane(Edge::Left), panes),
            KeyBinding::new("ctrl-alt-right", FocusPane(Edge::Right), panes),
            KeyBinding::new("ctrl-alt-up", FocusPane(Edge::Top), panes),
            KeyBinding::new("ctrl-alt-down", FocusPane(Edge::Bottom), panes),
        ]);
    }

    pub(super) fn toggle_pane_zoom(
        &mut self,
        id: EntityId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let task = &mut self.tabs[self.active];
        task.zoomed = !task.zoomed;
        self.focus_pane(id, window, cx);
    }

    pub(super) fn pane_navigation(area: Div, cx: &Context<Self>) -> Div {
        area.key_context("SplitPanes")
            .on_action(cx.listener(Self::focus_neighbor))
    }

    fn focus_neighbor(&mut self, action: &FocusPane, window: &mut Window, cx: &mut Context<Self>) {
        let task = &self.tabs[self.active];
        let layout = task.full_layout(self.surface);
        if let Some(id) = layout.neighbor(task.current().id(), action.0, task.previous) {
            self.focus_pane(id, window, cx);
        }
    }

    pub(super) fn task_index(&self, id: EntityId) -> Option<usize> {
        self.tabs
            .iter()
            .position(|task| task.sessions.iter().any(|s| s.id() == id))
    }

    pub(super) fn focus_pane(&mut self, id: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        let index = self.task_index(id).unwrap();
        self.tabs[index].compact_tool = None;
        self.activate_pane(index, id, window, cx);
    }

    pub(super) fn activate_pane(
        &mut self,
        index: usize,
        id: EntityId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let task = &mut self.tabs[index];
        if task.current().id() != id {
            if index == self.active {
                task.current().deactivate(window, cx);
            }
            task.previous = Some(task.current().id());
            task.focused = task.position(id);
        }
        self.select_pane(index, window, cx);
    }

    fn select_pane(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        // An explicit pane selection always targets its terminal.
        if let Some(pane) = self.tabs[index].current().ssh() {
            pane.update(cx, |pane, _| pane.resume_terminal = true);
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
        let source = self.task_index(drag.id).unwrap();
        let Destination {
            dest, target, edge, ..
        } = destination;
        self.commit_tab_name(window, cx);
        self.tabs[self.active].current().deactivate(window, cx);
        let moved = if drag.single {
            let src = &mut self.tabs[source];
            let leaf = src.take(drag.id);
            src.sync_panel(window, cx);
            TaskTab::new(leaf, src.panels)
        } else {
            self.tabs.remove(source)
        };
        self.active = dest - usize::from(!drag.single && source < dest);
        self.attach(moved, target, edge, window, cx);
    }

    pub(super) fn split_current(
        &mut self,
        edge: Edge,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.create_mux_pane(self.active, Some(edge), window, cx) {
            return;
        }
        let Some(content) = self.another_terminal(self.active, window, cx) else {
            return;
        };
        self.commit_tab_name(window, cx);
        let task = &self.tabs[self.active];
        let target = task.current().id();
        let layout = task.panels;
        task.current().deactivate(window, cx);
        let session = self.session(content, Some(target), window, cx);
        self.attach(TaskTab::new(session, layout), target, edge, window, cx);
    }

    pub(super) fn attach(
        &mut self,
        moved: TaskTab,
        target: EntityId,
        edge: Edge,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let task = &mut self.tabs[self.active];
        task.zoomed = false;
        task.tree.insert(target, moved.tree, edge);
        task.previous = Some(target);
        let slot = task.position(target) + usize::from(edge.after_target());
        task.focused = slot + moved.focused;
        task.sessions.splice(slot..slot, moved.sessions);
        task.compact_tool = None;
        self.finish_move(window, cx);
    }

    pub(super) fn finish_move(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.hovered_tab = None;
        self.hold_tab_slots = false;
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
        let leaf = src.take(id);
        src.sync_panel(window, cx);
        let new = TaskTab::new(leaf, self.shared.defaults.get());
        self.tabs.insert(slot, new);
        self.active = slot;
        self.finish_move(window, cx);
    }
}
