use std::{hint::black_box, time::Instant};
use ztermy::terminal::{GridSize, Screen};

fn main() {
    println!("case,samples,median_ns,p95_ns");
    for (case, suffix, cwd) in [
        ("unbroken output", b"a".as_slice(), None),
        ("nearby path", b" /tmp/report", None),
        ("quoted path", b" '/tmp/build outputs/report'", None),
        (
            "quoted diagnostic",
            b" '/tmp/build outputs/report':80:3",
            None,
        ),
        ("relative diagnostic", b" src/main.rs:123:45", Some("/work")),
    ] {
        let mut screen = Screen::new(GridSize::new(111, 26));
        screen.feed(&vec![b'a'; 1_000_000], |_| {});
        screen.feed(suffix, |_| {});
        let mut point = screen.term.grid().cursor.point;
        point.column.0 -= 1;
        let mut samples = Vec::new();
        for _ in 0..30 {
            let started = Instant::now();
            black_box(screen.path_at(black_box(point), cwd));
            samples.push(started.elapsed().as_nanos());
        }
        samples.sort();
        println!("{case},30,{},{}", samples[15], samples[28]);
    }
}
