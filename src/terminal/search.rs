use std::ops::{Range, RangeInclusive};

use alacritty_terminal::{
    grid::{Dimensions, Grid},
    index::{Column, Line, Point},
    selection::SelectionRange,
    term::cell::{Cell, Flags, LineLength},
};
use regex::{Regex, RegexBuilder};

pub type Hit = RangeInclusive<Point>;

struct Row {
    start: usize,
    byte_columns: bool,
}

// Jump within dense output without retaining a pair of grid points for each occurrence.
const STRIDE: usize = 128;

pub struct Search {
    pattern: Regex,
    text: String,
    rows: Vec<Row>,
    checkpoints: Vec<usize>,
    count: usize,
}

fn glyphs(grid: &Grid<Cell>, line: Line) -> impl Iterator<Item = (usize, char, &[char])> {
    let row = &grid[line];
    row[..row.line_length()]
        .iter()
        .enumerate()
        .filter_map(|(col, cell)| {
            if cell
                .flags
                .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
            {
                return None;
            }
            let (ch, marks) = if cell.flags.contains(Flags::HIDDEN) {
                // A match spanning concealed cells would copy their underlying characters.
                ('\n', &[][..])
            } else {
                (cell.c, cell.zerowidth().unwrap_or_default())
            };
            Some((col, ch, marks))
        })
}

fn byte_len(ch: char, marks: &[char]) -> usize {
    ch.len_utf8() + marks.iter().map(|c| c.len_utf8()).sum::<usize>()
}

pub fn selected_query(grid: &Grid<Cell>, range: SelectionRange) -> Option<String> {
    if range.start.line != range.end.line
        && (range.is_block
            || (range.start.line.0..range.end.line.0).any(|line| {
                !grid[Line(line)][grid.last_column()]
                    .flags
                    .contains(Flags::WRAPLINE)
            }))
    {
        return None;
    }
    let mut text = String::new();
    for line in range.start.line.0..=range.end.line.0 {
        for (col, ch, marks) in glyphs(grid, Line(line)) {
            let point = Point::new(Line(line), Column(col));
            if range.start <= point && point <= range.end {
                if ch == '\n' {
                    return None;
                }
                text.push(ch);
                text.extend(marks);
            }
        }
    }
    (!text.is_empty()).then_some(text)
}

impl Search {
    pub fn literal(query: &str) -> Result<Option<Self>, regex::Error> {
        if query.is_empty() || query.contains(['\r', '\n']) {
            return Ok(None);
        }
        let pattern = RegexBuilder::new(&regex::escape(query))
            .case_insensitive(true)
            .build()?;
        Ok(Some(Self {
            pattern,
            text: String::new(),
            rows: Vec::new(),
            checkpoints: Vec::new(),
            count: 0,
        }))
    }

    pub fn count(&self) -> usize {
        self.count
    }

    pub fn rebuild(&mut self, grid: &Grid<Cell>) {
        self.text.clear();
        self.rows.clear();
        for index in grid.topmost_line().0..=grid.bottommost_line().0 {
            let line = Line(index);
            let start = self.text.len();
            let mut byte_columns = true;
            for (col, ch, marks) in glyphs(grid, line) {
                byte_columns &= ch.is_ascii() && marks.is_empty() && self.text.len() - start == col;
                self.text.push(ch);
                self.text.extend(marks);
            }
            self.rows.push(Row {
                start,
                byte_columns,
            });
            if !grid[line][grid.last_column()]
                .flags
                .contains(Flags::WRAPLINE)
            {
                self.text.push('\n');
            }
        }
        self.index_matches();
    }

    /// The grid has not changed since the previous query. Only the matches differ.
    pub fn reuse_grid(&mut self, previous: Self) {
        self.text = previous.text;
        self.rows = previous.rows;
        self.checkpoints = previous.checkpoints;
        self.index_matches();
    }

    fn index_matches(&mut self) {
        self.checkpoints.clear();
        self.count = 0;
        for hit in self.pattern.find_iter(&self.text) {
            if self.count.is_multiple_of(STRIDE) {
                self.checkpoints.push(hit.start());
            }
            self.count += 1;
        }
    }

    fn row_start(&self, index: usize) -> usize {
        self.rows
            .get(index)
            .map_or(self.text.len(), |row| row.start)
    }

