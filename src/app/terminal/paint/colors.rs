use alacritty_terminal::{
    term::{
        cell::{Cell, Flags},
        color::Colors,
    },
    vte::ansi::{Color, NamedColor},
};
use gpui_kit::{App, Hsla, black, white};
use ztermy::terminal::{Screen, palette::Palette};

use super::ink;
use crate::app::theme;

// Resolve the common default pair once per frame, including any OSC overrides.
pub(super) struct CellColors<'a> {
    palette: &'static Palette,
    overrides: &'a Colors,
    foreground: Hsla,
    pub(super) background: Hsla,
    pub(super) cursor: Hsla,
    white_text: Option<(Hsla, Hsla)>,
}

impl<'a> CellColors<'a> {
    pub(super) fn new(screen: &'a Screen, cx: &App) -> Self {
        let overrides = screen.term.colors();
        let named = |name| ink(screen.palette.resolve(Color::Named(name), overrides));
        let white_text = (!theme::terminal_is_dark(cx)
            && overrides[NamedColor::Background].is_none())
        .then(|| {
            let colors = theme::terminal(cx);
            (colors.foreground, colors.muted_foreground)
        });
        Self {
            palette: screen.palette,
            overrides,
            foreground: named(NamedColor::Foreground),
            background: named(NamedColor::Background),
            cursor: named(NamedColor::Cursor),
            white_text,
        }
    }

    fn text(&self, cell: &Cell) -> Hsla {
        let dim = cell.flags().contains(Flags::DIM);
        if cell.fg == Color::Named(NamedColor::Foreground) && !dim {
            return self.foreground;
        }
        // Keep ANSI white on explicit backgrounds. Only the default light
        // surface needs a darker shade for plain white text.
        if let Some((bright, normal)) = self.white_text
            && cell.bg == Color::Named(NamedColor::Background)
        {
            match cell.fg {
                Color::Named(NamedColor::White) | Color::Indexed(7)
                    if self.overrides[NamedColor::White].is_none() =>
                {
                    return normal;
                }
                Color::Named(NamedColor::BrightWhite) | Color::Indexed(15)
                    if self.overrides[NamedColor::BrightWhite].is_none() =>
                {
                    return if dim { normal } else { bright };
                }
                _ => {}
            }
        }
        let color = match cell.fg {
            Color::Named(name) if dim => Color::Named(name.to_dim()),
            color => color,
        };
        ink(self.palette.resolve(color, self.overrides))
    }

    pub(super) fn pair(&self, cell: &Cell) -> (Hsla, Hsla) {
        let fg = self.text(cell);
        let bg = if cell.bg == Color::Named(NamedColor::Background) {
            self.background
        } else {
            ink(self.palette.resolve(cell.bg, self.overrides))
        };
        if cell.flags().contains(Flags::INVERSE) {
            (bg, fg)
        } else {
            (fg, bg)
        }
    }
}

pub(super) fn match_ink(background: Hsla) -> Hsla {
    let linear = |c: f32| {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let color = background.to_rgb();
    let luminance = 0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b);
    // At this luminance black and white have equal WCAG contrast.
    if luminance > 0.17913 {
        black()
    } else {
        white()
    }
}
