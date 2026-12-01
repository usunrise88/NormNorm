//! Declension of Russian personal names (first name, patronymic, surname), after the rules of the
//! Petrovich project (MIT), reimplemented here as suffix rules. Covers the common patterns; unknown
//! or foreign forms are left unchanged, which is also what Petrovich does for indeclinable names.

use crate::grammar::{Case, Gender};
use crate::morph::{is_sib, match_case};
use crate::text::is_vowel;

/// Gender of a person, for name declension.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameGender {
    Male,
    Female,
}

impl From<NameGender> for Gender {
    fn from(g: NameGender) -> Gender {
        match g {
            NameGender::Male => Gender::M,
            NameGender::Female => Gender::F,
        }
    }
}

/// Endings for gen, dat, acc, ins, prep: a rule removes `cut` characters and appends the ending.
struct Rule {
    suffix: &'static str,
    cut: usize,
    /// gen, dat, acc, ins, prep
    ends: [&'static str; 5],
}

const fn r(suffix: &'static str, cut: usize, ends: [&'static str; 5]) -> Rule {
    Rule { suffix, cut, ends }
}

// Rules are tried in order; the first matching suffix wins. "" matches anything.
const LAST_M: &[Rule] = &[
    r("ских", 0, ["", "", "", "", ""]),
    r("ых", 0, ["", "", "", "", ""]),
    r("их", 0, ["", "", "", "", ""]),
    r("ко", 0, ["", "", "", "", ""]),
    r("аго", 0, ["", "", "", "", ""]),
    r("яго", 0, ["", "", "", "", ""]),
    r("ово", 0, ["", "", "", "", ""]),
    r("ский", 2, ["ого", "ому", "ого", "им", "ом"]),
    r("цкий", 2, ["ого", "ому", "ого", "им", "ом"]),
    r("кий", 2, ["ого", "ому", "ого", "им", "ом"]),
    r("гий", 2, ["ого", "ому", "ого", "им", "ом"]),
    r("хий", 2, ["ого", "ому", "ого", "им", "ом"]),
    r("ний", 2, ["его", "ему", "его", "им", "ем"]),
    r("жий", 2, ["его", "ему", "его", "им", "ем"]),
    r("ший", 2, ["его", "ему", "его", "им", "ем"]),
    r("чий", 2, ["его", "ему", "его", "им", "ем"]),
    r("щий", 2, ["его", "ему", "его", "им", "ем"]),
    r("ый", 2, ["ого", "ому", "ого", "ым", "ом"]),
    r("жой", 2, ["ого", "ому", "ого", "им", "ом"]),
    r("шой", 2, ["ого", "ому", "ого", "им", "ом"]),
    r("кой", 2, ["ого", "ому", "ого", "им", "ом"]),
    r("гой", 2, ["ого", "ому", "ого", "им", "ом"]),
    r("хой", 2, ["ого", "ому", "ого", "им", "ом"]),
    r("ой", 2, ["ого", "ому", "ого", "ым", "ом"]),
    r("ов", 0, ["а", "у", "а", "ым", "е"]),
    r("ев", 0, ["а", "у", "а", "ым", "е"]),
    r("ёв", 0, ["а", "у", "а", "ым", "е"]),
    r("ин", 0, ["а", "у", "а", "ым", "е"]),
    r("ын", 0, ["а", "у", "а", "ым", "е"]),
    r("ий", 1, ["я", "ю", "я", "ем", "и"]),
    r("ей", 1, ["я", "ю", "я", "ем", "е"]),
    r("ай", 1, ["я", "ю", "я", "ем", "е"]),
    r("уй", 1, ["я", "ю", "я", "ем", "е"]),
    r("ь", 1, ["я", "ю", "я", "ем", "е"]),
    r("ца", 1, ["ы", "е", "у", "ей", "е"]),
    r("жа", 1, ["и", "е", "у", "ей", "е"]),
    r("ша", 1, ["и", "е", "у", "ей", "е"]),
    r("ча", 1, ["и", "е", "у", "ей", "е"]),
    r("ща", 1, ["и", "е", "у", "ей", "е"]),
    r("га", 1, ["и", "е", "у", "ой", "е"]),
    r("ка", 1, ["и", "е", "у", "ой", "е"]),
    r("ха", 1, ["и", "е", "у", "ой", "е"]),
    r("а", 1, ["ы", "е", "у", "ой", "е"]),
    r("ия", 1, ["и", "и", "ю", "ей", "и"]),
    r("я", 1, ["и", "е", "ю", "ей", "е"]),
    r("ец", 0, ["а", "у", "а", "ем", "е"]),
    r("ц", 0, ["а", "у", "а", "ем", "е"]),
    r("ж", 0, ["а", "у", "а", "ем", "е"]),
    r("ш", 0, ["а", "у", "а", "ем", "е"]),
    r("ч", 0, ["а", "у", "а", "ем", "е"]),
    r("щ", 0, ["а", "у", "а", "ем", "е"]),
];

