//! Rule-based Russian morphology for nouns and adjectives: paradigms built from the
//! nominative singular by its ending, a reverse guesser (surface form -> candidate lemmas),
//! and a small exact dictionary (`data/nouns.tsv` plus the unit nouns of the core).
//!
//! There is no full morphological dictionary here (the core is dependency-free and
//! OpenCorpora is CC BY-SA), so every guess carries a `prior` (0..=100): how likely the
//! lemma is a real noun of that class. Dictionary words have prior 100. Callers that must
//! be precise (the grammar checker) only act on confident analyses.

use std::sync::OnceLock;

use crate::grammar::{Case, Gender};
use crate::lexicon::{FxMap, default_lexicon};
use crate::numerals::{Quant, quant};
use crate::text::is_vowel;

#[inline]
pub(crate) fn is_sib(c: char) -> bool {
    matches!(c, 'ж' | 'ш' | 'ч' | 'щ')
}

#[inline]
pub(crate) fn is_velar(c: char) -> bool {
    matches!(c, 'г' | 'к' | 'х')
}

#[inline]
fn is_cons(c: char) -> bool {
    crate::text::is_cyr(c) && !is_vowel(c) && c != 'ь' && c != 'ъ' && c != 'й'
}

fn last(s: &str) -> Option<char> {
    s.chars().next_back()
}

fn last2(s: &str) -> Option<char> {
    let mut it = s.chars().rev();
    it.next();
    it.next()
}

fn drop_last(s: &str, n: usize) -> &str {
    let mut end = s.len();
    for _ in 0..n {
        match s[..end].chars().next_back() {
            Some(c) => end -= c.len_utf8(),
            None => break,
        }
    }
    &s[..end]
}

fn cat(a: &str, b: &str) -> String {
    let mut s = String::with_capacity(a.len() + b.len());
    s.push_str(a);
    s.push_str(b);
    s
}

/// Applies the case pattern of `model` (all caps / Capitalized / lower) to `word`.
pub fn match_case(model: &str, word: &str) -> String {
    let mut chars = model.chars();
    let first_up = chars.next().is_some_and(|c| c.is_uppercase());
    let all_up = model.chars().filter(|c| c.is_alphabetic()).count() > 1 && model.chars().all(|c| !c.is_lowercase());
    if all_up {
        word.to_uppercase()
    } else if first_up {
        let mut it = word.chars();
        match it.next() {
            Some(c) => c.to_uppercase().chain(it).collect(),
            None => String::new(),
        }
    } else {
        word.to_string()
    }
}

/// A noun paradigm: 6 cases x 2 numbers.
#[derive(Clone, Debug)]
pub struct NounParadigm {
    pub lemma: String,
    pub gender: Gender,
    /// `None`: animacy unknown (the accusative may equal the nominative or the genitive).
    pub animate: Option<bool>,
    /// `forms[0]` singular, `forms[1]` plural, indexed by `Case::idx`. The accusative is the inanimate one
    /// unless `animate == Some(true)`.
    pub forms: [[String; 6]; 2],
    /// Confidence (0..=100) of each generated form.
    pub conf: [[u8; 6]; 2],
    /// How likely the lemma is a real noun of this declension class (100 = dictionary).
    pub prior: u8,
    /// Indeclinable: every form is the lemma.
    pub indeclinable: bool,
    /// Alternative forms that are also correct ("пять человек" / "много людей").
    pub alt: Vec<(bool, Case, String)>,
}

impl NounParadigm {
    pub fn form(&self, plural: bool, case: Case) -> &str {
        &self.forms[plural as usize][case.idx()]
    }

    /// Accusative form given animacy (the stored one is inanimate unless the noun is known animate).
    pub fn acc(&self, plural: bool, animate: bool) -> &str {
        let p = plural as usize;
        if animate && (plural || self.gender == Gender::M) && !self.indeclinable {
            &self.forms[p][Case::Gen.idx()]
        } else {
            &self.forms[p][Case::Acc.idx()]
        }
    }

    /// All (plural, case) readings of `w` in this paradigm.
    pub fn readings(&self, w: &str) -> Vec<(bool, Case)> {
        let mut r = Vec::new();
        for plural in [false, true] {
            for case in Case::ALL {
                let p = plural as usize;
                let hit = self.forms[p][case.idx()] == w
                    || (case == Case::Acc
                        && self.animate.is_none()
                        && (plural || self.gender == Gender::M)
                        && self.forms[p][Case::Gen.idx()] == w);
                if hit || self.alt.iter().any(|(p2, c2, f)| *p2 == plural && *c2 == case && f == w) {
                    r.push((plural, case));
                }
            }
        }
        r
    }
}

const INDECLINABLE: &[&str] = &[
    "кофе",
    "кафе",
    "пальто",
    "кино",
    "метро",
    "бюро",
    "депо",
    "радио",
    "такси",
    "шоссе",
    "пюре",
    "ателье",
    "кашне",
    "интервью",
    "меню",
    "евро",
    "авокадо",
    "какао",
    "жалюзи",
    "фото",
    "видео",
    "аудио",
    "лото",
    "домино",
    "казино",
    "манго",
    "эскимо",
    "резюме",
    "кредо",
    "алиби",
    "хобби",
    "леди",
    "пенсне",
    "регби",
    "суши",
    "желе",
    "портфолио",
    "сальдо",
    "сабо",
    "кенгуру",
    "каре",
    "амплуа",
    "боа",
    "буржуа",
    "антраша",
    "кутюрье",
    "конферансье",
    "портмоне",
    "рандеву",
    "декольте",
    "попурри",
    "шимпанзе",
    "пони",
    "ноу-хау",
    "досье",
    "турне",
    "атташе",
    "кюре",
    "реле",
    "купе",
    "тире",
    "кашпо",
    "бра",
    "рагу",
    "пари",
    "жюри",
    "ралли",
    "либидо",
];

