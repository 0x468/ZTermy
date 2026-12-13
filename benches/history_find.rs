use std::{hint::black_box, time::Instant};

use alacritty_terminal::{grid::Dimensions, index::Point};
use ztermy::terminal::{GridSize, Screen, search::Search};

fn main() {
    let mut screen = Screen::new(GridSize::new(111, 26));
    screen.feed(&vec![b'a'; 1_000_000], |_| {});
    screen.feed(b"INCIDENT[42]", |_| {});
    let grid = screen.term.grid();
    let origin = Point::new(grid.bottommost_line(), grid.last_column());

    println!("query,count,rebuild_us,near_us,hit_us,viewport_us,four_edits_us");
    for query in ["incident[42]", "zzz", "a"] {
        for _ in 0..5 {
            let mut search = Search::literal(query).unwrap().unwrap();
            let start = Instant::now();
            search.rebuild(grid);
            let indexed = Instant::now();
            let active = black_box(search.near(grid, origin));
            let located = Instant::now();
            black_box(active.and_then(|index| search.hit(grid, index)));
            let selected = Instant::now();
            black_box(search.visible(grid));
            println!(
                "{query},{},{},{},{},{},",
                search.count(),
                (indexed - start).as_micros(),
                (located - indexed).as_micros(),
                (selected - located).as_micros(),
                selected.elapsed().as_micros()
            );
        }
    }

    // Type four characters into an existing search over a stationary log.
    for _ in 0..6 {
        for reuse in [false, true] {
            let mut previous = Search::literal("incident").unwrap().unwrap();
            previous.rebuild(grid);
            let start = Instant::now();
            for query in ["incident[", "incident[4", "incident[42", "incident[42]"] {
                let mut next = Search::literal(query).unwrap().unwrap();
                if reuse {
                    next.reuse_grid(previous);
                } else {
                    drop(previous);
                    next.rebuild(grid);
                }
                let index = next.near(grid, origin).unwrap();
                black_box(next.hit(grid, index).unwrap());
                previous = next;
            }
            let elapsed = start.elapsed().as_micros();
            println!("reuse_{reuse},{},,,,,{elapsed}", previous.count());
        }
    }
}
