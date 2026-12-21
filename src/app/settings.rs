mod controls;
mod editor;
mod family;
mod font;
mod panel;
mod preview;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use gpui_kit::{
    App, AppContext, Context, Entity, Global, ParentElement, SharedString, Styled, Task, Window,
    base::{ReduceMotionPreference, set_reduce_motion_preference},
    component::{
        dialog::DialogEntrance,
        menu::{PopupMenu, PopupMenuItem},
    },
    px, rems,
};
use serde::{Deserialize, Serialize};

use super::{OpenSettings, SavedConnections, Workspace, preferences as storage, theme};
pub(super) use editor::choose_editor;
pub(super) use font::FontSize;

const FILE: &str = "settings.json";

#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

const APPEARANCES: [(&str, Appearance); 3] = [
    ("跟随系统", Appearance::System),
    ("浅色", Appearance::Light),
    ("深色", Appearance::Dark),
];

#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Startup {
    #[default]
    Off,
    Ask,
    Restore,
}

#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Motion {
    #[default]
    System,
    On,
    Off,
}

impl Motion {
    fn apply(self, cx: &mut App) {
        let preference = match self {
            Self::System => ReduceMotionPreference::System,
            Self::On => ReduceMotionPreference::Allow,
            Self::Off => ReduceMotionPreference::Reduce,
        };
        set_reduce_motion_preference(preference, cx);
    }
}

#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum RightClick {
    #[default]
    CopyOrMenu,
    Menu,
    CopyOrPaste,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum ConflictPolicy {
    #[default]
    Ask,
    Overwrite,
    Skip,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Preferences {
    pub(super) appearance: Appearance,
    pub(super) startup: Startup,
    pub(super) motion: Motion,
    pub(super) follow_theme: bool,
    pub(super) font_family: Option<SharedString>,
    pub(super) font_size: FontSize,
    pub(super) right_click: RightClick,
    pub(super) clear_after_copy: bool,
    pub(super) copy_on_select: bool,
    pub(super) close_on_exit: bool,
    pub(super) close_last_tab: bool,
    pub(super) close_to_tray: bool,
    pub(super) always_on_top: bool,
    pub(super) keep_output: bool,
    pub(super) single_click: bool,
    pub(super) follow_directory: bool,
    pub(super) editor: Option<super::files::Program>,
    pub(super) custom_editor: Option<PathBuf>,
    pub(super) upload_conflict: ConflictPolicy,
    pub(super) download_conflict: ConflictPolicy,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            appearance: Appearance::System,
            startup: Startup::Off,
            motion: Motion::System,
            follow_theme: true,
            font_family: None,
            font_size: FontSize::DEFAULT,
            right_click: RightClick::default(),
            clear_after_copy: true,
            copy_on_select: false,
            close_on_exit: false,
            close_last_tab: false,
            close_to_tray: false,
            always_on_top: false,
            keep_output: true,
            single_click: false,
            follow_directory: false,
            editor: None,
            custom_editor: None,
            upload_conflict: ConflictPolicy::default(),
            download_conflict: ConflictPolicy::default(),
        }
    }
}

impl Global for Preferences {}

impl Preferences {
    fn set_conflict(&mut self, upload: bool, choice: ConflictPolicy) {
        if upload {
            self.upload_conflict = choice;
        } else {
            self.download_conflict = choice;
        }
    }
}

#[derive(Default)]
struct PendingSave(Option<Task<()>>);

impl Global for PendingSave {}

pub(super) fn init(cx: &mut App) {
    // In dialogs with multiple actions, Enter belongs to the focused control.
    cx.bind_keys([gpui_kit::KeyBinding::new(
        "enter",
        gpui_kit::NoAction,
        Some("DialogControls"),
    )]);
    cx.set_global(Preferences::default());
    cx.on_app_quit(|cx| {
        let pending = cx.default_global::<PendingSave>().0.take();
        async move {
            if let Some(task) = pending {
                task.await;
            }
        }
    })
    .detach();
}

pub(super) fn preferences(cx: &App) -> &Preferences {
    cx.global::<Preferences>()
}

