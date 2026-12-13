use super::*;
use crate::terminal::{GridSize, Screen};
use alacritty_terminal::term::Config;

#[test]
fn switching_options_reindexes_wrapped_words_without_splitting_them() {
    let mut screen = Screen::new(GridSize::new(8, 6));
    screen.feed("error ERROR ERROR2 _ERROR ERROR中 eRRoR".as_bytes(), |_| {});
    let grid = screen.term.grid();
    let mut find = Search::literal("ERROR").unwrap().unwrap();
    find.rebuild(grid);
    assert_eq!(find.count(), 6);
    for (case, whole, expected) in [(true, false, 4), (false, true, 3), (true, true, 1)] {
        let mut next = Search::with_options("ERROR", case, whole).unwrap().unwrap();
        next.reuse_grid(find);
        assert_eq!(next.count(), expected);
        find = next;
    }
    let hit = find.hit(grid, 0).unwrap();
    assert!(hit.start().line < hit.end().line);
    let selection = SelectionRange::new(*hit.start(), *hit.end(), false);
    assert_eq!(selected_query(grid, selection).as_deref(), Some("ERROR"));
}

#[test]
fn whole_words_check_unicode_neighbours_even_for_punctuation_queries() {
    let mut screen = Screen::new(GridSize::new(80, 4));
    screen.feed(
        "错误率，错误。无错误 e\u{301} E C++x XC++ C++/.NET a.NET .NET5".as_bytes(),
        |_| {},
    );
    for query in ["错误", "e", "C++", ".NET"] {
        let mut find = Search::with_options(query, false, true).unwrap().unwrap();
        find.rebuild(screen.term.grid());
        assert_eq!(find.count(), 1, "{query}");
    }
}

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
    let at = |byte: usize| Point::new(grid.topmost_line() + (byte / 13) as i32, Column(byte % 13));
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
