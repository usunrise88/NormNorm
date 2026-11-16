//! Low-level text helpers: character classes and word scanning.

#[inline]
pub fn is_cyr(c: char) -> bool {
    matches!(c, 'а'..='я' | 'А'..='Я' | 'ё' | 'Ё')
}

#[inline]
pub fn is_cyr_upper(c: char) -> bool {
    matches!(c, 'А'..='Я' | 'Ё')
}

#[inline]
pub fn is_upper_letter(c: char) -> bool {
    is_cyr_upper(c) || c.is_ascii_uppercase()
}

#[inline]
pub fn is_letter(c: char) -> bool {
    is_cyr(c) || c.is_ascii_alphabetic()
}

#[inline]
pub fn is_word_space(c: char) -> bool {
    c == ' ' || c == '\u{a0}' || c == '\u{202f}'
}

/// A hyphen, an en dash or an em dash.
#[inline]
pub fn is_dash(c: char) -> bool {
    matches!(c, '-' | '–' | '—')
}

#[inline]
pub fn is_hyphen(c: char) -> bool {
    c == '-' || c == '\u{2011}'
}

/// Length in bytes of a plain/no-break/narrow no-break space at `j` (0 if none).
#[inline]
pub fn sep_len_at(b: &[u8], j: usize) -> usize {
    match b.get(j) {
        Some(b' ') => 1,
        Some(0xC2) if b.get(j + 1) == Some(&0xA0) => 2,
        Some(0xE2) if b.get(j + 1) == Some(&0x80) && b.get(j + 2) == Some(&0xAF) => 3,
        _ => 0,
    }
}

#[inline]
pub fn prev_char(text: &str, k: usize) -> Option<char> {
    text[..k].chars().next_back()
}

#[inline]
pub fn char_at(text: &str, k: usize) -> Option<char> {
    text.get(k..).and_then(|s| s.chars().next())
}

/// End of the Cyrillic word starting at `i`: letters, with single inner hyphens.
pub fn read_cyr_word(text: &str, i: usize) -> usize {
    let mut end = i;
    let mut after_letter = false;
    let mut it = text[i..].char_indices().peekable();
    while let Some((off, c)) = it.next() {
        if is_cyr(c) {
            end = i + off + c.len_utf8();
            after_letter = true;
        } else if is_hyphen(c) && after_letter {
            match it.peek() {
                Some(&(_, n)) if is_cyr(n) => after_letter = false,
                _ => break,
            }
        } else {
            break;
        }
    }
    end
}

/// Span of the Cyrillic word that precedes position `i`, separated from it only by
/// a few spaces (and, if `skip_dot`, one dot directly after the word).
pub fn prev_word_span(text: &str, i: usize, skip_dot: bool) -> Option<(usize, usize)> {
    let mut k = i;
    let mut spaces = 0;
    while let Some(c) = prev_char(text, k) {
        if is_word_space(c) {
            k -= c.len_utf8();
            spaces += 1;
            if spaces > 3 {
                return None;
            }
        } else {
            break;
        }
    }
    if skip_dot && prev_char(text, k) == Some('.') {
        k -= 1;
    }
    let end = k;
    while let Some(c) = prev_char(text, k) {
        if is_cyr(c) {
            k -= c.len_utf8();
        } else if is_hyphen(c) && k < end {
            let kk = k - c.len_utf8();
            if prev_char(text, kk).is_some_and(is_cyr) {
                k = kk;
            } else {
                break;
            }
        } else {
            break;
        }
    }
    if k == end { None } else { Some((k, end)) }
}

/// Span of the Cyrillic word that follows position `p` after at most two spaces.
pub fn next_word_span(text: &str, p: usize) -> Option<(usize, usize)> {
    let b = text.as_bytes();
    let mut s = p;
    for _ in 0..2 {
        let k = sep_len_at(b, s);
        if k == 0 {
            break;
        }
        s += k;
    }
    let c = char_at(text, s)?;
    if !is_cyr(c) {
        return None;
    }
    Some((s, read_cyr_word(text, s)))
}

/// First non-space char at or after `p` (spaces only; a newline is returned as is).
pub fn next_nonspace_char(text: &str, p: usize) -> Option<char> {
    let b = text.as_bytes();
    let mut s = p;
    loop {
        let k = sep_len_at(b, s);
        if k == 0 {
            break;
        }
        s += k;
    }
    char_at(text, s)
}

/// Lowercases `w` into `buf` (cleared first). Fast paths for ASCII and the Russian alphabet.
pub fn lowercase_into(buf: &mut String, w: &str) {
    buf.clear();
    for c in w.chars() {
        match c {
            'А'..='Я' => buf.push(char::from_u32(c as u32 + 0x20).unwrap_or(c)),
            'Ё' => buf.push('ё'),
            _ if c.is_ascii() => buf.push(c.to_ascii_lowercase()),
            _ => buf.extend(c.to_lowercase()),
        }
    }
}

