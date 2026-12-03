//! Runs the golden files in `tests/golden/`: pairs of lines (input, expected),
//! separated by blank lines; `#` lines are comments; trailing whitespace is ignored.

use std::fs;

fn run(file: &str) {
    let path = format!("{}/../../tests/golden/{}", env!("CARGO_MANIFEST_DIR"), file);
    let src = fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {path}: {e}"));
    let n = normnorm::Normalizer::new();

    let mut cases: Vec<(String, String)> = Vec::new();
    let mut block: Vec<&str> = Vec::new();
    let flush = |block: &mut Vec<&str>, cases: &mut Vec<(String, String)>| {
        if block.is_empty() {
            return;
        }
        assert_eq!(block.len(), 2, "{file}: a case must have exactly 2 lines (input, expected), got {block:?}");
        cases.push((block[0].trim_end().to_string(), block[1].trim_end().to_string()));
        block.clear();
    };
    for line in src.lines() {
        if line.starts_with('#') {
            continue;
        }
        if line.trim().is_empty() {
            flush(&mut block, &mut cases);
        } else {
            block.push(line);
        }
    }
    flush(&mut block, &mut cases);

    let mut failures = Vec::new();
    for (input, expected) in &cases {
        let got = n.normalize(input);
        if got.trim_end() != expected {
            failures.push(format!("  input:    {input}\n  expected: {expected}\n  got:      {got}\n"));
        }
    }
    assert!(failures.is_empty(), "{file}: {}/{} cases failed:\n\n{}", failures.len(), cases.len(), failures.join("\n"));
}

#[test]
fn golden_utilities() {
    run("utilities.txt");
}

#[test]
fn golden_general() {
    run("general.txt");
}

#[test]
fn golden_notices() {
    run("notices.txt");
}

#[test]
fn golden_damga3() {
    run("damga3.txt");
}

#[test]
fn golden_ru_normalizr() {
    run("ru_normalizr.txt");
}
