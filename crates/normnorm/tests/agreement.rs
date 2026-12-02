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
    let g: Vec<(&str, &str, &str)> =
        r.edits.iter().filter(|e| e.stage == Stage::Grammar).map(|e| (e.rule_id.as_str(), e.before.as_str(), e.after.as_str())).collect();
    assert_eq!(g, [("gen_attr", "улица", "улицы"), ("coord", "улица", "улицы"), ("num_case", "двадцати одного", "двадцатью одним"),]);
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
    assert_eq!(found, [("gen_attr", Some("улицы")), ("coord", Some("улицы")), ("num_case", Some("двадцатью одним"))]);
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
    // the core: "ул." twice and "21"
    assert_eq!(r.edits.iter().filter(|e| e.stage == Stage::Core).count(), 3);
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
        let hit = analyze_noun(w)
            .into_iter()
            .any(|a| a.paradigm.lemma == lemma && a.paradigm.prior == 100 && a.readings.iter().any(|&(_, c)| c == case));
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

// ---------------------------------------------------------------- properties over generated phrases

use normnorm::morph::{agree_case, noun_paradigm};
use normnorm::numerals::cardinal;

/// Prepositions with the cases they govern (the single-case ones first), as the checker has them.
const PREPS: &[(&str, &[Case])] = &[
    ("к", &[Case::Dat]),
    ("от", &[Case::Gen]),
    ("для", &[Case::Gen]),
    ("до", &[Case::Gen]),
    ("из", &[Case::Gen]),
    ("у", &[Case::Gen]),
    ("без", &[Case::Gen]),
    ("около", &[Case::Gen]),
    ("после", &[Case::Gen]),
    ("над", &[Case::Ins]),
    ("перед", &[Case::Ins]),
    ("о", &[Case::Prep]),
    ("при", &[Case::Prep]),
    ("с", &[Case::Gen, Case::Ins]),
    ("на", &[Case::Prep]),
    ("в", &[Case::Prep]),
    ("через", &[Case::Acc]),
    ("за", &[Case::Ins]),
];
const NOUNS: &[&str] = &[
    "гость",
    "человек",
    "час",
    "день",
    "рубль",
    "услуга",
    "задолженность",
    "минута",
    "дом",
    "проспект",
    "улица",
    "квартира",
    "заявка",
    "ребёнок",
    "друг",
];
// no thousands: the noun after «тысяча» is a genitive plural whatever the case of the phrase («к двум тысячам гостей»), the generator makes it agree
const NUMBERS: &[u64] = &[1, 2, 3, 4, 5, 8, 11, 12, 14, 21, 22, 25, 32, 101, 102, 111];

/// "в двадцати одном гостях" and the like, built by the generators of the crate: numeral and noun in `case`.
fn phrase(prep: &str, n: u64, noun: &str, case: Case) -> Option<String> {
    let p = noun_paradigm(noun, None, None)?;
    // the generator has no animate accusative of the numerals ("одного", "двух")
    if case == Case::Acc && p.animate == Some(true) {
        return None;
    }
    let mut num = String::new();
    cardinal(&mut num, n, case, p.gender, false);
    let counted = agree_case(n, noun, case)?;
    Some(format!("{prep} {num} {counted}"))
}

#[test]
fn right_phrases_after_a_preposition_are_left_alone() {
    let norm = fix_at(0.5);
    let mut seen = 0;
    for &(prep, cases) in PREPS {
        for &case in cases {
            for noun in NOUNS {
                for &n in NUMBERS {
                    let Some(text) = phrase(prep, n, noun, case) else { continue };
                    let r = norm.process(&text);
                    let ours: Vec<_> = r.edits.iter().filter(|e| e.rule_id == "num_case").collect();
                    assert!(ours.is_empty(), "«{text}» is right, but num_case made it «{}»", r.text);
                    seen += 1;
                }
            }
        }
    }
    assert!(seen > 1000, "{seen}");
}

#[test]
fn a_numeral_in_the_wrong_case_gets_the_case_of_its_noun() {
    // the numeral is built in another case than the preposition asks for, the noun is right: the numeral is put right.
    // Only for the nouns the dictionary knows (prior 100): for a guessed noun the rule keeps its hands off (a wrong guess would change right text).
    let norm = fix_at(0.5);
    let mut by_noun: std::collections::BTreeMap<&str, (u32, u32)> = Default::default();
    let mut missed = Vec::new();
    for &(prep, cases) in PREPS {
        let [case] = cases else { continue };
        if *case == Case::Acc {
            continue;
        }
        for noun in NOUNS {
            for &n in NUMBERS {
                let Some(right) = phrase(prep, n, noun, *case) else { continue };
                for wrong_case in [Case::Nom, Case::Gen, Case::Dat, Case::Ins, Case::Prep] {
                    if wrong_case == *case {
                        continue;
                    }
                    let p = noun_paradigm(noun, None, None).unwrap();
                    let (mut num, mut right_num) = (String::new(), String::new());
                    cardinal(&mut num, n, wrong_case, p.gender, false);
                    cardinal(&mut right_num, n, *case, p.gender, false);
                    if num == right_num {
                        continue; // the same word in both cases: nothing is wrong
                    }
                    let counted = agree_case(n, noun, *case).unwrap();
                    let wrong = format!("{prep} {num} {counted}");
                    let e = by_noun.entry(noun).or_default();
                    e.0 += 1;
                    if norm.normalize(&wrong) == right {
                        e.1 += 1;
                    } else {
                        missed.push(format!("{wrong} -> {}", norm.normalize(&wrong)));
                    }
                }
            }
        }
    }
    let known = |noun: &str| analyze_noun(noun).first().is_some_and(|a| a.paradigm.prior == 100);
    let (mut seen, mut fixed) = (0, 0);
    let mut weak = Vec::new();
    for (noun, &(s, f)) in &by_noun {
        // "дом" labels a number («дом двадцать один»): the rules leave a numeral after it, and before it, alone
        if known(noun) && *noun != "дом" {
            seen += s;
            fixed += f;
            if f * 100 < s * 85 {
                weak.push(format!(
                    "{noun}: fixed {f} of {s}; misses: {:?}",
                    missed.iter().filter(|m| m.contains(noun)).take(12).collect::<Vec<_>>()
                ));
            }
        }
    }
    eprintln!("a numeral put right: {fixed} of {seen} cases of the dictionary nouns");
    assert!(weak.is_empty(), "{}", weak.join("\n"));
    assert!(seen > 1500, "{seen} cases of the nouns of the dictionary");
    assert!(fixed * 100 >= seen * 90, "fixed {fixed} of {seen}");
}

#[test]
fn thousands_govern_the_genitive_and_are_left_alone() {
    let norm = fix_at(0.5);
    for s in [
        "к двум тысячам гостей",
        "с двумя тысячами гостей",
        "от пяти тысяч гостей",
        "о двадцати одной тысяче гостей",
        "для двух миллионов человек",
        "с одной тысячей гостей",
    ] {
        assert_eq!(norm.normalize(s), s);
    }
}