const MYA: &[&str] = &["время", "имя", "пламя", "знамя", "семя", "племя", "бремя", "вымя", "темя", "стремя"];

/// Masculine nouns in -а/-я.
const MASC_A: &[&str] =
    &["мужчина", "папа", "дедушка", "дядя", "юноша", "судья", "слуга", "староста", "воевода", "дедуля", "парнишка", "мальчишка"];

/// Masculine nouns in -ь that the suffix rules do not catch.
const MASC_SOFT: &[&str] = &[
    "тесть",
    "зять",
    "князь",
    "гость",
    "вождь",
    "ферзь",
    "кремль",
    "корабль",
    "журавль",
    "госпиталь",
    "писатель",
    "житель",
    "родитель",
    "рубль",
    "день",
    "путь",
    "конь",
    "гость",
    "зверь",
    "дождь",
    "огонь",
    "камень",
    "корень",
    "уровень",
    "ноль",
    "нуль",
    "руль",
    "стиль",
    "файл",
    "пароль",
    "портфель",
    "контроль",
    "отель",
    "апрель",
    "июль",
    "сентябрь",
    "октябрь",
    "ноябрь",
    "декабрь",
    "январь",
    "февраль",
    "словарь",
    "календарь",
    "секретарь",
    "царь",
    "янтарь",
    "лагерь",
    "автомобиль",
    "профиль",
    "модуль",
    "уголь",
    "вексель",
    "тюль",
    "шампунь",
    "медведь",
    "лебедь",
    "гвоздь",
    "ремень",
    "олень",
    "пень",
    "сбербанк",
];

fn six(xs: [&str; 6]) -> [String; 6] {
    xs.map(str::to_string)
}

fn sixc(c: u8) -> [u8; 6] {
    [c; 6]
}

struct Build {
    sg: [String; 6],
    pl: [String; 6],
    csg: [u8; 6],
    cpl: [u8; 6],
}

fn build(stem: &str, sg: [&str; 6], pl: [&str; 6]) -> Build {
    Build { sg: sg.map(|e| cat(stem, e)), pl: pl.map(|e| cat(stem, e)), csg: sixc(95), cpl: sixc(95) }
}

/// Genitive plural with a zero ending: inserts the fleeting vowel in -ка / -ко stems ("ошибка" -> "ошибок",
/// "копейка" -> "копеек", "девушка" -> "девушек"). Returns the form and a confidence.
fn zero_gen_pl(stem: &str) -> (String, u8) {
    let l = last(stem);
    let l2 = last2(stem);
    match (l2, l) {
        (Some('й' | 'ь'), Some('к')) => (cat(drop_last(stem, 2), "ек"), 90),
        (Some(p), Some('к')) if is_sib(p) => (cat(drop_last(stem, 1), "ек"), 90),
        (Some(p), Some('к')) if is_cons(p) => (cat(drop_last(stem, 1), "ок"), 85),
        (Some(p), Some(q)) if is_cons(p) && is_cons(q) && p != q && matches!(q, 'н' | 'л' | 'р' | 'м') => (stem.to_string(), 50),
        _ => (stem.to_string(), 90),
    }
}

/// Builds the paradigm of a noun from its nominative singular `lemma` (lowercase).
/// `gender` and `animate` are hints; without them they are guessed from the ending.
pub fn noun_paradigm(lemma: &str, gender: Option<Gender>, animate: Option<bool>) -> Option<NounParadigm> {
    if let Some(p) = dict().get(lemma) {
        let mut p = p.clone();
        if animate.is_some() {
            p.animate = animate;
        }
        return Some(p);
    }
    guess_paradigm(lemma, gender, animate)
}

