use std::collections::{BTreeSet, HashMap};

use gpui_kit::Modifiers;

pub(super) struct SavedMarks<K> {
    kinds: HashMap<Vec<u8>, K>,
    anchor: Option<Vec<u8>>,
}

// None follows the ordinary row cursor. An empty set is an explicit deselection:
// Enter must not accidentally transfer the focused file in that state.
#[derive(Default)]
pub(super) struct Marks {
    rows: Option<BTreeSet<usize>>,
    anchor: Option<usize>,
}

impl Marks {
    pub fn active(&self) -> bool {
        self.rows.is_some()
    }

    pub fn len(&self) -> usize {
        self.rows.as_ref().map_or(0, BTreeSet::len)
    }

    pub fn contains(&self, index: usize) -> bool {
        self.rows.as_ref().is_some_and(|rows| rows.contains(&index))
    }

    pub fn indices(&self) -> impl Iterator<Item = usize> + '_ {
        self.rows.iter().flatten().copied()
    }

    pub fn selected(&self, cursor: Option<usize>) -> impl Iterator<Item = usize> + '_ {
        self.indices().chain(cursor.filter(|_| !self.active()))
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn replace(&mut self, indices: impl IntoIterator<Item = usize>, focus: Option<usize>) {
        self.rows = Some(indices.into_iter().collect());
        self.anchor = focus;
    }

    pub fn save<'a, K>(&self, entry: impl Fn(usize) -> (&'a [u8], K)) -> Option<SavedMarks<K>> {
        self.active().then(|| SavedMarks {
            kinds: self
                .indices()
                .map(|i| {
                    let (name, kind) = entry(i);
                    (name.to_vec(), kind)
                })
                .collect(),
            anchor: self.anchor.map(|i| entry(i).0.to_vec()),
        })
    }

    pub fn restore<'a, K: PartialEq>(
        &mut self,
        saved: Option<SavedMarks<K>>,
        entries: impl Iterator<Item = (&'a [u8], K)>,
        focus: &mut Option<usize>,
    ) {
        let Some(saved) = saved else {
            self.clear();
            return;
        };
        let mut anchor = None;
        let indices = entries.enumerate().filter_map(|(i, (name, kind))| {
            if saved.anchor.as_deref() == Some(name) {
                anchor = Some(i);
            }
            // A file replaced by a directory must never expand the next transfer.
            (saved.kinds.get(name) == Some(&kind)).then_some(i)
        });
        self.rows = Some(indices.collect());
        self.anchor = anchor;
        if focus.is_none() {
            *focus = self.indices().next();
        }
    }

    pub fn click(
        &mut self,
        index: usize,
        previous: Option<usize>,
        modifiers: Modifiers,
        eligible: impl Fn(usize) -> bool,
    ) {
        if modifiers.shift {
            let anchor = *self.anchor.get_or_insert(previous.unwrap_or(index));
            let range = anchor.min(index)..=anchor.max(index);
            let rows = self.rows.get_or_insert_default();
            if !modifiers.control {
                rows.clear();
            }
            rows.extend(range.filter(|&i| eligible(i)));
        } else if modifiers.control {
            let rows = self
                .rows
                .get_or_insert_with(|| previous.into_iter().filter(|&i| eligible(i)).collect());
            if eligible(index) && !rows.remove(&index) {
                rows.insert(index);
            }
            self.anchor = Some(index);
        } else {
            self.clear();
        }
    }

    pub fn retain_visible(&mut self, visible: impl Fn(usize) -> bool) {
        if let Some(rows) = &mut self.rows {
            rows.retain(|&i| visible(i));
            self.anchor = self.anchor.filter(|&i| visible(i));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extending_after_sort_uses_the_original_anchor_instead_of_the_last_focus() {
        let mut marks = Marks::default();
        let names = [b"a", b"b", b"c", b"d"];
        marks.click(3, Some(1), Modifiers::shift(), |_| true);
        let saved = marks.save(|i| (names[i].as_slice(), true));
        let mut focus = Some(0);
        marks.restore(
            saved,
            names.iter().rev().map(|n| (n.as_slice(), true)),
            &mut focus,
        );
        marks.click(1, focus, Modifiers::shift(), |_| true);
        assert_eq!(marks.indices().collect::<Vec<_>>(), [1, 2]);
    }

    #[test]
    fn shrinking_a_range_never_selects_filtered_entries_or_reuses_deselected_focus() {
        let mut marks = Marks::default();
        let visible = |i| i != 3;
        let shift = Modifiers::shift();
        marks.click(1, Some(5), shift, visible);
        assert_eq!(marks.indices().collect::<Vec<_>>(), [1, 2, 4, 5]);
        marks.click(4, Some(1), shift, visible);
        assert_eq!(marks.indices().collect::<Vec<_>>(), [4, 5]);
        marks.click(5, Some(4), Modifiers::control(), visible);
        marks.retain_visible(|i| i != 4);
        assert!(marks.active() && marks.len() == 0);
        assert_eq!(marks.selected(Some(4)).next(), None);
        marks.click(6, Some(5), Modifiers::control(), visible);
        assert_eq!(marks.indices().collect::<Vec<_>>(), [6]);
    }
}
