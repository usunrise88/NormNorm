//! The normalizer must never panic, whatever the input: random mixes of fragments that exercise
//! every rule next to multi-byte characters, truncated patterns and odd punctuation.

use normnorm::Normalizer;

const FRAGMENTS: &[&str] = &[
    "1",
    "2",
    "5",
    "0",
    "12",
    "175",
    "2026",
    "35936,37",
    "1 753",
    "1\u{a0}753",
    "3,5",
    "12.5",
    ",",
    ".",
    ":",
    ";",
    "-",
    "–",
    "/",
    "(",
    ")",
    "+",
    "%",
    "№",
    "°",
    "₽",
    "$",
    "€",
    " ",
    "  ",
    "\u{a0}",
    "\u{202f}",
    "\n",
    "\t",
    "руб.",
    "руб",
    "р.",
    "к.",
    "коп.",
    "коп",
    "кг",
    "м²",
    "м2",
    "кв.м",
    "г.",
    "г",
    "д.",
    "д",
    "кв.",
    "кв",
    "корп.",
    "стр.",
    "пр-т",
    "б-р",
    "ул.",
    "ул",
    "пер",
    "пл",
    "наб",
    "ш",
    "мкр",
    "р-н",
    "обл.",
    "т.д.",
    "т.е.",
    "т.",
    "и",
    "в",
    "на",
    "до",
    "с",
    "по",
    "к",
    "из-за",
    "размере",
    "течение",
    "часов",
    "дней",
    "года",
    "году",
    "г.",
    "января",
    "февраля",
    "числа",
    "этаж",
    "этаже",
    "тыс.",
    "млн",
    "ТЭЦ",
    "СГК-Алтай",
    "СГК",
    "А",
    "б",
    "Зеленый",
    "Москва",
    "Ленина",
    "-й",
    "-го",
    "-х",
    "-е",
    "😀",
    "é",
    "ё",
    "Ё",
    "\u{301}",
    "日本語",
    "abc",
    "Hello",
    "\u{0}",
    "\r\n",
    "15:30",
    "9:05",
    "31.11.2026",
    "15.12.26",
    "2026-12-31",
    "8-800-555-35-35",
    "23-04-21",
    "+7 (913) 123-45-67",
    "99999999999999999999999999999",
    "0000",
    "1/2",
    "5/2",
    "35А",
    "2б",
    "XXI",
    "ХХI",
    "XIX–XX",
    "IV",
    "MCMXC",
    "вв.",
    "в.",
    "век",
    "веке",
    "глава",
    "том",
    "1/2",
    "3/4",
    "24/7",
    "100/200/300",
    "2020–2022",
    "2020-2022",
    "гг.",
    "год",
    "лет",
    "Октября",
    "Марта",
    "info@sgk.ru",
    "https://sgk.ru/a?b=1",
    "www.x.ru",
    "x@",
    "@",
    "://",
    "Wi-Fi",
    "USB",
    "iPhone",
    "a-",
    "-b",
    "−5",
    "-5°C",
    "$5",
    "$",
    "€100,50",
    "₽250",
    "км/ч",
    "руб./кВт·ч",
    "руб./",
    "/",
    "тел.",
    "им.",
    "л/с",
    "л/",
    "А.С. Пушкин",
    "И.И.",
    "И.",
    "ст.",
    "п.",
    "2-комнатная",
    "50-летие",
    "9.00",
    "01.03",
    "5-10",
    "1–2",
    "н.э.",
    "лит",
    "пн",
    "пн–пт",
    "сб,",
    "вс",
    "з/у",
    "з/",
    "/у",
    "N 45-Т",
    "N",
    "№ 18-ТС/2025",
    "№",
    "п. 3.2.1",
    "3.2.1",
    "нояб.",
    "дек.",
    "лит. Б",
    "ч.",
    "кв. м",
    "куб. м",
    "сут.",
    "суток",
    "до15",
    "между 5 000 и 20 000 руб.",
    "и 5",
    "1 и 2 и 3 и 4",
    "1/300",
    "3/1",
    "5-ти",
    "3-х",
    "2-е",
    "АО",
    "АО «",
    "Ханты-Мансийский АО",
    "ТКО",
    "ПОГАСИТЬ ДОЛГ",
    "18.12 с 10:00",
    "ул. Петра I",
    "тел.",
    "в соответствии с",
    "2-1",
    "10–15",
    "10 — 15",
    "от 90 — 97%",
    "1997 -98",
    "1738 -1741",
    "£",
    "$4,5 млрд",
    "RU02 0445 2560 0407 0281 0412 3456 7890 1",
    "RU0204452560040702810412345678901",
    "007 495 123 45 67",
    "40702 810 4 0000 0012345",
    "123-45-67",
    "1-2-3",
    "01-01-86",
    "2/3/1906",
    "03-фев-2002",
    "версия 1.10.12",
    "384 с.",
    "м/с",
    "в 1511",
    "в мае 2010",
    "ок. 1475 г.",
    "км²",
    "USD",
    "экз.",
    "степени",
    "4-х",
    "25-ти",
    "3-й",
    "составляет",
];

