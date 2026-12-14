mod python;

use std::iter::Peekable;

use super::*;

const DIGITS: usize = u32::MAX.ilog10() as usize + 1;

fn previous(grid: &Grid<Cell>, point: Point) -> Option<Point> {
    let prev = grid.iter_from(point).prev()?;
    (prev.point.line == point.line || prev.flags().contains(Flags::WRAPLINE)).then_some(prev.point)
}

pub(super) fn after_word(grid: &Grid<Cell>, start: Point) -> bool {
    previous(grid, start).is_some_and(|p| grid[p].character().is_alphanumeric())
}

// Keep host:/dir links, but don't turn C:/dir into a remote /dir.
pub(super) fn after_prompt(grid: &Grid<Cell>, colon: Point, start: Point) -> bool {
    matches!(grid[start].character(), '/' | '~')
        && previous(grid, colon)
            .is_none_or(|p| !grid[p].character().is_ascii_alphabetic() || after_word(grid, p))
}

// A pointer may land on either number. Rewind at most two u32 fields and their colons,
// then let the normal path scanner decide whether the entire token is a link.
pub(super) fn anchor(grid: &Grid<Cell>, point: Point) -> Point {
    let mut anchor = point;
    let mut current = point;
    for _ in 0..2 * (DIGITS + 1) {
        let ch = grid[current].character();
        if ch != ':' && !ch.is_ascii_digit() {
            if anchor == point && python::MARKER.contains(ch) {
                return python::anchor(grid, current).unwrap_or(point);
            }
            break;
        }
        let Some(prev) = previous(grid, current) else {
            break;
        };
        if ch == ':' {
            anchor = prev;
        }
        current = prev;
    }
    anchor
}

fn number(cells: &mut Peekable<impl Iterator<Item = (Point, char)>>) -> Option<(u32, Point)> {
    let mut n = 0u32;
    let mut end = None;
    for _ in 0..DIGITS {
        let Some((point, ch)) = cells.next_if(|(_, ch)| ch.is_ascii_digit()) else {
            break;
        };
        n = n.checked_mul(10)?.checked_add(ch.to_digit(10)?)?;
        end = Some(point);
    }
    (n > 0).then_some((n, end?))
}

pub(super) struct Suffix {
    pub location: SourceLocation,
    pub end: Point,
    pub allow_bare_name: bool,
}

fn literal(cell: &Cell) -> char {
    if cell.flags().contains(Flags::HIDDEN) || cell.zerowidth().is_some() {
        '\0'
    } else {
        cell.character()
    }
}

pub(super) fn suffix(grid: &Grid<Cell>, range: &SelectionRange) -> Option<Suffix> {
    let mut cells = following(grid, range.end)
        .map(|(point, cell)| (point, literal(cell)))
        .peekable();
    if cells.peek().is_some_and(|(_, ch)| *ch == ',') {
        return python::suffix(grid, range, cells);
    }
    cells.next_if(|(_, ch)| *ch == ':')?;
    let (line, end) = number(&mut cells)?;
    let mut suffix = Suffix {
        location: SourceLocation { line, column: 1 },
        end,
        allow_bare_name: false,
    };
    let boundary = |next: Option<&(Point, char)>| {
        next.is_none_or(|(_, ch)| matches!(ch, ' ' | '\t' | ':' | ',' | ')' | ']' | '}'))
    };
    if !boundary(cells.peek()) {
        return None;
    }
    if cells.next_if(|(_, ch)| *ch == ':').is_some()
        && cells.peek().is_some_and(|(_, ch)| ch.is_ascii_digit())
    {
        // grep -n can put a date or other numeric text directly after the colon.
        let (column, end) = number(&mut cells)?;
        if boundary(cells.peek()) {
            suffix.location.column = column;
            suffix.end = end;
            suffix.allow_bare_name = true;
        }
    }
    Some(suffix)
}

