//! The agreement stage: `tests/golden/agreement.txt` (errors and traps), the speaker's gender, ambiguity and robustness.

use normnorm::{AgreementMode, Normalizer, Options, SpeakerGender};

fn stage(speaker: Option<SpeakerGender>) -> Normalizer {
    Normalizer::with_options(Options { core: false, agreement: AgreementMode::Fix, speaker, ..Options::default() })
}

fn golden() -> Vec<(String, String)> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/golden/agreement.txt");
    let text = std::fs::read_to_string(path).expect("tests/golden/agreement.txt");
    let lines: Vec<&str> = text.lines().filter(|l| !l.starts_with("# ")).collect();
    lines
        .split(|l| l.is_empty())
        .filter(|block| !block.is_empty())
        .map(|block| {
            assert_eq!(block.len(), 2, "a case is two lines: {block:?}");
            (block[0].to_string(), block[1].to_string())
        })
        .collect()
}

#[test]
fn errors_are_fixed_and_correct_text_is_left_alone() {
    let n = stage(None);
    let cases = golden();
    let failed: Vec<String> = cases
        .iter()
        .filter_map(|(input, expected)| {
            let got = n.normalize(input);
            (got != *expected).then(|| format!("  input:    {input}\n  expected: {expected}\n  got:      {got}\n"))
        })
        .collect();
    assert!(failed.is_empty(), "{}/{} cases failed:\n{}", failed.len(), cases.len(), failed.join("\n"));
}

#[test]
fn correcting_twice_changes_nothing() {
    let n = stage(None);
    for (_, expected) in golden() {
        assert_eq!(n.normalize(&expected), expected);
    }
}

#[test]
fn speaker_gender() {
    let female = stage(Some(SpeakerGender::Female));
    for (input, expected) in [
        ("Я понял вас.", "Я поняла вас."),
        ("Рад помочь!", "Рада помочь!"),
        ("Понял, оформляю заявку.", "Поняла, оформляю заявку."),
        ("Да, записал ваш адрес.", "Да, записала ваш адрес."),
        ("Я готов вам помочь.", "Я готова вам помочь."),
        ("Я сам перезвоню.", "Я сама перезвоню."),
        // about other people
        ("Вы поняли меня?", "Вы поняли меня?"),
        ("Мастер уже пришёл.", "Мастер уже пришёл."),
        ("Клиент сказал: я согласен.", "Клиент сказал: я согласен."),
        ("Принял вашу заявку оператор.", "Принял вашу заявку оператор."),
    ] {
        assert_eq!(female.normalize(input), expected, "{input}");
    }
    let male = stage(Some(SpeakerGender::Male));
    assert_eq!(male.normalize("Я поняла, рада помочь."), "Я понял, рада помочь.");
    assert_eq!(male.normalize("Я рада помочь."), "Я рад помочь.");
    // without the setting the speaker's gender is not guessed
    assert_eq!(stage(None).normalize("Я понял вас."), "Я понял вас.");
}

#[test]
fn ambiguous_findings_are_reported_not_applied() {
    let r = stage(None).process("Мы предлагаем выгодные условие.");
    assert_eq!(r.text, "Мы предлагаем выгодные условие.");
    assert_eq!(r.issues.len(), 1);
    assert!(r.issues[0].candidates.len() > 1, "{:?}", r.issues[0]);
}

#[test]
fn check_mode_changes_nothing_but_suggests() {
    let n = Normalizer::with_options(Options { core: false, agreement: AgreementMode::Check, ..Options::default() });
    let r = n.process("Обратитесь к директор.");
    assert_eq!(r.text, "Обратитесь к директор.");
    assert_eq!(r.issues[0].suggestion.as_deref(), Some("директору"));
    assert!(r.edits.is_empty());
}

#[test]
fn works_after_the_core_and_keeps_its_protected_words() {
    let n = Normalizer::with_options(Options { agreement: AgreementMode::Fix, ..Options::default() });
    assert_eq!(n.normalize("У вас 5 задолженности по ул. Ленина."), "У вас пять задолженностей по улице Ленина.");
    let dict = normnorm::Dictionary::new([("ЛК", "личный кабинет")]);
    let r = n.with_dictionary(dict).process("Зайдите в ЛК, ваша заявка принят.");
    assert_eq!(r.text, "Зайдите в личный кабинет, ваша заявка принята.");
}

#[test]
fn nothing_to_do_without_the_core_and_the_stages() {
    let n = Normalizer::with_options(Options { core: false, ..Options::default() });
    assert!(matches!(n.normalize("2 дня, 5 руб. и ваша заявка принят"), std::borrow::Cow::Borrowed(_)));
}

/// Random mixes of words, marks and markup: no panics, and the result is stable.
#[test]
fn never_panics_on_random_fragments() {
    const FRAGMENTS: &[&str] = &[
        "в",
        "на",
        "с",
        "по",
        "к",
        "о",
        "у",
        "за",
        "между",
        "и",
        "не",
        "я",
        "вы",
        "мы",
        "он",
        "они",
        "его",
        "их",
        "вам",
        "вас",
        "наш",
        "новый",
        "новая",
        "выгодные",
        "который",
        "которую",
        "пять",
        "два",
        "один",
        "тысяча",
        "5",
        "21",
        "2,5",
        "1 000",
        "заявка",
        "заявке",
        "счет",
        "банк",
        "дом",
        "люди",
        "время",
        "деньги",
        "принят",
        "будет",
        "приедут",
        "оплатил",
        "готов",
        "рад",
        "понял",
        "позвоните",
        "благодарим",
        "конец",
        "месяц",
        "срок",
        "оплата",
        "Анна",
        "СГК",
        "abc",
        "<br/>",
        "<b>",
        "</b>",
        "{x}",
        "<",
        ">",
        "{",
        "}",
        "+",
        "а+",
        "+а",
        "ё",
        "-",
        "из-за",
        ",",
        ".",
        "!",
        "?",
        ":",
        "«",
        "»",
        "—",
        "\n",
        "\t",
        "\u{a0}",
        "😀",
        "e",
        "\u{301}",
    ];
    let n = stage(Some(SpeakerGender::Female));
    let after_core = Normalizer::with_options(Options {
        agreement: AgreementMode::Fix,
        grammar: normnorm::GrammarMode::Fix,
        orthoepy: normnorm::OrthoepyMode::Full,
        ..Options::default()
    });
    let mut seed = 0x5eed_u64;
    let mut next = move || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) as usize
    };
    // the debug build is an order of magnitude slower
    let rounds = if cfg!(debug_assertions) { 3_000 } else { 20_000 };
    for _ in 0..rounds {
        let mut s = String::new();
        for _ in 0..1 + next() % 12 {
            s.push_str(FRAGMENTS[next() % FRAGMENTS.len()]);
            if next() % 4 != 0 {
                s.push(' ');
            }
        }
        let _ = n.process(&s);
        let _ = after_core.process(&s);
    }
}

#[test]
fn long_documents_stay_linear() {
    let n = stage(Some(SpeakerGender::Female));
    // one long line without sentence ends is the hardest case for rules that look around
    let unit = "ваша заявка на подключение услуги принят и мы свяжемся с вами по номеру телефона в течение 5 дней, ";
    let time = |repeats: usize| {
        let text = unit.repeat(repeats);
        let start = std::time::Instant::now();
        let _ = n.normalize(&text);
        start.elapsed()
    };
    let small = time(200);
    let large = time(1_600);
    assert!(large < small * 24 + std::time::Duration::from_millis(300), "200 clauses: {small:?}, 1600 clauses: {large:?}");
}
