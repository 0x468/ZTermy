use std::cmp::Ordering;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Column {
    #[default]
    Name,
    Modified,
    Size,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Order {
    pub column: Column,
    pub descending: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Key<'a> {
    pub name: &'a [u8],
    pub directory: bool,
    pub size: Option<u64>,
    pub modified: Option<u64>,
}

impl Order {
    fn toggle(&mut self, column: Column) {
        self.descending = if self.column == column {
            !self.descending
        } else {
            column != Column::Name
        };
        self.column = column;
    }

    pub(super) fn compare(self, a: Key<'_>, b: Key<'_>) -> Ordering {
        let directed = |order: Ordering| {
            if self.descending {
                order.reverse()
            } else {
                order
            }
        };
        let known_first = |left: Option<u64>, right: Option<u64>| match (left, right) {
            (Some(x), Some(y)) => directed(x.cmp(&y)),
            _ => right.cmp(&left),
        };
        b.directory
            .cmp(&a.directory)
            .then_with(|| match self.column {
                Column::Name => directed(a.name.cmp(b.name)),
                Column::Modified => known_first(a.modified, b.modified),
                Column::Size => known_first(a.size, b.size),
            })
            .then_with(|| a.name.cmp(b.name))
    }

    pub fn apply<T>(self, entries: &mut [T], key: fn(&T) -> Key<'_>) {
        entries.sort_unstable_by(|a, b| self.compare(key(a), key(b)));
    }

    pub fn reorder<T>(
        &mut self,
        column: Column,
        entries: &mut [T],
        key: fn(&T) -> Key<'_>,
        selected: Option<usize>,
    ) -> Option<usize> {
        let name = selected.map(|i| key(&entries[i]).name.to_owned());
        self.toggle(column);
        self.apply(entries, key);
        name.and_then(|name| entries.iter().position(|e| key(e).name == name))
    }
}
