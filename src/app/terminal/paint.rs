mod colors;
#[cfg(test)]
mod tests;

use alacritty_terminal::{
    selection::SelectionRange,
    term::cell::Flags,
    vte::ansi::{CursorShape, Rgb},
};
use gpui_kit::*;
use ztermy::terminal::{GridSize, palette};

use super::{Terminal, transport::Command};
use crate::app::theme;
use colors::{CellColors, match_ink};

pub(super) const PADDING: Pixels = px(10.);

pub(in crate::app) fn palette(cx: &App) -> &'static palette::Palette {
    if theme::terminal_is_dark(cx) {
        &palette::DARK
    } else {
        &palette::LIGHT
    }
}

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
            font_size: px(super::FontSize::DEFAULT.value() as f32),
        }
    }
}

impl Geometry {
    pub(super) fn position(&self, column: usize, row: i32) -> Point<Pixels> {
        self.area.origin + point(self.width * column as f32, self.height * row as f32)
    }
}

pub(in crate::app) fn ink(color: Rgb) -> Hsla {
    rgb(u32::from_be_bytes([0, color.r, color.g, color.b])).into()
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
    fn push(&mut self, ch: char, cells: usize, combining: Option<&[char]>) {
        // The background spans all cells. Plain spaces need glyphs only
        // when more text follows. Only single-byte ASCII runs can grow.
        let decorations = Flags::ALL_UNDERLINES | Flags::STRIKEOUT;
        if ch != ' ' || !self.ascii || self.style.flags.intersects(decorations) {
            if self.cells > self.text.len() {
                self.text
                    .extend(std::iter::repeat_n(' ', self.cells - self.text.len()));
            }
            self.text.push(ch);
            if let Some(marks) = combining {
                self.text.extend(marks);
            }
        }
        self.cells += cells;
    }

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
        if self.text.is_empty() {
            return;
        }
        let run = text_run(family, self.text.len(), self.style.fg, self.style.flags);
        let line = window.text_system().shape_line(
            self.text.into(),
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
            window.rem_size() * (self.font_size(cx).value() as f32 / 16.)
        };
        let cell_height = (font_size * 1.45).round();
        let sample = text_run(theme::terminal_font(cx), 1, white(), Flags::empty());
        let cell_width = window
            .text_system()
            .shape_line("M".into(), font_size, &[sample], None)
            .width;
        let area = bounds.inset(PADDING);
        let requested = GridSize::new(
            (area.size.width / cell_width) as u16,
            (area.size.height / cell_height) as u16,
        )
        .with_cell_pixels(
            (f32::from(cell_width) * window.scale_factor()).round() as u16,
            (f32::from(cell_height) * window.scale_factor()).round() as u16,
        );
        let grid = if let Some(endpoint) = self.mux.as_mut() {
            // A sibling with a larger font can constrain the shared dimension.
            // Keep interpreting VT output at the size confirmed by tmux.
            endpoint.grid(requested)
        } else {
            requested
        };
        let changed = self.screen.size() != grid;
        if changed || (self.mux.is_some() && self.geometry.area.size != area.size) {
            self.show_grid_size(window, cx);
        }
        self.geometry = Geometry {
            area,
            width: cell_width,
            height: cell_height,
            font_size,
        };
        if changed {
            self.apply_grid(grid, cx);
            if self.mux.is_none() {
                let _ = self.input.send(Command::Resize(grid));
            }
        }
        self.screen.palette = palette(cx);
        self.update_history_layout(cx);
    }

    pub(super) fn apply_grid(&mut self, grid: GridSize, cx: &mut Context<Self>) {
        let previous = self.screen.size();
        if previous == grid {
            return;
        }
        let reflow = if self.remote.is_some() {
            self.screen.resize(grid)
        } else {
            self.screen.resize_conpty(grid)
        };
        if reflow {
            self.graphics.update(&mut self.screen, cx);
            self.find_grid_changed(cx);
        }
        if previous.cols != grid.cols {
            self.schedule_history_trim(cx);
        }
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
        let family = theme::terminal_font(cx).clone();
        let inks = CellColors::new(&self.screen, cx);
        let background = inks.background;
        let cursor = inks.cursor;
        let colors = theme::terminal(cx);
        let selected_bg = background.blend(colors.selection);
        let selected_fg = match_ink(selected_bg);
        let focused = self.has_input_focus(window);
        let find = self.find.as_mut().filter(|find| find.has_focus(window, cx));
        let find_colors = find.as_ref().map(|_| {
            let current = colors.warning;
            let other = background.blend(current.opacity(0.32));
            (match_ink(current), current, match_ink(other), other)
        });
        let mut matches = find
            .map_or(&[][..], |find| find.highlights(self.screen.term.grid()))
            .iter()
            .peekable();
        let content = self.screen.term.renderable_content();
        window.paint_quad(fill(bounds, background));
        let shape = if self.ime.active() || matches!(self.state, super::State::Ended) {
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
                .flags()
                .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
            {
                continue;
            }
            let point = item.point;
            let row = point.line.0 + content.display_offset as i32;
            let cells = if item.flags().contains(Flags::WIDE_CHAR) {
                2
            } else {
                1
            };
            let (mut fg, mut bg) = inks.pair(item.cell);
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
                fg = selected_fg;
                bg = selected_bg;
            }
            if point == content.cursor.point && shape != CursorShape::Hidden {
                caret = Some(Bounds::new(
                    self.geometry.position(point.column.0, row),
                    size(self.geometry.width * cells as f32, self.geometry.height),
                ));
                if shape == CursorShape::Block {
                    fg = match_ink(cursor);
                    bg = cursor;
                }
            }
            let mut flags =
                item.flags() & (Flags::BOLD_ITALIC | Flags::ALL_UNDERLINES | Flags::STRIKEOUT);
            if link.is_some_and(|range| range.contains(point)) {
                flags.insert(Flags::UNDERLINE);
            }
            let style = Style { fg, bg, flags };
            let ch = if item.flags().contains(Flags::HIDDEN) {
                ' '
            } else {
                item.character()
            };
            let combining = item
                .zerowidth()
                .filter(|_| !item.flags().contains(Flags::HIDDEN));
            let ascii = ch.is_ascii() && combining.is_none() && cells == 1;
            if let Some(last) = span.take_if(|last| {
                !ascii
                    || !last.ascii
                    || last.style != style
                    || last.row != row
                    || last.column + last.cells != point.column.0
            }) {
                last.paint(self.geometry, &family, background, window, cx);
            }
            let current = span.get_or_insert_with(|| Span {
                style,
                text: String::new(),
                row,
                column: point.column.0,
                cells: 0,
                ascii,
            });
            current.push(ch, cells, combining);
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