fn guess_paradigm(lemma: &str, gender: Option<Gender>, animate: Option<bool>) -> Option<NounParadigm> {
    let n = lemma.chars().count();
    if n < 2 || !lemma.chars().all(|c| crate::text::is_cyr(c) || c == '-') {
        return None;
    }
    let l = last(lemma)?;
    let l2 = last2(lemma);
    // the stem (without the final letter) must have a vowel: "стрка" is not a word
    if !drop_last(lemma, 1).chars().any(is_vowel) {
        return None;
    }
    let mk = |b: Build, g: Gender, prior: u8| -> NounParadigm {
        NounParadigm {
            lemma: lemma.to_string(),
            gender: g,
            animate,
            forms: [b.sg, b.pl],
            conf: [b.csg, b.cpl],
            prior,
            indeclinable: false,
            alt: Vec::new(),
        }
    };

    // indeclinable
    if INDECLINABLE.contains(&lemma) || (l == 'о' && l2.is_some_and(|c| matches!(c, 'и' | 'е'))) {
        let f = six([lemma; 6]);
        return Some(NounParadigm {
            lemma: lemma.to_string(),
            gender: gender.unwrap_or(Gender::N),
            animate,
            forms: [f.clone(), f],
            conf: [sixc(95), sixc(95)],
            prior: if INDECLINABLE.contains(&lemma) { 95 } else { 70 },
            indeclinable: true,
            alt: Vec::new(),
        });
    }

    if lemma.ends_with("мя") {
        let s = drop_last(lemma, 1); // "вре|м"
        let known = MYA.contains(&lemma);
        let mut b = build(s, ["я", "ени", "ени", "я", "енем", "ени"], ["ена", "ён", "енам", "ена", "енами", "енах"]);
        if lemma == "семя" || lemma == "стремя" {
            b.pl[1] = cat(s, "ян");
        }
        return Some(mk(b, Gender::N, if known { 100 } else { 30 }));
    }

    match l {
        'ь' => {
            let s = drop_last(lemma, 1);
            let strong_f = lemma.ends_with("ость") || lemma.ends_with("есть");
            let f_like = strong_f
                || lemma.ends_with("сть")
                || lemma.ends_with("знь")
                || lemma.ends_with("бь")
                || lemma.ends_with("вь")
                || lemma.ends_with("пь")
                || lemma.ends_with("фь")
                || lemma.ends_with("мь")
                || l2.is_some_and(is_sib);
            // agent nouns "-итель/-атель/-ятель" are masculine; "постель", "метель" are not
            let agent = ["итель", "атель", "ятель"].iter().any(|e| lemma.ends_with(e));
            let m_like = agent || lemma.ends_with("арь") || MASC_SOFT.contains(&lemma);
            let infinitive = lemma.ends_with("ть") && l2 == Some('т') && last2(s).is_some_and(is_vowel) && n >= 6 && !strong_f;
            let (g, prior) = match gender {
                Some(g) => (g, if infinitive { 55 } else { 90 }),
                None if infinitive => (Gender::F, 60),
                // "гость" ends in "-ость" like the feminine "радость", but is masculine
                None if MASC_SOFT.contains(&lemma) => (Gender::M, 90),
                None if strong_f => (Gender::F, 95),
                None if m_like => (Gender::M, 90),
                None if f_like => (Gender::F, 80),
                None => (Gender::M, 50),
            };
            let sib = l2.is_some_and(is_sib);
            let (am, ami, ah) = if sib { ("ам", "ами", "ах") } else { ("ям", "ями", "ях") };
            let b = if g == Gender::F {
                build(s, ["ь", "и", "и", "ь", "ью", "и"], ["и", "ей", am, "и", ami, ah])
            } else {
                build(s, ["ь", "я", "ю", "ь", "ем", "е"], ["и", "ей", am, "и", ami, ah])
            };
            let mut p = mk(b, g, prior);
            if g == Gender::F {
                // the old instrumental "-ию" ("смертию", "плотию")
                p.alt.push((false, Case::Ins, format!("{s}ию")));
            }
            Some(p)
        }
        'й' => {
            let s = drop_last(lemma, 1);
            if l2 == Some('и') {
                Some(mk(build(s, ["й", "я", "ю", "й", "ем", "и"], ["и", "ев", "ям", "и", "ями", "ях"]), Gender::M, 80))
            } else if l2.is_some_and(is_vowel) {
                Some(mk(build(s, ["й", "я", "ю", "й", "ем", "е"], ["и", "ев", "ям", "и", "ями", "ях"]), Gender::M, 80))
            } else {
                None
            }
        }
        'а' => {
            let s = drop_last(lemma, 1);
            let p = l2?;
            if !is_cons(p) {
                return None;
            }
            let g = gender.unwrap_or(if MASC_A.contains(&lemma) { Gender::M } else { Gender::F });
            let soft_i = is_velar(p) || is_sib(p);
            let y = if soft_i { "и" } else { "ы" };
            let ins = if is_sib(p) || p == 'ц' { "ей" } else { "ой" };
            let mut b = build(s, ["а", y, "е", "у", ins, "е"], [y, "", "ам", y, "ами", "ах"]);
            let (gp, gc) = zero_gen_pl(s);
            b.pl[1] = gp;
            b.cpl[1] = gc;
            if is_sib(p) || p == 'ц' {
                b.csg[4] = 60;
            }
            let surname_like = ["ова", "ева", "ёва"].iter().any(|e| lemma.ends_with(e)) && n >= 6;
            let prior = if surname_like {
                60
            } else if lemma.ends_with("ица") || lemma.ends_with("ота") {
                90
            } else if lemma.ends_with("ка") {
                // close to the masculine "-к" nouns, whose genitive looks the same ("языка", "переводчика")
                85
            } else {
                80
            };
            let mut p = mk(b, g, prior);
            // the literary instrumental "-ою/-ею" ("женою", "просьбою")
            let ins = p.forms[0][4].clone();
            if let Some(st) = ins.strip_suffix("ой") {
                p.alt.push((false, Case::Ins, format!("{st}ою")));
            } else if let Some(st) = ins.strip_suffix("ей") {
                p.alt.push((false, Case::Ins, format!("{st}ею")));
            }
            Some(p)
        }
        'я' => {
            let s = drop_last(lemma, 1);
            let p = l2?;
            let g = gender.unwrap_or(if MASC_A.contains(&lemma) { Gender::M } else { Gender::F });
            if lemma.ends_with("ся") {
                return None; // a reflexive verb, not a noun
            }
            if p == 'и' {
                // "-ния/-тия/-ствия" are mostly forms of neuter "-ние/-тие/-ствие" (учреждения, развития), except these
                const IA_NOUNS: &[&str] = &[
                    "компания",
                    "кампания",
                    "линия",
                    "мания",
                    "гармония",
                    "колония",
                    "агония",
                    "церемония",
                    "симфония",
                    "партия",
                    "мафия",
                    "гвардия",
                    "эпопея",
                    "династия",
                    "демократия",
                    "стихия",
                    "пародия",
                    "трагедия",
                    "комедия",
                ];
                let neuter_like =
                    (lemma.ends_with("ния") || lemma.ends_with("тия") || lemma.ends_with("твия")) && !IA_NOUNS.contains(&lemma);
                Some(mk(
                    build(s, ["я", "и", "и", "ю", "ей", "и"], ["и", "й", "ям", "и", "ями", "ях"]),
                    g,
                    if neuter_like { 80 } else { 95 },
                ))
            } else if p == 'ь' {
                let s2 = drop_last(lemma, 2);
                let mut b = build(s, ["я", "и", "е", "ю", "ёй", "е"], ["и", "", "ям", "и", "ями", "ях"]);
                b.pl[1] = cat(s2, "ей");
                b.csg[4] = 60;
                b.cpl[1] = 70;
                Some(mk(b, g, 75))
            } else if is_vowel(p) {
                let mut b = build(s, ["я", "и", "е", "ю", "ей", "е"], ["и", "й", "ям", "и", "ями", "ях"]);
                b.csg[4] = 80;
                Some(mk(b, g, if p == 'е' { 60 } else { 50 }))
            } else if is_cons(p) {
                let mut b = build(s, ["я", "и", "е", "ю", "ей", "е"], ["и", "ь", "ям", "и", "ями", "ях"]);
                let cluster = last2(s).is_some_and(is_cons);
                b.cpl[1] = if cluster { 45 } else { 70 };
                Some(mk(b, g, if matches!(p, 'л' | 'н' | 'р') { 75 } else { 60 }))
            } else {
                None
            }
        }
        'о' => {
            let s = drop_last(lemma, 1);
            let p = l2?;
            if !is_cons(p) || lemma.ends_with("ого") || lemma.ends_with("его") {
                return None;
            }
            let mut b = build(s, ["о", "а", "у", "о", "ом", "е"], ["а", "", "ам", "а", "ами", "ах"]);
            b.pl[1] = s.to_string();
            let strong = lemma.ends_with("ство");
            if !strong && last2(s).is_some_and(is_cons) {
                b.cpl[1] = 45;
            }
            if is_velar(p) {
                b.cpl[0] = 50;
                b.cpl[3] = 50;
            }
            // short participles and adverbs: "отключено", "сделано", "давно"
            let participle =
                ["но", "то"].iter().any(|e| lemma.ends_with(e)) && last2(s).is_some_and(|c| matches!(c, 'е' | 'а' | 'я' | 'ё' | 'ы' | 'и'));
            let adverb_like = lemma.ends_with("но")
                || lemma.ends_with("ко")
                || lemma.ends_with("ло") && n > 5
                || lemma.ends_with("ово")
                || lemma.ends_with("ево");
            Some(mk(
                b,
                Gender::N,
                if strong {
                    95
                } else if participle {
                    45
                } else if adverb_like {
                    55
                } else {
                    75
                },
            ))
        }
        'е' => {
            let s = drop_last(lemma, 1);
            let p = l2?;
            if p == 'и' {
                // "служащие", "хорошие": participles and adjectives, not neuter nouns in -ие
                // ("противоречие", "оружие" are nouns: only -щие/-шие and velar stems are left out)
                let adjectival = last2(s).is_some_and(|c| matches!(c, 'щ' | 'ш') || is_velar(c))
                    // "последние", "зимние" are adjectives; nouns have a vowel before "-ние" ("здание", "мнение")
                    || (lemma.ends_with("ние") && last2(drop_last(s, 1)).is_some_and(is_cons));
                return Some(mk(
                    build(s, ["е", "я", "ю", "е", "ем", "и"], ["я", "й", "ям", "я", "ями", "ях"]),
                    Gender::N,
                    if adjectival { 40 } else { 95 },
                ));
            }
            if p == 'ь' {
                let mut b = build(s, ["е", "я", "ю", "е", "ем", "е"], ["я", "ев", "ям", "я", "ями", "ях"]);
                b.cpl[1] = 50;
                return Some(mk(b, Gender::N, 70));
            }
            if !is_cons(p) {
                return None;
            }
            if is_sib(p) || p == 'ц' {
                let mut b = build(s, ["е", "а", "у", "е", "ем", "е"], ["а", "", "ам", "а", "ами", "ах"]);
                b.pl[1] = s.to_string();
                b.cpl[1] = 60;
                return Some(mk(b, Gender::N, 75));
            }
            let mut b = build(s, ["е", "я", "ю", "е", "ем", "е"], ["я", "ей", "ям", "я", "ями", "ях"]);
            b.cpl[1] = 70;
            Some(mk(b, Gender::N, if matches!(p, 'л' | 'р') { 65 } else { 35 }))
        }
        c if is_cons(c) => {
            // masculine, hard or sibilant/ц stem; "-ец" has a fleeting vowel ("отец" -> "отца")
            let (s, fleeting) = if lemma.ends_with("ец") && n >= 4 {
                let base = drop_last(lemma, 2);
                if last(base).is_some_and(is_vowel) { (cat(base, "йц"), true) } else { (cat(base, "ц"), true) }
            } else if lemma.ends_with("ёк") && n >= 4 {
                (cat(drop_last(lemma, 2), "ьк"), true)
            } else {
                (lemma.to_string(), false)
            };
            let sl = last(&s).unwrap_or(c);
            let y = if is_velar(sl) || is_sib(sl) { "и" } else { "ы" };
            let syllables = s.chars().filter(|&c| is_vowel(c)).count();
            let (ins, ins_c) = if is_sib(sl) || sl == 'ц' {
                if syllables <= 1 && !fleeting {
                    ("ом", 70)
                } else if fleeting {
                    ("ом", 60)
                } else {
                    ("ем", 60)
                }
            } else {
                ("ом", 95)
            };
            let gen_pl = if is_sib(sl) { "ей" } else { "ов" };
            let mut b = Build {
                sg: [lemma.to_string(), cat(&s, "а"), cat(&s, "у"), lemma.to_string(), cat(&s, ins), cat(&s, "е")],
                pl: [cat(&s, y), cat(&s, gen_pl), cat(&s, "ам"), cat(&s, y), cat(&s, "ами"), cat(&s, "ах")],
                csg: sixc(95),
                cpl: sixc(90),
            };
            b.csg[4] = ins_c;
            if sl == 'ц' {
                b.cpl[1] = 50;
            }
            // three consonants at the end ("*стрк") are not a Russian noun ending; "-кт", "-нт", "-ст" are
            let odd_end = matches!(c, 'ъ') || (is_cons(c) && l2.is_some_and(is_cons) && last2(drop_last(lemma, 1)).is_some_and(is_cons));
            // "участников" is a genitive plural far more often than a noun (or surname) in -ов
            let gen_pl_like = (["ов", "ев", "ёв"].iter().any(|e| lemma.ends_with(e)) && n >= 5)
                // "запорожцам", "верстах" as a nominative: almost always a plural form instead
                || (["ам", "ям", "ах", "ях"].iter().any(|e| lemma.ends_with(e)) && n >= 5);
            let prior = if fleeting {
                70
            } else if gen_pl_like {
                60
            } else if odd_end {
                65
            } else {
                80
            };
            Some(mk(b, gender.unwrap_or(Gender::M), prior))
        }
        _ => None,
    }
}

