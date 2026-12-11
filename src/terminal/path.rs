use alacritty_terminal::{
    grid::BidirectionalIterator,
    index::{Boundary, Point},
    selection::SelectionRange,
    term::cell::{Cell, Flags},
};

use super::{Screen, search::selected_query};

// Hover runs on the UI thread. An explicit keyboard selection can exceed this budget.
const HOVER_CELLS: usize = 4096;

pub struct PathHit {
    pub range: SelectionRange,
    pub path: String,
}

impl Screen {
    pub fn selected_path(&self) -> Option<PathHit> {
        let range = self.term.selection.as_ref()?.to_range(&self.term)?;
        self.path_in(range)
    }

    pub fn path_at(&self, point: Point) -> Option<PathHit> {
        let term = &self.term;
        let grid = term.grid();
        if let Some(range) = term.selection.as_ref().and_then(|s| s.to_range(term))
            && range.contains(point)
            && range.end <= range.start.add(grid, Boundary::Grid, HOVER_CELLS - 1)
            && let Some(hit) = self.path_in(range)
        {
            return Some(hit);
        }

        let separator = |cell: &Cell| {
            !cell
                .flags
                .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
                && term.semantic_escape_chars().contains(cell.c)
        };
        if separator(&grid[point]) {
            return None;
        }
        let mut left = grid.iter_from(point);
        let mut start = point;
        let mut cells = 1;
        while let Some(prev) = left.prev() {
            if (prev.point.line != start.line && !prev.flags.contains(Flags::WRAPLINE))
                || separator(prev.cell)
            {
                break;
            }
            if cells == HOVER_CELLS {
                return None;
            }
            start = prev.point;
            cells += 1;
        }
        if !matches!(grid[start].c, '/' | '~') {
            return None;
        }
        let mut end = point;
        for next in grid.iter_from(point) {
            if (next.point.line != end.line && !grid[end].flags.contains(Flags::WRAPLINE))
                || separator(next.cell)
            {
                break;
            }
            if cells == HOVER_CELLS {
                return None;
            }
            end = next.point;
            cells += 1;
        }
        self.path_in(SelectionRange::new(start, end, false))
            .filter(|hit| !hit.path.starts_with("//"))
    }

    fn path_in(&self, range: SelectionRange) -> Option<PathHit> {
        let grid = self.term.grid();
        let first = grid[range.start].c;
        if !matches!(first, '/' | '~' | '\'' | '"') {
            return None;
        }
        let mut path = selected_query(grid, range)?;
        if matches!(first, '\'' | '"') && path.len() > 1 && path.ends_with(first) {
            path.remove(0);
            path.pop();
        }
        let rooted = path.starts_with('/') || path.starts_with("~/") || path == "~";
        rooted.then_some(PathHit { range, path })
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
        assert_eq!((hit.range.start, hit.range.end), (at(0, 3), at(1, 4)));
        assert!(screen.path_at(at(0, 2)).is_none());
        assert!(screen.path_at(at(2, 9)).is_none());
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
