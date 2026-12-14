use super::*;

pub(super) const MARKER: &str = ", line ";

// Only rewind across the traceback separator. A quoted argument followed by
// a comma and a different relative diagnostic must leave that link intact.
pub(super) fn anchor(grid: &Grid<Cell>, mut point: Point) -> Option<Point> {
    for _ in 0..MARKER.len() {
        let ch = grid[point].character();
        point = previous(grid, point)?;
        if ch == ',' {
            return (grid[point].character() == '"'
                && following(grid, point)
                    .take(MARKER.len())
                    .map(|(_, cell)| cell.character())
                    .eq(MARKER.chars()))
            .then_some(point);
        }
        if !MARKER.contains(ch) {
            break;
        }
    }
    None
}

pub(super) fn suffix(
    grid: &Grid<Cell>,
    range: &SelectionRange,
    mut cells: Peekable<impl Iterator<Item = (Point, char)>>,
) -> Option<Suffix> {
    let mut start = range.start;
    if grid[start].character() != '"' || following(grid, start).next()?.1.character() == '<' {
        return None;
    }
    for expected in "File ".chars().rev() {
        start = previous(grid, start)?;
        if literal(&grid[start]) != expected {
            return None;
        }
    }
    if previous(grid, start).is_some_and(|prev| {
        let ch = grid[prev].character();
        ch.is_alphanumeric() || ch == '_'
    }) {
        return None;
    }
    for expected in MARKER.chars() {
        cells.next_if(|(_, ch)| *ch == expected)?;
    }
    let (line, end) = number(&mut cells)?;
    // SyntaxError ends after the number, other frames append ", in <name>".
    if cells.peek().is_some_and(|(_, ch)| !matches!(ch, ',' | ' ')) {
        return None;
    }
    Some(Suffix {
        location: SourceLocation { line, column: 1 },
        end,
        allow_bare_name: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::GridSize;
    use alacritty_terminal::index::Line;

    #[test]
    fn wrapped_traceback_links_the_quoted_name_through_the_last_digit() {
        let mut screen = Screen::new(GridSize::new(12, 5));
        screen.feed(
            "  File \"\x1b[35m/tmp/报告 1.py\x1b[0m\", line \x1b[35m83\x1b[0m, in main".as_bytes(),
            |_| {},
        );
        let at = |n: usize| Point::new(Line((n / 12) as i32), Column(n % 12));
        for i in 7..=31 {
            let hit = screen.path_at(at(i)).unwrap();
            assert_eq!(hit.path, "/tmp/报告 1.py");
            assert_eq!((hit.range.start, hit.range.end), (at(7), at(31)));
            assert_eq!(
                hit.location,
                Some(SourceLocation {
                    line: 83,
                    column: 1
                })
            );
        }
        assert!(screen.path_at(at(32)).is_none());
    }

    #[test]
    fn syntax_error_needs_a_real_file_and_a_visible_line_number() {
        let mut screen = Screen::new(GridSize::new(60, 8));
        screen.term.output_directory = Some("/work".into());
        screen.feed(
            concat!(
                "  File \"src/task.py\", line 7\r\n",
                "  File \"<stdin>\", line 3\r\n",
                "  File \"<frozen pkg/main.py>\", line 4\r\n",
                "  myFile \"src/task.py\", line 3\r\n",
                "  File \"src/task.py\", line \x1b[8m5\x1b[0m\r\n",
                "  File \"src/task.py\", line 9ms\r\n",
                "  File \"src/task.py\",\r\n line 7",
            )
            .as_bytes(),
            |_| {},
        );
        let in_path = |row| Point::new(Line(row), Column(11));
        let hit = screen.path_at(in_path(0)).unwrap();
        assert_eq!(hit.path, "/work/src/task.py");
        assert_eq!(hit.location.unwrap().line, 7);
        for row in 1..=6 {
            assert!(screen.path_at(in_path(row)).is_none(), "{row}");
        }
    }
}
