//! Every option changes behaviour in the documented way.

use normnorm::{Normalizer, Options};

fn with(f: impl FnOnce(&mut Options)) -> Normalizer {
    let mut o = Options::default();
    f(&mut o);
    Normalizer::with_options(o)
}

#[test]
fn omit_one_thousand() {
    // an amount keeps "одна тысяча" by default, a year never has it: "в тысяча семьсот пятьдесят третьем году"
    assert_eq!(Normalizer::new().normalize("1753 руб."), "одна тысяча семьсот пятьдесят три рубля.");
    assert_eq!(Normalizer::new().normalize("в 1753 году"), "в тысяча семьсот пятьдесят третьем году");
    assert_eq!(Normalizer::new().normalize("1914-1918"), "тысяча девятьсот четырнадцать — тысяча девятьсот восемнадцать");
    let n = with(|o| o.omit_one_thousand = true);
    assert_eq!(n.normalize("в 1753 году"), "в тысяча семьсот пятьдесят третьем году");
    assert_eq!(n.normalize("1753 руб."), "тысяча семьсот пятьдесят три рубля.");
}

#[test]
fn unitless_money() {
    let s = "в размере 16286,82";
    assert!(Normalizer::new().normalize(s).contains("копеек"));
    let n = with(|o| o.unitless_money = false);
    assert!(n.normalize(s).contains("целых"), "{}", n.normalize(s));
    assert!(!n.normalize(s).contains("копеек"));
}

#[test]
fn strict_dates() {
    let s = "до 31.11.2026";
    assert!(Normalizer::new().normalize(s).contains("ноября"));
    let n = with(|o| o.strict_dates = true);
    assert!(!n.normalize(s).contains("ноября"));
    // an existing date is still read
    assert!(n.normalize("до 30.11.2026").contains("ноября"));
}

#[test]
fn yo_and_acronyms() {
    assert_eq!(Normalizer::new().normalize("Зеленый"), "Зелёный");
    assert_eq!(with(|o| o.restore_yo = false).normalize("Зеленый"), "Зеленый");
    assert_eq!(Normalizer::new().normalize("СГК"), "эс гэ ка");
    assert_eq!(with(|o| o.expand_acronyms = false).normalize("СГК"), "СГК");
}

#[test]
fn phone_pauses() {
    // a bare local number is a phone number only where the text says so
    assert_eq!(Normalizer::new().normalize("по номеру 23-04-21"), "по номеру двадцать три, ноль четыре, двадцать один");
    assert_eq!(with(|o| o.phone_pauses = false).normalize("по номеру 23-04-21"), "по номеру двадцать три ноль четыре двадцать один");
    // without that context the chain is still spoken (digits must never reach the TTS unread), group by group and flagged
    assert_eq!(Normalizer::new().normalize("123-45-67"), "сто двадцать три, сорок пять, шестьдесят семь");
    assert!(Normalizer::new().normalize_report("123-45-67").edits.iter().all(|e| e.uncertain));
}

#[test]
fn street_numerals() {
    let s = "пл. 40 лет Октября";
    assert_eq!(Normalizer::new().normalize(s), "площадь сорока лет Октября");
    assert_eq!(with(|o| o.street_numerals_genitive = false).normalize(s), "площадь сорок лет Октября");
}

#[test]
fn versions() {
    let s = "Версия 1.10.12 и патч 1.0.1.";
    assert_eq!(Normalizer::new().normalize(s), "Версия один точка десять точка двенадцать и патч один точка ноль точка один.");
    // kept verbatim after "версия" only
    assert_eq!(with(|o| o.read_versions = false).normalize(s), "Версия 1.10.12 и патч один точка ноль точка один.");
}

#[test]
fn translit_latin() {
    assert_eq!(Normalizer::new().normalize("Altai"), "Altai");
    assert_eq!(with(|o| o.translit_latin = true).normalize("altai"), "алтай");
    // known words are read either way
    assert_eq!(Normalizer::new().normalize("google"), "гугл");
}

#[test]
fn report_marks_uncertain_edits_and_warnings() {
    let n = Normalizer::new();
    let r = n.normalize_report("в размере 16286,82 до 31.11.2026");
    assert!(r.edits.iter().any(|e| e.uncertain), "unit-less money must be flagged");
    assert_eq!(r.warnings.len(), 1);
    let r = n.normalize_report("лицевой счёт 123456789");
    assert!(r.edits.iter().any(|e| e.uncertain), "spelled identifiers must be flagged");
}

#[test]
fn core_off_leaves_the_text_alone_and_the_later_stages_independent() {
    use normnorm::{GrammarMode, OrthoepyMode, Stage};
    let off = |f: &dyn Fn(&mut Options)| with(|o| {
        o.core = false;
        f(o)
    });
    // the core alone: nothing is read, nothing is reported
    let n = off(&|_| {});
    assert_eq!(n.normalize("Остался 1 час, 15 мин. 31.11.2026"), "Остался 1 час, 15 мин. 31.11.2026");
    let r = n.normalize_report("в размере 16286,82 руб.");
    assert_eq!(r.output, "в размере 16286,82 руб.");
    assert!(r.edits.is_empty() && r.warnings.is_empty());
    let r = n.process("Зеленый СГК 5 лет");
    assert_eq!(r.text, "Зеленый СГК 5 лет");
    assert!(r.edits.is_empty());

    // orthoepy alone: digits stay digits, the word is respelled
    let n = off(&|o| o.orthoepy = OrthoepyMode::Safe);
    let r = n.process("Его 5 лет");
    assert_eq!(r.text, "Ево 5 лет");
    assert_eq!(r.source_text, "Его 5 лет");
    assert!(r.edits.iter().all(|e| e.stage == Stage::Orthoepy), "{:?}", r.edits);

    // grammar alone works on the words that are already written
    let n = off(&|o| o.grammar = GrammarMode::Fix);
    let r = n.process("У вас пять задолженности");
    assert_eq!(r.text, "У вас пять задолженностей");
    assert!(r.edits.iter().all(|e| e.stage == Stage::Grammar), "{:?}", r.edits);

    // the default stays on
    assert_eq!(Normalizer::new().normalize("1 час"), "один час");
    assert!(Options::default().core);
}