struct Dict {
    by_lemma: FxMap<String, NounParadigm>,
    /// surface form -> lemmas that have it
    by_form: FxMap<String, Vec<String>>,
}

impl Dict {
    fn get(&self, lemma: &str) -> Option<&NounParadigm> {
        self.by_lemma.get(lemma).or_else(|| self.by_lemma.get(&lemma.replace('е', "ё")))
    }
}

fn dict_inner() -> &'static Dict {
    static D: OnceLock<Dict> = OnceLock::new();
    D.get_or_init(|| {
        let mut d = Dict { by_lemma: FxMap::default(), by_form: FxMap::default() };
        let mut add = |p: NounParadigm| {
            for f in p.forms.iter().flatten().chain(p.alt.iter().map(|a| &a.2)) {
                let v = d.by_form.entry(f.clone()).or_default();
                if !v.contains(&p.lemma) {
                    v.push(p.lemma.clone());
                }
                if f.contains('ё') {
                    let v = d.by_form.entry(f.replace('ё', "е")).or_default();
                    if !v.contains(&p.lemma) {
                        v.push(p.lemma.clone());
                    }
                }
            }
            d.by_lemma.insert(p.lemma.clone(), p);
        };
        for n in &default_lexicon().nouns {
            if n.lemma.contains(' ') {
                continue;
            }
            add(NounParadigm {
                lemma: n.lemma.to_string(),
                gender: n.gender,
                animate: Some(false),
                forms: [six(n.sg), six(n.pl)],
                conf: [sixc(100), sixc(100)],
                prior: 100,
                indeclinable: n.sg.iter().chain(n.pl.iter()).all(|f| *f == n.lemma),
                alt: Vec::new(),
            });
        }
        for &m in MYA {
            if let Some(mut p) = guess_paradigm(m, None, Some(false)) {
                p.prior = 100;
                add(p);
            }
        }
        for line in include_str!("../data/nouns.tsv").lines() {
            let line = line.trim_end_matches('\r');
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let c: Vec<&str> = line.split('\t').collect();
            assert!(c.len() == 5, "nouns.tsv: bad line {line:?}");
            let g = Gender::from_char(c[1].chars().next().unwrap_or('m')).expect("nouns.tsv: gender");
            let sg: Vec<&str> = c[3].split(',').collect();
            let pl: Vec<&str> = c[4].split(',').collect();
            assert!(sg.len() == 6 && pl.len() == 6, "nouns.tsv: need 6+6 forms in {line:?}");
            let arr = |v: &[&str]| -> [String; 6] { std::array::from_fn(|i| v[i].split('|').next().unwrap_or("").to_string()) };
            let mut alt = Vec::new();
            for (plural, v) in [(false, &sg), (true, &pl)] {
                for (i, f) in v.iter().enumerate() {
                    for a in f.split('|').skip(1) {
                        alt.push((plural, Case::ALL[i], a.to_string()));
                    }
                }
            }
            add(NounParadigm {
                lemma: c[0].to_string(),
                gender: g,
                animate: Some(c[2] == "a"),
                forms: [arr(&sg), arr(&pl)],
                conf: [sixc(100), sixc(100)],
                prior: 100,
                indeclinable: false,
                alt,
            });
        }
        d
    })
}

