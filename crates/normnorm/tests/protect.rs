//! Protected spans, markup and sentence boundaries: what an embedding needs besides the stages themselves.

use normnorm::{AgreementMode, GrammarMode, Normalizer, Options, OrthoepyMode, find_spans, markup_spans, sentence_end};

fn everything() -> Normalizer {
    Normalizer::with_options(Options {
        skip_markup: true,
        agreement: AgreementMode::Fix,
        grammar: GrammarMode::Fix,
        orthoepy: OrthoepyMode::Safe,
        ..Options::default()
    })
}

#[test]
fn markup_is_left_as_written() {
    let n = Normalizer::with_options(Options { skip_markup: true, ..Options::default() });
    assert_eq!(n.normalize(r#"Ваш долг <break time="300ms"/> 5 руб."#), r#"Ваш долг <break time="300ms"/> пять рублей."#);
    assert_eq!(
        n.normalize(r#"<say-as interpret-as="digits">1234</say-as> и 1234"#),
        r#"<say-as interpret-as="digits">1234</say-as> и одна тысяча двести тридцать четыре"#
            .replace("тысяча двести тридцать четыре</say-as>", "1234</say-as>")
    );
    assert_eq!(
        n.normalize("Здравствуйте, {client_name}! Долг {amount} руб. до 5 числа."),
        "Здравствуйте, {client_name}! Долг {amount} рублей до пятого числа."
    );
    // without the option the markup is read like any text
    assert_eq!(Normalizer::new().normalize(r#"<break time="300ms"/>"#), "<break time=\"триста миллисекунд\"/>");
}

#[test]
fn a_comparison_is_not_markup() {
    let n = Normalizer::with_options(Options { skip_markup: true, ..Options::default() });
    assert_eq!(n.normalize("если a <5 и b > 3"), "если a <пять и b > три");
}

#[test]
fn protected_ranges_survive_every_stage() {
    let n = everything();
    let text = "Что у вас 5 задолженности? Позвоните в ЛК 24 часа, ваша заявка принят.";
    let keep = find_spans(text, &["ЛК 24 часа"]);
    assert_eq!(keep.len(), 1);
    let r = n.process_protected(text, &keep);
    assert!(r.text.contains("ЛК 24 часа"), "{}", r.text);
    assert_eq!(r.text, "Што у вас пять задолженностей? Позвоните в ЛК 24 часа, ваша заявка принята.");
    assert!(r.source_text.contains("ЛК 24 часа"));
    // edits and issues carry the original text too
    assert!(r.edits.iter().all(|e| !e.before.contains('\u{e000}') && !e.after.contains('\u{e000}')), "{:?}", r.edits);
    assert!(n.normalize_protected(text, &keep).contains("ЛК 24 часа"));
}

#[test]
fn protection_does_not_leak_into_neighbouring_words() {
    let n = Normalizer::new();
    let text = "5 {unit}";
    let keep = find_spans(text, &["{unit}"]);
    assert_eq!(n.normalize_protected(text, &keep), "пять {unit}");
    // nothing to protect: the same as normalize
    assert_eq!(n.normalize_protected("2 дня", &[]), n.normalize("2 дня"));
    // a private-use character in the text itself does not confuse the masking
    let odd = "\u{e000} 5 {x} и \u{e001}";
    assert_eq!(n.normalize_protected(odd, &find_spans(odd, &["{x}"])), "\u{e000} пять {x} и \u{e001}");
}

#[test]
fn an_unchanged_text_is_borrowed() {
    let n = Normalizer::with_options(Options { skip_markup: true, ..Options::default() });
    assert!(matches!(n.normalize("Просто <b>текст</b> {x}."), std::borrow::Cow::Borrowed(_)));
}

#[test]
fn markup_spans_are_found() {
    let text = r#"a <b>b</b> {c} <break time="1s"/>"#;
    let found: Vec<&str> = markup_spans(text).iter().map(|r| &text[r.clone()]).collect();
    assert_eq!(found, ["<b>", "</b>", "{c}", "<break time=\"1s\"/>"]);
}

/// The stream of a language model is cut where `sentence_end` says; every piece reads the same as the whole text.
#[test]
fn cutting_a_stream_does_not_change_the_reading() {
    let n = Normalizer::new();
    let text = "Добрый день. По адресу г. Барнаул, ул. Малахова, д. 87, под. 3 с 9:00 до 17:00 будет отключена электроэнергия. \
                Долг 1753 р. 35 к. Просим оплатить до 31.12.2026. Спасибо! Приём ведёт А. С. Петров.";
    // feed it in small pieces, as a stream does
    let mut buffer = String::new();
    let mut pieces = Vec::new();
    for ch in text.chars() {
        buffer.push(ch);
        while let Some(end) = sentence_end(&buffer) {
            pieces.push(buffer[..end].trim().to_string());
            buffer = buffer[end..].to_string();
        }
    }
    pieces.push(buffer.trim().to_string());
    assert_eq!(pieces.len(), 5, "{pieces:#?}");
    let joined: Vec<String> = pieces.iter().map(|p| n.normalize(p).into_owned()).collect();
    assert_eq!(joined.join(" "), n.normalize(text));
}

#[test]
fn protection_keeps_the_stages_fast() {
    let n = everything();
    let text = "Ваша заявка на подключение {service} принят, срок 5 дня. ".repeat(4000);
    let start = std::time::Instant::now();
    let r = n.process(&text);
    assert!(r.text.contains("{service}"));
    assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
}
