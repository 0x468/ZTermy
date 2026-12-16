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

pub(super) fn compare_names(left: &[u8], right: &[u8]) -> Ordering {
    fn lower(name: &[u8]) -> impl Iterator<Item = char> {
        name.utf8_chunks().flat_map(|chunk| {
            chunk
                .valid()
                .chars()
                .flat_map(char::to_lowercase)
                .chain((!chunk.invalid().is_empty()).then_some(char::REPLACEMENT_CHARACTER))
        })
    }

    let order = if left.is_ascii() && right.is_ascii() {
        left.iter()
            .map(u8::to_ascii_lowercase)
            .cmp(right.iter().map(u8::to_ascii_lowercase))
    } else {
        lower(left).cmp(lower(right))
    };
    // Distinct server names may share the same lowercase or lossy display text.
    order.then_with(|| left.cmp(right))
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
        let names = || compare_names(a.name, b.name);
        b.directory
            .cmp(&a.directory)
            .then_with(|| match self.column {
                Column::Name => directed(names()),
                Column::Modified => known_first(a.modified, b.modified).then_with(names),
                Column::Size => known_first(a.size, b.size).then_with(names),
            })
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

#[cfg(test)]
mod tests {
    use super::compare_names;

    #[test]
    fn case_variants_sort_together_without_merging_distinct_remote_names() {
        let mut names = [
            b"Build".as_slice(),
            b"alpha",
            b"ALPHA",
            b"beta-\xff",
            b"beta-\xfe",
            "Été".as_bytes(),
            "école".as_bytes(),
        ];
        names.sort_unstable_by(|a, b| compare_names(a, b));
        assert_eq!(
            names,
            [
                b"ALPHA".as_slice(),
                b"alpha",
                b"beta-\xfe",
                b"beta-\xff",
                b"Build",
                "école".as_bytes(),
                "Été".as_bytes(),
            ]
        );
    }
}