    fn through_cell(&self, grid: &Grid<Cell>, point: Point) -> usize {
        let index = (point.line.0 - grid.topmost_line().0) as usize;
        let row = &self.rows[index];
        if row.byte_columns {
            (row.start + point.column.0 + 1).min(self.row_start(index + 1))
        } else {
            row.start
                + glyphs(grid, point.line)
                    .take_while(|&(col, _, _)| col <= point.column.0)
                    .map(|(_, ch, marks)| byte_len(ch, marks))
                    .sum::<usize>()
        }
    }

    fn point_at(&self, grid: &Grid<Cell>, byte: usize) -> Point {
        let index = self.rows.partition_point(|row| row.start <= byte) - 1;
        let line = grid.topmost_line() + index as i32;
        let row = &self.rows[index];
        let offset = byte - row.start;
        let column = if row.byte_columns {
            offset
        } else {
            let mut end = 0;
            glyphs(grid, line)
                .find_map(|(col, ch, marks)| {
                    end += byte_len(ch, marks);
                    (offset < end).then_some(col)
                })
                .expect("a matched byte belongs to a visible glyph")
        };
        Point::new(line, Column(column))
    }

    fn matches_from(&self, start: usize) -> impl Iterator<Item = Range<usize>> + '_ {
        self.pattern
            .find_iter(&self.text[start..])
            .map(move |hit| start + hit.start()..start + hit.end())
    }

    fn points(&self, grid: &Grid<Cell>, bytes: Range<usize>) -> Hit {
        self.point_at(grid, bytes.start)..=self.point_at(grid, bytes.end - 1)
    }

    /// Start at the last match at or before the reader's position, wrapping at the top.
    pub fn near(&self, grid: &Grid<Cell>, point: Point) -> Option<usize> {
        let last = self.count.checked_sub(1)?;
        let boundary = self.through_cell(grid, point);
        let next = self.checkpoints.partition_point(|&start| start < boundary);
        let Some(block) = next.checked_sub(1) else {
            return Some(last);
        };
        let before = self
            .matches_from(self.checkpoints[block])
            .take(STRIDE)
            .take_while(|hit| hit.start < boundary)
            .count();
        Some(block * STRIDE + before - 1)
    }

    fn hit_bytes(&self, index: usize) -> Option<Range<usize>> {
        let start = *self.checkpoints.get(index / STRIDE)?;
        self.matches_from(start).nth(index % STRIDE)
    }

    pub fn hit(&self, grid: &Grid<Cell>, index: usize) -> Option<Hit> {
        self.hit_bytes(index).map(|hit| self.points(grid, hit))
    }

    /// Soft wraps preserve match order. If the count changed, keep the index
    /// only when the hit still occupies the same byte range.
    pub fn reflow(&mut self, grid: &Grid<Cell>, active: Option<usize>) -> Option<usize> {
        let count = self.count;
        let bytes = active.and_then(|index| self.hit_bytes(index));
        self.rebuild(grid);
        active.filter(|&index| self.count == count || self.hit_bytes(index) == bytes)
    }

    pub fn visible(&self, grid: &Grid<Cell>) -> Vec<Hit> {
        let top = grid.history_size() - grid.display_offset();
        let first = self.row_start(top);
        let end = self.row_start(top + grid.screen_lines());
        let block = self
            .checkpoints
            .partition_point(|&start| start < first)
            .saturating_sub(1);
        let Some(&start) = self.checkpoints.get(block) else {
            return Vec::new();
        };
        self.matches_from(start)
            .take_while(|hit| hit.start < end)
            .filter(|hit| hit.end > first)
            .map(|hit| self.points(grid, hit))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::{GridSize, Screen};
    use alacritty_terminal::term::Config;

    #[test]
    fn literal_hits_follow_visible_graphemes_across_soft_wraps_only() {
        let mut screen = Screen::new(GridSize::new(8, 4));
        screen.feed(
            "1234567界e\u{301}[Ok]\r\n\x1b[8mhidden\u{301}\x1b[0m\r\ncut\r\nhere".as_bytes(),
            |_| {},
        );
        let grid = screen.term.grid();
        let mut find = Search::literal("7界E\u{301}[ok]").unwrap().unwrap();
        find.rebuild(grid);
        assert_eq!(find.count(), 1);
        let hit = find.hit(grid, 0).unwrap();
        assert!(hit.start().line < hit.end().line);
        let selection = SelectionRange::new(*hit.start(), *hit.end(), false);
        assert_eq!(
            selected_query(grid, selection).as_deref(),
            Some("7界e\u{301}[Ok]")
        );
        for absent in ["hidden", "cuthere", "[o.]"] {
            let mut find = Search::literal(absent).unwrap().unwrap();
            find.rebuild(grid);
            assert_eq!(find.count(), 0, "{absent}");
        }
    }

    #[test]
    fn evicted_and_alternate_screen_cells_leave_the_results() {
        let mut screen = Screen::new(GridSize::new(20, 3));
        screen.term.set_options(Config {
            scrolling_history: 4,
            ..Config::default()
        });
        let mut find = Search::literal("mark").unwrap().unwrap();
        screen.feed(b"MARK early\r\n", |_| {});
        screen.feed(&b"log\r\n".repeat(8), |_| {});
        screen.feed(b"mark A mark B\r\n", |_| {});
        let grid = screen.term.grid();
        find.rebuild(grid);
        assert_eq!(find.count(), 2);
        let first = find.hit(grid, 0).unwrap();
        let last = find.hit(grid, 1).unwrap();
        assert_eq!(find.near(grid, *first.start()), Some(0));
        assert_eq!(find.near(grid, *last.start()), Some(1));
        assert_eq!(find.visible(grid), [first, last]);
        screen.feed(b"\x1b[?1049h", |_| {});
        find.rebuild(screen.term.grid());
        assert_eq!(find.count(), 0);
        screen.feed(b"\x1b[?1049l", |_| {});
        find.rebuild(screen.term.grid());
        assert_eq!(find.count(), 2);
    }

    #[test]
    fn copying_a_search_hit_cannot_reveal_concealed_cells() {
        use alacritty_terminal::{
            index::Side,
            selection::{Selection, SelectionType},
        };
        let mut screen = Screen::new(GridSize::new(20, 4));
        screen.feed(b"L\x1b[8mX\x1b[0mR\r\nL R", |_| {});
        let grid = screen.term.grid();
        let hidden = SelectionRange::new(
            Point::new(Line(0), Column(0)),
            Point::new(Line(0), Column(2)),
            false,
        );
        assert!(selected_query(grid, hidden).is_none());
        let mut find = Search::literal("L R").unwrap().unwrap();
        find.rebuild(grid);
        assert_eq!(find.count(), 1);
        let hit = find.hit(grid, 0).unwrap();
        let mut selection = Selection::new(SelectionType::Simple, *hit.start(), Side::Left);
        selection.update(*hit.end(), Side::Right);
        screen.term.selection = Some(selection);
        assert_eq!(screen.term.selection_to_string().as_deref(), Some("L R"));
    }

    #[test]
    fn navigation_and_highlighting_include_partial_hits_at_the_viewport_edges() {
        let mut screen = Screen::new(GridSize::new(13, 3));
        let text = "ab".repeat(400);
        screen.feed(text.as_bytes(), |_| {});
        screen
            .term
            .scroll_display(alacritty_terminal::grid::Scroll::Top);
        screen
            .term
            .scroll_display(alacritty_terminal::grid::Scroll::Delta(-10));
        let grid = screen.term.grid();
        let at =
            |byte: usize| Point::new(grid.topmost_line() + (byte / 13) as i32, Column(byte % 13));
        let expected: Vec<_> = text
            .match_indices("baba")
            .map(|(byte, word)| at(byte)..=at(byte + word.len() - 1))
            .collect();
        let mut find = Search::literal("baba").unwrap().unwrap();
        find.rebuild(grid);
        assert_eq!(find.count(), expected.len());
        for index in [0, STRIDE - 1, STRIDE, expected.len() - 1] {
            assert_eq!(find.hit(grid, index).as_ref(), Some(&expected[index]));
            assert_eq!(find.near(grid, *expected[index].start()), Some(index));
        }
        let top = Line(-(grid.display_offset() as i32));
        let end = top + grid.screen_lines() as i32;
        assert_eq!(
            find.visible(grid),
            expected
                .into_iter()
                .filter(|hit| hit.end().line >= top && hit.start().line < end)
                .collect::<Vec<_>>()
        );
    }
}
