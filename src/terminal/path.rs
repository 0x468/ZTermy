mod diagnostic;

use alacritty_terminal::{
    grid::{BidirectionalIterator, Dimensions, Grid},
    index::{Boundary, Column, Line, Point},
    selection::SelectionRange,
    term::cell::{Cell, Flags},
};

use super::{Screen, search::selected_query};

// Hover runs on the UI thread. An explicit keyboard selection can exceed this budget.
const HOVER_CELLS: usize = 4096;

pub struct PathHit {
    pub range: SelectionRange,
    pub path: String,
    pub location: Option<SourceLocation>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceLocation {
    pub line: u32,
    pub column: u32,
}

fn first_quote(grid: &Grid<Cell>, point: Point) -> Option<Point> {
    let is_quote = |cell: &Cell| matches!(cell.character(), '\'' | '"');
    let row = &grid[point.line];
    // No closing quote on the final row: skip the entire wrapped prefix.
    if !row[grid.last_column()].flags().contains(Flags::WRAPLINE)
        && !row[point.column..].iter().take(HOVER_CELLS).any(is_quote)
    {
        return None;
    }

    let limit = point.sub(grid, Boundary::Grid, HOVER_CELLS - 1);
    let mut end = point;
    let mut first = None;
    loop {
        let row = &grid[end.line];
        let from = if end.line == limit.line {
            limit.column.0
        } else {
            0
        };
        if let Some(col) = row[Column(from)..end.column + 1].iter().position(is_quote) {
            first = Some(Point::new(end.line, Column(from + col)));
        }
        if end.line == limit.line {
            break;
        }
        end = Point::new(end.line - 1, grid.last_column());
        if !grid[end].flags().contains(Flags::WRAPLINE) {
            break;
        }
    }

    first
}

fn following(grid: &Grid<Cell>, point: Point) -> impl Iterator<Item = (Point, &Cell)> {
    grid.iter_from(point)
        .take_while(|cell| {
            cell.point.column.0 != 0
                || grid[cell.point.line - 1i32][grid.last_column()]
                    .flags()
                    .contains(Flags::WRAPLINE)
        })
        .map(|cell| (cell.point, cell.cell))
}

fn quoted_range(grid: &Grid<Cell>, point: Point, has_cwd: bool) -> Option<SelectionRange> {
    let first = first_quote(grid, point)?;
    let mut cells = std::iter::once((first, &grid[first]))
        .chain(following(grid, first))
        .peekable();
    while let Some((start, cell)) = cells.next() {
        if start > point {
            break;
        }
        let quote = cell.character();
        if !matches!(quote, '\'' | '"') {
            continue;
        }
        if !matches!(cells.peek()?.1.character(), '/' | '~')
            && (!has_cwd || diagnostic::after_word(grid, start))
        {
            continue;
        }
        let last = start.add(grid, Boundary::Grid, HOVER_CELLS - 1);
        while let Some((end, cell)) = cells.next() {
            if end > last {
                return None;
            }
            if cell.character() != quote {
                continue;
            }
            // The file panel encodes a literal apostrophe as the POSIX sequence '\''.
            if quote == '\''
                && cells.peek().is_some_and(|(_, c)| c.character() == '\\')
                && grid
                    .iter_from(end)
                    .take(3)
                    .map(|c| c.character())
                    .eq(r"\''".chars())
            {
                cells.nth(2);
                continue;
            }
            if point <= end {
                return Some(SelectionRange::new(start, end, false));
            }
            break;
        }
    }
    None
}

impl Screen {
    pub fn selected_path(&self) -> Option<PathHit> {
        let range = self.term.selection.as_ref()?.to_range(&self.term)?;
        self.path_in(range, None)
    }

