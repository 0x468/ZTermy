mod hosts;
mod list;
mod open;
mod rows;
#[cfg(test)]
mod tests;
mod view;

use std::path::{Path, PathBuf};
use std::rc::Rc;

use anyhow::{Context as _, Result, anyhow, ensure};
use gpui_kit::*;
use ztermy::ssh::profiles::{self, Change, Login};

use crate::app::form::Form;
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
    entries: Rc<[Login]>,
    busy: bool,
    error: Option<String>,
}

impl SavedConnections {
    pub fn new(directory: Result<PathBuf>) -> Self {
        Self {
            directory: directory.map_err(|error| error.to_string()),
            entries: Rc::default(),
            busy: false,
            error: None,
        }
    }

    pub fn directory(&self) -> Result<&Path> {
        self.directory
            .as_deref()
            .map_err(|message| anyhow!("{message}"))
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if !self.busy {
            self.run(None, cx).detach();
        }
    }

    fn run(&mut self, change: Option<Change>, cx: &mut Context<Self>) -> Task<bool> {
        self.busy = true;
        self.error = None;
        cx.notify();
        let directory = self.directory.clone();
        let worker = cx.background_executor().spawn(async move {
            let directory = directory.map_err(anyhow::Error::msg)?;
            match change {
                Some(change) => profiles::write(&directory, change),
                None => profiles::load(&directory),
            }
        });
        cx.spawn(async move |model, cx| {
            let result = worker.await;
            let success = result.is_ok();
            let _ = model.update(cx, |model, cx| {
                model.busy = false;
                match result {
                    Ok(entries) if model.entries.as_ref() != entries => {
                        model.entries = entries.into()
                    }
                    Ok(_) => {}
                    Err(error) => model.error = Some(error.to_string()),
                }
                cx.notify();
            });
            success
        })
    }
}

pub(super) struct SavedEdit {
    original: Login,
    pub(super) draft: Form,
    pub ask_passphrase: bool,
}

pub(super) enum SavedView {
    List(Option<Login>),
    Open(Login),
    Edit(SavedEdit),
}
