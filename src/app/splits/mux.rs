use std::collections::HashMap;

use gpui_kit::{Axis, EntityId};
use ztermy::ssh::mux::layout::{Axis as MuxAxis, Cell, Layout};

use super::{SavedTree, Splits};

impl Splits {
    pub(in crate::app) fn from_mux(layout: &Layout, ids: &HashMap<u32, EntityId>) -> Self {
        tree(layout).restore(|id| ids[&id])
    }
}

fn tree(layout: &Layout) -> SavedTree<u32> {
    match layout.cell() {
        Cell::Pane(id) => SavedTree::Leaf(*id),
        Cell::Split(axis, children) => group(*axis, children).0,
    }
}

// A tmux split may contain an entire row or column. Build a balanced binary
// tree, counting the interior borders when weighing each half.
fn group(axis: MuxAxis, children: &[Layout]) -> (SavedTree<u32>, u16) {
    if let [child] = children {
        return (tree(child), child.span(axis));
    }
    let (left, right) = children.split_at(children.len() / 2);
    let (a, first) = group(axis, left);
    let (b, second) = group(axis, right);
    let split = SavedTree::Split {
        axis: match axis {
            MuxAxis::Columns => Axis::Horizontal,
            MuxAxis::Rows => Axis::Vertical,
        },
        ratio: f32::from(first) / f32::from(first + second),
        children: Box::new([a, b]),
    };
    (split, first + 1 + second)
}

#[cfg(test)]
mod tests {
    use gpui_kit::{Bounds, point, px, size};

    use super::*;

    #[test]
    fn three_columns_keep_the_stacked_middle_in_place_and_resizable() {
        let remote =
            "5eeb,160x40,0,0{38x40,0,0,0,70x40,39,0[70x27,39,0,2,70x12,39,28,3],50x40,110,0,1}"
                .parse()
                .unwrap();
        let [a, b, c, d] = [1, 2, 3, 4].map(EntityId::from);
        let mut splits =
            Splits::from_mux(&remote, &HashMap::from([(0, a), (2, b), (3, c), (1, d)]));
        let region = Bounds::new(point(px(0.), px(0.)), size(px(960.), px(396.)));
        let layout = splits.layout(region);
        assert_eq!(
            layout.panes.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
            [a, b, c, d]
        );
        assert_eq!(layout.panes[0].1.size, size(px(228.), px(396.)));
        assert_eq!(layout.panes[1].1.size, size(px(420.), px(270.)));
        assert_eq!(layout.panes[2].1.origin, point(px(234.), px(276.)));
        assert_eq!(layout.panes[3].1.size, size(px(300.), px(396.)));
        splits.resize(c, 0.5);
        let changed = splits.layout(region);
        assert_eq!(changed.panes[1].1.size, size(px(420.), px(195.)));
        assert_eq!(changed.panes[3], layout.panes[3]);
    }
}
