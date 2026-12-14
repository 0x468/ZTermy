use std::{
    collections::{BTreeMap, HashMap, HashSet},
    rc::Rc,
};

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

#[derive(Default)]
pub(super) struct Catalog {
    pub(super) rows: Vec<Row>,
    pub(super) matches: usize,
    pub(super) total: usize,
    pub(super) filtered: bool,
}

// Prepare the search text and tag menu off the UI thread, once per changed file.
#[derive(Default)]
pub(super) struct Records {
    pub(super) entries: Vec<Login>,
    keys: Vec<SearchKey>,
    tags: BTreeMap<String, String>,
}

impl From<Vec<Login>> for Records {
    fn from(entries: Vec<Login>) -> Self {
        let mut tags = BTreeMap::new();
        let keys = entries
            .iter()
            .map(|entry| SearchKey::new(entry, &mut tags))
            .collect();
        Self {
            entries,
            keys,
            tags,
        }
    }
}

// The same directory is displayed by every login page and host dock.
#[derive(Default)]
pub(super) struct Directory {
    records: Rc<Records>,
    pub(super) all: Rc<Catalog>,
    order: Vec<usize>,
    pinned: usize,
}

impl std::ops::Deref for Directory {
    type Target = [Login];

    fn deref(&self) -> &Self::Target {
        &self.records.entries
    }
}

impl Directory {
    pub(super) fn reorder(&self, access: &Access) -> Self {
        Self::new(self.records.clone(), access)
    }

    pub(super) fn tags(&self) -> &BTreeMap<String, String> {
        &self.records.tags
    }

    pub(super) fn new(records: Rc<Records>, access: &Access) -> Self {
        let entries = &records.entries;
        let indices = 0..entries.len();
        let pinned = |&i: &usize| access.pinned.contains(&entries[i].endpoint);
        let mut order = Vec::with_capacity(entries.len());
        if !access.pinned.is_empty() {
            order.extend(indices.clone().filter(pinned));
        }
        let count = order.len();
        if count == 0 {
            order.extend(indices);
        } else {
            order.extend(indices.filter(|i| !pinned(i)));
        }
        let rows = grouped_rows(entries, &order);
        Self {
            all: Rc::new(Catalog {
                rows,
                matches: entries.len(),
                total: entries.len(),
                filtered: false,
            }),
            records,
            order,
            pinned: count,
        }
    }

    pub(super) fn view(
        &self,
        query: &str,
        collapsed: &HashSet<String>,
        scope: Scope,
        access: &Access,
    ) -> Rc<Catalog> {
        let query = query.trim();
        if scope == Scope::All && query.is_empty() {
            if collapsed.is_empty() {
                return self.all.clone();
            }
            let mut rows = Vec::new();
            let mut visible = true;
            for row in &self.all.rows {
                if let Row::Group { name, .. } = row {
                    visible = !collapsed.contains(name);
                } else if !visible {
                    continue;
                }
                rows.push(row.clone());
            }
            return Rc::new(Catalog { rows, ..*self.all });
        }
        let recent;
        let hosts = match scope {
            Scope::All => &self.order[..],
            Scope::Pinned => &self.order[..self.pinned],
            Scope::Recent => {
                recent = self.recent_hosts(access);
                &recent
            }
        };
        let rows = self.search(hosts, query, Row::Host);
        Rc::new(Catalog {
            matches: rows.len(),
            rows,
            total: hosts.len(),
            filtered: true,
        })
    }

    fn recent_hosts(&self, access: &Access) -> Vec<usize> {
        let mut recent: HashMap<_, _> = access.recent.iter().map(|key| (key, None)).collect();
        for (i, entry) in self.iter().enumerate() {
            if let Some(slot) = recent.get_mut(&entry.endpoint) {
                *slot = Some(i);
            }
        }
        access.recent.iter().filter_map(|key| recent[key]).collect()
    }

    pub(super) fn quick_order(&self, access: &Access) -> Vec<usize> {
        if access.recent.is_empty() {
            return self.order.clone();
        }
        let (pinned, rest) = self.order.split_at(self.pinned);
        let recent = self.recent_hosts(access);
        let mut seen = vec![false; self.len()];
        let mut order = Vec::with_capacity(self.len());
        for &i in pinned.iter().chain(&recent).chain(rest) {
            if !seen[i] {
                order.push(i);
                seen[i] = true;
            }
        }
        order
    }

    pub(super) fn quick_matches(&self, order: &[usize], query: &str) -> Vec<usize> {
        self.search(order, query.trim(), |index| index)
    }

    fn search<T>(&self, hosts: &[usize], query: &str, row: impl Fn(usize) -> T) -> Vec<T> {
        if query.is_empty() {
            return hosts.iter().copied().map(row).collect();
        }
        let terms: Vec<_> = query
            .split_whitespace()
            .map(|s| (s, s.to_lowercase()))
            .collect();
        let mut rows = Vec::new();
        let mut full_matches = 0;
        for &index in hosts {
            let key = &self.records.keys[index];
            if !terms.iter().all(|(_, term)| key.matches(term)) {
                continue;
            }
            // Enter opens the first row. A tag or alias must not shadow a complete login.
            let address = &key.text[..key.address_end];
            if let Some((raw, _)) = terms.iter().find(|(_, term)| {
                address == *term || address.strip_suffix(":22") == Some(term.as_str())
            }) {
                let position = if raw.starts_with(&self[index].endpoint.user) {
                    0
                } else {
                    full_matches
                };
                rows.insert(position, row(index));
                full_matches += 1;
            } else {
                rows.push(row(index));
            }
        }
        rows
    }
}

fn grouped_rows(entries: &[Login], order: &[usize]) -> Vec<Row> {
    if entries.iter().all(|entry| entry.group.is_empty()) {
        return order.iter().copied().map(Row::Host).collect();
    }
    let mut groups: BTreeMap<_, Vec<usize>> = BTreeMap::new();
    for &index in order {
        let name = entries[index].group.as_str();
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
        rows.extend(hosts.into_iter().map(Row::Host));
    }
    rows
}

// A query term contains no whitespace, so it cannot match across fields.
struct SearchKey {
    text: Box<str>,
    address_end: usize,
    tags_start: usize,
}

impl SearchKey {
    fn new(login: &Login, tags: &mut BTreeMap<String, String>) -> Self {
        let group = if login.group.is_empty() {
            "未分组"
        } else {
            &login.group
        };
        let endpoint = &login.endpoint;
        let mut text = format!("{}@{}", endpoint.user, endpoint.authority()).to_lowercase();
        let address_end = text.len();
        text.push('\n');
        text.push_str(&login.name.to_lowercase());
        text.push('\n');
        text.push_str(&group.to_lowercase());
        let tags_start = text.len();
        for tag in &login.tags {
            text.push('\n');
            let key = tag.to_lowercase();
            text.push_str(&key);
            tags.entry(key).or_insert_with(|| tag.clone());
        }
        Self {
            text: text.into_boxed_str(),
            address_end,
            tags_start,
        }
    }

    fn matches(&self, term: &str) -> bool {
        match term.strip_prefix('#') {
            Some("") => self.tags_start < self.text.len(),
            Some(tag) => self.text[self.tags_start..].split('\n').any(|v| v == tag),
            None => self.text.contains(term),
        }
    }
}

#[cfg(test)]
mod tests;
