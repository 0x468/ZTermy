use std::{
    fs::{self, File},
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

use anyhow::Result;
use gpui_kit::*;
use tokio::runtime::Handle;
use winsafe::co;

use super::{
    PanelLayout, Workspace, handoff, history, preferences, saved,
    settings::{self, Preferences, Startup},
    theme,
};

pub(super) struct Launch {
    directory: Result<PathBuf>,
    preferences: Result<Preferences>,
    panels: Result<PanelLayout>,
    lease: Result<File, &'static str>,
    frames: Result<Vec<history::Frame>>,
    placement: Result<Option<history::Placement>>,
}

// A second process can still open an independent workspace. Only the owner
// reads and replaces the shared snapshot, including after a forced exit.
fn acquire(directory: &Path) -> std::io::Result<File> {
    fs::create_dir_all(directory)?;
    File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .custom_flags(co::FILE_FLAG::DELETE_ON_CLOSE.raw())
        .open(directory.join("workspace.lock"))
}

impl Launch {
    pub(super) fn load() -> Self {
        let directory = saved::data_directory();
        let path = directory.as_deref().ok();
        let preferences = settings::load(path);
        let panels = path
            .map(PanelLayout::load)
            .transpose()
            .map(Option::unwrap_or_default);
        let lease = path.ok_or("找不到数据目录").and_then(|path| {
            acquire(path).map_err(|error| {
                if error.raw_os_error() == Some(co::ERROR::SHARING_VIOLATION.raw() as i32) {
                    "另一实例正在管理工作区记录"
                } else {
                    "无法保存工作区，请检查数据目录"
                }
            })
        });
        let enabled = preferences
            .as_ref()
            .is_ok_and(|prefs| prefs.startup != Startup::Off);
        let frames = match path {
            Some(path) if enabled && lease.is_ok() => history::load(path),
            _ => Ok(vec![]),
        };
        let first = frames.as_deref().unwrap_or_default().first();
        let placement = match (first, path) {
            (Some(frame), _) => Ok(Some(frame.placement)),
            (None, Some(path)) if lease.is_ok() => preferences::read(path, history::WINDOW_FILE),
            _ => Ok(None),
        };
        Self {
            directory,
            preferences,
            panels,
            lease,
            frames,
            placement,
        }
    }

    pub(super) fn options(&self, cx: &App) -> WindowOptions {
        match self.placement {
            Ok(Some(placement)) => placement.options(cx),
            _ => {
                handoff::window_options(WindowBounds::centered(None, size(px(940.), px(640.)), cx))
            }
        }
    }

    pub(super) fn open(
        self,
        runtime: Handle,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Workspace> {
        settings::restore(self.preferences, window, cx);
        handoff::prepare_window(window, cx);
        let mode = settings::preferences(cx).startup;
        if self.placement.is_err() {
            window.defer(cx, |window, cx| {
                theme::warn::<history::Placement>("无法读取窗口位置", window, cx)
            });
        }
        if self.panels.is_err() {
            window.defer(cx, |window, cx| {
                theme::warn::<PanelLayout>("读取默认布局失败", window, cx)
            });
        }
        if self.frames.is_err() {
            window.defer(cx, |window, cx| {
                theme::warn::<Workspace>("无法读取工作区记录", window, cx)
            });
        }
        match self.lease {
            Ok(lease) => history::install(
                lease,
                self.directory.as_deref().unwrap(),
                mode,
                self.frames.unwrap_or_default(),
                cx,
            ),
            Err(reason) if mode != Startup::Off => window.defer(cx, move |window, cx| {
                theme::warn::<Launch>(reason, window, cx)
            }),
            Err(_) => {}
        }
        cx.new(|cx| {
            Workspace::new(
                runtime,
                self.directory,
                self.panels.unwrap_or_default(),
                window,
                cx,
            )
        })
    }
}