/// Uppercases the first character of `s[from..]` in place.
pub fn capitalize_first(s: &mut String, from: usize) {
    if let Some(c) = s[from..].chars().next() {
        let up: String = c.to_uppercase().collect();
        s.replace_range(from..from + c.len_utf8(), &up);
    }
}

pub fn is_vowel(c: char) -> bool {
    matches!(c, 'а' | 'е' | 'ё' | 'и' | 'о' | 'у' | 'ы' | 'э' | 'ю' | 'я' | 'А' | 'Е' | 'Ё' | 'И' | 'О' | 'У' | 'Ы' | 'Э' | 'Ю' | 'Я')
}

/// Russian name of a Cyrillic letter (lowercase input).
pub fn cyr_letter_name(c: char) -> Option<&'static str> {
    Some(match c {
        'а' => "а",
        'б' => "бэ",
        'в' => "вэ",
        'г' => "гэ",
        'д' => "дэ",
        'е' => "е",
        'ё' => "ё",
        'ж' => "жэ",
        'з' => "зэ",
        'и' => "и",
        'й' => "и краткое",
        'к' => "ка",
        'л' => "эль",
        'м' => "эм",
        'н' => "эн",
        'о' => "о",
        'п' => "пэ",
        'р' => "эр",
        'с' => "эс",
        'т' => "тэ",
        'у' => "у",
        'ф' => "эф",
        'х' => "ха",
        'ц' => "цэ",
        'ч' => "че",
        'ш' => "ша",
        'щ' => "ща",
        'ъ' => "твёрдый знак",
        'ы' => "ы",
        'ь' => "мягкий знак",
        'э' => "э",
        'ю' => "ю",
        'я' => "я",
        _ => return None,
    })
}

/// Name of a Latin letter as used in Russian addresses: look-alikes (A, B, C, E, H, K, M, O, P, T, X)
/// are read as the Cyrillic letters they are usually mistyped for; the rest get English names.
pub fn latin_letter_name_addr(c: char) -> Option<&'static str> {
    Some(match c.to_ascii_lowercase() {
        'a' => "а",
        'b' => "вэ",
        'c' => "эс",
        'e' => "е",
        'h' => "эн",
        'k' => "ка",
        'm' => "эм",
        'o' => "о",
        'p' => "эр",
        't' => "тэ",
        'x' => "ха",
        'd' => "ди",
        'f' => "эф",
        'g' => "джи",
        'i' => "ай",
        'j' => "джей",
        'l' => "эль",
        'n' => "эн",
        'q' => "кью",
        'r' => "ар",
        's' => "эс",
        'u' => "ю",
        'v' => "ви",
        'w' => "дабл-ю",
        'y' => "уай",
        'z' => "зет",
        _ => return None,
    })
}

/// English letter names as Russians spell Latin acronyms: USB -> "ю эс би".
pub fn latin_letter_name_en(c: char) -> Option<&'static str> {
    Some(match c.to_ascii_lowercase() {
        'a' => "эй",
        'b' => "би",
        'c' => "си",
        'd' => "ди",
        'e' => "и",
        'f' => "эф",
        'g' => "джи",
        'h' => "эйч",
        'i' => "ай",
        'j' => "джей",
        'k' => "кей",
        'l' => "эл",
        'm' => "эм",
        'n' => "эн",
        'o' => "оу",
        'p' => "пи",
        'q' => "кью",
        'r' => "ар",
        's' => "эс",
        't' => "ти",
        'u' => "ю",
        'v' => "ви",
        'w' => "дабл-ю",
        'x' => "икс",
        'y' => "уай",
        'z' => "зед",
        _ => return None,
    })
}

/// Month index (1..=12) for a lowercase month abbreviation ("нояб").
pub fn month_abbr_index(w: &str) -> Option<u8> {
    Some(match w {
        "янв" => 1,
        "февр" | "фев" => 2,
        "мар" => 3,
        "апр" => 4,
        "июн" => 6,
        "июл" => 7,
        "авг" => 8,
        "сент" | "сен" => 9,
        "окт" => 10,
        "нояб" | "ноя" => 11,
        "дек" => 12,
        _ => return None,
    })
}

/// Weekday abbreviations with their case forms (nom, gen, dat, acc, ins, prep).
pub const WEEKDAYS: [[&str; 6]; 7] = [
    ["понедельник", "понедельника", "понедельнику", "понедельник", "понедельником", "понедельнике"],
    ["вторник", "вторника", "вторнику", "вторник", "вторником", "вторнике"],
    ["среда", "среды", "среде", "среду", "средой", "среде"],
    ["четверг", "четверга", "четвергу", "четверг", "четвергом", "четверге"],
    ["пятница", "пятницы", "пятнице", "пятницу", "пятницей", "пятнице"],
    ["суббота", "субботы", "субботе", "субботу", "субботой", "субботе"],
    ["воскресенье", "воскресенья", "воскресенью", "воскресенье", "воскресеньем", "воскресенье"],
];

