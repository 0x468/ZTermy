use alacritty_terminal::{grid::Row, term::cell::Cell};
use std::{hint::black_box, time::Instant};
use ztermy::terminal::{GridSize, Screen};

fn main() {
    println!(
        "cell_bytes={} row_bytes={}",
        size_of::<Cell>(),
        size_of::<Row<Cell>>()
    );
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
        (
            "Python traceback",
            b"  File \"/tmp/build outputs/report.py\", line 80",
            None,
        ),
        ("relative diagnostic", b" src/main.rs:123:45", Some("/work")),
    ] {
        let mut screen = Screen::new(GridSize::new(111, 26));
        screen.term.output_directory = cwd.map(Into::into);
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
    let plain = "0123456789".repeat(10) + "\r\n";
    let batch = plain.repeat(10_000);
    let mut screens = [
        Screen::new(GridSize::new(111, 26)),
        Screen::new(GridSize::new(111, 26)),
    ];
    screens[1].term.output_directory = Some("/home/user/project".into());
    let mut samples = [Vec::new(), Vec::new()];
    for round in 0..32 {
        for index in [round % 2, 1 - round % 2] {
            let start = Instant::now();
            screens[index].feed(black_box(batch.as_bytes()), |_| {});
            if round >= 2 {
                samples[index].push(start.elapsed().as_nanos());
            }
        }
    }
    for (label, mut times) in ["10k lines", "10k lines with directory"]
        .into_iter()
        .zip(samples)
    {
        times.sort_unstable();
        println!("{label},30,{},{}", times[15], times[28]);
    }
}