    pub fn path_at(&self, point: Point) -> Option<PathHit> {
        let term = &self.term;
        let grid = term.grid();
        if let Some(range) = term.selection.as_ref().and_then(|s| s.to_range(term))
            && range.contains(point)
            && range.end <= range.start.add(grid, Boundary::Grid, HOVER_CELLS - 1)
            && let Some(hit) = self.path_in(range, None)
        {
            return Some(hit);
        }

        let anchor = diagnostic::anchor(grid, point);
        let has_cwd = grid[point.line].directory().is_some();
        let range =
            quoted_range(grid, anchor, has_cwd).or_else(|| self.bare_range(anchor, has_cwd))?;
        let suffix = diagnostic::suffix(grid, &range);
        let mut hit = self.path_in(range, suffix.as_ref())?;
        if hit.path.starts_with("//") {
            return None;
        }
        if let Some(suffix) = suffix {
            if suffix.end > range.start.add(grid, Boundary::Grid, HOVER_CELLS - 1) {
                return None;
            }
            hit.location = Some(suffix.location);
            hit.range.end = suffix.end;
        }
        hit.range.contains(point).then_some(hit)
    }

    fn bare_range(&self, point: Point, has_cwd: bool) -> Option<SelectionRange> {
        let term = &self.term;
        let grid = term.grid();
        let separator = |cell: &Cell| {
            !cell
                .flags()
                .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
                && term.semantic_escape_chars().contains(cell.character())
        };
        if separator(&grid[point]) {
            return None;
        }
        let mut left = grid.iter_from(point);
        let mut start = point;
        let mut cells = 1;
        while let Some(prev) = left.prev() {
            if prev.point.line != start.line && !prev.flags().contains(Flags::WRAPLINE) {
                break;
            }
            if matches!(prev.character(), '\'' | '"')
                || (prev.character() == ':' && !diagnostic::after_prompt(grid, prev.point, start))
            {
                return None;
            }
            if separator(prev.cell) {
                break;
            }
            if cells == HOVER_CELLS {
                return None;
            }
            start = prev.point;
            cells += 1;
        }
        if !has_cwd && !matches!(grid[start].character(), '/' | '~') {
            return None;
        }
        let mut end = point;
        for (next, cell) in following(grid, point) {
            if separator(cell) {
                break;
            }
            if cells == HOVER_CELLS {
                return None;
            }
            end = next;
            cells += 1;
        }
        Some(SelectionRange::new(start, end, false))
    }