pub(super) fn is_relative(path: &str, allow_bare_name: bool) -> bool {
    if path.starts_with('~') || path.contains(['\\', ':']) {
        return false;
    }
    if path.contains('/') {
        return true;
    }
    if path.contains('@') {
        return false;
    }
    // Without a column, a bare name can also be a host:port pair.
    const EXTENSIONS: &[&str] = &[
        "rs", "c", "cpp", "cc", "h", "hpp", "go", "py", "js", "jsx", "ts", "tsx", "java", "cs",
        "rb", "php", "sh", "toml", "yaml", "yml", "json", "txt", "log", "conf", "sql", "lua",
        "zig", "kt", "md", "vue", "css", "html",
    ];
    // Bare names such as Makefile must not match timestamps like 2026-12-14T12:34:56.
    (allow_bare_name && path.starts_with(|c: char| c.is_alphabetic() || c == '_'))
        || path
            .rsplit_once('.')
            .is_some_and(|(_, ext)| EXTENSIONS.contains(&ext))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::GridSize;
    use alacritty_terminal::{
        index::{Line, Side},
        selection::{Selection, SelectionType},
    };

    fn at(col: usize) -> Point {
        Point::new(Line(0), Column(col))
    }

    #[test]
    fn relative_diagnostic_needs_a_shell_directory_and_includes_both_numbers() {
        for (text, path) in [
            ("src/main.rs", "src/main.rs"),
            ("main.rs", "main.rs"),
            ("Makefile", "Makefile"),
            ("'build dir/a b.c'", "build dir/a b.c"),
        ] {
            let mut screen = Screen::new(GridSize::new(40, 3));
            screen.term.output_directory = Some("/work/".into());
            let target = format!("{text}:12:3");
            screen.feed(format!("{target}: error").as_bytes(), |_| {});
            for col in 0..target.len() {
                let hit = screen.path_at(at(col)).unwrap();
                assert_eq!(hit.path, format!("/work/{path}"));
                assert_eq!(
                    hit.location,
                    Some(SourceLocation {
                        line: 12,
                        column: 3
                    })
                );
                assert_eq!(hit.range.end, at(target.len() - 1));
            }
            assert!(screen.path_at(at(target.len())).is_none());
        }
    }

    #[test]
    fn grep_text_is_not_part_of_the_link_or_a_column() {
        for content in ["fn main() {}", "2026-12-14T12:34:56 INFO", "123abc"] {
            let mut screen = Screen::new(GridSize::new(50, 2));
            screen.term.output_directory = Some("/".into());
            screen.feed(format!("main.rs:42:{content}").as_bytes(), |_| {});
            let hit = screen.path_at(at(9)).unwrap();
            assert_eq!(hit.path, "/main.rs");
            assert_eq!(
                hit.location,
                Some(SourceLocation {
                    line: 42,
                    column: 1
                })
            );
            assert_eq!(hit.range.end, at(9));
            assert!(screen.path_at(at(11)).is_none());
        }
    }

    #[test]
    fn a_prompt_keeps_its_path_while_a_relative_position_can_wrap_after_the_colon() {
        let mut screen = Screen::new(GridSize::new(12, 6));
        screen.term.output_directory = Some("/work/".into());
        screen.feed(b"test@host:/x\r\nsrc/main.rs:123:4: error", |_| {});
        assert_eq!(screen.path_at(at(11)).unwrap().path, "/x");
        let target = Point::new(Line(2), Column(4));
        let hit = screen.path_at(target).unwrap();
        assert_eq!(hit.path, "/work/src/main.rs");
        assert_eq!(hit.range.end, target);
        let location = hit.location.unwrap();
        assert_eq!((location.line, location.column), (123, 4));
    }

    #[test]
    fn ports_drives_hidden_digits_and_invalid_positions_do_not_open_an_editor() {
        for text in [
            "host:22",
            "12:34:56",
            "2026-12-14T12:34:56 INFO",
            "db.example.org:443",
            "db.example.org:443: connection refused",
            "127.0.0.1:80",
            "https://example.org:80/main.rs:9",
            "C:/foo.rs:7",
            "C:\\foo.rs:7",
            "src/main.rs",
            "src/main.rs:0",
            "main.rs:5:0",
            "src/main.rs:4294967296:1",
            "src/main.rs:23ms",
            "main.rs:\x1b[8m123\x1b[0m",
            "src/main.rs:\r\n17:3",
        ] {
            let mut screen = Screen::new(GridSize::new(60, 3));
            screen.term.output_directory = Some("/work/".into());
            screen.feed(text.as_bytes(), |_| {});
            for col in 0..text.len() {
                assert!(screen.path_at(at(col)).is_none(), "{text} at {col}");
            }
        }
    }

    #[test]
    fn explicit_selection_and_quoted_numbers_are_literal_file_names() {
        let mut screen = Screen::new(GridSize::new(40, 3));
        screen.feed(b"/tmp/a:23 '/tmp/a:23'", |_| {});
        assert_eq!(screen.path_at(at(3)).unwrap().path, "/tmp/a");
        let mut selection = Selection::new(SelectionType::Simple, at(0), Side::Left);
        selection.update(at(8), Side::Right);
        screen.term.selection = Some(selection);
        for point in [at(3), at(8), at(19)] {
            let hit = screen.path_at(point).unwrap();
            assert_eq!(hit.path, "/tmp/a:23");
            assert_eq!(hit.location, None);
        }
    }
}
