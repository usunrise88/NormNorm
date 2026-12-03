//! Tests of the grammar and orthoepy stages: the golden files with mode directives
//! (`tests/golden/orthoepy.txt`, `tests/golden/grammar.txt`), idempotence, the user lexicon,
//! `source_text`, traceability and the name/agreement generators.

use std::fs;

use normnorm::grammar::Case;
use normnorm::{GrammarMode, Normalizer, Options, OrthoLexicon, OrthoepyMode, Stage};

fn opts(orthoepy: OrthoepyMode, grammar: GrammarMode) -> Options {
    Options { orthoepy, grammar, ..Options::default() }
}

fn run_golden(file: &str) -> usize {
    let path = format!("{}/../../tests/golden/{}", env!("CARGO_MANIFEST_DIR"), file);
    let src = fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {path}: {e}"));
    let mut o = OrthoepyMode::Off;
    let mut g = GrammarMode::Off;
    let mut block: Vec<String> = Vec::new();
    let mut failures = Vec::new();
    let mut count = 0;
    let mut check = |block: &mut Vec<String>, o: OrthoepyMode, g: GrammarMode, failures: &mut Vec<String>| {
        if block.is_empty() {
            return;
        }
        assert_eq!(block.len(), 2, "{file}: a case must have 2 lines, got {block:?}");
        count += 1;
        let n = Normalizer::with_options(opts(o, g));
        let (input, expected) = (&block[0], &block[1]);
        let r = n.process(input);
        let got = if let Some(rules) = expected.strip_prefix('!') {
            let ids: Vec<&str> = r.issues.iter().map(|i| i.rule_id).collect();
            let want: Vec<&str> = rules.split_whitespace().filter(|r| *r != "-").collect();
            if ids == want { expected.clone() } else { format!("! {} {:?}", ids.join(" "), r.issues) }
        } else {
            r.text.trim_end().to_string()
        };
        if got != *expected {
            failures.push(format!("  [{o:?} {g:?}] input:    {input}\n  expected: {expected}\n  got:      {got}\n"));
        }
        block.clear();
    };
    for line in src.lines() {
        if line.starts_with('#') {
            continue;
        }
        if let Some(d) = line.strip_prefix('@') {
            check(&mut block, o, g, &mut failures);
            for kv in d.split_whitespace() {
                match kv.split_once('=') {
                    Some(("orthoepy", v)) => o = v.parse().unwrap(),
                    Some(("grammar", v)) => g = v.parse().unwrap(),
                    _ => panic!("{file}: bad directive {line:?}"),
                }
            }
            continue;
        }
        if line.trim().is_empty() {
            check(&mut block, o, g, &mut failures);
        } else {
            block.push(line.trim_end().to_string());
        }
    }
    check(&mut block, o, g, &mut failures);
    assert!(failures.is_empty(), "{file}: {} failed:\n\n{}", failures.len(), failures.join("\n"));
    count
}

#[test]
fn golden_orthoepy() {
    assert!(run_golden("orthoepy.txt") >= 100);
}

#[test]
fn golden_grammar() {
    assert!(run_golden("grammar.txt") >= 50);
}

#[test]
fn golden_grammar_agreement() {
    assert!(run_golden("grammar_agreement.txt") >= 70);
}

/// All golden and real-data inputs of the repository.
fn corpus() -> Vec<String> {
    let root = format!("{}/../..", env!("CARGO_MANIFEST_DIR"));
    let mut out = Vec::new();
    for dir in ["tests/golden", "tests/data"] {
        for e in fs::read_dir(format!("{root}/{dir}")).unwrap() {
            let s = fs::read_to_string(e.unwrap().path()).unwrap();
            for l in s.lines() {
                if !l.starts_with(['#', '@', '!']) && !l.trim().is_empty() {
                    out.push(l.split('\t').next().unwrap().to_string());
                }
            }
        }
    }
    out
}

#[test]
fn idempotence() {
    for (o, g) in [
        (OrthoepyMode::Safe, GrammarMode::Off),
        (OrthoepyMode::Full, GrammarMode::Off),
        (OrthoepyMode::Full, GrammarMode::Fix),
        (OrthoepyMode::Off, GrammarMode::Fix),
    ] {
        let n = Normalizer::with_options(opts(o, g));
        let mut bad = Vec::new();
        for x in corpus() {
            let once = n.normalize(&x).into_owned();
            let twice = n.normalize(&once).into_owned();
            // the core is not fully idempotent on its own (it may re-read words it produced);
            // what must hold is that the stages add no change of their own on a second run
            let core = Normalizer::with_options(opts(OrthoepyMode::Off, GrammarMode::Off));
            let core_twice = core.normalize(&once).into_owned();
            if twice != once && core_twice == once {
                bad.push(format!("  {x}\n  1: {once}\n  2: {twice}"));
            }
        }
        assert!(bad.is_empty(), "[{o:?} {g:?}] not idempotent:\n{}", bad.join("\n"));
    }
}

