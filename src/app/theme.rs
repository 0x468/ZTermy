use std::time::Duration;

use gpui_kit::{
    App, Window,
    component::{Theme, ThemeMode, ThemeRegistry},
};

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
    // Kit checks its default mono font against a nonexistent family. On Windows
    // each missing candidate can force DirectWrite to refresh the collection.
    cx.default_global::<Theme>().mono_font_family = ".SystemUIFont".into();
    gpui_kit::init(cx);
    let family = monospace(&cx.text_system().all_font_names());
    let theme = Theme::global_mut(cx);
    theme.mono_font_family = family.into();
    theme.cursor_blink = theme.cursor_blink.with_idle_timeout(Duration::from_secs(5));
}

pub(super) fn sync_appearance(window: &mut Window, cx: &mut App) {
    apply(window.appearance().into(), cx);
}

fn apply(mode: ThemeMode, cx: &mut App) {
    // Theme::change would repeat the font probe when the system theme changes.
    let config = ThemeRegistry::global(cx).default_themes()[&mode].clone();
    Theme::global_mut(cx).apply_config(&config);
    Theme::sync_base(cx);
    cx.refresh_windows();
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
            apply(ThemeMode::Light, cx);
            let light = Theme::global(cx).background;
            apply(ThemeMode::Dark, cx);
            assert_ne!(Theme::global(cx).background, light);
            assert_eq!(
                base::Theme::global(cx).tokens,
                Theme::global(cx).semantic_tokens()
            );
            apply(ThemeMode::Light, cx);
            assert_eq!(Theme::global(cx).background, light);
            assert_eq!(
                base::Theme::global(cx).tokens.typography.mono,
                "Cascadia Mono"
            );
        });
    }
}