#[test]
fn deep_chains_do_not_overflow_the_stack() {
    let n = Normalizer::new();
    // "1 и 1 и 1 ..." joins numbers through the governor lookup: the depth is bounded
    let text = "между 1 и ".repeat(20_000) + "1 руб.";
    let out = n.normalize(&text);
    assert!(out.len() > text.len() / 2);
    let text = "1/2 ".repeat(50_000);
    let _ = n.normalize(&text);
}

/// A rule that rescans everything before its match makes long documents quadratic: seconds instead of milliseconds.
#[test]
fn long_documents_stay_linear() {
    let n = Normalizer::new();
    // one long line: page cues, addresses and units are the rules that look around their match
    let unit = "Он писал (там же, стр. 5) и на стр. 7, д. 3, стр. 1, ток 10 А и 5 кг, штаб 4-й армии. ";
    let time = |repeats: usize| {
        let text = unit.repeat(repeats);
        let start = std::time::Instant::now();
        let _ = n.normalize(&text);
        start.elapsed()
    };
    let small = time(2_000);
    let large = time(16_000);
    // eight times the text: about eight times the time when linear, about sixty-four when quadratic
    assert!(large < small * 24 + std::time::Duration::from_millis(200), "2000 lines: {small:?}, 16000 lines: {large:?}");
}

/// A no-break space is two bytes: the orthoepy stage used to cut a word out of the text one byte too early.
#[test]
fn multibyte_spaces_do_not_panic_in_the_stages() {
    let n = Normalizer::with_options(normnorm::Options {
        orthoepy: normnorm::OrthoepyMode::Full,
        grammar: normnorm::GrammarMode::Fix,
        agreement: normnorm::AgreementMode::Fix,
        ..normnorm::Options::default()
    });
    for space in ["\u{a0}", "\u{202f}", "\u{2009}", "\u{3000}"] {
        let text = format!("abc{space}что{space}его{space}конечно{space}нет{space}5{space}дней.");
        let r = n.process(&text);
        assert!(r.text.contains("што"), "{space:?}: {}", r.text);
    }
}

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 33
    }
}

#[test]
fn never_panics_on_random_fragments() {
    let n = Normalizer::new();
    let mut rng = Lcg(0x5eed);
    for _ in 0..20_000 {
        let len = 1 + rng.next() as usize % 12;
        let mut s = String::new();
        for _ in 0..len {
            s.push_str(FRAGMENTS[rng.next() as usize % FRAGMENTS.len()]);
            if rng.next() % 3 == 0 {
                s.push(' ');
            }
        }
        let out = n.normalize(&s);
        let rep = n.normalize_report(&s);
        assert_eq!(out, rep.output, "report and plain output differ for {s:?}");
        for e in &rep.edits {
            assert!(s.is_char_boundary(e.src.start) && s.is_char_boundary(e.src.end), "bad src range for {s:?}");
            assert!(rep.output.is_char_boundary(e.out.start) && rep.output.is_char_boundary(e.out.end), "bad out range for {s:?}");
        }
    }
}

#[test]
fn never_panics_on_every_prefix() {
    let n = Normalizer::new();
    let text = "Добрый день. По адресу г Бийск Загородное ш д175 задолженность размере 1753 р. 35 к. в срок до 31.11.2026, +7 (913) 123-45-67, 15:30, 5-й этаж, 2,5%, СГК-Алтай 😀 т.д.";
    for (i, _) in text.char_indices() {
        let _ = n.normalize(&text[..i]);
        let _ = n.normalize(&text[i..]);
    }
}

#[test]
fn unchanged_text_is_borrowed() {
    let n = Normalizer::new();
    let s = "Просто текст без чисел и сокращений.";
    assert!(matches!(n.normalize(s), std::borrow::Cow::Borrowed(_)));
}
