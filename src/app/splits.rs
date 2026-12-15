mod mux;
mod saved;

use gpui_kit::{Along, Axis, Bounds, EntityId, Pixels, Point, Size, px, size};
pub(super) use saved::SavedTree;

pub(super) const GAP: Pixels = px(6.);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}

impl Edge {
    pub fn after_target(self) -> bool {
        matches!(self, Self::Right | Self::Bottom)
    }
}

#[derive(Clone)]
pub(super) struct Splits {
    first: EntityId,
    minimum: Size<Pixels>,
    fork: Option<Box<Fork>>,
}

#[derive(Clone)]
struct Fork {
    axis: Axis,
    ratio: f32,
    children: [Splits; 2],
}

#[derive(Default)]
pub(super) struct Layout {
    pub panes: Vec<(EntityId, Bounds<Pixels>)>,
    pub dividers: Vec<Divider>,
}

impl Layout {
    pub fn neighbor(
        &self,
        current: EntityId,
        edge: Edge,
        previous: Option<EntityId>,
    ) -> Option<EntityId> {
        let (_, a) = self.panes.iter().find(|(id, _)| *id == current).unwrap();
        // Retracing a step should return to the same pane, even across a T junction.
        self.panes
            .iter()
            .rev()
            .filter_map(|&(id, b)| {
                let distance = match edge {
                    Edge::Left => a.left() - b.right(),
                    Edge::Right => b.left() - a.right(),
                    Edge::Top => a.top() - b.bottom(),
                    Edge::Bottom => b.top() - a.bottom(),
                };
                if !(px(0.)..=GAP).contains(&distance) {
                    return None;
                }
                let overlap = match edge {
                    Edge::Left | Edge::Right => a.bottom().min(b.bottom()) - a.top().max(b.top()),
                    Edge::Top | Edge::Bottom => a.right().min(b.right()) - a.left().max(b.left()),
                };
                (overlap > px(0.)).then_some((id, overlap))
            })
            .max_by_key(|&(id, overlap)| (previous == Some(id), overlap))
            .map(|(id, _)| id)
    }
}

#[derive(Clone, Copy)]
pub(super) struct Divider {
    pub id: EntityId,
    pub axis: Axis,
    pub bounds: Bounds<Pixels>,
    pub region: Bounds<Pixels>,
}

impl Divider {
    pub fn ratio_at(self, position: Point<Pixels>) -> f32 {
        let offset = (position - self.region.origin).along(self.axis);
        let gap = self.bounds.size.along(self.axis);
        (offset - gap * 0.5) / (self.region.size.along(self.axis) - gap).max(px(1.))
    }
}

impl Splits {
    pub fn new(id: EntityId) -> Self {
        Self {
            first: id,
            minimum: size(px(200.), px(120.)),
            fork: None,
        }
    }

    pub fn expand(&mut self, target: EntityId, subtree: Self) {
        *self.find(|node| node.is_leaf(target)).unwrap() = subtree;
        self.measure();
    }

    pub fn insert(&mut self, target: EntityId, incoming: Self, edge: Edge) {
        let leaf = self.find(|node| node.is_leaf(target)).unwrap();
        let axis = match edge {
            Edge::Left | Edge::Right => Axis::Horizontal,
            Edge::Top | Edge::Bottom => Axis::Vertical,
        };
        let children = if edge.after_target() {
            [Self::new(target), incoming]
        } else {
            [incoming, Self::new(target)]
        };
        leaf.fork = Some(Box::new(Fork {
            axis,
            ratio: 0.5,
            children,
        }));
        self.measure();
    }

    pub fn remove(&mut self, id: EntityId, previous: Option<EntityId>) -> EntityId {
        let parent = self
            .find(|node| {
                node.fork
                    .as_ref()
                    .is_some_and(|fork| fork.children.iter().any(|child| child.is_leaf(id)))
            })
            .unwrap();
        let [left, right] = parent.fork.take().unwrap().children;
        *parent = if left.is_leaf(id) { right } else { left };
        let successor = previous
            .filter(|&recent| parent.find(|node| node.is_leaf(recent)).is_some())
            .unwrap_or(parent.first);
        self.measure();
        successor
    }

    pub fn replace_id(&mut self, old: EntityId, new: EntityId) {
        // Ancestors cache their first leaf, also used as the divider's ID.
        if self.first == old {
            self.first = new;
        }
        if let Some(fork) = &mut self.fork {
            for child in &mut fork.children {
                child.replace_id(old, new);
            }
        }
    }

    pub fn resize(&mut self, id: EntityId, ratio: f32) {
        let node = self
            .find(|node| node.fork.as_ref().is_some_and(|fork| fork.id() == id))
            .unwrap();
        node.fork.as_mut().unwrap().ratio = ratio.clamp(0., 1.);
    }

    fn is_leaf(&self, id: EntityId) -> bool {
        self.first == id && self.fork.is_none()
    }

    fn find(&mut self, matches: impl Fn(&Self) -> bool + Copy) -> Option<&mut Self> {
        if matches(self) {
            return Some(self);
        }
        self.fork
            .as_mut()?
            .children
            .iter_mut()
            .find_map(|child| child.find(matches))
    }

    // Only structural edits change the subtree minima. Keep resize and preview linear.
    fn measure(&mut self) {
        if let Some(fork) = &mut self.fork {
            let [a, b] = &mut fork.children;
            a.measure();
            b.measure();
            self.first = a.first;
            self.minimum = fork.minimum();
        }
    }

