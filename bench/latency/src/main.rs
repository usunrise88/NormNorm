//! Per-call latency of the library: `normnorm-latency FILE PASSES`, one input per line.
//! Prints `load <ns>` and then, for every pass, `pass <ns> <ns> …` in the order of the lines.

use std::hint::black_box;
use std::io::Write;
use std::time::Instant;

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().expect("usage: normnorm-latency FILE PASSES");
    let passes: usize = args.next().and_then(|p| p.parse().ok()).unwrap_or(5);
    let text = std::fs::read_to_string(&path).expect("cannot read the input file");
    let lines: Vec<&str> = text.lines().collect();

    let start = Instant::now();
    let normalizer = normnorm::Normalizer::new();
    black_box(normalizer.normalize("Тест 5 руб."));
    let load = start.elapsed();
    for line in lines.iter().take(3) {
        black_box(normalizer.normalize(line));
    }

    let mut out = std::io::stdout().lock();
    writeln!(out, "load {}", load.as_nanos()).unwrap();
    for _ in 0..passes {
        let times: Vec<String> = lines
            .iter()
            .map(|line| {
                let t = Instant::now();
                black_box(normalizer.normalize(black_box(line)));
                t.elapsed().as_nanos().to_string()
            })
            .collect();
        writeln!(out, "pass {}", times.join(" ")).unwrap();
    }
}