/// Index into `WEEKDAYS` for a lowercase two-letter abbreviation.
pub fn weekday_index(w: &str) -> Option<usize> {
    Some(match w {
        "пн" => 0,
        "вт" => 1,
        "ср" => 2,
        "чт" => 3,
        "пт" => 4,
        "сб" => 5,
        "вс" => 6,
        _ => return None,
    })
}

/// Words after which a bare year is genitive ("30 февраля 2027", "в мае 2010", "IV кв. 2026").
pub fn year_follows_word(w: &str) -> bool {
    month_index(w).is_some() || month_other_case(w) || matches!(w, "кв" | "квартал" | "квартала" | "кварталу" | "кварталом" | "квартале")
}

/// A month name in the nominative or the prepositional case ("январь", "в мае").
pub fn month_other_case(w: &str) -> bool {
    matches!(
        w,
        "январь"
            | "февраль"
            | "март"
            | "апрель"
            | "май"
            | "июнь"
            | "июль"
            | "август"
            | "сентябрь"
            | "октябрь"
            | "ноябрь"
            | "декабрь"
            | "январе"
            | "феврале"
            | "марте"
            | "апреле"
            | "мае"
            | "июне"
            | "июле"
            | "августе"
            | "сентябре"
            | "октябре"
            | "ноябре"
            | "декабре"
    )
}

/// Month index (1..=12) for a lowercase genitive month name (or abbreviation).
pub fn month_index(w: &str) -> Option<u8> {
    if let Some(m) = month_abbr_index(w) {
        return Some(m);
    }
    Some(match w {
        "января" => 1,
        "февраля" => 2,
        "марта" => 3,
        "апреля" => 4,
        "мая" => 5,
        "июня" => 6,
        "июля" => 7,
        "августа" => 8,
        "сентября" => 9,
        "октября" => 10,
        "ноября" => 11,
        "декабря" => 12,
        _ => return None,
    })
}

pub const MONTHS_GEN: [&str; 12] =
    ["января", "февраля", "марта", "апреля", "мая", "июня", "июля", "августа", "сентября", "октября", "ноября", "декабря"];

pub fn days_in_month(month: u8, year: u32) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => 31,
    }
}

/// Words after which a bare amount is most likely money.
pub fn is_money_context(w: &str) -> bool {
    matches!(
        w,
        "размере"
            | "сумма"
            | "суммы"
            | "сумме"
            | "сумму"
            | "задолженность"
            | "задолженности"
            | "задолженностью"
            | "долг"
            | "долга"
            | "пени"
            | "пеней"
            | "штраф"
            | "штрафа"
            | "стоимость"
            | "стоимости"
            | "оплата"
            | "оплаты"
            | "оплату"
            | "платёж"
            | "платеж"
            | "платежа"
            | "тариф"
            | "итого"
            | "составляет"
            | "составила"
            | "составили"
            | "составляют"
    )
}

/// Gender guess for a word (noun or adjective) that follows a numeral of class `q`.
/// After "1" the noun is nominative singular ("одна услуга"); after "2-4" it is genitive
/// singular, where feminine nouns end in -ы/-и ("две услуги") and masculine/neuter in -а/-я.
pub fn guess_gender(w: &str, q: crate::numerals::Quant, adjective: bool) -> crate::grammar::Gender {
    use crate::grammar::Gender;
    use crate::numerals::Quant;
    let last = w.chars().next_back();
    // masculine nouns that look feminine ("91 мужчина", "два дедушки")
    if !adjective && ["мужчин", "дедушк", "дяд", "юнош", "пап", "старост", "судь", "слуг", "воевод"].iter().any(|s| w.starts_with(s))
    {
        return Gender::M;
    }
    match q {
        Quant::Few => {
            // feminine: noun in -ы/-и, adjective in nominative plural -ые/-ие
            let fem = if adjective { w.ends_with("ые") || w.ends_with("ие") } else { matches!(last, Some('ы') | Some('и')) };
            if fem { Gender::F } else { Gender::M }
        }
        _ => match last {
            Some('а') | Some('я') => Gender::F,
            Some('о') | Some('е') | Some('ё') => Gender::N,
            _ => Gender::M,
        },
    }
}

pub fn is_adjective_like(w: &str) -> bool {
    const ENDS: [&str; 20] =
        ["ый", "ий", "ой", "ая", "яя", "ое", "ее", "ые", "ие", "ых", "их", "ого", "его", "ому", "ему", "ую", "юю", "ым", "им", "ей"];
    w.chars().count() > 3 && ENDS.iter().any(|e| w.ends_with(e))
}

/// Case guess for an unknown noun from clear plural / instrumental endings.
pub fn guess_mask(w: &str) -> crate::grammar::FormMask {
    use crate::grammar::{Case, FormMask};
    let mut m = FormMask::default();
    if w.chars().count() < 4 {
        return m;
    }
    if w.ends_with("ами") || w.ends_with("ями") || w.ends_with("ьми") {
        m.add(true, Case::Ins);
    } else if w.ends_with("ах") || w.ends_with("ях") {
        m.add(true, Case::Prep);
    } else if w.ends_with("ам") || w.ends_with("ям") {
        m.add(true, Case::Dat);
    }
    m
}