    pub fn layout(&self, bounds: Bounds<Pixels>) -> Layout {
        let mut layout = Layout::default();
        self.place(bounds, &mut layout);
        layout
    }

    fn place(&self, region: Bounds<Pixels>, layout: &mut Layout) {
        let Some(fork) = &self.fork else {
            layout.panes.push((self.first, region));
            return;
        };
        let axis = fork.axis;
        let span = region.size.along(axis);
        let gap = GAP.min(span);
        let usable = span - gap;
        let first = fork.first_span(usable);
        let slice = |offset, length| Bounds {
            origin: region.origin.apply_along(axis, |start| start + offset),
            size: region.size.apply_along(axis, |_| length),
        };
        layout.dividers.push(Divider {
            id: fork.id(),
            axis,
            bounds: slice(first, gap),
            region,
        });
        fork.children[0].place(slice(px(0.), first), layout);
        fork.children[1].place(slice(first + gap, usable - first), layout);
    }
}

impl Fork {
    fn minimum(&self) -> Size<Pixels> {
        let [a, b] = &self.children;
        a.minimum.max(&b.minimum).apply_along(self.axis, |_| {
            a.minimum.along(self.axis) + GAP + b.minimum.along(self.axis)
        })
    }

    // Each boundary precedes exactly one leaf in the layout's traversal order.
    fn id(&self) -> EntityId {
        self.children[1].first
    }

    fn first_span(&self, usable: Pixels) -> Pixels {
        let a = self.children[0].minimum.along(self.axis);
        let b = self.children[1].minimum.along(self.axis);
        if usable < a + b {
            // Shrink both subtrees proportionally without rewriting the user's split.
            (usable * (a / (a + b))).round().min(usable)
        } else {
            (usable * self.ratio).round().clamp(a, usable - b)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::point;

    fn region(width: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(38.), px(50.)), size(px(width), px(606.)))
    }

    #[test]
    fn resizing_and_resetting_a_nested_divider_keeps_the_neighbor_in_place() {
        let [a, b, c] = [1, 2, 3].map(EntityId::from);
        let mut task = Splits::new(a);
        task.insert(a, Splits::new(b), Edge::Right);
        task.resize(b, 0.6);
        task.insert(b, Splits::new(c), Edge::Top);
        let area = region(1006.);
        let initial = task.layout(area);
        let inner = initial.dividers[1];
        task.resize(inner.id, inner.ratio_at(point(px(750.), px(203.))));
        let moved = task.layout(area);
        assert_eq!(moved.panes[0], initial.panes[0]);
        assert_eq!(moved.panes[1].1.size, size(px(400.), px(150.)));
        assert_eq!(moved.panes[2].1.origin, point(px(644.), px(206.)));
        assert_eq!(moved.panes[2].1.bottom_right(), area.bottom_right());
        task.resize(inner.id, 0.5);
        assert_eq!(task.layout(area).panes, initial.panes);
    }

    #[test]
    fn narrowing_a_task_reserves_space_for_each_leaf_and_keeps_the_preferred_ratio() {
        let [a, b, c] = [1, 2, 3].map(EntityId::from);
        let mut task = Splits::new(a);
        task.insert(a, Splits::new(c), Edge::Right);
        task.insert(c, Splits::new(b), Edge::Left);
        task.resize(b, 0.6);
        let widths = |width| {
            task.layout(region(width))
                .panes
                .into_iter()
                .map(|(_, bounds)| bounds.size.width)
                .collect::<Vec<_>>()
        };
        assert_eq!(widths(706.), [px(294.), px(200.), px(200.)]);
        assert_eq!(widths(309.), [px(100.), px(99.), px(98.)]);
        assert_eq!(widths(1206.), [px(720.), px(237.), px(237.)]);
    }

    #[test]
    fn removing_a_pane_promotes_the_entire_sibling_layout_with_its_custom_split() {
        let [a, b, c] = [1, 2, 3].map(EntityId::from);
        let mut source = Splits::new(b);
        source.insert(b, Splits::new(c), Edge::Bottom);
        source.resize(c, 0.25);
        let mut destination = Splits::new(a);
        destination.insert(a, source.clone(), Edge::Left);
        assert_eq!(destination.remove(a, Some(c)), c);
        let area = region(920.);
        assert_eq!(destination.layout(area).panes, source.layout(area).panes);
        assert_eq!(destination.remove(b, None), c);
        let single = destination.layout(area);
        assert!(single.dividers.is_empty());
        assert_eq!(single.panes, [(c, area)]);
    }

    #[test]
    fn crossing_an_uneven_split_prefers_the_return_path_but_never_skips_a_pane() {
        let [a, b, c, d] = [1, 2, 3, 4].map(EntityId::from);
        let mut task = Splits::new(a);
        task.insert(a, Splits::new(b), Edge::Right);
        task.insert(b, Splits::new(c), Edge::Bottom);
        task.resize(c, 0.25);
        task.insert(b, Splits::new(d), Edge::Right);
        let layout = task.layout(region(1206.));
        assert_eq!(layout.neighbor(a, Edge::Right, None), Some(c));
        assert_eq!(layout.neighbor(a, Edge::Right, Some(b)), Some(b));
        assert_eq!(layout.neighbor(d, Edge::Left, Some(a)), Some(b));
        assert_eq!(layout.neighbor(c, Edge::Top, Some(d)), Some(d));
        assert_eq!(layout.neighbor(a, Edge::Bottom, Some(c)), None);
        assert_eq!(task.remove(d, Some(a)), b);
    }
}
