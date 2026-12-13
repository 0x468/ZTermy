use std::{collections::HashSet, path::Path, rc::Rc};

use anyhow::Result;
use gpui_kit::Context;
use serde::{Deserialize, Serialize};
use ztermy::ssh::{
    Endpoint,
    profiles::{self, Login},
};

use super::SavedConnections;
use crate::app::preferences;

const FILE: &str = "host-access.json";
const RECENT_LIMIT: usize = 12;

#[derive(Default, Deserialize, Serialize, PartialEq)]
pub(super) struct Access {
    pub(super) pinned: HashSet<Endpoint>,
    pub(super) recent: Vec<Endpoint>,
}

pub(super) enum Update {
    Pin(Endpoint, bool),
    Visit(Endpoint),
    ClearRecent,
}

impl Access {
    fn apply(&mut self, update: Update) -> bool {
        match update {
            Update::Pin(account, true) => self.pinned.insert(account),
            Update::Pin(account, false) => self.pinned.remove(&account),
            Update::Visit(account) => {
                if self.recent.first() == Some(&account) {
                    return false;
                }
                self.recent.retain(|item| item != &account);
                self.recent.insert(0, account);
                true
            }
            Update::ClearRecent => !std::mem::take(&mut self.recent).is_empty(),
        }
    }

    fn retain(&mut self, entries: &[Login]) -> bool {
        let count = self.pinned.len() + self.recent.len();
        if count == 0 {
            return false;
        }
        let accounts: HashSet<_> = entries.iter().map(|entry| &entry.endpoint).collect();
        self.pinned.retain(|key| accounts.contains(key));
        self.recent.retain(|key| accounts.contains(key));
        count != self.pinned.len() + self.recent.len()
    }

    pub(super) fn load(directory: &Path, entries: &[Login]) -> Result<Self> {
        let mut access: Self = preferences::read(directory, FILE)?;
        if access.retain(entries) {
            // Only prune after rechecking both files under the cross-process lock.
            return Self::write(directory, None);
        }
        Ok(access)
    }

    fn write(directory: &Path, update: Option<Update>) -> Result<Self> {
        let _lock = profiles::lock(directory)?;
        let mut access: Self = preferences::read(directory, FILE)?;
        let adds_account = matches!(update, Some(Update::Pin(_, true) | Update::Visit(_)));
        let changed = match update {
            Some(update) => access.apply(update),
            None => access.retain(&profiles::load(directory)?),
        };
        if changed {
            if adds_account {
                // A login may complete after another process removed the account.
                access.retain(&profiles::load(directory)?);
                access.recent.truncate(RECENT_LIMIT);
            }
            preferences::write(directory, FILE, &access)?;
        }
        Ok(access)
    }
}

impl SavedConnections {
    pub(in crate::app) fn visited(&mut self, login: &Login, cx: &mut Context<Self>) {
        if let Some(stored) = self.account(login) {
            self.update_access(Update::Visit(stored.endpoint.clone()), cx);
        }
    }

    pub(super) fn update_access(&mut self, update: Update, cx: &mut Context<Self>) {
        self.enqueue(
            move |directory| Access::write(directory, Some(update)),
            Self::set_access,
            cx,
        )
        .detach();
    }

    pub(super) fn set_access(&mut self, result: Result<Access>) -> bool {
        self.access_error = result.is_err();
        if let Ok(access) = result
            && *self.access != access
        {
            self.access = Rc::new(access);
        }
        !self.access_error
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::saved::tests::account;
    use profiles::Change;

    #[test]
    fn late_login_of_removed_host_cannot_evict_a_recent_host() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        let mut endpoints = Vec::new();
        for index in 0..=RECENT_LIMIT {
            let login = account(&index.to_string());
            profiles::write(dir, Change::Save(login.clone())).unwrap();
            endpoints.push(login.endpoint);
        }
        let mut history = Access::default();
        history.recent.extend(endpoints[1..].iter().cloned());
        preferences::write(dir, FILE, &history).unwrap();

        let visit = |key| Access::write(dir, Some(Update::Visit(key))).unwrap().recent;
        assert_eq!(visit(account("removed").endpoint), history.recent);
        assert_eq!(visit(endpoints[0].clone()), endpoints[..RECENT_LIMIT]);
        let again = visit(endpoints[1].clone());
        endpoints.swap(0, 1);
        assert_eq!(again, endpoints[..RECENT_LIMIT]);
    }
}