const LAST_F: &[Rule] = &[
    r("ова", 1, ["ой", "ой", "у", "ой", "ой"]),
    r("ева", 1, ["ой", "ой", "у", "ой", "ой"]),
    r("ёва", 1, ["ой", "ой", "у", "ой", "ой"]),
    r("ина", 1, ["ой", "ой", "у", "ой", "ой"]),
    r("ына", 1, ["ой", "ой", "у", "ой", "ой"]),
    r("ская", 2, ["ой", "ой", "ую", "ой", "ой"]),
    r("цкая", 2, ["ой", "ой", "ую", "ой", "ой"]),
    r("жая", 2, ["ей", "ей", "ую", "ей", "ей"]),
    r("шая", 2, ["ей", "ей", "ую", "ей", "ей"]),
    r("чая", 2, ["ей", "ей", "ую", "ей", "ей"]),
    r("щая", 2, ["ей", "ей", "ую", "ей", "ей"]),
    r("ая", 2, ["ой", "ой", "ую", "ой", "ой"]),
    r("яя", 2, ["ей", "ей", "юю", "ей", "ей"]),
    r("ца", 1, ["ы", "е", "у", "ей", "е"]),
    r("жа", 1, ["и", "е", "у", "ей", "е"]),
    r("ша", 1, ["и", "е", "у", "ей", "е"]),
    r("ча", 1, ["и", "е", "у", "ей", "е"]),
    r("ща", 1, ["и", "е", "у", "ей", "е"]),
    r("га", 1, ["и", "е", "у", "ой", "е"]),
    r("ка", 1, ["и", "е", "у", "ой", "е"]),
    r("ха", 1, ["и", "е", "у", "ой", "е"]),
    r("а", 1, ["ы", "е", "у", "ой", "е"]),
    r("ия", 1, ["и", "и", "ю", "ей", "и"]),
    r("я", 1, ["и", "е", "ю", "ей", "е"]),
];

const FIRST_M: &[Rule] = &[
    r("ий", 1, ["я", "ю", "я", "ем", "и"]),
    r("ей", 1, ["я", "ю", "я", "ем", "е"]),
    r("ай", 1, ["я", "ю", "я", "ем", "е"]),
    r("ой", 1, ["я", "ю", "я", "ем", "е"]),
    r("уй", 1, ["я", "ю", "я", "ем", "е"]),
    r("ь", 1, ["я", "ю", "я", "ем", "е"]),
    r("ья", 1, ["и", "е", "ю", "ёй", "е"]),
    r("ия", 1, ["и", "и", "ю", "ей", "и"]),
    r("я", 1, ["и", "е", "ю", "ей", "е"]),
    r("га", 1, ["и", "е", "у", "ой", "е"]),
    r("ка", 1, ["и", "е", "у", "ой", "е"]),
    r("ха", 1, ["и", "е", "у", "ой", "е"]),
    r("ша", 1, ["и", "е", "у", "ей", "е"]),
    r("жа", 1, ["и", "е", "у", "ей", "е"]),
    r("а", 1, ["ы", "е", "у", "ой", "е"]),
    r("ц", 0, ["а", "у", "а", "ем", "е"]),
    r("ж", 0, ["а", "у", "а", "ем", "е"]),
    r("ш", 0, ["а", "у", "а", "ем", "е"]),
    r("ч", 0, ["а", "у", "а", "ем", "е"]),
    r("щ", 0, ["а", "у", "а", "ем", "е"]),
];

