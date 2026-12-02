//! The agreement rules above a single word pair (`gen_attr`, `coord`, `num_case`, streets after prepositions):
//! the phrase of a real Forge test, which no threshold used to fix, its trace, and the dictionary behind it.
//! The broad table of cases is `tests/golden/grammar_agreement.txt` (run by `modes.rs`).

use normnorm::grammar::Case;
use normnorm::morph::analyze_noun;
use normnorm::{GrammarMode, Normalizer, Options, OrthoepyMode, Stage};

/// The phrase of the owner's test (agent «Тест нормализации», robot «Подтверждение заказа Искра Тех»).
const PHRASE: &str = "Конечно, ничего скучного не будет, что бы он ни говорил: пятнадцатого марта две тысячи двадцать шестого года \
    в восемнадцать тридцать ждём его на углу улица Пушкина и улица Мира, дом двадцать один, — придём с двадцати одного гостем и тремя тортами";

const FIXED: &str = "Конечно, ничего скучного не будет, что бы он ни говорил: пятнадцатого марта две тысячи двадцать шестого года \
    в восемнадцать тридцать ждём его на углу улицы Пушкина и улицы Мира, дом двадцать один, — придём с двадцатью одним гостем и тремя тортами";

fn fix_at(threshold: f32) -> Normalizer {
    Normalizer::with_options(Options { grammar: GrammarMode::Fix, grammar_fix_threshold: threshold, ..Options::default() })
}

#[test]
fn the_phrase_is_fixed_at_every_threshold() {
    for t in [0.5, 0.6, 0.7, 0.8, 0.9, 0.95, 1.0] {
        let r = fix_at(t).process(PHRASE);
        assert_eq!(r.text, FIXED, "threshold {t}");
        assert_eq!(r.source_text, FIXED, "threshold {t}");
        assert!(r.issues.is_empty(), "threshold {t}: left {:?}", r.issues);
    }
}

#[test]
fn the_phrase_trace() {
    let r = fix_at(0.8).process(PHRASE);
    let g: Vec<(&str, &str, &str)> = r
        .edits
        .iter()
        .filter(|e| e.stage == Stage::Grammar)
        .map(|e| (e.rule_id.as_str(), e.before.as_str(), e.after.as_str()))
        .collect();
    assert_eq!(
        g,
        [
            ("gen_attr", "улица", "улицы"),
            ("coord", "улица", "улицы"),
            ("num_case", "двадцати одного", "двадцатью одним"),
        ]
    );
    // the spans are in the core's output and rebuild the text
    let mut out = String::new();
    let mut at = 0;
    for e in r.edits.iter().filter(|e| e.stage == Stage::Grammar) {
        assert!(e.span.start >= at, "edits overlap or are out of order");
        out.push_str(&PHRASE[at..e.span.start]);
        out.push_str(&e.after);
        at = e.span.end;
    }
    out.push_str(&PHRASE[at..]);
    assert_eq!(out, FIXED);
    assert!(r.edits.iter().filter(|e| e.stage == Stage::Grammar).all(|e| e.confidence >= 0.9), "{:?}", r.edits);
    // the dates in words, "дом двадцать один", "ничего скучного" and "ждём его" are right: nothing else is touched
    assert_eq!(r.edits.iter().filter(|e| e.stage == Stage::Grammar).count(), 3);
    assert_eq!(r.edits.iter().filter(|e| e.stage == Stage::Core).count(), 0, "the numbers are already words");
}

#[test]
fn the_phrase_in_check_mode_reports_and_changes_nothing() {
    let n = Normalizer::with_options(Options { grammar: GrammarMode::Check, ..Options::default() });
    let r = n.process(PHRASE);
    assert_eq!(r.text, PHRASE);
    let found: Vec<(&str, Option<&str>)> = r.issues.iter().map(|i| (i.rule_id, i.suggestion.as_deref())).collect();
    assert_eq!(
        found,
        [("gen_attr", Some("улицы")), ("coord", Some("улицы")), ("num_case", Some("двадцатью одним"))]
    );
}

#[test]
fn fixed_phrase_is_stable() {
    for t in [0.5, 1.0] {
        let n = fix_at(t);
        assert_eq!(n.normalize(FIXED), FIXED, "a correct phrase is not touched (threshold {t})");
    }
}

#[test]
fn the_phrase_through_all_stages() {
    // orthoepy runs after grammar and works on the fixed text
    let n = Normalizer::with_options(Options { grammar: GrammarMode::Fix, orthoepy: OrthoepyMode::Safe, ..Options::default() });
    let r = n.process(PHRASE);
    assert_eq!(r.source_text, FIXED);
    assert!(r.text.contains("улицы Пушкина и улицы Мира"));
    assert!(r.text.contains("с двадцатью одним гостем"));
}

#[test]
fn the_abbreviation_form_gives_the_same_text() {
    // "ул." is read by the core in the nominative after "на углу"; grammar makes it genitive
    let a = "Ждём его на углу ул. Пушкина и ул. Мира, дом 21, придём с двадцати одного гостем.";
    let r = fix_at(0.8).process(a);
    assert_eq!(r.text, "Ждём его на углу улицы Пушкина и улицы Мира, дом двадцать один, придём с двадцатью одним гостем.");
    assert_eq!(r.edits.iter().filter(|e| e.stage == Stage::Core).count(), 4);
}

#[test]
fn guest_is_masculine() {
    // "гость" ends in "-ость" but is masculine: "двадцать один гость" is right (it used to become "одна гость")
    let r = fix_at(0.5).process("Двадцать один гость.");
    assert_eq!(r.text, "Двадцать один гость.");
    for a in analyze_noun("гость") {
        assert_eq!(a.paradigm.gender, normnorm::grammar::Gender::M, "{a:?}");
    }
}

#[test]
fn dictionary_knows_the_address_words() {
    // exact forms, not guesses: dictionary words have prior 100
    for (w, lemma, case) in [
        ("углу", "угол", Case::Dat),
        ("углу", "угол", Case::Prep),
        ("перекрёстке", "перекрёсток", Case::Prep),
        ("пересечении", "пересечение", Case::Prep),
        ("улицы", "улица", Case::Gen),
        ("проспекту", "проспект", Case::Dat),
        ("гостем", "гость", Case::Ins),
    ] {
        let hit = analyze_noun(w).into_iter().any(|a| {
            a.paradigm.lemma == lemma && a.paradigm.prior == 100 && a.readings.iter().any(|&(_, c)| c == case)
        });
        assert!(hit, "{w} must be {case:?} of {lemma}");
    }
}

#[test]
fn nothing_else_is_made_up_in_correct_address_text() {
    let n = fix_at(0.5);
    for s in [
        "Мы живём на улице Пушкина, дом пять, квартира двенадцать.",
        "Подъедьте к входу, затем поверните на улицу Мира.",
        "Курьер приедет на проспект Победы к двум часам.",
        "Школа на углу улицы Ленина и проспекта Мира.",
        "Звоните с пяти до восемнадцати часов.",
    ] {
        assert_eq!(n.normalize(s), s);
    }
}
