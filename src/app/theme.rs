use std::{cell::OnceCell, rc::Rc, time::Duration};

use super::settings::{self, Appearance};
use gpui_kit::{
    AnyView, App, Div, Global, IntoElement, SharedString, Styled, Window,
    component::{
        ActiveTheme, Theme, ThemeColor, ThemeConfig, ThemeMode, ThemeRegistry, WindowExt,
        live_region::LiveRegion,
        notification::{Notification, NotificationType},
        tooltip::Tooltip,
    },
    div,
};

#[derive(Default)]
struct State {
    applied: Option<ThemeMode>,
    terminal: OnceCell<ThemeColor>,
}

impl Global for State {}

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
    settings::init(cx);
    // Kit checks its default mono font against a nonexistent family. On Windows
    // each missing candidate can force DirectWrite to refresh the collection.
    cx.default_global::<Theme>().mono_font_family = ".SystemUIFont".into();
    gpui_kit::component::set_locale("zh-CN");
    gpui_kit::init(cx);
    // Keep menus and their pointer targets inside the owning workspace.
    gpui_kit::base::set_popups_beyond_window(false, cx);
    let family = monospace(&cx.text_system().all_font_names());
    let theme = Theme::global_mut(cx);
    theme.mono_font_family = family.into();
    // Keep Kit’s focused border without its additional outer band.
    theme.focus_ring = false;
    theme.cursor_blink = theme.cursor_blink.with_idle_timeout(Duration::from_secs(5));
}

pub(super) fn sync_appearance(window: &mut Window, cx: &mut App) {
    sync(window.appearance().into(), cx);
}

fn sync(system: ThemeMode, cx: &mut App) {
    let mode = match settings::preferences(cx).appearance {
        Appearance::System => system,
        Appearance::Light => ThemeMode::Light,
        Appearance::Dark => ThemeMode::Dark,
    };
    let state = cx.global_mut::<State>();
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

pub(super) fn terminal_font(cx: &App) -> &SharedString {
    settings::preferences(cx)
        .font_family
        .as_ref()
        .unwrap_or(&cx.theme().mono_font_family)
}

pub(super) fn terminal_is_dark(cx: &App) -> bool {
    cx.theme().is_dark() || !settings::preferences(cx).follow_theme
}

pub(super) fn terminal(cx: &App) -> &ThemeColor {
    if cx.theme().is_dark() || settings::preferences(cx).follow_theme {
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
    c.input = tone("#cdd1df", "#303848");
    c.muted_foreground = tone("#536579", "#9fadc1");
    c.muted = tone("#eaf0f5", "#212936");
    c.tab_bar_segmented = c.muted.clone();
    c.secondary = c.muted.clone();
    c.secondary_foreground = c.foreground.clone();
    c.accent = tone("#edeafa", "#303046");
    c.accent_foreground = c.foreground.clone();
    c.popover = tone("#ffffff", "#1c2330");
    c.popover_foreground = c.foreground.clone();
    c.button = tone("#ffffff", "#212a38");
    c.button_foreground = c.foreground.clone();
    c.button_hover = c.accent.clone();
    c.button_active = tone("#dfd9f6", "#40375b");
    c.primary = tone("#6844c5", "#b79aff");
    c.primary_foreground = tone("#ffffff", "#201339");
    c.primary_hover = tone("#5937b5", "#c8b1ff");
    c.primary_active = tone("#482a9b", "#a78aee");
    c.ring = tone("#7550cd", "#aa8df6");
    c.caret = c.primary.clone();
    c.list_active = tone("#ece6ff", "#342c50");
    c.secondary_active = c.list_active.clone();
    c.list_hover = c.accent.clone();
    c.selection = tone("#ba9dff80", "#9870f85c");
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
            assert_eq!(terminal(cx).background, light);
            assert_eq!(terminal(cx).background, cx.theme().tab_active);
            assert!(!terminal_is_dark(cx));
            cx.set_global(settings::Preferences {
                appearance: Appearance::Light,
                follow_theme: false,
                ..Default::default()
            });
            let terminal_background = terminal(cx).background;
            assert!(terminal_is_dark(cx));
            // A detached window and Windows appearance events must respect a pinned choice.
            cx.set_global(settings::Preferences {
                appearance: Appearance::Dark,
                ..Default::default()
            });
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
            cx.set_global(settings::Preferences::default());
            sync(ThemeMode::Light, cx);
            assert_eq!(Theme::global(cx).background, light);
            assert_eq!(
                base::Theme::global(cx).tokens.typography.mono,
                "Cascadia Mono"
            );
        });
    }
}