const FIRST_F: &[Rule] = &[
    r("ья", 1, ["и", "е", "ю", "ей", "е"]),
    r("ия", 1, ["и", "и", "ю", "ей", "и"]),
    r("я", 1, ["и", "е", "ю", "ей", "е"]),
    r("га", 1, ["и", "е", "у", "ой", "е"]),
    r("ка", 1, ["и", "е", "у", "ой", "е"]),
    r("ха", 1, ["и", "е", "у", "ой", "е"]),
    r("ша", 1, ["и", "е", "у", "ей", "е"]),
    r("жа", 1, ["и", "е", "у", "ей", "е"]),
    r("ча", 1, ["и", "е", "у", "ей", "е"]),
    r("ща", 1, ["и", "е", "у", "ей", "е"]),
    r("ца", 1, ["ы", "е", "у", "ей", "е"]),
    r("а", 1, ["ы", "е", "у", "ой", "е"]),
    r("ь", 1, ["и", "и", "ь", "ью", "и"]),
];

const MIDDLE_M: &[Rule] = &[r("ич", 0, ["а", "у", "а", "ем", "е"]), r("ыч", 0, ["а", "у", "а", "ем", "е"])];
const MIDDLE_F: &[Rule] = &[r("на", 1, ["ы", "е", "у", "ой", "е"])];

/// First names whose stem changes ("Павел" -> "Павла").
const FIRST_EXCEPTIONS: &[(&str, [&str; 5])] = &[
    ("павел", ["павла", "павлу", "павла", "павлом", "павле"]),
    ("лев", ["льва", "льву", "льва", "львом", "льве"]),
    ("пётр", ["петра", "петру", "петра", "петром", "петре"]),
    ("петр", ["петра", "петру", "петра", "петром", "петре"]),
    ("любовь", ["любови", "любови", "любовь", "любовью", "любови"]),
];

/// Masculine first names ending in -а/-я.
const MALE_A: &[&str] = &[
    "никита",
    "илья",
    "кузьма",
    "фома",
    "лука",
    "савва",
    "иона",
    "миша",
    "саша",
    "паша",
    "гоша",
    "лёша",
    "алёша",
    "дима",
    "вова",
    "петя",
    "ваня",
    "коля",
    "толя",
    "юра",
    "женя",
    "серёжа",
    "сережа",
    "миша",
    "гриша",
    "федя",
    "вася",
    "костя",
    "слава",
    "сеня",
];
/// Female first names ending in a consonant or -ь.
const FEMALE_CONS: &[&str] = &["любовь", "нинель", "рахиль", "юдифь", "эсфирь", "айгуль", "гузель"];

/// Guesses the gender of a person from the patronymic, then the first name, then the surname.
pub fn detect_gender(first: Option<&str>, middle: Option<&str>, last: Option<&str>) -> Option<NameGender> {
    if let Some(m) = middle.map(str::to_lowercase) {
        if m.ends_with("ич") || m.ends_with("оглы") {
            return Some(NameGender::Male);
        }
        if m.ends_with("на") || m.ends_with("кызы") {
            return Some(NameGender::Female);
        }
    }
    if let Some(f) = first.map(str::to_lowercase) {
        if MALE_A.contains(&f.as_str()) {
            return Some(NameGender::Male);
        }
        if FEMALE_CONS.contains(&f.as_str()) {
            return Some(NameGender::Female);
        }
        if f.ends_with('а') || f.ends_with('я') {
            return Some(NameGender::Female);
        }
        if f.chars().next_back().is_some_and(|c| !is_vowel(c)) {
            return Some(NameGender::Male);
        }
    }
    if let Some(l) = last.map(str::to_lowercase) {
        if ["ова", "ева", "ёва", "ина", "ына", "ая", "яя"].iter().any(|s| l.ends_with(s)) {
            return Some(NameGender::Female);
        }
        if ["ов", "ев", "ёв", "ин", "ын", "ий", "ый", "ой"].iter().any(|s| l.ends_with(s)) {
            return Some(NameGender::Male);
        }
    }
    None
}