fn dict() -> &'static Dict {
    dict_inner()
}

/// Is `w` a form of a dictionary noun? A lookup, unlike [`analyze_noun`], which guesses paradigms for unknown words.
pub(crate) fn is_dictionary_form(w: &str) -> bool {
    dict().by_form.contains_key(w)
}

/// A candidate analysis of a noun surface form.
#[derive(Clone, Debug)]
pub struct NounAnalysis {
    pub paradigm: NounParadigm,
    /// (plural, case) readings of the surface form.
    pub readings: Vec<(bool, Case)>,
}

/// The dictionary analyses of a lowercase noun surface form (empty if the word is not in the dictionary): cheap, no guessing.
pub fn analyze_noun_dict(w: &str) -> Vec<NounAnalysis> {
    let d = dict();
    let mut out = Vec::new();
    if let Some(lemmas) = d.by_form.get(w) {
        for l in lemmas {
            let p = &d.by_lemma[l];
            let mut r = p.readings(w);
            if r.is_empty() {
                // matched through ё -> е
                let alt: NounParadigm = NounParadigm { forms: p.forms.clone().map(|f| f.map(|s| s.replace('ё', "е"))), ..p.clone() };
                r = alt.readings(w);
            }
            if !r.is_empty() {
                out.push(NounAnalysis { paradigm: p.clone(), readings: r });
            }
        }
    }
    out
}

