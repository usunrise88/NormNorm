//! Evaluation against reference sets (see `eval/README.md`): prints a score per set and category and ratchets a baseline.
//!
//! * `cargo test --release --test eval -- --nocapture` — the scores;
//! * `EVAL_REPORT=failures.tsv cargo test ...` — every mismatch together with the actual output;
//! * `EVAL_UPDATE=1 cargo test ...` — rewrite `eval/baseline.txt` after an intentional change.
//!
//! A case listed in the baseline must keep passing; the scores themselves are information, not a threshold.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::PathBuf;

use normnorm::{Normalizer, Options};

struct Case {
    id: String,
    category: String,
    /// The reference was produced for TTS reading (latin words and acronyms are spoken), not the conservative mode.
    tts: bool,
    input: String,
    expected: String,
}

#[derive(Default, Clone, Copy)]
struct Score {
    total: usize,
    exact: usize,
    loose: usize,
}

impl Score {
    fn add(&mut self, exact: bool, loose: bool) {
        self.total += 1;
        self.exact += usize::from(exact);
        self.loose += usize::from(loose);
    }

    fn line(&self, name: &str) -> String {
        let pct = |n: usize| if self.total == 0 { 0.0 } else { n as f64 * 100.0 / self.total as f64 };
        format!(
            "{name:<44} {:>5}  exact {:>5} ({:>5.1}%)  loose {:>5} ({:>5.1}%)",
            self.total,
            self.exact,
            pct(self.exact),
            self.loose,
            pct(self.loose)
        )
    }
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(rel: &str) -> String {
    let path = root().join(rel);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

/// `id, category, mode, input, expected`, tab separated.
fn load_tsv(rel: &str) -> Vec<Case> {
    read(rel)
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            assert_eq!(f.len(), 5, "{rel}: a case has 5 columns: {l}");
            Case { id: f[0].into(), category: f[1].into(), tts: f[2] == "tts", input: unescape(f[3]), expected: unescape(f[4]) }
        })
        .collect()
}

/// `number, input, expected` (the damga golden set).
fn load_damga() -> Vec<Case> {
    read("tests/data/damga_set3.tsv")
        .lines()
        .filter(|l| !l.is_empty())
        .map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            assert_eq!(f.len(), 3, "damga: a case has 3 columns: {l}");
            Case { id: format!("damga/{:0>3}", f[0]), category: "damga".into(), tts: true, input: f[1].into(), expected: f[2].into() }
        })
        .collect()
}

/// Words and digits only: case, "ё", punctuation, quotes and dashes do not count.
fn loose(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut gap = false;
    for c in s.chars().flat_map(char::to_lowercase) {
        let c = if c == 'ё' { 'е' } else { c };
        if c.is_alphanumeric() {
            if gap && !out.is_empty() {
                out.push(' ');
            }
            gap = false;
            out.push(c);
        } else {
            gap = true;
        }
    }
    out
}

#[test]
fn eval_suite() {
    let sets: [(&str, Vec<Case>); 4] = [
        ("ru-normalizr/modern", load_tsv("eval/ru-normalizr/modern.tsv")),
        ("ru-normalizr/phones", load_tsv("eval/ru-normalizr/phones.tsv")),
        ("ru-normalizr/regressions", load_tsv("eval/ru-normalizr/regressions.tsv")),
        ("damga", load_damga()),
    ];
    let speaking = Normalizer::with_options(Options { translit_latin: true, ..Options::default() });
    let conservative = Normalizer::with_options(Options { expand_acronyms: false, ..Options::default() });

    let mut passing = BTreeSet::new();
    let mut known = BTreeSet::new();
    let mut by_set = Vec::new();
    let mut by_category: BTreeMap<String, Score> = BTreeMap::new();
    let mut report = String::from("id\tcategory\tmode\tinput\texpected\tgot\n");
    let mut outputs: BTreeMap<String, String> = BTreeMap::new();

    for (name, cases) in &sets {
        let mut score = Score::default();
        for case in cases {
            assert!(known.insert(case.id.clone()), "duplicate case id {}", case.id);
            let n = if case.tts { &speaking } else { &conservative };
            let got = n.normalize(&case.input);
            let exact = got == case.expected;
            let ok = exact || loose(&got) == loose(&case.expected);
            score.add(exact, ok);
            by_category.entry(format!("{name}/{}", case.category.split('/').next().unwrap_or(""))).or_default().add(exact, ok);
            if ok {
                passing.insert(case.id.clone());
            } else {
                let flat = |s: &str| s.replace('\n', "\\n").replace('\t', "\\t");
                let mode = if case.tts { "tts" } else { "safe" };
                let _ = writeln!(
                    report,
                    "{}\t{}\t{mode}\t{}\t{}\t{}",
                    case.id,
                    case.category,
                    flat(&case.input),
                    flat(&case.expected),
                    flat(&got)
                );
                outputs.insert(case.id.clone(), got.into_owned());
            }
        }
        by_set.push((*name, score));
    }

    println!("\n== eval: scores per set ==");
    for (name, score) in &by_set {
        println!("{}", score.line(name));
    }
    println!("\n== per category ==");
    for (name, score) in &by_category {
        println!("{}", score.line(name));
    }

    if let Ok(path) = std::env::var("EVAL_REPORT") {
        fs::write(&path, &report).unwrap_or_else(|e| panic!("cannot write {path}: {e}"));
    }

    let baseline_path = root().join("eval/baseline.txt");
    if std::env::var_os("EVAL_UPDATE").is_some() {
        let mut text = String::from("# Cases that pass (loose comparison) and must keep passing. Regenerate with EVAL_UPDATE=1.\n");
        for id in &passing {
            text.push_str(id);
            text.push('\n');
        }
        fs::write(&baseline_path, text).expect("cannot write the baseline");
        println!("\nbaseline updated: {} cases", passing.len());
        return;
    }

    let baseline: BTreeSet<String> = fs::read_to_string(&baseline_path)
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(str::to_string)
        .collect();
    let newly = passing.difference(&baseline).count();
    if newly > 0 {
        println!("\nnewly passing: {newly} (EVAL_UPDATE=1 locks them in)");
    }
    let lost: Vec<&String> = baseline.iter().filter(|id| !passing.contains(*id)).collect();
    let details: Vec<String> =
        lost.iter().take(25).map(|id| format!("{id}: {}", outputs.get(*id).map_or("(case removed)", String::as_str))).collect();
    assert!(lost.is_empty(), "{} baseline cases no longer pass:\n{}", lost.len(), details.join("\n"));
}
