//! `normnorm` — command line interface for the NormNorm Russian text normalizer.

use std::io::{self, Read, Write};
use std::process::ExitCode;
use std::time::Instant;

use normnorm::{Normalizer, Options, OrthoLexicon, Stage};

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
        --no-core           skip the core (numbers, dates, abbreviations, ё): only the stages below run
        --no-yo             do not restore \"ё\"
        --no-acronyms       do not expand acronyms (ТЭЦ, СГК, ...)
        --no-phone-pauses   no commas between groups of digits in phone numbers
        --translit-latin    roughly transliterate unknown Latin words (known words/acronyms/URLs are always read)
        --dict FILE         replace words by your own readings first: lines \"source=replacement\", \"#\" comments
        --keep-versions     leave \"версия 2.14.3\" as written (default: \"два точка четырнадцать точка три\")
        --street-numerals-nom  read \"пл. 40 лет Октября\" as \"сорок лет\" (default: genitive, \"сорока лет\")

STAGES (run after the core, in this order: agreement, grammar, orthoepy):
        --agreement MODE    off | check | fix: case and gender endings over the OpenCorpora dictionary (default off)
        --agreement-rules LIST  phrases,numerals,verbs,pronouns,predicates,relative (default: all)
        --speaker GENDER    female | male: the voice speaking the text, for \"я поняла\" / \"рад помочь\" (with --agreement)
        --skip-markup       leave <tags> (SSML) and {placeholders} exactly as written
        --grammar MODE      off | check | fix: case and ending agreement (default off);
                            check reports findings with --explain, fix applies the confident ones
        --fix-threshold X   minimal confidence for an auto-fix (default 0.8)
        --orthoepy MODE     off | safe | full: respell words into their spoken form (default off);
                            safe = lexicon + high-precision rules, full adds the morphology rules
        --lexicon FILE      user respelling lexicon (TSV: word<TAB>respelling[<TAB>rule id]), wins over every rule
        --source-text       print the text after grammar, before orthoepy (the reference for ASR checks)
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
    lexicon: Option<String>,
    source_text: bool,
    dict: Option<String>,
}

fn parse_args() -> Result<Args, String> {
    let mut a = Args {
        text: Vec::new(),
        file: None,
        output: None,
        lines: false,
        explain: false,
        bench: None,
        opts: Options::default(),
        lexicon: None,
        source_text: false,
        dict: None,
    };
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
            "--dict" => a.dict = Some(it.next().ok_or("--dict needs a path")?),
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
            "--no-core" => a.opts.core = false,
            "--no-yo" => a.opts.restore_yo = false,
            "--no-acronyms" => a.opts.expand_acronyms = false,
            "--no-phone-pauses" => a.opts.phone_pauses = false,
            "--translit-latin" => a.opts.translit_latin = true,
            "--street-numerals-nom" => a.opts.street_numerals_genitive = false,
            "--keep-versions" => a.opts.read_versions = false,
            "--agreement" => a.opts.agreement = it.next().ok_or("--agreement needs off, check or fix")?.parse()?,
            "--agreement-rules" => a.opts.agreement_rules = it.next().ok_or("--agreement-rules needs a list")?.parse()?,
            "--speaker" => a.opts.speaker = Some(it.next().ok_or("--speaker needs female or male")?.parse()?),
            "--skip-markup" => a.opts.skip_markup = true,
            "--grammar" => a.opts.grammar = it.next().ok_or("--grammar needs off, check or fix")?.parse()?,
            "--orthoepy" => a.opts.orthoepy = it.next().ok_or("--orthoepy needs off, safe or full")?.parse()?,
            "--fix-threshold" => {
                let v = it.next().ok_or("--fix-threshold needs a number")?;
                a.opts.grammar_fix_threshold = v.parse().map_err(|_| format!("--fix-threshold: not a number: {v}"))?;
            }
            "--lexicon" => a.lexicon = Some(it.next().ok_or("--lexicon needs a path")?),
            "--source-text" => a.source_text = true,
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
    let r = n.process(text);
    let mut err = io::stderr().lock();
    for e in &r.edits {
        let stage = match e.stage {
            Stage::Core => "core",
            Stage::Agreement => "agreement",
            Stage::Grammar => "grammar",
            Stage::Orthoepy => "orthoepy",
        };
        let _ = writeln!(
            err,
            "{:>8} {:>12}  {:>5}..{:<5} {:?} -> {:?}{}",
            stage,
            e.rule_id,
            e.span.start,
            e.span.end,
            e.before,
            e.after,
            if e.confidence < 1.0 { format!("   ({:.2})", e.confidence) } else { String::new() }
        );
    }
    for i in &r.issues {
        let sugg = match (&i.suggestion, i.candidates.len()) {
            (Some(s), _) => format!(" -> {s:?}"),
            (None, 0) => String::new(),
            (None, _) => format!(" -> one of {:?}", i.candidates),
        };
        let _ = writeln!(
            err,
            "   issue {:>12}  {:>5}..{:<5} {:?}{}   ({:.2}) {}",
            i.rule_id,
            i.span.start,
            i.span.end,
            // the span is in the input of the stage that found it: it need not be a boundary of the final text
            r.source_text.get(i.span.clone()).unwrap_or("…"),
            sugg,
            i.confidence,
            i.message
        );
    }
    for k in &r.skipped {
        let _ = writeln!(err, " skipped {}  {:>5}..{:<5} {:?}", k.rule_id, k.span.start, k.span.end, k.before);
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
    let mut n = Normalizer::with_options(a.opts);
    if let Some(path) = &a.lexicon {
        n = n.with_lexicon(OrthoLexicon::from_file(path)?);
    }
    if let Some(path) = &a.dict {
        let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}"))?;
        n = n.with_dictionary(normnorm::Dictionary::parse(&text)?);
    }

    if let Some(iters) = a.bench {
        bench(&n, &input, iters.max(1));
    }
    if a.explain {
        explain(&n, &input);
    }

    let mut out = String::with_capacity(input.len() * 2);
    let one = |s: &str| -> String { if a.source_text { n.process(s).source_text } else { n.normalize(s).into_owned() } };
    if a.lines {
        for line in input.split_inclusive('\n') {
            out.push_str(&one(line));
        }
    } else {
        out.push_str(&one(&input));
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