/// Candidate analyses of a lowercase noun surface form, best prior first. Dictionary words return only
/// their dictionary analyses.
pub fn analyze_noun(w: &str) -> Vec<NounAnalysis> {
    let out = analyze_noun_dict(w);
    if !out.is_empty() {
        return out;
    }
    let d = dict();
    let n = w.chars().count();
    if n < 3 || !w.chars().all(crate::text::is_cyr) {
        return Vec::new();
    }
    const STRIP: [&str; 29] = [
        "", "а", "я", "о", "е", "ы", "и", "у", "ю", "ь", "й", "ом", "ем", "ём", "ой", "ей", "ёй", "ью", "ов", "ев", "ам", "ям", "ами",
        "ями", "ах", "ях", "ию", "ою", "ею",
    ];
    const NOM: [&str; 7] = ["", "а", "я", "о", "е", "ь", "й"];
    let mut lemmas: Vec<String> = Vec::new();
    let mut push = |l: String| {
        if !lemmas.contains(&l) {
            lemmas.push(l);
        }
    };
    for e in STRIP {
        let Some(stem) = w.strip_suffix(e) else { continue };
        if stem.chars().count() < 2 {
            continue;
        }
        for nom in NOM {
            push(cat(stem, nom));
        }
        // fleeting vowels
        if stem.ends_with('ц') && stem.chars().count() >= 3 {
            let base = drop_last(stem, 1);
            if let Some(b) = base.strip_suffix('й') {
                push(cat(b, "ец"));
            } else {
                push(cat(base, "ец"));
            }
        }
        if stem.ends_with("ьк") {
            push(cat(drop_last(stem, 2), "ёк"));
        }
    }
    // zero genitive plural with an inserted vowel: "ошибок" -> "ошибка", "копеек" -> "копейка"
    if let Some(s) = w.strip_suffix("ок") {
        push(cat(s, "ка"));
    }
    if let Some(s) = w.strip_suffix("ек") {
        push(cat(s, "ка"));
        if last(s).is_some_and(is_vowel) {
            push(cat(s, "йка"));
        } else {
            push(cat(s, "ька"));
        }
    }
    let mut out: Vec<NounAnalysis> = Vec::new();
    for l in lemmas {
        if l.ends_with("ый") || l.ends_with('ы') || l.ends_with("ые") || l.ends_with("ое") || l.ends_with("ее") {
            continue;
        }
        if d.by_lemma.contains_key(&l) {
            continue; // a dictionary lemma would have matched the surface form exactly
        }
        // a lemma longer than a form that already ends in a case ending is a phantom ("заводами" -> *"заводамь")
        let ends = ["ами", "ями", "ах", "ях", "ам", "ям", "ом", "ем", "ой", "ей", "ов", "ев"];
        let base = if l.ends_with(['ь', 'й']) { drop_last(&l, 1) } else { l.as_str() };
        if (l.chars().count() >= w.chars().count() && ends.iter().any(|e| w.ends_with(e)) && l != w && l.ends_with(['ь', 'й']))
            || ["ами", "ями"].iter().any(|e| base.ends_with(e))
        {
            continue;
        }
        let Some(p) = guess_paradigm(&l, None, None) else { continue };
        if l.ends_with('ь') && p.prior == 50 {
            // gender unknown: both declensions are plausible ("очередь", "сеть" vs "руль")
            for g in [Gender::F, Gender::M] {
                if let Some(mut p) = guess_paradigm(&l, Some(g), None) {
                    p.prior = 65;
                    let r = p.readings(w);
                    if !r.is_empty() {
                        out.push(NounAnalysis { paradigm: p, readings: r });
                    }
                }
            }
            continue;
        }
        let mut p = p;
        let r = p.readings(w);
        // a zero-ending genitive plural is the only explanation ("работник" as gen. pl. of *"работника"):
        // the nominative of a real noun is far more likely
        if !r.is_empty() && r.iter().all(|&(pl, c)| pl && matches!(c, Case::Gen | Case::Acc)) && matches!(last(&l), Some('а' | 'я' | 'о'))
        {
            p.prior = p.prior.saturating_sub(20);
        }
        if !r.is_empty() {
            out.push(NounAnalysis { paradigm: p, readings: r });
        }
    }
    out.sort_by_key(|a| std::cmp::Reverse(a.paradigm.prior));
    out
}

/// Inflects a noun given in the nominative singular. `None` if the word does not look like a noun.
///
/// ```
/// use normnorm::grammar::Case;
/// assert_eq!(normnorm::morph::inflect("задолженность", Case::Gen, true).as_deref(), Some("задолженностей"));
/// assert_eq!(normnorm::morph::inflect("Квитанция", Case::Ins, false).as_deref(), Some("Квитанцией"));
/// ```
pub fn inflect(word: &str, case: Case, plural: bool) -> Option<String> {
    inflect_with(word, case, plural, None, None)
}

/// Like [`inflect`], with gender and animacy hints (animacy decides the accusative of masculine
/// and plural nouns).
pub fn inflect_with(word: &str, case: Case, plural: bool, gender: Option<Gender>, animate: Option<bool>) -> Option<String> {
    let lower = word.to_lowercase();
    let p = noun_paradigm(&lower, gender, animate)?;
    let f = if case == Case::Acc { p.acc(plural, p.animate.unwrap_or(false)) } else { p.form(plural, case) };
    Some(match_case(word, f))
}

/// The form of `noun` (nominative singular) counted by the number `n`, in the nominative:
/// `agree(3, "задолженность")` = "задолженности", `agree(5, ...)` = "задолженностей".
pub fn agree(n: u64, noun: &str) -> Option<String> {
    agree_case(n, noun, Case::Nom)
}