    fn path_in(
        &self,
        range: SelectionRange,
        relative: Option<&diagnostic::Suffix>,
    ) -> Option<PathHit> {
        let grid = self.term.grid();
        let first = grid[range.start].character();
        if relative.is_none() && !matches!(first, '/' | '~' | '\'' | '"') {
            return None;
        }
        let mut path = selected_query(grid, range)?;
        if matches!(first, '\'' | '"') && path.len() > 1 && path.ends_with(first) {
            path.remove(0);
            path.pop();
            if first == '\'' && path.contains(r"'\''") {
                path = path.replace(r"'\''", "'");
            }
        }
        if !path.starts_with('/') && !path.starts_with("~/") && path != "~" {
            let suffix = relative?;
            let base = grid[range.start.line].directory()?;
            let lines = range.start.line.0 + 1..=suffix.end.line.0;
            if !diagnostic::is_relative(&path, suffix.allow_bare_name)
                || lines
                    .into_iter()
                    .any(|i| grid[Line(i)].directory() != Some(base))
            {
                return None;
            }
            path = format!("{}/{}", base.trim_end_matches('/'), path);
        }
        Some(PathHit {
            range,
            path,
            location: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::GridSize;
    use alacritty_terminal::{
        index::{Column, Line, Side},
        selection::{Selection, SelectionType},
    };

    fn at(row: i32, col: usize) -> Point {
        Point::new(Line(row), Column(col))
    }

    #[test]
    fn remote_paths_follow_visible_wrapped_text_and_leave_urls_alone() {
        let mut screen = Screen::new(GridSize::new(10, 8));
        screen.feed(
            "ok /var/界e\u{301}.log:17\r\nhttps://x/file".as_bytes(),
            |_| {},
        );
        let hit = screen.path_at(at(0, 9)).unwrap();
        assert_eq!(hit.path, "/var/界e\u{301}.log");
        assert_eq!((hit.range.start, hit.range.end), (at(0, 3), at(1, 7)));
        let location = hit.location.unwrap();
        assert_eq!((location.line, location.column), (17, 1));
        assert!(screen.path_at(at(0, 2)).is_none());
        assert!(screen.path_at(at(2, 9)).is_none());
    }

    #[test]
    fn quoted_links_include_spaces_and_wide_cells_on_both_sides_of_a_wrap() {
        let mut screen = Screen::new(GridSize::new(10, 8));
        screen.feed(
            "log \"/tmp/记录 1.log\":17\r\n'~/build outputs'".as_bytes(),
            |_| {},
        );
        for point in [at(0, 5), at(1, 1), at(1, 4), at(1, 9), at(2, 2)] {
            let hit = screen.path_at(point).unwrap();
            assert_eq!(hit.path, "/tmp/记录 1.log");
            assert_eq!((hit.range.start, hit.range.end), (at(0, 4), at(2, 3)));
            assert_eq!(hit.location.unwrap().line, 17);
        }
        assert!(screen.path_at(at(2, 4)).is_none());
        assert_eq!(screen.path_at(at(4, 2)).unwrap().path, "~/build outputs");
    }

    #[test]
    fn file_panel_shell_argument_round_trips_through_hover_and_selection() {
        let mut screen = Screen::new(GridSize::new(64, 4));
        let argument = r"'/build'\''s/$logs/报告 $(date).txt'";
        let path = "/build's/$logs/报告 $(date).txt";
        screen.feed(argument.as_bytes(), |_| {});
        let hit = screen.path_at(at(0, 24)).unwrap();
        assert_eq!(hit.path, path);
        assert_eq!(screen.path_at(at(0, 3)).unwrap().path, path);
        let mut selection = Selection::new(SelectionType::Simple, hit.range.start, Side::Left);
        selection.update(hit.range.end, Side::Right);
        screen.term.selection = Some(selection);
        assert_eq!(screen.selected_path().unwrap().path, path);
    }

    #[test]
    fn quoted_links_stay_on_one_visible_logical_line() {
        let mut screen = Screen::new(GridSize::new(70, 6));
        screen.feed(
            b"'/first log' \"/second file\"\r\n'/tmp/missing\r\npart'\r\n\"/tmp/a \x1b[8msecret\x1b[0m b\"\r\n'https://x/file'\r\n'//server/share'",
            |_| {},
        );
        assert_eq!(screen.path_at(at(0, 8)).unwrap().path, "/first log");
        assert_eq!(screen.path_at(at(0, 22)).unwrap().path, "/second file");
        for point in [
            at(0, 12),
            at(1, 3),
            at(2, 0),
            at(3, 2),
            at(3, 16),
            at(4, 11),
            at(5, 4),
        ] {
            assert!(screen.path_at(point).is_none(), "{point:?}");
        }
    }

    #[test]
    fn hover_budget_does_not_limit_an_explicit_path_selection() {
        let mut screen = Screen::new(GridSize::new(80, 60));
        let path = format!("/tmp/{}", "x".repeat(HOVER_CELLS));
        screen.feed(format!("'{path}'").as_bytes(), |_| {});
        let grid = screen.term.grid();
        let end = grid.cursor.point.sub(grid, Boundary::Grid, 1);
        assert!(screen.path_at(at(0, 3)).is_none());
        assert!(screen.path_at(end.sub(grid, Boundary::Grid, 1)).is_none());
        let mut selection = Selection::new(SelectionType::Simple, at(0, 0), Side::Left);
        selection.update(end, Side::Right);
        screen.term.selection = Some(selection);
        assert_eq!(screen.selected_path().unwrap().path, path);
    }

    #[test]
    fn selection_preserves_spaces_and_never_joins_separate_output_lines() {
        let mut screen = Screen::new(GridSize::new(12, 5));
        screen.feed("'~/build logs/汇总'\r\n/tmp/other".as_bytes(), |_| {});
        let mut selection = Selection::new(SelectionType::Simple, at(0, 0), Side::Left);
        selection.update(at(1, 6), Side::Right);
        screen.term.selection = Some(selection);
        assert_eq!(screen.selected_path().unwrap().path, "~/build logs/汇总");
        assert_eq!(screen.path_at(at(0, 7)).unwrap().path, "~/build logs/汇总");
        screen
            .term
            .selection
            .as_mut()
            .unwrap()
            .update(at(2, 9), Side::Right);
        assert!(screen.selected_path().is_none());
    }
}
