use alacritty_terminal::{
    term::cell::Flags,
    vte::ansi::{Color, CursorShape, NamedColor, Rgb},
};
use gpui_kit::*;
use ztermy::terminal::{GridSize, palette};

use super::{Terminal, transport::Command};

#[derive(Clone, Copy)]
pub(super) struct Geometry {
    pub area: Bounds<Pixels>,
    pub width: Pixels,
    pub height: Pixels,
    font_size: Pixels,
}

impl Default for Geometry {
    fn default() -> Self {
        Self {
            area: Bounds::default(),
            width: px(9.),
            height: px(21.),
            font_size: px(15.),
        }
    }
}

impl Geometry {
    fn position(&self, column: usize, row: i32) -> Point<Pixels> {
        self.area.origin + point(self.width * column as f32, self.height * row as f32)
    }
}

fn ink(color: Rgb) -> Hsla {
    rgb(u32::from_be_bytes([0, color.r, color.g, color.b])).into()
}

fn text_run(len: usize, color: Hsla, flags: Flags) -> TextRun {
    let mut face = font("Consolas");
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
    fn paint(self, geometry: Geometry, background: Hsla, window: &mut Window, cx: &mut App) {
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
        let run = text_run(text.len(), self.style.fg, self.style.flags);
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
    pub(super) fn layout(&mut self, bounds: Bounds<Pixels>, window: &mut Window, _: &mut App) {
        let font_size = window.rem_size() * 0.9375;
        let cell_height = (font_size * 1.45).round();
        let sample = text_run(1, white(), Flags::empty());
        let cell_width = window
            .text_system()
            .shape_line("M".into(), font_size, &[sample], None)
            .width;
        let area = bounds.inset(px(10.));
        let grid = GridSize::new(
            (area.size.width / cell_width) as u16,
            (area.size.height / cell_height) as u16,
        );
        self.geometry = Geometry {
            area,
            width: cell_width,
            height: cell_height,
            font_size,
        };
        if self.screen.resize(
            grid,
            f32::from(cell_width).round() as u16,
            f32::from(cell_height) as u16,
        ) {
            let _ = self.input.send(Command::Resize(grid));
        }
    }

    pub(super) fn caret_bounds(&self) -> Bounds<Pixels> {
        let grid = self.screen.term.grid();
        let cursor = grid.cursor.point;
        Bounds::new(
            self.geometry.position(
                cursor.column.0,
                cursor.line.0 + grid.display_offset() as i32,
            ),
            size(self.geometry.width, self.geometry.height),
        )
    }

    pub(super) fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let content = self.screen.term.renderable_content();
        let background = ink(palette::background(content.colors));
        let cursor = ink(palette::resolve(
            Color::Named(NamedColor::Cursor),
            content.colors,
        ));
        window.paint_quad(fill(bounds, background));
        let shape = if !self.focus.is_focused(window) && content.cursor.shape != CursorShape::Hidden
        {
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
            if content.selection.is_some_and(|s| s.contains(point)) {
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
            let style = Style {
                fg,
                bg,
                flags: item.flags & (Flags::BOLD_ITALIC | Flags::ALL_UNDERLINES | Flags::STRIKEOUT),
            };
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
                last.paint(self.geometry, background, window, cx);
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
            last.paint(self.geometry, background, window, cx);
        }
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
            if !self.marked.is_empty() {
                let run = text_run(self.marked.len(), cursor, Flags::UNDERLINE);
                let line = window.text_system().shape_line(
                    self.marked.clone().into(),
                    self.geometry.font_size,
                    &[run],
                    None,
                );
                let origin = self.caret_bounds().origin;
                window.paint_quad(fill(
                    Bounds::new(origin, size(line.width, self.geometry.height)),
                    background,
                ));
                let _ = line.paint(
                    origin,
                    self.geometry.height,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            }
        }
    }
}
