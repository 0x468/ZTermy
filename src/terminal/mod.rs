pub mod palette;
pub mod path;
mod redraw;
mod reflow;
pub mod search;
mod viewport;

use std::{
    sync::{Arc, Mutex},
    time::Instant,
};

use alacritty_terminal::{
    Term,
    event::{Event, EventListener, WindowSize},
    grid::Dimensions,
    term::{ClipboardType, Config, Osc52, TermMode, cell::Flags},
    vte::ansi::{KeyboardModes, Processor},
};

pub const TERM_TYPE: &str = "xterm-256color";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GridSize {
    pub cols: u16,
    pub rows: u16,
    cell_width: u16,
    cell_height: u16,
}

impl GridSize {
    pub fn new(cols: u16, rows: u16) -> Self {
        Self {
            cols: cols.max(2),
            rows: rows.max(1),
            cell_width: 9,
            cell_height: 21,
        }
    }

    pub fn with_cell_pixels(mut self, width: u16, height: u16) -> Self {
        self.cell_width = width.max(1);
        self.cell_height = height.max(1);
        self
    }

    pub fn raster_size(self) -> (u32, u32) {
        (
            u32::from(self.cols) * u32::from(self.cell_width),
            u32::from(self.rows) * u32::from(self.cell_height),
        )
    }

    pub fn cell_pixels(self) -> (u16, u16) {
        (self.cell_width, self.cell_height)
    }
}

impl Dimensions for GridSize {
    fn columns(&self) -> usize {
        self.cols.into()
    }
    fn screen_lines(&self) -> usize {
        self.rows.into()
    }
    fn total_lines(&self) -> usize {
        self.screen_lines()
    }
    fn cell_width(&self) -> f32 {
        self.cell_width.into()
    }
    fn cell_height(&self) -> f32 {
        self.cell_height.into()
    }
}

#[derive(Clone, Default)]
pub struct Replies(Arc<Mutex<Vec<Event>>>);

impl EventListener for Replies {
    fn send_event(&self, event: Event) {
        if matches!(
            event,
            Event::PtyWrite(_)
                | Event::TextAreaSizeRequest(_)
                | Event::ColorRequest(_, _)
                | Event::ClipboardStore(ClipboardType::Clipboard, _)
        ) {
            self.0.lock().unwrap().push(event);
        }
    }
}

pub struct Screen {
    pub term: Term<Replies>,
    pub palette: &'static palette::Palette,
    parser: Processor,
    redraw: Option<redraw::Redraw>,
    replies: Replies,
    pending_copy: Option<String>,
    size: GridSize,
    graphic_cell_pixels: (u16, u16),
}

impl Screen {
    pub fn new(grid: GridSize) -> Self {
        let config = Config {
            osc52: Osc52::OnlyCopy,
            kitty_keyboard: KeyboardModes::DISAMBIGUATE_ESC_CODES,
            ..Config::default()
        };
        let replies = Replies::default();
        Self {
            term: Term::new(config, &grid, replies.clone()),
            palette: &palette::DARK,
            parser: Processor::new(),
            redraw: None,
            replies,
            pending_copy: None,
            size: grid,
            graphic_cell_pixels: grid.cell_pixels(),
        }
    }

    fn apply_size(&mut self, grid: GridSize) -> bool {
        let reflow = grid.cols != self.size.cols || grid.rows != self.size.rows;
        if reflow {
            // The Sixel decoder adopts cell metrics only when its grid reflows.
            self.resize_grid(grid);
            self.graphic_cell_pixels = grid.cell_pixels();
        }
        self.size = grid;
        reflow
    }

    pub fn size(&self) -> GridSize {
        self.size
    }

    pub fn graphic_cell_pixels(&self) -> (u16, u16) {
        self.graphic_cell_pixels
    }

    pub fn feed(&mut self, mut bytes: &[u8], reply: impl FnMut(String)) {
        while !bytes.is_empty()
            && let Some(redraw) = self.redraw.take()
        {
            bytes = self.reconcile_redraw(redraw, bytes);
        }
        self.parser.advance(&mut self.term, bytes);
        self.send_replies(reply);
    }

    pub fn sync_deadline(&self) -> Option<Instant> {
        self.parser.sync_timeout().sync_timeout()
    }

    pub fn finish_sync(&mut self, reply: impl FnMut(String)) {
        self.parser.stop_sync(&mut self.term);
        self.send_replies(reply);
    }