#[test]
fn source_text_is_before_orthoepy() {
    let n = Normalizer::with_options(opts(OrthoepyMode::Safe, GrammarMode::Fix));
    let r = n.process("Что у вас 5 задолженности?");
    assert_eq!(r.source_text, "Что у вас пять задолженностей?");
    assert_eq!(r.text, "Што у вас пять задолженностей?");
    let stages: Vec<Stage> = r.edits.iter().map(|e| e.stage).collect();
    assert_eq!(stages, [Stage::Core, Stage::Grammar, Stage::Orthoepy]);
    let g = &r.edits[1];
    assert_eq!((g.rule_id.as_str(), g.before.as_str(), g.after.as_str()), ("num_noun", "пять задолженности", "пять задолженностей"));
    let o = &r.edits[2];
    assert_eq!(&r.source_text[o.span.clone()], "Что");
    assert_eq!((o.rule_id.as_str(), o.after.as_str()), ("chto", "Што"));
}

#[test]
fn modes_off_change_nothing() {
    let n = Normalizer::new();
    assert_eq!(n.normalize("Что его нет сегодня? Мы пошёл."), "Что его нет сегодня? Мы пошёл.");
}

#[test]
fn user_lexicon_wins() {
    let lex = OrthoLexicon::parse_user("# comment\nчто\tчто\nсегодня\tсиводня\tmy_rule\nдождь\tдошть\n").unwrap();
    let n = Normalizer::with_options(opts(OrthoepyMode::Safe, GrammarMode::Off)).with_lexicon(lex);
    let r = n.process("Что сегодня? Дождь.");
    assert_eq!(r.text, "Что сиводня? Дошть.");
    assert!(r.edits.iter().any(|e| e.rule_id == "my_rule"));
    assert!(OrthoLexicon::parse_user("одно поле").is_err());
}

#[test]
fn skipped_are_logged() {
    let n = Normalizer::with_options(opts(OrthoepyMode::Full, GrammarMode::Off));
    let r = n.process("Улица Толстого.");
    assert_eq!(r.text, "Улица Толстого.");
    assert_eq!(r.skipped.len(), 1);
    assert!(r.skipped[0].rule_id.starts_with("gen_ogo"));
}

#[test]
fn check_mode_reports_without_changing() {
    let n = Normalizer::with_options(opts(OrthoepyMode::Off, GrammarMode::Check));
    let r = n.process("У вас пять задолженности.");
    assert_eq!(r.text, "У вас пять задолженности.");
    assert_eq!(r.issues.len(), 1);
    let i = &r.issues[0];
    assert_eq!(i.suggestion.as_deref(), Some("пять задолженностей"));
    assert_eq!(&r.source_text[i.span.clone()], "пять задолженности");
    assert!(i.confidence >= 0.8);
}

#[test]
fn fix_threshold() {
    let mut o = opts(OrthoepyMode::Off, GrammarMode::Fix);
    o.grammar_fix_threshold = 0.99;
    let r = Normalizer::with_options(o).process("Мы пошёл.");
    assert_eq!(r.text, "Мы пошёл.");
    assert_eq!(r.issues[0].suggestion.as_deref(), Some("пошли"));
}

#[test]
fn generators() {
    use normnorm::morph::{agree, inflect};
    use normnorm::names::inflect_name;
    assert_eq!(agree(3, "задолженность").unwrap(), "задолженности");
    assert_eq!(agree(5, "задолженность").unwrap(), "задолженностей");
    assert_eq!(agree(1, "задолженность").unwrap(), "задолженность");
    assert_eq!(agree(11, "человек").unwrap(), "человек");
    assert_eq!(inflect("услуга", Case::Ins, true).unwrap(), "услугами");
    let (f, m, l) = inflect_name(Some("Пётр"), Some("Ильич"), Some("Чайковский"), Case::Dat, None);
    assert_eq!((f.unwrap(), m.unwrap(), l.unwrap()), ("Петру".into(), "Ильичу".into(), "Чайковскому".into()));
}