pub(super) fn load(directory: Option<&Path>) -> anyhow::Result<Preferences> {
    match directory {
        Some(directory) => {
            let mut values: Preferences = storage::read(directory, FILE)?;
            values.font_family = values.font_family.filter(|name| family::available(name));
            Ok(values)
        }
        None => Ok(Preferences::default()),
    }
}

pub(super) fn restore(result: anyhow::Result<Preferences>, window: &mut Window, cx: &mut App) {
    match result {
        Ok(values) => {
            if values.motion != Motion::System {
                values.motion.apply(cx);
            }
            cx.set_global(values);
        }
        Err(_) => window.defer(cx, |window, cx| {
            theme::warn::<Preferences>("无法读取设置，已使用默认值", window, cx)
        }),
    }
}

pub(super) fn menu(mut menu: PopupMenu, saved: &Entity<SavedConnections>, cx: &App) -> PopupMenu {
    let current = preferences(cx).appearance;
    for (title, mode) in APPEARANCES {
        let saved = saved.clone();
        menu = menu.item(PopupMenuItem::new(title).checked(current == mode).on_click(
            move |_, window, cx| {
                change(&saved, window, cx, |prefs| prefs.appearance = mode);
            },
        ));
    }
    menu
}

pub(super) fn remember_conflict(
    upload: bool,
    choice: ConflictPolicy,
    window: &mut Window,
    cx: &mut App,
) {
    let values = cx.global_mut::<Preferences>();
    values.set_conflict(upload, choice);
    save(super::saved::data_directory(), values.clone(), window, cx);
}

fn change(
    saved: &Entity<SavedConnections>,
    window: &mut Window,
    cx: &mut App,
    edit: impl FnOnce(&mut Preferences),
) {
    let previous_appearance = preferences(cx).appearance;
    let previous_mode = preferences(cx).startup;
    let previous_motion = preferences(cx).motion;
    let pinned = preferences(cx).always_on_top;
    let background = preferences(cx).close_to_tray;
    edit(cx.global_mut::<Preferences>());
    let values = preferences(cx).clone();
    if pinned != values.always_on_top {
        super::desktop::pin_all(window, cx);
    }
    if background && !values.close_to_tray {
        super::desktop::restore(false, cx);
    }
    if values.motion != previous_motion {
        values.motion.apply(cx);
    }
    if previous_mode != values.startup {
        if !cx.has_global::<super::history::Journal>() {
            cx.global_mut::<Preferences>().startup = previous_mode;
            theme::warn::<Preferences>("此窗口无法更改工作区恢复设置", window, cx);
            return;
        }
        super::history::mode_changed(values.startup, cx);
    }
    if values.appearance != previous_appearance {
        theme::sync_appearance(window, cx);
    }
    let directory = saved.read(cx).directory().map(Path::to_owned);
    save(directory, values, window, cx);
}

fn save(directory: anyhow::Result<PathBuf>, values: Preferences, window: &Window, cx: &mut App) {
    cx.refresh_windows();
    // All windows share the same file. Keep rapid choices in click order.
    let previous = cx.default_global::<PendingSave>().0.take();
    let handle = window.window_handle();
    let next = storage::enqueue(
        previous,
        move || storage::write(&directory?, FILE, &values),
        move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                theme::warn::<Preferences>(
                    "设置未保存，仅本次生效。请检查数据目录后重试",
                    window,
                    cx,
                )
            });
        },
        cx,
    );
    cx.global_mut::<PendingSave>().0 = Some(next);
}

impl Workspace {
    pub(super) fn open_settings(
        &mut self,
        _: &OpenSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let saved = self.shared.saved.clone();
        let panel = cx.new(|cx| panel::Panel::new(saved, window, cx));
        self.workspace_dialog(window, cx, move |dialog, window, _| {
            let compact = panel::compact(window);
            dialog
                .title("设置")
                .p_0()
                .pt(panel::header_inset(compact))
                .pl(px(if compact { 16. } else { 44. }))
                .centered()
                .entrance(DialogEntrance::FadeSlide)
                .w(px(852.))
                // Share the title line with search while keeping Kit's accessible dialog name.
                .content({
                    let panel = panel.clone();
                    move |body, _, _| body.p_0().mt(rems(-1.75)).child(panel.clone())
                })
        });
    }
}
