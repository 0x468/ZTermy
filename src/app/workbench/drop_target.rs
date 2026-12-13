use gpui_kit::*;

use crate::app::{
    TaskTab, Workspace,
    splits::{Edge, Splits},
    tab_order::DraggedTab,
};

#[derive(Clone, Copy)]
pub(in crate::app) struct Destination {
    pub dest: usize,
    pub target: EntityId,
    pub edge: Edge,
    pub preview: Bounds<Pixels>,
}

fn nearest_edge(b: Bounds<Pixels>, p: Point<Pixels>) -> Edge {
    let dx = (p.x - b.center().x) / b.size.width;
    let dy = (p.y - b.center().y) / b.size.height;
    if dx.abs() >= dy.abs() {
        if dx < 0. { Edge::Left } else { Edge::Right }
    } else if dy < 0. {
        Edge::Top
    } else {
        Edge::Bottom
    }
}

// The middle third of another session tab combines tasks. Both ends still reorder.
impl Workspace {
    fn tab_center(&self, mouse: Point<Pixels>) -> Option<(usize, Bounds<Pixels>)> {
        let viewport = self.tab_scroll.bounds();
        if !viewport.contains(&mouse) {
            return None;
        }
        (0..self.tabs.len()).find_map(|index| {
            let mut bounds = self.tab_scroll.bounds_for_item(index)?;
            bounds.origin += self.tab_scroll.offset();
            ((mouse.x - bounds.center().x).abs() < bounds.size.width / 6.)
                .then(|| (index, bounds.intersect(&viewport)))
        })
    }

    pub(in crate::app) fn destination(
        &self,
        drag: &DraggedTab,
        mouse: Point<Pixels>,
        cx: &App,
    ) -> Option<Destination> {
        let source = self.task_index(drag.id)?;
        self.incoming(drag, &self.tabs[source], Some(source), mouse, cx)
    }

    pub(in crate::app) fn incoming(
        &self,
        drag: &DraggedTab,
        src: &TaskTab,
        source: Option<usize>,
        mouse: Point<Pixels>,
        cx: &App,
    ) -> Option<Destination> {
        if !src.sessions.iter().all(|s| s.ready(cx)) {
            return None;
        }
        if let Some((dest, preview)) = self.tab_center(mouse) {
            let task = &self.tabs[dest];
            if source == Some(dest) || !task.current().ready(cx) {
                return None;
            }
            return Some(Destination {
                dest,
                target: task.current().id(),
                edge: Edge::Right,
                preview,
            });
        }
        let dest = self.displayed_index();
        let task = &self.tabs[dest];
        if self.shown_tool().is_some()
            || !self.surface.contains(&mouse)
            || (source == Some(dest) && !drag.single)
            || !task.current().ready(cx)
        {
            return None;
        }
        let (target, bounds) = task
            .visible_layout(self.surface)
            .panes
            .into_iter()
            .find(|(_, rect)| rect.contains(&mouse))?;
        if drag.id == target {
            return None;
        }
        let edge = nearest_edge(bounds, mouse);
        let mut tree = task.tree.clone();
        if source == Some(dest) {
            tree.remove(drag.id, None);
        }
        let incoming = if drag.single {
            Splits::new(drag.id)
        } else {
            src.tree.clone()
        };
        tree.insert(target, incoming, edge);
        let mut moved = tree
            .layout(self.surface)
            .panes
            .into_iter()
            .filter(|(id, _)| {
                if drag.single {
                    *id == drag.id
                } else {
                    src.sessions.iter().any(|s| s.id() == *id)
                }
            })
            .map(|(_, bounds)| bounds);
        let first = moved.next()?;
        let preview = moved.fold(first, |rect, b| rect.union(&b));
        Some(Destination {
            dest,
            target,
            edge,
            preview,
        })
    }

    pub(in crate::app) fn drop_on_surface(
        &mut self,
        drag: &DraggedTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(dest) = self.destination(drag, window.mouse_position(), cx) {
            self.merge(drag, dest, window, cx);
        }
    }
}
