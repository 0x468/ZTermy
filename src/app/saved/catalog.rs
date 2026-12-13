use std::collections::{BTreeMap, HashSet};

use ztermy::ssh::profiles::Login;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Row {
    Group { name: String, count: usize },
    Host(usize),
}

pub(super) struct Catalog {
    pub(super) rows: Vec<Row>,
    pub(super) matches: usize,
    pub(super) filtered: bool,
}

impl Catalog {
    pub(super) fn new(entries: &[Login], query: &str, collapsed: &HashSet<String>) -> Self {
        if !query.trim().is_empty() {
            let rows = search(entries, query);
            return Self {
                matches: rows.len(),
                rows,
                filtered: true,
            };
        }
        let rows = if entries.iter().all(|entry| entry.group.is_empty()) {
            (0..entries.len()).map(Row::Host).collect()
        } else {
            grouped_rows(entries, collapsed)
        };
        Self {
            rows,
            matches: entries.len(),
            filtered: false,
        }
    }
}

fn grouped_rows(entries: &[Login], collapsed: &HashSet<String>) -> Vec<Row> {
    let mut groups: BTreeMap<_, Vec<usize>> = BTreeMap::new();
    for (index, entry) in entries.iter().enumerate() {
        let name = entry.group.as_str();
        // Put ungrouped hosts last, preserving catalog order within each group.
        groups
            .entry((name.is_empty(), name))
            .or_default()
            .push(index);
    }
    let mut rows = Vec::with_capacity(entries.len() + groups.len());
    for ((_, name), hosts) in groups {
        rows.push(Row::Group {
            name: name.to_owned(),
            count: hosts.len(),
        });
        if !collapsed.contains(name) {
            rows.extend(hosts.into_iter().map(Row::Host));
        }
    }
    rows
}

fn search(entries: &[Login], query: &str) -> Vec<Row> {
    let terms: Vec<_> = query
        .split_whitespace()
        .map(|s| (s, s.to_lowercase()))
        .collect();
    let mut rows = Vec::new();
    let mut full_matches = 0;
    for (index, login) in entries.iter().enumerate() {
        let endpoint = &login.endpoint;
        let address = format!("{}@{}", endpoint.user, endpoint.authority()).to_lowercase();
        let name = login.name.to_lowercase();
        let group = login.group.to_lowercase();
        let group = if group.is_empty() {
            "未分组"
        } else {
            &group
        };
        let tags = login.tags.iter().map(|tag| tag.to_lowercase());
        if !terms.iter().all(|(_, term)| match term.strip_prefix('#') {
            Some("") => !login.tags.is_empty(),
            Some(tag) => tags.clone().any(|value| value == tag),
            None => {
                address.contains(term)
                    || name.contains(term)
                    || group.contains(term)
                    || tags.clone().any(|tag| tag.contains(term))
            }
        }) {
            continue;
        }
        // Enter opens the first row. A tag or alias must not shadow a complete login.
        if let Some((raw, _)) = terms.iter().find(|(_, term)| {
            address == *term || address.strip_suffix(":22") == Some(term.as_str())
        }) {
            let position = if raw.starts_with(&endpoint.user) {
                0
            } else {
                full_matches
            };
            rows.insert(position, Row::Host(index));
            full_matches += 1;
        } else {
            rows.push(Row::Host(index));
        }
    }
    rows
}

#[cfg(test)]
mod tests;