/// The form of `noun` counted by `n` when the whole phrase stands in `case`
/// ("о 5 задолженностях", "с 21 задолженностью").
pub fn agree_case(n: u64, noun: &str, case: Case) -> Option<String> {
    let lower = noun.to_lowercase();
    let p = noun_paradigm(&lower, None, None)?;
    let q = quant(n);
    let anim = p.animate.unwrap_or(false);
    let f = match (case, q) {
        (Case::Nom, Quant::One) => p.form(false, Case::Nom),
        (Case::Acc, Quant::One) => p.acc(false, anim),
        (Case::Nom, _) => {
            if q == Quant::Few {
                p.form(false, Case::Gen)
            } else {
                p.form(true, Case::Gen)
            }
        }
        (Case::Acc, _) => {
            if anim && q == Quant::Few && n < 5 {
                p.form(true, Case::Gen)
            } else if q == Quant::Few {
                p.form(false, Case::Gen)
            } else {
                p.form(true, Case::Gen)
            }
        }
        (c, Quant::One) => p.form(false, c),
        (c, _) => p.form(true, c),
    };
    Some(match_case(noun, f))
}

// ---------------------------------------------------------------- adjectives

/// Agreement slot of an adjective: a gender in the singular, or the plural.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Slot {
    M,
    F,
    N,
    Pl,
}

