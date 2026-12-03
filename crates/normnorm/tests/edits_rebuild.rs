//! The edits of every stage are the whole difference between the stage's input and output: replacing each edit's
//! `before` by its `after` (by the byte ranges the edit reports) rebuilds the output exactly. A consumer that moves
//! something along with the text (the stress marks of a TTS caller) depends on it.

use normnorm::{GrammarMode, Normalizer, Options, OrthoepyMode, Stage, StageEdit};

fn rebuild(input: &str, edits: &[&StageEdit]) -> String {
    let mut out = String::new();
    let mut pos = 0;
    for e in edits {
        assert!(pos <= e.span.start && e.span.start <= e.span.end, "ascending and not overlapping: {e:?}");
        assert_eq!(&input[e.span.clone()], e.before, "{e:?}");
        out.push_str(&input[pos..e.span.start]);
        out.push_str(&e.after);
        pos = e.span.end;
    }
    out.push_str(&input[pos..]);
    out
}

fn lines() -> Vec<String> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests");
    let mut out = Vec::new();
    for dir in ["data", "golden"] {
        for entry in std::fs::read_dir(root.join(dir)).unwrap() {
            let path = entry.unwrap().path();
            let text = std::fs::read_to_string(&path).unwrap();
            for line in text.lines() {
                for field in line.split('\t') {
                    if field.chars().count() > 12 {
                        out.push(field.to_string());
                    }
                }
            }
        }
    }
    out
}

#[test]
fn the_edits_of_every_stage_rebuild_its_output() {
    let n = Normalizer::with_options(Options { grammar: GrammarMode::Fix, orthoepy: OrthoepyMode::Full, ..Options::default() });
    let all = lines();
    assert!(all.len() > 100);
    for text in all {
        let r = n.process(&text);
        let of = |s: Stage| r.edits.iter().filter(|e| e.stage == s).collect::<Vec<_>>();
        let core = rebuild(&text, &of(Stage::Core));
        // the grammar stage worked on the core's output, which only the core's own report knows
        assert_eq!(core, n.normalize_report(&text).output, "core: {text}");
        let source = rebuild(&core, &of(Stage::Grammar));
        assert_eq!(source, r.source_text, "grammar: {text}");
        assert_eq!(rebuild(&source, &of(Stage::Orthoepy)), r.text, "orthoepy: {text}");
    }
}
