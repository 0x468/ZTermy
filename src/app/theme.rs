use std::{
    cell::OnceCell,
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

use gpui_kit::{
    AnyView, App, Div, Entity, Global, IntoElement, SharedString, Styled, Task, Window,
    component::{
        ActiveTheme, Theme, ThemeColor, ThemeConfig, ThemeMode, ThemeRegistry, WindowExt,
        live_region::LiveRegion,
        menu::{PopupMenu, PopupMenuItem},
        notification::{Notification, NotificationType},
        tooltip::Tooltip,
    },
    div,
};
use serde::{Deserialize, Serialize};

use super::{SavedConnections, preferences};

const FILE: &str = "appearance.json";

#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Default)]
struct State {
    selected: Appearance,
    applied: Option<ThemeMode>,
    pending: Option<Task<()>>,
    terminal: OnceCell<ThemeColor>,
}

impl Global for State {}

pub(super) fn load(directory: Option<&Path>) -> anyhow::Result<Appearance> {
    match directory {
        Some(directory) => preferences::read(directory, FILE),
        None => Ok(Appearance::System),
    }
}

pub(super) fn restore(result: anyhow::Result<Appearance>, window: &mut Window, cx: &mut App) {
    match result {
        Ok(mode) => cx.global_mut::<State>().selected = mode,
        Err(_) => window.defer(cx, |window, cx| {
            warn::<Appearance>("无法读取外观设置，已跟随系统", window, cx)
        }),
    }
}

pub(super) fn menu(mut menu: PopupMenu, saved: &Entity<SavedConnections>, cx: &App) -> PopupMenu {
    let current = cx.global::<State>().selected;
    for (title, mode) in [
        ("跟随系统", Appearance::System),
        ("浅色", Appearance::Light),
        ("深色", Appearance::Dark),
    ] {
        let saved = saved.clone();
        menu = menu.item(PopupMenuItem::new(title).checked(current == mode).on_click(
            move |_, window, cx| {
                cx.global_mut::<State>().selected = mode;
                sync_appearance(window, cx);
                let directory = saved.read(cx).directory().map(Path::to_owned);
                save(mode, directory, window, cx);
            },
        ));
    }
    menu
}

fn save(mode: Appearance, directory: anyhow::Result<PathBuf>, window: &Window, cx: &mut App) {
    // All windows share the same file. Keep rapid choices in click order.
    let previous = cx.global_mut::<State>().pending.take();
    let handle = window.window_handle();
    let worker = cx.background_executor().clone();
    let next = cx.spawn(async move |cx| {
        if let Some(previous) = previous {
            previous.await;
        }
        let result = worker
            .spawn(async move { preferences::write(&directory?, FILE, &mode) })
            .await;
        if result.is_err() {
            let _ = handle.update(cx, |_, window, cx| {
                warn::<Appearance>("外观未保存，仅本次生效。请检查数据目录后重试", window, cx)
            });
        }
    });
    cx.global_mut::<State>().pending = Some(next);
}

pub(super) fn warn<T: 'static>(reason: &'static str, window: &mut Window, cx: &mut App) {
    window.push_notification(
        Notification::new()
            .id::<T>()
            .with_type(NotificationType::Warning)
            .content(move |_, _, _| {
                LiveRegion::new("warning", reason)
                    .text_sm()
                    .into_any_element()
            }),
        cx,
    );
}

pub(super) fn panel(cx: &App) -> Div {
    div()
        .bg(cx.theme().background)
        .rounded(cx.theme().radius)
        .overflow_hidden()
        .border_1()
        .border_color(cx.theme().border)
}

pub(super) fn text_tooltip(text: SharedString) -> impl Fn(&mut Window, &mut App) -> AnyView {
    move |window, cx| {
        Tooltip::new(text.clone())
            .max_w(window.viewport_size().width - window.rem_size() * 2.)
            .build(window, cx)
    }
}

fn monospace(installed: &[String]) -> &'static str {
    ["Consolas", "Cascadia Mono", "Courier New"]
        .into_iter()
        .find(|family| {
            installed
                .iter()
                .any(|name| name.eq_ignore_ascii_case(family))
        })
        .unwrap_or(".SystemUIFont")
}

pub(super) fn init(cx: &mut App) {
    cx.set_global(State::default());
    cx.on_app_quit(|cx| {
        let pending = cx.global_mut::<State>().pending.take();
        async move {
            if let Some(task) = pending {
                task.await;
            }
        }
    })
    .detach();
    // Kit checks its default mono font against a nonexistent family. On Windows
    // each missing candidate can force DirectWrite to refresh the collection.
    cx.default_global::<Theme>().mono_font_family = ".SystemUIFont".into();
    gpui_kit::init(cx);
    // Keep menus and their pointer targets inside the owning workspace.
    gpui_kit::base::set_popups_beyond_window(false, cx);
    let family = monospace(&cx.text_system().all_font_names());
    let theme = Theme::global_mut(cx);
    theme.mono_font_family = family.into();
    theme.cursor_blink = theme.cursor_blink.with_idle_timeout(Duration::from_secs(5));
}

pub(super) fn sync_appearance(window: &mut Window, cx: &mut App) {
    sync(window.appearance().into(), cx);
}

