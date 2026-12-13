use gpui_kit::{Axis, EntityId};
use serde::{Deserialize, Serialize};

use super::{Fork, Splits};

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(in crate::app) enum SavedTree<T> {
    Leaf(T),
    Split {
        axis: Axis,
        ratio: f32,
        children: Box<[Self; 2]>,
    },
}

impl Splits {
    pub(in crate::app) fn snapshot<T>(
        &self,
        save: &mut impl FnMut(EntityId) -> Option<T>,
    ) -> Option<SavedTree<T>> {
        let Some(fork) = &self.fork else {
            return save(self.first).map(SavedTree::Leaf);
        };
        let children = fork.children.each_ref().map(|child| child.snapshot(save));
        match children {
            [Some(a), Some(b)] => Some(SavedTree::Split {
                axis: fork.axis,
                ratio: fork.ratio,
                children: Box::new([a, b]),
            }),
            [child, None] | [None, child] => child,
        }
    }
}

impl<T> SavedTree<T> {
    pub fn visit(&self, mut f: impl FnMut(&T)) {
        self.walk(&mut f);
    }

    fn walk(&self, f: &mut impl FnMut(&T)) {
        match self {
            Self::Leaf(value) => f(value),
            Self::Split { children, .. } => {
                for child in children.iter() {
                    child.walk(f);
                }
            }
        }
    }

    pub fn restore(self, mut f: impl FnMut(T) -> EntityId) -> Splits {
        self.build(&mut f)
    }

    fn build(self, f: &mut impl FnMut(T) -> EntityId) -> Splits {
        match self {
            Self::Leaf(value) => Splits::new(f(value)),
            Self::Split {
                axis,
                ratio,
                children,
            } => {
                let fork = Fork {
                    axis,
                    ratio: ratio.clamp(0., 1.),
                    children: children.map(|child| child.build(f)),
                };
                Splits {
                    first: fork.children[0].first,
                    minimum: fork.minimum(),
                    fork: Some(Box::new(fork)),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::Edge;
    use super::*;
    use gpui_kit::{Bounds, point, px, size};

    #[test]
    fn restoring_filtered_splits_keeps_ratios_minima_and_live_divider_ids() {
        let [a, b, c, d, draft] = [1, 2, 3, 4, 5].map(EntityId::from);
        let mut tree = Splits::new(a);
        tree.insert(a, Splits::new(b), Edge::Right);
        tree.resize(b, 0.6);
        tree.insert(b, Splits::new(c), Edge::Bottom);
        tree.resize(c, 0.25);
        tree.insert(b, Splits::new(d), Edge::Right);
        tree.insert(b, Splits::new(draft), Edge::Left);

        let saved = tree
            .snapshot(&mut |id| [a, b, c, d].iter().position(|&leaf| leaf == id))
            .unwrap();
        let bytes = serde_json::to_vec(&saved).unwrap();
        let saved: SavedTree<usize> = serde_json::from_slice(&bytes).unwrap();
        let mut order = Vec::new();
        saved.visit(|&leaf| order.push(leaf));
        assert_eq!(order, [0, 1, 3, 2]);

        let ids = [11, 12, 13, 14].map(EntityId::from);
        let mut restored = saved.restore(|leaf| ids[leaf]);
        let area = |width| Bounds::new(point(px(0.), px(0.)), size(px(width), px(606.)));
        assert_eq!(restored.layout(area(706.)).panes[0].1.size.width, px(294.));
        let live = EntityId::from(22);
        restored.replace_id(ids[1], live);
        let wide = restored.layout(area(1206.));
        assert_eq!(wide.panes[0].1.size.width, px(720.));
        assert_eq!(wide.panes[1].0, live);
        assert_eq!(wide.panes[1].1.size, size(px(237.), px(150.)));
        assert_eq!(wide.dividers[0].id, live);
    }
}
