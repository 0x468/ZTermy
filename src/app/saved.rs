mod access;
mod catalog;
mod drag;
mod hosts;
mod list;
mod menu;
mod open;
mod rows;
mod sidebar;
#[cfg(test)]
mod tests;
mod toolbar;
mod view;

use std::path::{Path, PathBuf};
use std::rc::Rc;

use anyhow::{Context as _, Result, anyhow, ensure};
use gpui_kit::*;
use tokio::sync::oneshot;
use ztermy::ssh::profiles::{Change, Login, Revision};

use crate::app::form::Form;
use access::Access;
use catalog::{Directory, Records, Row};
pub(super) use hosts::{Hosts, OpenHost};
pub(super) use list::SavedList;

pub(super) fn data_directory() -> Result<PathBuf> {
    if let Some(directory) = std::env::var_os("ZTERMY_DATA_DIR") {
        let path = PathBuf::from(directory);
        ensure!(path.is_absolute(), "ZTERMY_DATA_DIR 需要绝对路径");
        return Ok(path);
    }
    Ok(
        PathBuf::from(std::env::var_os("LOCALAPPDATA").context("找不到 Windows 本地数据目录")?)
            .join("ztermy"),
    )
}

pub(super) struct SavedConnections {
    directory: Result<PathBuf, String>,
    entries: Rc<Directory>,
    revision: Revision,
    access: Rc<Access>,
    access_error: bool,
    pending: Option<oneshot::Receiver<()>>,
    busy: bool,
    error: Option<String>,
}

impl SavedConnections {
    pub fn new(directory: Result<PathBuf>) -> Self {
        Self {
            directory: directory.map_err(|error| error.to_string()),
            entries: Rc::default(),
            revision: Revision::default(),
            access: Rc::default(),
            access_error: false,
            pending: None,
            busy: false,
            error: None,
        }
    }

    pub fn directory(&self) -> Result<&Path> {
        self.directory
            .as_deref()
            .map_err(|message| anyhow!("{message}"))
    }

    fn error(&self) -> Option<String> {
        self.error.clone().or_else(|| {
            self.access_error
                .then(|| "无法更新置顶和最近使用，请检查 host-access.json".into())
        })
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if !self.busy {
            let mut revision = self.revision;
            self.run(
                move |dir| {
                    let entries = revision.reload(dir)?;
                    Ok((revision, entries))
                },
                cx,
            )
            .detach();
        }
    }

    pub fn account(&self, login: &Login) -> Option<&Login> {
        self.entries.iter().find(|entry| entry.same_account(login))
    }

    pub(super) fn groups(&self) -> Vec<String> {
        self.entries
            .all
            .rows
            .iter()
            .filter_map(|row| match row {
                Row::Group { name, .. } if !name.is_empty() => Some(name.clone()),
                _ => None,
            })
            .collect()
    }

    fn bookmark_matches(stored: &Login, login: &Login) -> bool {
        stored.endpoint == login.endpoint
            && stored.terminal == login.terminal
            && stored.auth == login.auth
            && stored.protected == login.protected
    }

    pub(in crate::app) fn bookmark_change(&self, login: &Login) -> Change {
        let Some(stored) = self.account(login) else {
            return Change::Save(login.clone());
        };
        if Self::bookmark_matches(stored, login) {
            return Change::Remove(stored.clone());
        }
        // A running session must not undo later changes in the host directory.
        Change::Edit {
            before: stored.clone(),
            after: Login {
                name: stored.name.clone(),
                group: stored.group.clone(),
                tags: stored.tags.clone(),
                endpoint: login.endpoint.clone(),
                terminal: login.terminal,
                auth: login.auth.clone(),
                protected: login.protected.clone(),
            },
        }
    }

    pub fn has_current_credentials(&self, login: &Login) -> bool {
        self.account(login)
            .is_some_and(|stored| stored.auth == login.auth && stored.protected == login.protected)
    }

    // A manual login can have a newer password than the saved account.
    pub fn retry_login(&self, login: &Login) -> Login {
        let mut retry = login.clone();
        if !self.has_current_credentials(login) {
            retry.protected = None;
        }
        retry
    }

    fn replace(&mut self, records: Option<Records>, result: Result<Access>) -> bool {
        self.access_error = result.is_err();
        let mut reorder = false;
        match result {
            Ok(access) if *self.access != access => {
                reorder = self.access.pinned != access.pinned;
                self.access = Rc::new(access);
            }
            Ok(_) => {}
            // The next refresh must retry pruning removed accounts after a failed write.
            Err(_) => self.revision = Revision::default(),
        }
        if let Some(records) = records
            && self.entries[..] != records.entries
        {
            self.entries = Rc::new(Directory::new(records.into(), &self.access));
        } else if reorder {
            self.entries = Rc::new(self.entries.reorder(&self.access));
        }
        !self.access_error
    }

    fn write(
        &mut self,
        operation: impl FnOnce(&Path) -> Result<Vec<Login>> + Send + 'static,
        cx: &mut Context<Self>,
    ) -> Task<bool> {
        self.run(
            move |dir| Ok((Revision::default(), Some(operation(dir)?))),
            cx,
        )
    }

    fn run(
        &mut self,
        operation: impl FnOnce(&Path) -> Result<(Revision, Option<Vec<Login>>)> + Send + 'static,
        cx: &mut Context<Self>,
    ) -> Task<bool> {
        self.busy = true;
        self.error = None;
        cx.notify();
        self.enqueue(
            move |directory| {
                let (revision, entries) = operation(directory)?;
                let access = Access::load(directory, entries.as_deref());
                Ok((revision, entries.map(Records::from), access))
            },
            |model, result| {
                model.busy = false;
                match result {
                    Ok((revision, entries, access)) => {
                        model.revision = revision;
                        model.replace(entries, access);
                        true
                    }
                    Err(error) => {
                        model.error = Some(error.to_string());
                        false
                    }
                }
            },
            cx,
        )
    }

    // Keep visits, pin actions and directory refreshes in order across all windows.
    fn enqueue<T: Send + 'static>(
        &mut self,
        operation: impl FnOnce(&Path) -> Result<T> + Send + 'static,
        apply: impl FnOnce(&mut Self, Result<T>) -> bool + 'static,
        cx: &mut Context<Self>,
    ) -> Task<bool> {
        let (done, wait) = oneshot::channel();
        let previous = self.pending.replace(wait);
        let directory = self.directory.clone();
        let worker = cx.background_executor().spawn(async move {
            if let Some(previous) = previous {
                let _ = previous.await;
            }
            operation(&directory.map_err(anyhow::Error::msg)?)
        });
        cx.spawn(async move |model, cx| {
            let result = worker.await;
            let success = model.update(cx, |model, cx| {
                let success = apply(model, result);
                cx.notify();
                success
            });
            let _ = done.send(());
            success.unwrap_or(false)
        })
    }
}

pub(super) struct SavedEdit {
    original: Login,
    pub(super) draft: Form,
}

impl SavedEdit {
    pub fn secret_label(&self, form: &Form, cx: &App) -> Option<&'static str> {
        let old = &self.original;
        old.protected.as_ref()?;
        let (endpoint, auth) = form.identity(old.needs_input(), cx).ok()?;
        if endpoint != old.endpoint || auth != old.auth {
            return None;
        }
        match (form.key_auth, old.needs_input()) {
            (false, _) => Some("密码 · 已保存"),
            (true, true) => Some("口令 · 已保存"),
            (true, false) => None,
        }
    }
}

pub(super) enum SavedView {
    List,
    Open(Login),
    Edit(Box<SavedEdit>),
}
