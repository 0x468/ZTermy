use std::{hint::black_box, time::Instant};
use ztermy::terminal::{GridSize, Screen};

fn main() {
    println!("case,samples,median_ns,p95_ns");
    for (case, suffix) in [
        ("unbroken output", b"a".as_slice()),
        ("nearby path", b" /tmp/report"),
        ("quoted path", b" '/tmp/build outputs/report'"),
    ] {
        let mut screen = Screen::new(GridSize::new(111, 26));
        screen.feed(&vec![b'a'; 1_000_000], |_| {});
        screen.feed(suffix, |_| {});
        let mut point = screen.term.grid().cursor.point;
        point.column.0 -= 1;
        let mut samples = Vec::new();
        for _ in 0..30 {
            let started = Instant::now();
            black_box(screen.path_at(black_box(point)));
            samples.push(started.elapsed().as_nanos());
        }
        samples.sort();
        println!("{case},30,{},{}", samples[15], samples[28]);
    }
}