impl Slot {
    pub fn of(gender: Gender, plural: bool) -> Slot {
        if plural {
            Slot::Pl
        } else {
            match gender {
                Gender::M => Slot::M,
                Gender::F => Slot::F,
                Gender::N => Slot::N,
            }
        }
    }
    fn idx(self) -> usize {
        self as usize
    }
    const ALL: [Slot; 4] = [Slot::M, Slot::F, Slot::N, Slot::Pl];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdjKind {
    /// новый
    Hard,
    /// молодой
    HardStressed,
    /// русский
    Velar,
    /// дорогой
    VelarStressed,
    /// хороший
    Sib,
    /// большой
    SibStressed,
    /// синий
    Soft,
}

type AdjTable = [[&'static str; 6]; 4];

const ADJ_HARD: AdjTable = [
    ["ый", "ого", "ому", "ый", "ым", "ом"],
    ["ая", "ой", "ой", "ую", "ой", "ой"],
    ["ое", "ого", "ому", "ое", "ым", "ом"],
    ["ые", "ых", "ым", "ые", "ыми", "ых"],
];
const ADJ_HARD_STR: AdjTable = [
    ["ой", "ого", "ому", "ой", "ым", "ом"],
    ["ая", "ой", "ой", "ую", "ой", "ой"],
    ["ое", "ого", "ому", "ое", "ым", "ом"],
    ["ые", "ых", "ым", "ые", "ыми", "ых"],
];
const ADJ_VELAR: AdjTable = [
    ["ий", "ого", "ому", "ий", "им", "ом"],
    ["ая", "ой", "ой", "ую", "ой", "ой"],
    ["ое", "ого", "ому", "ое", "им", "ом"],
    ["ие", "их", "им", "ие", "ими", "их"],
];
const ADJ_VELAR_STR: AdjTable = [
    ["ой", "ого", "ому", "ой", "им", "ом"],
    ["ая", "ой", "ой", "ую", "ой", "ой"],
    ["ое", "ого", "ому", "ое", "им", "ом"],
    ["ие", "их", "им", "ие", "ими", "их"],
];
const ADJ_SIB: AdjTable = [
    ["ий", "его", "ему", "ий", "им", "ем"],
    ["ая", "ей", "ей", "ую", "ей", "ей"],
    ["ее", "его", "ему", "ее", "им", "ем"],
    ["ие", "их", "им", "ие", "ими", "их"],
];
const ADJ_SIB_STR: AdjTable = ADJ_VELAR_STR;
const ADJ_SOFT: AdjTable = [
    ["ий", "его", "ему", "ий", "им", "ем"],
    ["яя", "ей", "ей", "юю", "ей", "ей"],
    ["ее", "его", "ему", "ее", "им", "ем"],
    ["ие", "их", "им", "ие", "ими", "их"],
];

impl AdjKind {
    fn table(self) -> &'static AdjTable {
        match self {
            AdjKind::Hard => &ADJ_HARD,
            AdjKind::HardStressed => &ADJ_HARD_STR,
            AdjKind::Velar => &ADJ_VELAR,
            AdjKind::VelarStressed => &ADJ_VELAR_STR,
            AdjKind::Sib => &ADJ_SIB,
            AdjKind::SibStressed => &ADJ_SIB_STR,
            AdjKind::Soft => &ADJ_SOFT,
        }
    }
    const ALL: [AdjKind; 7] =
        [AdjKind::Hard, AdjKind::HardStressed, AdjKind::Velar, AdjKind::VelarStressed, AdjKind::Sib, AdjKind::SibStressed, AdjKind::Soft];
    fn stem_ok(self, stem: &str) -> bool {
        let Some(c) = last(stem) else { return false };
        if stem.chars().count() < 2 || !stem.chars().any(is_vowel) {
            return false;
        }
        match self {
            AdjKind::Hard | AdjKind::HardStressed => is_cons(c) && !is_velar(c) && !is_sib(c) && c != 'ц',
            AdjKind::Velar | AdjKind::VelarStressed => is_velar(c),
            AdjKind::Sib | AdjKind::SibStressed => is_sib(c),
            AdjKind::Soft => c == 'н',
        }
    }
}

/// One reading of an adjective surface form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdjReading {
    pub kind: AdjKind,
    pub stem: String,
    pub slot: Slot,
    pub case: Case,
    /// For an accusative reading of M/Pl: `Some(true)` = the animate (genitive-like) form.
    pub animate_acc: Option<bool>,
}

/// Readings of a lowercase surface form as a full adjective (or participle).
pub fn analyze_adj(w: &str) -> Vec<AdjReading> {
    let mut out = Vec::new();
    if w.chars().count() < 4 {
        return out;
    }
    // the literary feminine instrumental "-ою/-ею" ("большою", "синею")
    for (alt, std) in [("ою", "ой"), ("ею", "ей")] {
        if let Some(st) = w.strip_suffix(alt) {
            let w2 = format!("{st}{std}");
            for r in analyze_adj(&w2) {
                if r.slot == Slot::F && r.case == Case::Ins {
                    out.push(r);
                }
            }
        }
    }
    for kind in AdjKind::ALL {
        let t = kind.table();
        for slot in Slot::ALL {
            for case in Case::ALL {
                let e = t[slot.idx()][case.idx()];
                if let Some(stem) = w.strip_suffix(e) {
                    if kind.stem_ok(stem) {
                        let animate_acc = if case == Case::Acc && matches!(slot, Slot::M | Slot::Pl) { Some(false) } else { None };
                        out.push(AdjReading { kind, stem: stem.to_string(), slot, case, animate_acc });
                    }
                }
                // animate accusative = genitive
                if case == Case::Acc && matches!(slot, Slot::M | Slot::Pl) {
                    let g = t[slot.idx()][Case::Gen.idx()];
                    if let Some(stem) = w.strip_suffix(g) {
                        if kind.stem_ok(stem) {
                            out.push(AdjReading { kind, stem: stem.to_string(), slot, case, animate_acc: Some(true) });
                        }
                    }
                }
            }
        }
    }
    out
}

/// Builds an adjective form.
pub fn adj_form(kind: AdjKind, stem: &str, slot: Slot, case: Case, animate: bool) -> String {
    let t = kind.table();
    let c = if case == Case::Acc && animate && matches!(slot, Slot::M | Slot::Pl) { Case::Gen } else { case };
    cat(stem, t[slot.idx()][c.idx()])
}

/// Inflects an adjective given in the masculine nominative singular ("новый", "синий", "большой").
pub fn inflect_adj(word: &str, slot: Slot, case: Case, animate: bool) -> Option<String> {
    let lower = word.to_lowercase();
    let r = analyze_adj(&lower).into_iter().find(|r| r.slot == Slot::M && r.case == Case::Nom)?;
    Some(match_case(word, &adj_form(r.kind, &r.stem, slot, case, animate)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn forms(l: &str) -> (Vec<String>, Vec<String>) {
        let p = noun_paradigm(l, None, None).unwrap();
        (p.forms[0].to_vec(), p.forms[1].to_vec())
    }

    #[test]
    fn paradigms() {
        assert_eq!(forms("ошибка").1[1], "ошибок");
        assert_eq!(forms("копейка").1[1], "копеек");
        assert_eq!(forms("девушка").1[1], "девушек");
        assert_eq!(forms("линия").0, ["линия", "линии", "линии", "линию", "линией", "линии"]);
        assert_eq!(forms("линия").1[1], "линий");
        assert_eq!(forms("здание").1[1], "зданий");
        assert_eq!(forms("музей").1, ["музеи", "музеев", "музеям", "музеи", "музеями", "музеях"]);
        assert_eq!(forms("время").0[1], "времени");
        assert_eq!(forms("продавец").0[1], "продавца");
        assert_eq!(forms("кофе").1[4], "кофе");
        assert_eq!(forms("ключ").1[1], "ключей");
        assert_eq!(forms("ночь").1[2], "ночам");
        assert_eq!(forms("учитель").0[4], "учителем");
    }

    #[test]
    fn agreement() {
        assert_eq!(agree(3, "задолженность").unwrap(), "задолженности");
        assert_eq!(agree(5, "задолженность").unwrap(), "задолженностей");
        assert_eq!(agree(21, "услуга").unwrap(), "услуга");
        assert_eq!(agree(12, "услуга").unwrap(), "услуг");
        assert_eq!(agree(2, "Квитанция").unwrap(), "Квитанции");
        assert_eq!(agree_case(5, "задолженность", Case::Prep).unwrap(), "задолженностях");
        assert_eq!(agree_case(2, "клиент", Case::Acc).unwrap(), "клиентов");
    }

    #[test]
    fn analysis() {
        let a = analyze_noun("задолженностей");
        assert_eq!(a[0].paradigm.lemma, "задолженность");
        assert!(a[0].readings.contains(&(true, Case::Gen)));
        let a = analyze_noun("квитанциями");
        assert_eq!(a[0].paradigm.lemma, "квитанция");
        let a = analyze_noun("продавца");
        assert!(a.iter().any(|x| x.paradigm.lemma == "продавец"));
    }

    #[test]
    fn adjectives() {
        assert_eq!(inflect_adj("новый", Slot::F, Case::Gen, false).unwrap(), "новой");
        assert_eq!(inflect_adj("синий", Slot::F, Case::Nom, false).unwrap(), "синяя");
        assert_eq!(inflect_adj("хороший", Slot::N, Case::Ins, false).unwrap(), "хорошим");
        assert_eq!(inflect_adj("русский", Slot::Pl, Case::Gen, false).unwrap(), "русских");
        assert_eq!(inflect_adj("новый", Slot::M, Case::Acc, true).unwrap(), "нового");
        assert!(analyze_adj("новой").iter().any(|r| r.slot == Slot::F && r.case == Case::Dat));
    }
}
