use std::path::Path;

use gpui_kit::{
    App, Context, Div, Entity, Global, IntoElement, ParentElement, Styled, Task, Window,
    component::{
        ActiveTheme, Disableable, Icon, Selectable, Sizable,
        button::{Button, ButtonGroup},
        dialog::DialogEntrance,
        menu::{PopupMenu, PopupMenuItem},
        switch::Switch,
    },
    div,
};
use serde::{Deserialize, Serialize};

use super::{OpenSettings, SavedConnections, Workspace, preferences as storage, theme};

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

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Preferences {
    pub(super) appearance: Appearance,
    pub(super) follow_theme: bool,
    pub(super) close_on_exit: bool,
    pub(super) keep_output: bool,
    pub(super) single_click: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            appearance: Appearance::System,
            follow_theme: true,
            close_on_exit: false,
            keep_output: true,
            single_click: false,
        }
    }
}

impl Global for Preferences {}

#[derive(Default)]
struct PendingSave(Option<Task<()>>);

impl Global for PendingSave {}

pub(super) fn init(cx: &mut App) {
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

pub(super) fn preferences(cx: &App) -> Preferences {
    *cx.global::<Preferences>()
}

pub(super) fn load(directory: Option<&Path>) -> anyhow::Result<Preferences> {
    match directory {
        Some(directory) => storage::read(directory, FILE),
        None => Ok(Preferences::default()),
    }
}

pub(super) fn restore(result: anyhow::Result<Preferences>, window: &mut Window, cx: &mut App) {
    match result {
        Ok(values) => cx.set_global(values),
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

fn change(
    saved: &Entity<SavedConnections>,
    window: &mut Window,
    cx: &mut App,
    edit: impl FnOnce(&mut Preferences),
) {
    edit(cx.global_mut::<Preferences>());
    theme::sync_appearance(window, cx);
    cx.refresh_windows();

    let values = preferences(cx);
    let directory = saved.read(cx).directory().map(Path::to_owned);
    // All windows share the same file. Keep rapid choices in click order.
    let previous = cx.default_global::<PendingSave>().0.take();
    let handle = window.window_handle();
    let worker = cx.background_executor().clone();
    let next = cx.spawn(async move |cx| {
        if let Some(previous) = previous {
            previous.await;
        }
        let result = worker
            .spawn(async move { storage::write(&directory?, FILE, &values) })
            .await;
        if result.is_err() {
            let _ = handle.update(cx, |_, window, cx| {
                theme::warn::<Preferences>(
                    "设置未保存，仅本次生效。请检查数据目录后重试",
                    window,
                    cx,
                )
            });
        }
    });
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
        self.workspace_dialog(window, cx, move |dialog, _, cx| {
            let prefs = preferences(cx);
            let keep_output = Switch::new("keep-output")
                .small()
                .accessibility_label("保留终端内容")
                .checked(!prefs.close_on_exit && prefs.keep_output)
                .disabled(prefs.close_on_exit)
                .on_change({
                    let saved = saved.clone();
                    move |checked, window, cx| {
                        change(&saved, window, cx, |prefs| prefs.keep_output = *checked);
                    }
                });
            dialog
                .title("设置")
                .centered()
                .entrance(DialogEntrance::FadeSlide)
                .w(gpui_kit::px(478.))
                .child(
                    section("外观", gpui_kit::assets::IconName::Palette, cx)
                        .child(row(
                            "程序主题",
                            choices(
                                "appearance",
                                &saved,
                                APPEARANCES,
                                prefs.appearance,
                                |prefs, value| prefs.appearance = value,
                            ),
                        ))
                        .child(row(
                            "终端配色",
                            choices(
                                "terminal-theme",
                                &saved,
                                [("跟随程序", true), ("始终深色", false)],
                                prefs.follow_theme,
                                |prefs, value| prefs.follow_theme = value,
                            ),
                        )),
                )
                .child(
                    section("终端", gpui_kit::assets::IconName::SquareTerminal, cx)
                        .mt_3()
                        .child(row(
                            "会话结束后",
                            choices(
                                "session-exit",
                                &saved,
                                [("保留窗格", false), ("关闭窗格", true)],
                                prefs.close_on_exit,
                                |prefs, value| prefs.close_on_exit = value,
                            ),
                        ))
                        .child(row("保留终端内容", keep_output).text_color(
                            if prefs.close_on_exit {
                                cx.theme().muted_foreground
                            } else {
                                cx.theme().foreground
                            },
                        )),
                )
                .child(
                    section("文件", gpui_kit::assets::IconName::Folder, cx)
                        .mt_3()
                        .child(row(
                            "打开方式",
                            choices(
                                "file-open",
                                &saved,
                                [("双击", false), ("单击", true)],
                                prefs.single_click,
                                |prefs, value| prefs.single_click = value,
                            ),
                        )),
                )
        });
    }
}

fn choices<T: Copy + PartialEq + 'static, const N: usize>(
    id: &'static str,
    saved: &Entity<SavedConnections>,
    choices: [(&'static str, T); N],
    selected: T,
    set: fn(&mut Preferences, T),
) -> ButtonGroup {
    ButtonGroup::new(id)
        .small()
        .w(gpui_kit::px(174.))
        .children(choices.into_iter().map(|(label, value)| {
            let saved = saved.clone();
            Button::new(label)
                .flex_grow(1.)
                .label(label)
                .selected(value == selected)
                .on_click(move |_, window, cx| {
                    change(&saved, window, cx, |prefs| set(prefs, value));
                })
        }))
}

fn section(title: &'static str, icon: gpui_kit::assets::IconName, cx: &App) -> Div {
    div().flex().flex_col().gap_2().child(
        div()
            .flex()
            .items_center()
            .gap_1p5()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(Icon::new(icon).small())
            .child(title)
            .child(div().flex_1().h_px().bg(cx.theme().border)),
    )
}

fn row(title: &'static str, control: impl IntoElement) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .h_8()
        .text_sm()
        .child(title)
        .child(control)
}
