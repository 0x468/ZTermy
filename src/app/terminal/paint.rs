use alacritty_terminal::{
    selection::SelectionRange,
    term::cell::Flags,
    vte::ansi::{Color, CursorShape, NamedColor, Rgb},
};
use gpui_kit::component::ActiveTheme;
use gpui_kit::*;
use ztermy::terminal::{GridSize, palette};

use super::{Terminal, transport::Command};

pub(super) const PADDING: Pixels = px(10.);

#[derive(Clone, Copy)]
pub(super) struct Geometry {
    pub area: Bounds<Pixels>,
    pub width: Pixels,
    pub height: Pixels,
    pub(super) font_size: Pixels,
}

impl Default for Geometry {
    fn default() -> Self {
        Self {
            area: Bounds::default(),
            width: px(9.),
            height: px(21.),
            font_size: px(super::DEFAULT_FONT_SIZE as f32),
        }
    }
}

impl Geometry {
    pub(super) fn position(&self, column: usize, row: i32) -> Point<Pixels> {
        self.area.origin + point(self.width * column as f32, self.height * row as f32)
    }
}

pub(super) fn ink(color: Rgb) -> Hsla {
    rgb(u32::from_be_bytes([0, color.r, color.g, color.b])).into()
}

fn match_ink(background: Hsla) -> Hsla {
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

pub(super) fn text_run(family: &SharedString, len: usize, color: Hsla, flags: Flags) -> TextRun {
    let mut face = font(family.clone());
    if flags.contains(Flags::BOLD) {
        face.weight = FontWeight::BOLD;
    }
    if flags.contains(Flags::ITALIC) {
        face.style = FontStyle::Italic;
    }
    TextRun {
        len,
        color,
        font: face,
        background_color: None,
        underline: flags
            .intersects(Flags::ALL_UNDERLINES)
            .then_some(UnderlineStyle {
                thickness: px(1.),
                color: Some(color),
                wavy: flags.contains(Flags::UNDERCURL),
            }),
        strikethrough: flags
            .contains(Flags::STRIKEOUT)
            .then_some(StrikethroughStyle {
                thickness: px(1.),
                color: Some(color),
            }),
    }
}

#[derive(PartialEq)]
struct Style {
    fg: Hsla,
    bg: Hsla,
    flags: Flags,
}

struct Span {
    style: Style,
    text: String,
    row: i32,
    column: usize,
    cells: usize,
    ascii: bool,
}

impl Span {
    fn paint(
        self,
        geometry: Geometry,
        family: &SharedString,
        background: Hsla,
        window: &mut Window,
        cx: &mut App,
    ) {
        let origin = geometry.position(self.column, self.row);
        let width = geometry.width * self.cells as f32;
        if self.style.bg != background {
            window.paint_quad(fill(
                Bounds::new(origin, size(width, geometry.height)),
                self.style.bg,
            ));
        }
        let text = if self
            .style
            .flags
            .intersects(Flags::ALL_UNDERLINES | Flags::STRIKEOUT)
        {
            self.text.as_str()
        } else {
            self.text.trim_end_matches(' ')
        };
        if text.is_empty() {
            return;
        }
        let run = text_run(family, text.len(), self.style.fg, self.style.flags);
        let line = window.text_system().shape_line(
            text.to_owned().into(),
            geometry.font_size,
            &[run],
            self.ascii.then_some(geometry.width),
        );
        let _ = line.paint(origin, geometry.height, TextAlign::Left, None, window, cx);
    }
}

impl Terminal {
    pub(super) fn layout(
        &mut self,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Windows keeps an open Pinyin candidate at its old position until the next edit.
        let font_size = if self.ime.active() {
            self.geometry.font_size
        } else {
            window.rem_size() * (self.font_size as f32 / 16.)
        };
        let cell_height = (font_size * 1.45).round();
        let sample = text_run(&cx.theme().mono_font_family, 1, white(), Flags::empty());
        let cell_width = window
            .text_system()
            .shape_line("M".into(), font_size, &[sample], None)
            .width;
        let area = bounds.inset(PADDING);
        let grid = GridSize::new(
            (area.size.width / cell_width) as u16,
            (area.size.height / cell_height) as u16,
        )
        .with_cell_pixels(
            (f32::from(cell_width) * window.scale_factor()).round() as u16,
            (f32::from(cell_height) * window.scale_factor()).round() as u16,
        );
        self.geometry = Geometry {
            area,
            width: cell_width,
            height: cell_height,
            font_size,
        };
        let previous = self.screen.size();
        if previous != grid {
            self.show_grid_size(window, cx);
            let reflow = if self.remote.is_some() {
                self.screen.resize(grid)
            } else {
                self.screen.resize_conpty(grid)
            };
            if reflow {
                self.find_grid_changed(cx);
            }
            if previous.cols != grid.cols {
                self.schedule_history_trim(cx);
            }
            let _ = self.input.send(Command::Resize(grid));
        }
        self.update_history_layout(cx);
    }

    pub(super) fn input_cell_bounds(&self) -> Bounds<Pixels> {
        // Windows requests the candidate anchor before the first preedit reveals this row.
        let cursor = self.screen.term.grid().cursor.point;
        Bounds::new(
            self.geometry.position(cursor.column.0, cursor.line.0),
            size(self.geometry.width, self.geometry.height),
        )
    }

    pub(super) fn paint(
        &mut self,
        bounds: Bounds<Pixels>,
        link: Option<SelectionRange>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let family = cx.theme().mono_font_family.clone();
        let background = ink(palette::background(self.screen.term.colors()));
        let focused = self.has_input_focus(window);
        let find = self.find.as_mut().filter(|find| find.has_focus(window, cx));
        let find_colors = find.as_ref().map(|_| {
            let current = cx.theme().warning;
            let other = background.blend(current.opacity(0.32));
            (match_ink(current), current, match_ink(other), other)
        });
        let mut matches = find
            .map_or(&[][..], |find| find.highlights(self.screen.term.grid()))
            .iter()
            .peekable();
        let content = self.screen.term.renderable_content();
        let cursor = ink(palette::resolve(
            Color::Named(NamedColor::Cursor),
            content.colors,
        ));
        window.paint_quad(fill(bounds, background));
        let shape = if self.ime.active() {
            CursorShape::Hidden
        } else if content.cursor.shape != CursorShape::Hidden && !focused {
            CursorShape::HollowBlock
        } else {
            content.cursor.shape
        };
        let mut span: Option<Span> = None;
        let mut caret = None;
        for item in content.display_iter {
            if item
                .flags
                .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
            {
                continue;
            }
            let point = item.point;
            let row = point.line.0 + content.display_offset as i32;
            let cells = if item.flags.contains(Flags::WIDE_CHAR) {
                2
            } else {
                1
            };
            let foreground = if let Color::Named(name) = item.fg
                && item.flags.contains(Flags::DIM)
            {
                Color::Named(name.to_dim())
            } else {
                item.fg
            };
            let mut fg = ink(palette::resolve(foreground, content.colors));
            let mut bg = ink(palette::resolve(item.bg, content.colors));
            if item.flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
            }
            let selected = content.selection.is_some_and(|s| s.contains(point));
            if let Some((active_fg, active_bg, other_fg, other_bg)) = find_colors {
                while matches.peek().is_some_and(|hit| *hit.end() < point) {
                    matches.next();
                }
                if selected {
                    fg = active_fg;
                    bg = active_bg;
                } else if matches.peek().is_some_and(|hit| hit.contains(&point)) {
                    fg = other_fg;
                    bg = other_bg;
                }
            } else if selected {
                bg = rgb(0x364d70).into();
            }
            if point == content.cursor.point && shape != CursorShape::Hidden {
                caret = Some(Bounds::new(
                    self.geometry.position(point.column.0, row),
                    size(self.geometry.width * cells as f32, self.geometry.height),
                ));
                if shape == CursorShape::Block {
                    fg = background;
                    bg = cursor;
                }
            }
            let mut flags =
                item.flags & (Flags::BOLD_ITALIC | Flags::ALL_UNDERLINES | Flags::STRIKEOUT);
            if link.is_some_and(|range| range.contains(point)) {
                flags.insert(Flags::UNDERLINE);
            }
            let style = Style { fg, bg, flags };
            let ch = if item.flags.contains(Flags::HIDDEN) {
                ' '
            } else {
                item.c
            };
            let combining = item
                .zerowidth()
                .filter(|_| !item.flags.contains(Flags::HIDDEN));
            let ascii = ch.is_ascii() && combining.is_none() && cells == 1;
            if ascii
                && let Some(last) = &mut span
                && last.ascii
                && last.style == style
                && last.row == row
                && last.column + last.cells == point.column.0
            {
                last.text.push(ch);
                last.cells += 1;
                continue;
            }
            if let Some(last) = span.take() {
                last.paint(self.geometry, &family, background, window, cx);
            }
            let mut text = String::from(ch);
            if let Some(marks) = combining {
                text.extend(marks);
            }
            span = Some(Span {
                style,
                text,
                row,
                column: point.column.0,
                cells,
                ascii,
            });
        }
        if let Some(last) = span {
            last.paint(self.geometry, &family, background, window, cx);
        }
        self.graphics.paint(&self.screen, self.geometry, window);
        if let Some(mut rect) = caret {
            match shape {
                CursorShape::Beam => {
                    rect.size.width = px(2.);
                    window.paint_quad(fill(rect, cursor));
                }
                CursorShape::Underline => {
                    rect.origin.y = rect.bottom() - px(2.);
                    rect.size.height = px(2.);
                    window.paint_quad(fill(rect, cursor));
                }
                CursorShape::HollowBlock => {
                    window.paint_quad(outline(rect, cursor, BorderStyle::Solid))
                }
                _ => {}
            }
        }
        self.paint_composition(background, window, cx);
    }
}