    pub fn take_clipboard_write(&mut self) -> Option<String> {
        self.pending_copy.take()
    }

    fn send_replies(&mut self, mut reply: impl FnMut(String)) {
        for event in self.replies.0.lock().unwrap().drain(..) {
            match event {
                Event::PtyWrite(text) => reply(text),
                Event::ClipboardStore(_, text) if self.term.is_focused => {
                    self.pending_copy = Some(text);
                }
                Event::TextAreaSizeRequest(format) => reply(format(WindowSize {
                    num_cols: self.size.cols,
                    num_lines: self.size.rows,
                    cell_width: self.size.cell_width,
                    cell_height: self.size.cell_height,
                })),
                Event::ColorRequest(index, format) => {
                    reply(format(self.palette.indexed(index, self.term.colors())));
                }
                _ => {}
            }
        }
    }

    pub fn paste(&self, text: &str) -> String {
        if self.term.mode().contains(TermMode::BRACKETED_PASTE) {
            // A pasted terminator must not be able to end the shell's paste mode.
            format!("\x1b[200~{}\x1b[201~", text.replace(['\x1b', '\x03'], ""))
        } else {
            text.replace("\r\n", "\n").replace('\n', "\r")
        }
    }

    pub fn visible_text(&self) -> String {
        let mut text = String::new();
        let mut end_of_text = 0;
        for cell in self.term.grid().display_iter() {
            if cell.point.column.0 == 0 && !text.is_empty() {
                text.truncate(text.trim_end_matches(' ').len());
                text.push('\n');
            }
            if cell
                .flags()
                .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
            {
                continue;
            }
            if cell.flags().contains(Flags::HIDDEN) {
                text.push(' ');
            } else {
                text.push(cell.character());
                if let Some(marks) = cell.zerowidth() {
                    text.extend(marks);
                }
                if cell.character() != ' ' {
                    end_of_text = text.len();
                }
            }
        }
        text.truncate(end_of_text);
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alacritty_terminal::{
        index::{Column, Line, Point, Side},
        selection::{Selection, SelectionType},
        term::cell::{Cell, Flags},
    };

    #[test]
    fn keyboard_queries_follow_supported_flags_and_each_screen_stack() {
        let mut screen = Screen::new(GridSize::new(24, 6));
        for (request, expected) in [
            ("", false),
            ("\x1b[=31u", true),
            ("\x1b[>2u", false),
            ("\x1b[<u", true),
            ("\x1b[?1049h", false),
            ("\x1b[>31u", true),
            ("\x1b[=1;3u", false),
            ("\x1b[?1049l", true),
            ("\x1b[?1049h", false),
            ("\x1b[=1;2u", true),
            ("\x1b[<u", false),
            ("\x1b[?1049l", true),
            ("\x1bc", false),
        ] {
            let mut response = String::new();
            screen.feed(request.as_bytes(), |s| response.push_str(&s));
            screen.feed(b"\x1b[?u", |s| response.push_str(&s));
            let flags = *screen.term.mode() & TermMode::KITTY_KEYBOARD_PROTOCOL;
            assert_eq!(
                flags,
                if expected {
                    TermMode::DISAMBIGUATE_ESC_CODES
                } else {
                    TermMode::empty()
                },
                "{request:?}"
            );
            assert_eq!(
                response,
                if expected { "\x1b[?1u" } else { "\x1b[?0u" },
                "{request:?}"
            );
        }
    }

    fn copy_to(screen: &mut Screen, ty: SelectionType, end: Point) -> String {
        let mut selection = Selection::new(ty, Point::default(), Side::Left);
        selection.update(end, Side::Right);
        screen.term.selection = Some(selection);
        screen.term.selection_to_string().unwrap()
    }

    #[test]
    fn selection_masks_concealed_columns_without_changing_raw_bounds() {
        let mut screen = Screen::new(GridSize::new(8, 3));
        screen.feed(
            "A\x1b[8mx\u{301}界\u{308}\x1b[28mB\u{301}\r\nC\x1b[8m123\x1b[0mD".as_bytes(),
            |_| {},
        );
        let end = Point::new(Line(1), Column(4));
        for ty in [SelectionType::Simple, SelectionType::Block] {
            assert_eq!(copy_to(&mut screen, ty, end), "A   B\u{301}\nC   D");
        }
        assert_eq!(
            copy_to(&mut screen, SelectionType::Lines, end),
            "A   B\u{301}\nC   D\n"
        );
        assert_eq!(
            screen.term.bounds_to_string(Point::default(), end),
            "Ax\u{301}界\u{308}B\u{301}\nC123D"
        );
    }

    #[test]
    fn selection_keeps_tab_spacing_when_a_concealed_cell_is_overwritten() {
        let mut screen = Screen::new(GridSize::new(12, 3));
        screen.feed(b"\x1b[8m \r\t\x1b[28mA\r\n\tB", |_| {});
        let end = Point::new(Line(1), Column(8));
        assert_eq!(
            copy_to(&mut screen, SelectionType::Simple, end),
            "        A\n\tB"
        );
    }

    #[test]
    fn selection_resolves_a_wrapped_wide_glyph_once_even_at_the_first_row() {
        for (style, expected) in [("\x1b[8m", "  "), ("\x1b[28m", "界\u{301}")] {
            let mut screen = Screen::new(GridSize::new(4, 2));
            screen.feed(format!("abc{style}界\u{301}\x1b[0m!").as_bytes(), |_| {});
            let spacer = Point::new(Line(0), Column(3));
            let end = Point::new(Line(1), Column(2));
            assert_eq!(
                copy_to(&mut screen, SelectionType::Simple, spacer),
                format!("abc{expected}")
            );
            assert_eq!(
                copy_to(&mut screen, SelectionType::Simple, end),
                format!("abc{expected}!")
            );
        }
    }

    #[test]
    fn linked_text_shares_attributes_across_widths_and_keeps_marks_local() {
        let mut screen = Screen::new(GridSize::new(80, 24));
        screen.feed(
            "\x1b]8;;https://example.org/\x1b\\a中e\u{301}z\x1b]8;;\x1b\\!".as_bytes(),
            |_| {},
        );
        let row = &screen.term.grid()[Line(0)];
        assert!(size_of::<Cell>() <= 16);
        let Cell::Extended(_, _, link) = &row[Column(0)] else {
            panic!("missing OSC 8 attributes");
        };
        for col in [1, 2, 4] {
            assert!(
                matches!(&row[Column(col)], Cell::Extended(_, _, data) if Arc::ptr_eq(link, data))
            );
        }
        assert!(row[Column(1)].flags().contains(Flags::WIDE_CHAR));
        assert!(row[Column(2)].flags().contains(Flags::WIDE_CHAR_SPACER));
        assert!(row[Column(0)].zerowidth().is_none());
        assert_eq!(row[Column(3)].zerowidth(), Some(&['\u{301}'][..]));
        assert_eq!(row[Column(3)].hyperlink(), row[Column(0)].hyperlink());
        assert!(row[Column(5)].hyperlink().is_none());
        assert_eq!(screen.visible_text(), "a中e\u{301}z!");

        screen.feed(b"\x1b[3Gx", |_| {});
        assert_eq!(screen.visible_text(), "a xe\u{301}z!");
    }

    #[test]
    fn split_utf8_and_terminal_queries_survive_an_alternate_screen_round_trip() {
        let mut screen = Screen::new(GridSize::new(80, 24));
        let mut reply = String::new();
        for byte in "中e\u{301}\x1b[6n\x1b[?1049hfullscreen\x1b[?1049l".bytes() {
            screen.feed(&[byte], |s| reply.push_str(&s));
        }
        let row = &screen.term.grid()[Line(0)];
        assert_eq!(row[Column(0)].character(), '中');
        assert!(row[Column(1)].flags().contains(Flags::WIDE_CHAR_SPACER));
        assert_eq!(row[Column(2)].zerowidth(), Some(&['\u{301}'][..]));
        assert_eq!(
            screen.term.grid().cursor.point,
            Point::new(Line(0), Column(3))
        );
        assert_eq!(reply, "\x1b[1;4R");
        screen.feed(b"\r\n\x1b[8msecret\x1b[28m", |_| {});
        assert_eq!(screen.visible_text(), "中e\u{301}");
    }

    #[test]
    fn paste_cannot_terminate_bracketing_from_the_clipboard() {
        let mut screen = Screen::new(GridSize::new(80, 24));
        assert_eq!(screen.paste("a\r\nb\n"), "a\rb\r");
        screen.feed(b"\x1b[?2004h", |_| {});
        assert_eq!(screen.paste("a\x1b[201~b"), "\x1b[200~a[201~b\x1b[201~");
    }
}