fn apply(rules: &[Rule], word: &str, case: Case) -> String {
    if case == Case::Nom {
        return word.to_string();
    }
    let lower = word.to_lowercase();
    let ci = case.idx() - 1;
    for rule in rules {
        if lower.ends_with(rule.suffix) {
            let ending = rule.ends[ci];
            let mut base: String = lower.clone();
            for _ in 0..rule.cut {
                base.pop();
            }
            base.push_str(ending);
            return match_case(word, &base);
        }
    }
    word.to_string()
}

fn decline_part(word: &str, case: Case, rules: &[Rule]) -> String {
    // double-barrelled surnames and names: decline each part
    if word.contains('-') {
        return word.split('-').map(|p| apply(rules, p, case)).collect::<Vec<_>>().join("-");
    }
    apply(rules, word, case)
}

/// Declines a first name.
pub fn inflect_first_name(first: &str, case: Case, gender: NameGender) -> String {
    let lower = first.to_lowercase();
    if case != Case::Nom {
        if let Some((_, f)) = FIRST_EXCEPTIONS.iter().find(|(n, _)| *n == lower) {
            return match_case(first, f[case.idx() - 1]);
        }
    }
    match gender {
        NameGender::Male => {
            let last = lower.chars().next_back();
            if last.is_some_and(|c| !is_vowel(c) && c != 'ь' && c != 'й') && !lower.ends_with('ц') && !last.is_some_and(is_sib) {
                return apply(&[r("", 0, ["а", "у", "а", "ом", "е"])], first, case);
            }
            if last.is_some_and(|c| matches!(c, 'о' | 'е' | 'и' | 'у' | 'ю' | 'э')) {
                return first.to_string();
            }
            decline_part(first, case, FIRST_M)
        }
        NameGender::Female => {
            if lower.chars().next_back().is_some_and(|c| !is_vowel(c) && c != 'ь') {
                return first.to_string(); // Ким, Элен: indeclinable
            }
            decline_part(first, case, FIRST_F)
        }
    }
}

/// Declines a patronymic.
pub fn inflect_middle_name(middle: &str, case: Case, gender: NameGender) -> String {
    match gender {
        NameGender::Male => decline_part(middle, case, MIDDLE_M),
        NameGender::Female => decline_part(middle, case, MIDDLE_F),
    }
}

/// Declines a surname.
pub fn inflect_last_name(last: &str, case: Case, gender: NameGender) -> String {
    let lower = last.to_lowercase();
    let lc = lower.chars().next_back();
    match gender {
        NameGender::Male => {
            if lc.is_some_and(|c| matches!(c, 'о' | 'е' | 'и' | 'у' | 'ю' | 'э' | 'ы')) {
                return last.to_string();
            }
            if lc.is_some_and(|c| !is_vowel(c) && c != 'ь' && c != 'й' && !is_sib(c) && c != 'ц')
                && !["ов", "ев", "ёв", "ин", "ын", "их", "ых"].iter().any(|s| lower.ends_with(s))
            {
                // hard consonant: Шмидт, Иванчук, Бах
                let ins = "ом";
                return apply(&[r("", 0, ["а", "у", "а", ins, "е"])], last, case);
            }
            decline_part(last, case, LAST_M)
        }
        NameGender::Female => {
            if lc.is_some_and(|c| !is_vowel(c)) {
                return last.to_string(); // Шмидт, Черных (female): indeclinable
            }
            if lc.is_some_and(|c| matches!(c, 'о' | 'е' | 'и' | 'у' | 'ю' | 'э' | 'ы')) {
                return last.to_string();
            }
            decline_part(last, case, LAST_F)
        }
    }
}

/// Declines a full name. Any part may be absent. Without `gender`, it is detected from the parts;
/// if that fails the name is treated as male. Returns the parts in the order first, middle, last.
///
/// ```
/// use normnorm::grammar::Case;
/// use normnorm::names::inflect_name;
/// let (f, m, l) = inflect_name(Some("Анна"), Some("Сергеевна"), Some("Иванова"), Case::Dat, None);
/// assert_eq!((f.unwrap(), m.unwrap(), l.unwrap()), ("Анне".into(), "Сергеевне".into(), "Ивановой".into()));
/// ```
pub fn inflect_name(
    first: Option<&str>,
    middle: Option<&str>,
    last: Option<&str>,
    case: Case,
    gender: Option<NameGender>,
) -> (Option<String>, Option<String>, Option<String>) {
    let g = gender.or_else(|| detect_gender(first, middle, last)).unwrap_or(NameGender::Male);
    (
        first.map(|f| inflect_first_name(f, case, g)),
        middle.map(|m| inflect_middle_name(m, case, g)),
        last.map(|l| inflect_last_name(l, case, g)),
    )
}