fn sync(system: ThemeMode, cx: &mut App) {
    let state = cx.global_mut::<State>();
    let mode = match state.selected {
        Appearance::System => system,
        Appearance::Light => ThemeMode::Light,
        Appearance::Dark => ThemeMode::Dark,
    };
    if state.applied != Some(mode) {
        state.applied = Some(mode);
        apply(mode, cx);
    }
}

fn config(mode: ThemeMode, cx: &App) -> Rc<ThemeConfig> {
    let mut config = ThemeRegistry::global(cx).default_themes()[&mode].clone();
    workspace_colors(Rc::make_mut(&mut config));
    config
}

// Terminal surfaces keep their dark palette independent of window appearance.
pub(super) fn terminal(cx: &App) -> &ThemeColor {
    if cx.theme().is_dark() {
        return &cx.theme().colors;
    }
    cx.global::<State>().terminal.get_or_init(|| {
        let mut theme = cx.theme().clone();
        theme.apply_config(&config(ThemeMode::Dark, cx));
        theme.colors
    })
}

fn apply(mode: ThemeMode, cx: &mut App) {
    // Theme::change would repeat the font probe when the system theme changes.
    let config = config(mode, cx);
    Theme::global_mut(cx).apply_config(&config);
    Theme::sync_base(cx);
    cx.refresh_windows();
}

fn workspace_colors(config: &mut ThemeConfig) {
    let dark = config.mode.is_dark();
    let tone = |light: &'static str, night: &'static str| {
        Some(SharedString::from(if dark { night } else { light }))
    };
    let c = &mut config.colors;
    c.background = tone("#fbfcfe", "#171c23");
    c.foreground = tone("#192333", "#e7edf6");
    c.sidebar = tone("#f0f4f8", "#171c26");
    c.tab_bar = tone("#e8edf3", "#0e1118");
    c.tab_active = c.background.clone();
    c.tab_active_foreground = c.foreground.clone();
    c.tab_foreground = tone("#526173", "#a9b5c7");
    c.border = tone("#d8e0ea", "#2b3442");
    c.sidebar_border = c.border.clone();
    c.input = tone("#bcc8d6", "#3a4556");
    c.muted_foreground = tone("#536579", "#9fadc1");
    c.muted = tone("#eaf0f5", "#212936");
    c.tab_bar_segmented = c.muted.clone();
    c.secondary = c.muted.clone();
    c.secondary_foreground = c.foreground.clone();
    c.accent = tone("#dce7ef", "#2a3646");
    c.accent_foreground = c.foreground.clone();
    c.popover = tone("#ffffff", "#1c2330");
    c.popover_foreground = c.foreground.clone();
    c.button = tone("#ffffff", "#212a38");
    c.button_foreground = c.foreground.clone();
    c.button_hover = c.accent.clone();
    c.button_active = tone("#d4e0eb", "#354457");
    c.primary = tone("#087461", "#56d9ba");
    c.primary_foreground = tone("#ffffff", "#09241f");
    c.primary_hover = tone("#056453", "#74e6cc");
    c.primary_active = tone("#055647", "#40c3a5");
    c.ring = tone("#07816b", "#42c9ad");
    c.caret = c.primary.clone();
    c.list_active = tone("#d4f1ea", "#193a38");
    c.secondary_active = c.list_active.clone();
    c.list_hover = c.accent.clone();
    c.selection = tone("#8addcb80", "#36b6a257");
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{TestAppContext, base};

    #[test]
    fn missing_consolas_keeps_a_fixed_width_family_when_available() {
        let mut fonts = vec!["Courier New".into(), "Cascadia Mono".into()];
        assert_eq!(monospace(&fonts), "Cascadia Mono");
        fonts.push("Consolas".into());
        assert_eq!(monospace(&fonts), "Consolas");
        assert_eq!(monospace(&[]), ".SystemUIFont");
    }

    #[gpui_kit::test]
    fn switching_appearance_keeps_the_terminal_font_and_updates_base_controls(
        cx: &mut TestAppContext,
    ) {
        cx.update(init);
        cx.update(|cx| {
            Theme::global_mut(cx).mono_font_family = "Cascadia Mono".into();
            sync(ThemeMode::Light, cx);
            let light = Theme::global(cx).background;
            let terminal_background = terminal(cx).background;
            // A detached window and Windows appearance events must respect a pinned choice.
            cx.global_mut::<State>().selected = Appearance::Dark;
            sync(ThemeMode::Light, cx);
            let dark = Theme::global(cx).background;
            assert_ne!(dark, light);
            assert_eq!(dark, terminal_background);
            sync(ThemeMode::Dark, cx);
            sync(ThemeMode::Light, cx);
            assert_eq!(Theme::global(cx).background, dark);
            assert_eq!(
                base::Theme::global(cx).tokens,
                Theme::global(cx).semantic_tokens()
            );
            cx.global_mut::<State>().selected = Appearance::System;
            sync(ThemeMode::Light, cx);
            assert_eq!(Theme::global(cx).background, light);
            assert_eq!(
                base::Theme::global(cx).tokens.typography.mono,
                "Cascadia Mono"
            );
        });
    }
}
