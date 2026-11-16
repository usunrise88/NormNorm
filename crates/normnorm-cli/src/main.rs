//! `normnorm` — command line interface for the NormNorm Russian text normalizer.

use std::io::{self, Read, Write};
use std::process::ExitCode;
use std::time::Instant;

use normnorm::{Normalizer, Options};

const HELP: &str = "\
normnorm — Russian text normalizer for TTS

USAGE:
    normnorm [OPTIONS] [TEXT...]
    normnorm [OPTIONS] -f FILE
    echo \"в течение 2 часов\" | normnorm

Text is taken from the arguments, from --file, or from stdin (in that order).

OPTIONS:
    -f, --file FILE         read input from FILE (UTF-8; \"-\" = stdin)
    -o, --output FILE       write the result to FILE instead of stdout
        --lines             normalize each input line independently (default: whole input)
        --explain           print every applied rule to stderr
        --bench [N]         time N normalizations (default 1000) and print throughput to stderr
        --omit-one-thousand read 1753 as \"тысяча семьсот ...\" instead of \"одна тысяча ...\"
        --no-unitless-money do not read \"в размере 16286,82\" as rubles and kopecks
        --strict-dates      leave non-existent dates (31.11.2026) untouched
        --no-yo             do not restore \"ё\"
        --no-acronyms       do not expand acronyms (ТЭЦ, СГК, ...)
        --no-phone-pauses   no commas between groups of digits in phone numbers
        --translit-latin    roughly transliterate unknown Latin words (known words/acronyms/URLs are always read)
        --street-numerals-nom  read \"пл. 40 лет Октября\" as \"сорок лет\" (default: genitive, \"сорока лет\")
    -h, --help              show this help
    -V, --version           show the version
";

struct Args {
    text: Vec<String>,
    file: Option<String>,
    output: Option<String>,
    lines: bool,
    explain: bool,
    bench: Option<u32>,
    opts: Options,
}

fn parse_args() -> Result<Args, String> {
    let mut a = Args { text: Vec::new(), file: None, output: None, lines: false, explain: false, bench: None, opts: Options::default() };
    let mut it = std::env::args().skip(1).peekable();
    let mut only_text = false;
    while let Some(arg) = it.next() {
        if only_text {
            a.text.push(arg);
            continue;
        }
        match arg.as_str() {
            "--" => only_text = true,
            "-h" | "--help" => {
                print!("{HELP}");
                std::process::exit(0);
            }
            "-V" | "--version" => {
                println!("normnorm {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            "-f" | "--file" => a.file = Some(it.next().ok_or("--file needs a path")?),
            "-o" | "--output" => a.output = Some(it.next().ok_or("--output needs a path")?),
            "--lines" => a.lines = true,
            "--explain" => a.explain = true,
            "--bench" => {
                let n = match it.peek().and_then(|s| s.parse::<u32>().ok()) {
                    Some(n) => {
                        it.next();
                        n
                    }
                    None => 1000,
                };
                a.bench = Some(n);
            }
            "--omit-one-thousand" => a.opts.omit_one_thousand = true,
            "--no-unitless-money" => a.opts.unitless_money = false,
            "--strict-dates" => a.opts.strict_dates = true,
            "--no-yo" => a.opts.restore_yo = false,
            "--no-acronyms" => a.opts.expand_acronyms = false,
            "--no-phone-pauses" => a.opts.phone_pauses = false,
            "--translit-latin" => a.opts.translit_latin = true,
            "--street-numerals-nom" => a.opts.street_numerals_genitive = false,
            s if s.starts_with('-') && s.len() > 1 => return Err(format!("unknown option: {s}")),
            _ => a.text.push(arg),
        }
    }
    Ok(a)
}

fn read_input(a: &Args) -> Result<String, String> {
    if !a.text.is_empty() {
        return Ok(a.text.join(" "));
    }
    match a.file.as_deref() {
        Some("-") | None => {
            let mut s = String::new();
            io::stdin().read_to_string(&mut s).map_err(|e| format!("cannot read stdin: {e}"))?;
            Ok(s)
        }
        Some(path) => std::fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}")),
    }
}

fn explain(n: &Normalizer, text: &str) {
    let r = n.normalize_report(text);
    let mut err = io::stderr().lock();
    for e in &r.edits {
        let _ = writeln!(
            err,
            "{:>9?}  {:>5}..{:<5} {:?} -> {:?}{}",
            e.rule,
            e.src.start,
            e.src.end,
            &text[e.src.clone()],
            &r.output[e.out.clone()],
            if e.uncertain { "   (uncertain)" } else { "" }
        );
    }
    for w in &r.warnings {
        let _ = writeln!(err, "  warning  {:>5}..{:<5} {}", w.src.start, w.src.end, w.message);
    }
}

fn bench(n: &Normalizer, text: &str, iters: u32) {
    // warm up
    for _ in 0..(iters / 10).max(1) {
        std::hint::black_box(n.normalize(std::hint::black_box(text)));
    }
    let t = Instant::now();
    let mut out_len = 0usize;
    for _ in 0..iters {
        out_len += n.normalize(std::hint::black_box(text)).len();
    }
    let dt = t.elapsed();
    let bytes = text.len() as f64 * iters as f64;
    let secs = dt.as_secs_f64();
    eprintln!(
        "{} iterations of {} bytes: {:.3} ms total, {:.2} µs/iter, {:.1} MB/s (output {} bytes/iter)",
        iters,
        text.len(),
        secs * 1e3,
        secs * 1e6 / iters as f64,
        bytes / secs / 1e6,
        out_len / iters as usize
    );
}

fn run() -> Result<(), String> {
    let a = parse_args()?;
    let input = read_input(&a)?;
    let n = Normalizer::with_options(a.opts);

    if let Some(iters) = a.bench {
        bench(&n, &input, iters.max(1));
    }
    if a.explain {
        explain(&n, &input);
    }

    let mut out = String::with_capacity(input.len() * 2);
    if a.lines {
        for line in input.split_inclusive('\n') {
            out.push_str(&n.normalize(line));
        }
    } else {
        out.push_str(&n.normalize(&input));
    }
    match a.output {
        Some(path) => std::fs::write(&path, out).map_err(|e| format!("cannot write {path}: {e}")),
        None => {
            let mut stdout = io::stdout().lock();
            stdout.write_all(out.as_bytes()).map_err(|e| e.to_string())?;
            if !out.ends_with('\n') {
                stdout.write_all(b"\n").map_err(|e| e.to_string())?;
            }
            Ok(())
        }
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("normnorm: {e}");
            ExitCode::from(2)
        }
    }
}