/// Declines a full name written as one string: "Фамилия Имя Отчество" (two or three words)
/// or "Имя Отчество Фамилия" when the second word is a patronymic.
pub fn inflect_full_name(full: &str, case: Case, gender: Option<NameGender>) -> String {
    let parts: Vec<&str> = full.split_whitespace().collect();
    let is_patr = |w: &str| {
        let l = w.to_lowercase();
        ["вич", "вна", "чна", "ична", "ич", "инична"].iter().any(|s| l.ends_with(s))
    };
    let (f, m, l) = match parts.as_slice() {
        [a] => (None, None, Some(*a)),
        [a, b] if is_patr(b) => (Some(*a), Some(*b), None),
        [a, b] => (Some(*b), None, Some(*a)),
        [a, b, c] if is_patr(b) => (Some(*a), Some(*b), Some(*c)),
        [a, b, c] => (Some(*b), Some(*c), Some(*a)),
        _ => return full.to_string(),
    };
    let (fo, mo, lo) = inflect_name(f, m, l, case, gender);
    let mut out: Vec<String> = Vec::new();
    match parts.len() {
        3 if is_patr(parts[1]) => out.extend([fo, mo, lo].into_iter().flatten()),
        2 if is_patr(parts[1]) => out.extend([fo, mo].into_iter().flatten()),
        _ => out.extend([lo, fo, mo].into_iter().flatten()),
    }
    out.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(f: &str, m: &str, l: &str, c: Case) -> String {
        let (a, b, c) = inflect_name(Some(f), Some(m), Some(l), c, None);
        format!("{} {} {}", a.unwrap(), b.unwrap(), c.unwrap())
    }

    #[test]
    fn names() {
        assert_eq!(n("Иван", "Петрович", "Сидоров", Case::Gen), "Ивана Петровича Сидорова");
        assert_eq!(n("Иван", "Петрович", "Сидоров", Case::Ins), "Иваном Петровичем Сидоровым");
        assert_eq!(n("Анна", "Сергеевна", "Иванова", Case::Acc), "Анну Сергеевну Иванову");
        assert_eq!(n("Мария", "Ильинична", "Петровская", Case::Prep), "Марии Ильиничне Петровской");
        assert_eq!(n("Андрей", "Викторович", "Толстой", Case::Dat), "Андрею Викторовичу Толстому");
        assert_eq!(n("Павел", "Андреевич", "Шевченко", Case::Gen), "Павла Андреевича Шевченко");
        assert_eq!(n("Ольга", "Ивановна", "Шмидт", Case::Dat), "Ольге Ивановне Шмидт");
        assert_eq!(n("Олег", "Иванович", "Шмидт", Case::Dat), "Олегу Ивановичу Шмидту");
        assert_eq!(n("Никита", "Сергеевич", "Глинка", Case::Ins), "Никитой Сергеевичем Глинкой");
        assert_eq!(n("Наталья", "Петровна", "Горькая", Case::Gen), "Натальи Петровны Горькой");
        assert_eq!(n("Василий", "Ильич", "Горький", Case::Prep), "Василии Ильиче Горьком");
        assert_eq!(n("Игорь", "Олегович", "Черных", Case::Ins), "Игорем Олеговичем Черных");
        assert_eq!(n("Любовь", "Ивановна", "Римская-Корсакова", Case::Gen), "Любови Ивановны Римской-Корсаковой");
        assert_eq!(inflect_full_name("Иванов Сергей Петрович", Case::Dat, None), "Иванову Сергею Петровичу");
        assert_eq!(inflect_full_name("Анна Сергеевна", Case::Ins, None), "Анной Сергеевной");
    }
}
