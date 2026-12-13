use std::collections::{BTreeMap, HashMap, HashSet};

use ztermy::ssh::profiles::Login;

use super::access::Access;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(in crate::app) enum Scope {
    #[default]
    All,
    Pinned,
    Recent,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Row {
    Group { name: String, count: usize },
    Host(usize),
}

pub(super) struct Catalog {
    pub(super) rows: Vec<Row>,
    pub(super) matches: usize,
    pub(super) total: usize,
    pub(super) filtered: bool,
}

impl Catalog {
    pub(super) fn new(
        entries: &[Login],
        query: &str,
        collapsed: &HashSet<String>,
        scope: Scope,
        access: &Access,
    ) -> Self {
        let query = query.trim();
        let filtered = scope != Scope::All || !query.is_empty();
        let hosts = ordered_hosts(entries, scope, access);
        let total = hosts.len();
        let rows = if !query.is_empty() {
            search(entries, hosts, query)
        } else if filtered || entries.iter().all(|entry| entry.group.is_empty()) {
            hosts.into_iter().map(Row::Host).collect()
        } else {
            grouped_rows(entries, hosts, collapsed)
        };
        Self {
            matches: if filtered { rows.len() } else { entries.len() },
            rows,
            total,
            filtered,
        }
    }
}

fn ordered_hosts(entries: &[Login], scope: Scope, access: &Access) -> Vec<usize> {
    let indices = 0..entries.len();
    let pinned = |&index: &usize| access.pinned.contains(&entries[index].endpoint);
    match scope {
        Scope::All if !access.pinned.is_empty() => {
            let mut hosts = Vec::with_capacity(entries.len());
            hosts.extend(indices.clone().filter(pinned));
            hosts.extend(indices.filter(|index| !pinned(index)));
            hosts
        }
        Scope::All => indices.collect(),
        Scope::Pinned => indices.filter(pinned).collect(),
        Scope::Recent => {
            // Index only the bounded history, borrowing its endpoints.
            let mut recent: HashMap<_, _> = access.recent.iter().map(|key| (key, None)).collect();
            for (index, entry) in entries.iter().enumerate() {
                if let Some(slot) = recent.get_mut(&entry.endpoint) {
                    *slot = Some(index);
                }
            }
            access.recent.iter().filter_map(|key| recent[key]).collect()
        }
    }
}

fn grouped_rows(entries: &[Login], hosts: Vec<usize>, collapsed: &HashSet<String>) -> Vec<Row> {
    let mut groups: BTreeMap<_, Vec<usize>> = BTreeMap::new();
    for index in hosts {
        let name = entries[index].group.as_str();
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

fn search(entries: &[Login], hosts: Vec<usize>, query: &str) -> Vec<Row> {
    let terms: Vec<_> = query
        .split_whitespace()
        .map(|s| (s, s.to_lowercase()))
        .collect();
    let mut rows = Vec::new();
    let mut full_matches = 0;
    for index in hosts {
        let login = &entries[index];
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
