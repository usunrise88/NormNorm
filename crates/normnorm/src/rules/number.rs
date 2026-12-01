//! Numbers: the context-sensitive core. A number is read as a cardinal, ordinal,
//! decimal, amount of money, measure, year or day depending on its neighbours.

use crate::engine::{Agreement, Engine, PREP_DO, PREP_NOM, Rule, agree_number, ordinal_case, resolve_case};
use crate::grammar::{Case, FormMask, Gender};
use crate::lexicon::{Cat, Prep};
use crate::numerals::{self, Quant, quant};
use crate::text::*;

/// A short digit string kept on the stack.
#[derive(Clone, Copy)]
pub(crate) struct Digits {
    buf: [u8; 24],
    len: u8,
}

impl Digits {
    fn new() -> Self {
        Digits { buf: [0; 24], len: 0 }
    }
    fn push(&mut self, d: u8) -> bool {
        if self.len as usize >= self.buf.len() {
            return false;
        }
        self.buf[self.len as usize] = d;
        self.len += 1;
        true
    }
    pub(crate) fn as_str(&self) -> &str {
        std::str::from_utf8(&self.buf[..self.len as usize]).unwrap_or("")
    }
    fn len(&self) -> usize {
        self.len as usize
    }
}

pub(crate) struct NumTok {
    pub end: usize,
    pub int: Digits,
    /// Byte range of the fraction digits in the text.
    pub frac: Option<(usize, usize)>,
}

/// A unit / currency / noun token right after a number.
pub(crate) struct UnitTok {
    pub entry: u32,
    /// End of the token, excluding a trailing dot.
    pub end: usize,
    pub has_dot: bool,
    /// An abbreviation (to be expanded) rather than a full word.
    pub abbr: bool,
    pub mask: FormMask,
    /// The token is exactly "г".
    pub is_g: bool,
}

fn quant_of(int: &str) -> Quant {
    let b = int.as_bytes();
    let l = b.len();
    if l == 0 {
        return Quant::Many;
    }
    let d1 = (b[l - 1] - b'0') as u64;
    let d2 = if l >= 2 { (b[l - 2] - b'0') as u64 * 10 + d1 } else { d1 };
    quant(d2)
}

/// A number that ends in a scale word ("20 000": "двадцать тысяч") governs the genitive plural in every case.
fn ends_with_scale(int: &str) -> bool {
    int.len() > 3 && int.ends_with("000") && int.bytes().any(|c| c != b'0')
}

/// The counted noun for an integer: "двадцатью тысячами рублей", but "двадцатью рублями".
fn count_form_for(noun: &crate::lexicon::Noun, int: &str, case: Case) -> &'static str {
    if ends_with_scale(int) { noun.pl[Case::Gen.idx()] } else { noun.count_form(quant_of(int), case) }
}

pub(crate) fn sg_mask(m: FormMask) -> FormMask {
    FormMask(m.0 & 0x3f)
}

/// Case for the year noun when it is written as an abbreviation ("в 2026 г.").
pub(crate) fn year_abbr_case(gov: Option<&Prep>) -> Case {
    match gov {
        None => Case::Nom,
        Some(p) if p.word == "в" => Case::Prep,
        Some(p) => p.primary,
    }
}

/// A narrower test for plain numerals ("94 женщин", "33 участников"): a bare consonant ending is also a nominative
/// singular ("3 передатчик"), so only the unambiguous endings count.
fn clearly_genitive_plural(w: &str) -> bool {
    looks_like_genitive_plural(w) && ["ов", "ев", "ёв", "щин", "чин", "ниц"].iter().any(|e| w.ends_with(e))
}

/// Does an unknown lower-case word look like a genitive plural ("пицц", "стульев", "ножей")?
/// A zero ending after a consonant or "-ов/-ев/-ёв/-ей" is enough; adjectives and nouns in other forms do not match.
fn looks_like_genitive_plural(w: &str) -> bool {
    let mut chars = w.chars();
    if w.chars().count() < 4
        || !chars.next().is_some_and(|c| matches!(c, 'а'..='я' | 'ё'))
        || !w.chars().all(|c| matches!(c, 'а'..='я' | 'ё'))
    {
        return false;
    }
    w.ends_with("ов")
        || w.ends_with("ев")
        || w.ends_with("ёв")
        || w.ends_with("ей")
        || !w.ends_with(['а', 'е', 'ё', 'и', 'о', 'у', 'ы', 'э', 'ю', 'я', 'ь', 'ъ', 'й'])
}

/// Reads "-й", "-го", "-х", ... after a digit string.
pub(crate) fn decode_ord_suffix(s: &str, gov: Option<&Prep>, noun_gender: Option<Gender>, plural: bool) -> Option<(Case, Gender, bool)> {
    use Case::*;
    use Gender::*;
    let prep_gov = gov.is_some_and(|p| p.primary == Prep || p.alt == Some(Prep));
    // "-го", "-му", "-м", "-ом" are masculine/neuter endings: a feminine noun after them is a misanalysis
    let g = |d: Gender| noun_gender.filter(|&n| n != F).unwrap_or(d);
    Some(match s {
        "й" | "ый" | "ий" => (Nom, M, false),
        "я" | "ая" => (Nom, F, false),
        "е" => {
            if plural {
                (Nom, M, true)
            } else {
                (Nom, N, false)
            }
        }
        "ое" => (Nom, N, false),
        "ые" | "ие" => (Nom, M, true),
        "ой" => match gov {
            Some(p) => (if prep_gov { Prep } else { p.primary }, F, false),
            None => (Nom, M, false),
        },
        "го" | "ого" | "его" => (Gen, g(M), false),
        "му" | "ому" | "ему" => (Dat, g(M), false),
        "м" | "ым" | "им" => (if prep_gov { Prep } else { Ins }, g(M), false),
        "ом" | "ем" => (Prep, g(M), false),
        "ю" | "ую" => (Acc, F, false),
        "х" | "ых" | "их" => (if prep_gov { Prep } else { Gen }, M, true),
        "ми" | "ыми" | "ими" => (Ins, M, true),
        _ => return None,
    })
}

/// Scans the run of letters/symbols that may be a unit starting at `p`.
fn scan_unit_run(text: &str, p: usize) -> usize {
    let mut end = p;
    let mut it = text[p..].char_indices().peekable();
    while let Some(&(off, ch)) = it.peek() {
        let abs = p + off;
        if is_letter(ch) {
            end = abs + ch.len_utf8();
            it.next();
        } else if ch == '²' || ch == '³' {
            end = abs + ch.len_utf8();
            break;
        } else if matches!(ch, '.' | '·' | '*') {
            it.next();
            match it.peek() {
                Some(&(_, c2)) if is_letter(c2) => continue,
                _ => break,
            }
        } else if (ch == '2' || ch == '3') && matches!(&text[p..end], "м" | "км" | "см" | "мм") {
            end = abs + 1;
            break;
        } else {
            break;
        }
    }
    // abbreviations written with a space: "кв. м", "л. с", "мм рт. ст", "п. п"
    const SPACED: [&str; 7] = ["кв. м", "куб. м", "л. с", "мм рт. ст", "мм рт.ст", "п. п", "б. п"];
    for s in SPACED {
        if text[p..].starts_with(s) && !text[p + s.len()..].chars().next().is_some_and(is_letter) {
            return p + s.len();
        }
    }
    end
}

impl<'t> Engine<'t> {
    pub(crate) fn rule_digits(&mut self, i: usize) -> Option<usize> {
        // "версия 1.10.12" is never a date
        if let Some(e) = self.try_version(i, true) {
            return Some(e);
        }
        if let Some(e) = self.try_digit_groups(i) {
            return Some(e);
        }
        if let Some(e) = self.try_phone(i) {
            return Some(e);
        }
        if let Some(e) = self.try_date(i) {
            return Some(e);
        }
        if let Some(e) = self.try_time(i) {
            return Some(e);
        }
        if let Some(e) = self.try_fraction(i) {
            return Some(e);
        }
        if let Some(e) = self.try_year_range(i) {
            return Some(e);
        }
        if let Some(e) = self.try_version(i, false) {
            return Some(e);
        }
        // "123-45-67" without a phone context, "1-2-3": read group by group
        if let Some(e) = self.try_hyphen_chain(i) {
            return Some(e);
        }
        self.try_number(i)
    }

    /// "1.0.1" -> "один точка ноль точка один"; after "версии" / "релиз" two groups are enough ("2.14").
    fn try_version(&mut self, i: usize, need_word: bool) -> Option<usize> {
        let b = self.b;
        if prev_char(self.text, i).is_some_and(|c| c.is_alphanumeric() || c == '.' || c == ',') {
            return None;
        }
        let mut q = i;
        let mut dots = 0;
        loop {
            while q < b.len() && b[q].is_ascii_digit() {
                q += 1;
            }
            if b.get(q) == Some(&b'.') && b.get(q + 1).is_some_and(|c| c.is_ascii_digit()) {
                dots += 1;
                q += 1;
            } else {
                break;
            }
        }
        let versioned = self.prev_word_matches(i, |w| {
            matches!(w, "версия" | "версии" | "версию" | "версией" | "релиз" | "релиза" | "сборка" | "сборки" | "ver")
        });
        if dots == 0 || (need_word && !versioned) || (!versioned && dots < 2) {
            return None;
        }
        if !versioned && self.addr_head_before(i) {
            return None; // "п. 3.2.1" is a document reference
        }
        if versioned && !self.opts.read_versions {
            return Some(q); // an identifier the caller wants verbatim
        }
        let omit = self.opts.omit_one_thousand;
        self.tmp.clear();
        for (k, part) in self.text[i..q].split('.').enumerate() {
            if k > 0 {
                self.tmp.push_str(" точка ");
            }
            if part.len() > 1 && part.starts_with('0') || part.len() > 9 {
                numerals::spell_digits(&mut self.tmp, part);
            } else {
                numerals::cardinal_digits(&mut self.tmp, part, Case::Nom, Gender::M, omit);
            }
        }
        self.emit(Rule::Cardinal, i, q, false);
        Some(q)
    }

    /// Three or more numbers joined by hyphens that are neither a date nor a phone: "двенадцать, тридцать четыре, пятьдесят шесть".
    fn try_hyphen_chain(&mut self, i: usize) -> Option<usize> {
        let end = self.hyphen_chain_end(i)?;
        let omit = self.opts.omit_one_thousand;
        self.tmp.clear();
        for (k, part) in self.text[i..end].split('-').enumerate() {
            if k > 0 {
                self.tmp.push_str(", ");
            }
            if part.len() > 1 && part.starts_with('0') || part.len() > 9 {
                numerals::spell_digits(&mut self.tmp, part);
            } else {
                numerals::cardinal_digits(&mut self.tmp, part, Case::Nom, Gender::M, omit);
            }
        }
        self.emit(Rule::Cardinal, i, end, true);
        Some(end)
    }

    /// "3, 5 и 7 участникам": the end of the number list that starts after `p`.
    fn list_tail(&self, mut p: usize) -> Option<usize> {
        let b = self.b;
        let text = self.text;
        let mut found = None;
        loop {
            let mut q = if b.get(p) == Some(&b',') {
                p + 1
            } else {
                let sep = sep_len_at(b, p);
                if sep == 0 || !text[p + sep..].starts_with("и ") {
                    break;
                }
                p + sep + "и ".len()
            };
            q += sep_len_at(b, q);
            let start = q;
            while b.get(q).is_some_and(u8::is_ascii_digit) {
                q += 1;
            }
            if q == start {
                break;
            }
            p = q;
            found = Some(q);
        }
        found
    }

    /// "4-й армии", "между 1-й и 2-й линиями": the noun after an unknown-gender "-й" shows a feminine oblique form.
    fn feminine_oblique_follows(&mut self, after: usize) -> bool {
        let text = self.text;
        let b = self.b;
        let mut p = after;
        if let Some((s, e)) = next_word_span(text, p) {
            if &text[s..e] == "и" {
                let mut q = e + sep_len_at(b, e);
                while b.get(q).is_some_and(u8::is_ascii_digit) {
                    q += 1;
                }
                if text[q..].starts_with("-й") {
                    p = q + "-й".len();
                }
            }
        }
        for _ in 0..3 {
            let Some((s, e)) = next_word_span(text, p) else { return false };
            lowercase_into(&mut self.lower, &text[s..e]);
            let w = self.lower.as_str();
            if w.ends_with("ой") || w.ends_with("ей") || w.ends_with("ая") {
                p = e; // an adjective, look at the noun
                continue;
            }
            return w.ends_with("ии") || w.ends_with("ией") || w.ends_with('ы') || w.ends_with("ями");
        }
        false
    }

    /// The end of a chain of three or more numbers joined by hyphens, if one starts at `i`.
    fn hyphen_chain_end(&self, i: usize) -> Option<usize> {
        let b = self.b;
        if prev_char(self.text, i).is_some_and(|c| c.is_alphanumeric() || c == '-') {
            return None;
        }
        let mut q = i;
        let mut count = 0;
        loop {
            let s = q;
            while q < b.len() && b[q].is_ascii_digit() {
                q += 1;
            }
            if q == s {
                return None;
            }
            count += 1;
            if b.get(q) == Some(&b'-') && b.get(q + 1).is_some_and(|c| c.is_ascii_digit()) {
                q += 1;
            } else {
                break;
            }
        }
        if count >= 3 { Some(q) } else { None }
    }

    pub(crate) fn scan_number(&self, i: usize, allow_group: bool) -> Option<NumTok> {
        let b = self.b;
        let n = b.len();
        let mut int = Digits::new();
        let mut j = i;
        while j < n && b[j].is_ascii_digit() {
            if !int.push(b[j]) {
                return None;
            }
            j += 1;
        }
        if allow_group && int.len() <= 3 {
            // "1 753 000": groups of exactly three digits after a space / no-break space
            loop {
                let sep = sep_len_at(b, j);
                if sep == 0 {
                    break;
                }
                let k = j + sep;
                if k + 3 <= n && b[k..k + 3].iter().all(u8::is_ascii_digit) && !(k + 3 < n && b[k + 3].is_ascii_digit()) {
                    for &d in &b[k..k + 3] {
                        if !int.push(d) {
                            return None;
                        }
                    }
                    j = k + 3;
                } else {
                    break;
                }
            }
        }
        let mut frac = None;
        if j + 1 < n && (b[j] == b',' || b[j] == b'.') && b[j + 1].is_ascii_digit() {
            let fs = j + 1;
            let mut fe = fs;
            while fe < n && b[fe].is_ascii_digit() {
                fe += 1;
            }
            let more = fe + 1 < n && (b[fe] == b'.' || b[fe] == b',') && b[fe + 1].is_ascii_digit();
            if !more {
                frac = Some((fs, fe));
                j = fe;
            }
        }
        Some(NumTok { end: j, int, frac })
    }

    /// Looks for a unit / currency / counted noun right after `after`.
    /// With `kop_ctx`, a lone "к" is accepted as "копейка".
    pub(crate) fn right_unit(&mut self, after: usize, kop_ctx: bool) -> Option<UnitTok> {
        let lex = self.lex;
        let text = self.text;
        let b = self.b;
        let mut p = after;
        p += sep_len_at(b, p);
        let c = char_at(text, p)?;
        let (end, symbol) = if matches!(c, '%' | '₽' | '€' | '$' | '£' | '₴' | '₸' | '₺' | '₹' | '₩' | '¥') {
            (p + c.len_utf8(), true)
        } else if c == '°' {
            let mut e = p + c.len_utf8();
            if let Some(c2) = char_at(text, e) {
                if c2 == 'C' || c2 == 'С' {
                    e += c2.len_utf8();
                }
            }
            (e, true)
        } else if is_letter(c) {
            (scan_unit_run(text, p), false)
        } else {
            return None;
        };
        // "пом. 4Н", "кв. 5В" are letters of a label, not newtons and volts: a one-letter capital unit needs a space.
        // "См.: с. 22" after a number is "смотри", not centimetres.
        let word = &text[p..end];
        if (p == after && word.chars().count() == 1 && word.starts_with(|c: char| c.is_uppercase() && is_cyr(c))) || word == "См" {
            return None;
        }
        let mut end = end;
        loop {
            let run = &text[p..end];
            let mut found: Option<(u32, bool, FormMask)> = lex.unit_abbr.get(run).map(|&idx| (idx, true, FormMask::default()));
            if found.is_none() && !symbol {
                lowercase_into(&mut self.lower, run);
                // "лет 20 тому назад": the pronoun, not the dative of "том" ("IX тому" still is the volume)
                let ago = self.lower == "тому" && text[end..].trim_start().starts_with("назад");
                if !run.contains(['.', '·', '*', '²', '³']) && !ago {
                    if let Some(fi) = lex.forms.get(self.lower.as_str()) {
                        found = Some((fi.entry, false, fi.mask));
                    }
                }
                if found.is_none() && run.chars().count() >= 2 {
                    if let Some(&idx) = lex.unit_abbr.get(self.lower.as_str()) {
                        found = Some((idx, true, FormMask::default()));
                    }
                }
                if found.is_none() && kop_ctx && self.lower == "к" {
                    found = Some((lex.kop, true, FormMask::default()));
                }
            }
            // "384 с." (страницы): abbreviations that are only units when written with a dot
            if found.is_none() && !symbol && b.get(end) == Some(&b'.') {
                let key = format!("{run}.");
                found = lex.unit_abbr.get(key.as_str()).map(|&idx| (idx, true, FormMask::default()));
            }
            if let Some((entry, abbr, mask)) = found {
                return Some(UnitTok { entry, end, has_dot: b.get(end) == Some(&b'.'), abbr, mask, is_g: run == "г" });
            }
            // "тыс.руб": retry with the part before the last inner dot
            match text[p..end].rfind(['.', '·', '*']) {
                Some(pos) if pos > 0 => end = p + pos,
                _ => return None,
            }
        }
    }

    fn write_number(&mut self, tok: &NumTok, case: Case, gender: Gender) {
        let omit = self.opts.omit_one_thousand;
        match tok.frac {
            Some((fs, fe)) => numerals::decimal(&mut self.tmp, tok.int.as_str(), &self.text[fs..fe], case, omit),
            None => numerals::cardinal_digits(&mut self.tmp, tok.int.as_str(), case, gender, omit),
        }
    }

    pub(crate) fn try_number(&mut self, i: usize) -> Option<usize> {
        let text = self.text;
        let omit = self.opts.omit_one_thousand;
        let head = self.addr_head_before(i);
        let mut tok = self.scan_number(i, !head)?;
        if head {
            // "площадь 45 кв.м" is an area, not an address; decimals are never house numbers
            let lex = self.lex;
            // a single capital letter after a house number is a letter of the address ("д. 16 А", "корпус 2 В"), not a unit
            let unit_start = tok.end + sep_len_at(self.b, tok.end);
            let measure_follows = self.right_unit(tok.end, false).is_some_and(|u| {
                let run = &self.text[unit_start..u.end];
                let letter = run.chars().count() == 1 && run.chars().all(|c| c.is_uppercase());
                !letter && matches!(lex.nouns[u.entry as usize].cat, Cat::Unit | Cat::Money | Cat::Scale)
            });
            if (tok.frac.is_some() && !self.head_doc) || measure_follows {
                tok = self.scan_number(i, true)?;
            } else {
                // "ул. 1-я Курская": an ordinal suffix makes it a name, not a house number
                if self.b.get(tok.end) == Some(&b'-') {
                    if let Some(e) = self.try_ord_suffix(i, &tok, None) {
                        return Some(e);
                    }
                }
                return self.number_after_head(i, &tok);
            }
        }
        let gov = self.governor(i);
        let has_frac = tok.frac.is_some();
        let int_val = tok.int.as_str().parse::<u64>().ok();

        // 1. "5-й", "15-го", "90-х"; "2-комнатная" -> "двухкомнатная"
        if !has_frac {
            if let Some(e) = self.try_ord_suffix(i, &tok, gov) {
                return Some(e);
            }
            if let Some(e) = self.try_compound(i, &tok) {
                return Some(e);
            }
            if let Some(e) = self.try_slash_pair(i, &tok) {
                return Some(e);
            }
            if let Some(e) = self.try_numeric_range(i, &tok, gov) {
                return Some(e);
            }
        }

        // 2. number + unit / currency / counted noun
        if let Some(u) = self.right_unit(tok.end, false) {
            if let Some(e) = self.number_with_unit(i, &tok, &u, gov) {
                return Some(e);
            }
        }

        // 3. day before a month: "30 февраля", "с 1 по 5 марта"
        if !has_frac && int_val.is_some_and(|v| (1..=31).contains(&v)) && self.month_or_chain_after(tok.end) {
            let has_year = self.year_after_month(tok.end);
            let case = self.date_case(i, gov, has_year);
            self.tmp.clear();
            numerals::ordinal_digits(&mut self.tmp, tok.int.as_str(), case, Gender::N, false, omit);
            self.emit(Rule::Date, i, tok.end, false);
            return Some(tok.end);
        }

        // 4. year after a month or a quarter: "30 февраля 2027", "в мае 2010" -> "... две тысячи десятого года"
        if !has_frac && tok.int.len() == 4 && matches!(int_val, Some(1000..=2999)) && self.prev_word_matches_dot(i, year_follows_word) {
            self.tmp.clear();
            numerals::ordinal_digits(&mut self.tmp, tok.int.as_str(), Case::Gen, Gender::M, false, numerals::YEAR_OMIT_ONE);
            self.tmp.push_str(" года");
            self.emit(Rule::Year, i, tok.end, false);
            return Some(tok.end);
        }

        // 4c. a bare year after "в": "в 1511" -> "в тысяча пятьсот одиннадцатом"
        if !has_frac
            && tok.int.len() == 4
            && matches!(int_val, Some(1000..=2999))
            && gov.is_some_and(|g| g.word == "в")
            && !next_nonspace_char(text, tok.end).is_some_and(is_letter)
        {
            self.tmp.clear();
            numerals::ordinal_digits(&mut self.tmp, tok.int.as_str(), Case::Prep, Gender::M, false, numerals::YEAR_OMIT_ONE);
            self.emit(Rule::Year, i, tok.end, false);
            return Some(tok.end);
        }

        // 4b. year before "по|до|и <year> год": "с 2020 по 2022 год"
        if !has_frac && tok.int.len() == 4 && matches!(int_val, Some(1000..=2999)) && self.year_chain_after(tok.end) {
            let case = resolve_case(gov, FormMask::default());
            self.tmp.clear();
            numerals::ordinal_digits(&mut self.tmp, tok.int.as_str(), case, Gender::M, false, numerals::YEAR_OMIT_ONE);
            self.emit(Rule::Year, i, tok.end, false);
            return Some(tok.end);
        }

        // 5. unit-less amount in a money context: "в размере 16286,82"
        if let Some((fs, fe)) = tok.frac {
            if self.opts.unitless_money && fe - fs == 2 && self.prev_word_matches(i, is_money_context) {
                let lex = self.lex;
                let noun = &lex.nouns[lex.rub as usize];
                let case = resolve_case(gov, FormMask::default());
                let kop: u64 = text[fs..fe].parse().unwrap_or(0);
                self.write_money(tok.int.as_str(), Some(kop), lex.rub, noun.gender, case);
                self.emit(Rule::Money, i, tok.end, true);
                return Some(tok.end);
            }
        }

        // 6. identifiers (account numbers, "0123") are spelled digit by digit
        let digits = tok.int.as_str();
        if !has_frac && (digits.len() >= 9 || (digits.len() > 1 && digits.starts_with('0'))) {
            self.tmp.clear();
            numerals::spell_digits(&mut self.tmp, digits);
            self.emit(Rule::Cardinal, i, tok.end, true);
            return Some(tok.end);
        }

        // 7. default: agree with the noun that follows (for a range "1-2 услуги": the one after the range)
        let look_from = self.range_tail(tok.end);
        let q = if has_frac {
            Quant::Many
        } else if look_from != tok.end {
            // the noun after a range agrees with the last number: "1-2 услуги" -> "одна-две услуги"
            let mut s = look_from;
            while s > 0 && self.b[s - 1].is_ascii_digit() {
                s -= 1;
            }
            quant_of(&text[s..look_from])
        } else {
            quant_of(tok.int.as_str())
        };
        let noun = self.right_noun_gov(look_from, q, gov);
        // "января 29 сухим путём": after a month name the number is a date, not a count of the next noun
        let after_month = prev_word_span(text, i, false).is_some_and(|(s, e)| month_index(&text[s..e].to_lowercase()).is_some());
        let mut agreement = if after_month {
            Agreement::Cardinal(resolve_case(gov, FormMask::default()))
        } else if noun.known {
            // a guessed analysis may mistake a counted form for a nominative ("13 строк" as if from *"строк"):
            // an ordinal needs a dictionary noun or an unmistakably oblique form
            let sure = (noun.dict || !(noun.mask.has_case(Case::Nom) || noun.mask.has_case(Case::Acc)))
                // "в 1383 брат его": a big number before a noun is a year or an amount, not an ordinal of it
                && tok.int.len() <= 3
                && !noun.adj_plural
                // "25 тысяч ... билета": a number with a scale word is a count
                && !text[i..tok.end].chars().any(|c| c.is_alphabetic());
            let ordinal_ok = sure
                && !has_frac
                && look_from == tok.end
                && !self.prev_is_range_dash(i)
                && !self.short_measure(noun.entry, noun.mask)
                && self.day_part_ok(look_from, noun.entry);
            agree_number(gov, q, noun.mask, ordinal_ok)
        } else {
            Agreement::Cardinal(resolve_case(gov, noun.mask))
        };
        // corrections the form of the next noun alone does not give: lists, "1 части", unknown genitive plurals
        if let (false, None, Agreement::Cardinal(case)) = (has_frac, gov, &mut agreement) {
            // "3, 5 и 7 участникам": an oblique noun after the list decides the case of every number in it
            if let Some(tail) = self.list_tail(tok.end) {
                let last = self.right_noun(tail, Quant::Many);
                if !last.mask.is_empty() && !last.mask.has_case(Case::Nom) && !last.mask.has_case(Case::Acc) {
                    *case = resolve_case(None, last.mask);
                }
            }
            // "1 части": a form that cannot be nominative or accusative
            if q == Quant::One && noun.mask.has(false, Case::Gen) && !noun.mask.has(false, Case::Nom) && !noun.mask.has(false, Case::Acc) {
                *case = Case::Gen;
            }
            // "локоны 94 женщин": 2-4 in a direct case would need a genitive singular, a genitive plural means the genitive
            if q == Quant::Few
                && noun.entry.is_none()
                && next_word_span(text, tok.end).is_some_and(|(s, e)| clearly_genitive_plural(&text[s..e]))
            {
                *case = Case::Gen;
            }
        }
        self.tmp.clear();
        match agreement {
            Agreement::Cardinal(case) => {
                self.write_number(&tok, case, noun.gender);
                self.emit(if has_frac { Rule::Decimal } else { Rule::Cardinal }, i, tok.end, false);
            }
            Agreement::Ordinal(case) => {
                numerals::ordinal_digits(&mut self.tmp, tok.int.as_str(), case, noun.gender, false, omit);
                self.emit(Rule::Ordinal, i, tok.end, false);
            }
        }
        Some(tok.end)
    }

    /// "<rubles> рублей <kopecks> копеек" into `self.tmp`.
    fn write_money(&mut self, int: &str, sub_val: Option<u64>, entry: u32, gender: Gender, case: Case) {
        let lex = self.lex;
        let omit = self.opts.omit_one_thousand;
        let noun = &lex.nouns[entry as usize];
        self.tmp.clear();
        numerals::cardinal_digits(&mut self.tmp, int, case, gender, omit);
        self.tmp.push(' ');
        self.tmp.push_str(count_form_for(noun, int, case));
        if let (Some(sv), Some(sub)) = (sub_val, lex.sub_unit(entry)) {
            if sv > 0 {
                let sn = &lex.nouns[sub as usize];
                self.tmp.push(' ');
                numerals::cardinal(&mut self.tmp, sv, case, sn.gender, omit);
                self.tmp.push(' ');
                self.tmp.push_str(sn.count_form(quant(sv), case));
            }
        }
    }

    /// "1753 р. 35 к." — the kopecks that follow a ruble token ending at `p`.
    fn scan_kopecks(&mut self, p: usize, sub_entry: u32) -> Option<(u64, usize)> {
        let b = self.b;
        let n = b.len();
        let mut q = p;
        q += sep_len_at(b, q);
        let ds = q;
        while q < n && b[q].is_ascii_digit() {
            q += 1;
        }
        let dl = q - ds;
        if dl == 0 || dl > 2 {
            return None;
        }
        if b.get(q).is_some_and(|c| matches!(c, b'.' | b',')) && b.get(q + 1).is_some_and(|c| c.is_ascii_digit()) {
            return None;
        }
        let val: u64 = self.text[ds..q].parse().ok()?;
        let u2 = self.right_unit(q, true)?;
        if u2.entry != sub_entry {
            return None;
        }
        let end = if u2.abbr { self.dot_end(u2.end, u2.has_dot) } else { u2.end };
        Some((val, end))
    }

    fn number_with_unit(&mut self, i: usize, tok: &NumTok, u: &UnitTok, gov: Option<&'static Prep>) -> Option<usize> {
        let lex = self.lex;
        let text = self.text;
        let omit = self.opts.omit_one_thousand;
        let noun = &lex.nouns[u.entry as usize];
        let has_frac = tok.frac.is_some();
        let int = tok.int.as_str();
        let int_val = int.parse::<u64>().ok();
        // "20 А. Тюменка-речка...": a single capital letter after a number that opens a line is a label, not a unit
        if u.abbr {
            let unit_start = tok.end + sep_len_at(self.b, tok.end);
            let run = &text[unit_start..u.end];
            // only the blanks before the number are looked at: searching back for '\n' would make one long line quadratic
            let line_start =
                text[..i].trim_end_matches(|c: char| c.is_whitespace() && c != '\n').chars().next_back().is_none_or(|c| c == '\n');
            if line_start && run.chars().count() == 1 && run.chars().all(char::is_uppercase) {
                return None;
            }
        }

        // "с." after a number is "страницы" in a bibliography ("— 384 с.") and "секунды" in "за 90 с", "пауза 5 с."
        if noun.lemma == "страница" && u.abbr && text[..u.end].ends_with('с') {
            let before = text[..i].trim_end();
            let bibliographic =
                before.ends_with(['—', '–']) || before.strip_suffix('.').is_some_and(|b| b.ends_with(|c: char| c.is_ascii_digit()));
            let timed =
                gov.is_some_and(|g| matches!(g.word, "за" | "через" | "на" | "по" | "до" | "около" | "течение" | "после" | "спустя"));
            if timed || has_frac || (!bibliographic && int_val.is_some_and(|v| v < 100)) {
                let second = UnitTok { entry: lex.sec, end: u.end, has_dot: u.has_dot, abbr: true, mask: FormMask::default(), is_g: false };
                return self.number_with_unit(i, tok, &second, gov);
            }
        }

        // Years: "2026 г.", "в 2026 году"
        if !has_frac && noun.lemma == "год" && matches!(int_val, Some(1000..=2999)) && (u.is_g || (!u.abbr && u.mask.has_singular())) {
            // "г" resolves to the year noun, not to grams
            let year_noun = &lex.nouns[lex.year as usize];
            let case = if u.abbr { self.year_case_for_abbr(i, gov) } else { ordinal_case(gov, sg_mask(u.mask)) };
            self.tmp.clear();
            numerals::ordinal_digits(&mut self.tmp, int, case, Gender::M, false, numerals::YEAR_OMIT_ONE);
            let end = if u.abbr {
                self.tmp.push(' ');
                self.tmp.push_str(year_noun.sg[case.idx()]);
                self.dot_end(u.end, u.has_dot)
            } else {
                tok.end
            };
            self.emit(Rule::Year, i, end, false);
            return Some(end);
        }
        // "50 г. до н. э.", "в 55 г.": a year, not grams (an era after it, or "в" before a dotted "г.")
        if !has_frac
            && u.is_g
            && u.has_dot
            && matches!(int_val, Some(1..=999))
            && (self.era_follows(u.end + 1)
                || (gov.is_some_and(|g| g.word == "в")
                    && !next_word_span(text, u.end + 1).is_some_and(|(s, _)| text[s..].chars().next().is_some_and(|c| c.is_lowercase()))))
        {
            let year_noun = &lex.nouns[lex.year as usize];
            let case = self.year_case_for_abbr(i, gov);
            self.tmp.clear();
            numerals::ordinal_digits(&mut self.tmp, int, case, Gender::M, false, numerals::YEAR_OMIT_ONE);
            self.tmp.push(' ');
            self.tmp.push_str(year_noun.sg[case.idx()]);
            let end = self.dot_end(u.end, true);
            self.emit(Rule::Year, i, end, false);
            return Some(end);
        }
        if !has_frac && u.is_g && matches!(int_val, Some(1000..=2999)) {
            // "г" after a year-like number (the noun entry is grams): same reading
            let year_noun = &lex.nouns[lex.year as usize];
            let case = self.year_case_for_abbr(i, gov);
            self.tmp.clear();
            numerals::ordinal_digits(&mut self.tmp, int, case, Gender::M, false, numerals::YEAR_OMIT_ONE);
            self.tmp.push(' ');
            self.tmp.push_str(year_noun.sg[case.idx()]);
            let end = self.dot_end(u.end, u.has_dot);
            self.emit(Rule::Year, i, end, false);
            return Some(end);
        }

        match noun.cat {
            // "5,25 ₸": no common subunit; read the decimal ("пять целых двадцать пять сотых тенге")
            Cat::Money if has_frac && lex.sub_unit(u.entry).is_none() => self.unit_generic(i, tok, u, gov),
            Cat::Money => {
                let mut sub_val: Option<u64> = None;
                let mut end = if u.abbr { self.dot_end(u.end, u.has_dot) } else { u.end };
                if let Some((fs, fe)) = tok.frac {
                    let flen = fe - fs;
                    if flen > 2 {
                        return None;
                    }
                    let f: u64 = text[fs..fe].parse().ok()?;
                    sub_val = Some(if flen == 1 { f * 10 } else { f });
                } else if let Some(sub) = lex.sub_unit(u.entry) {
                    if let Some((v, e)) = self.scan_kopecks(end, sub) {
                        sub_val = Some(v);
                        end = e;
                    }
                }
                let case = resolve_case(gov, u.mask);
                self.write_money(int, sub_val, u.entry, noun.gender, case);
                self.append_per_unit(Cat::Money, &mut end);
                self.emit(Rule::Money, i, end, false);
                Some(end)
            }
            Cat::Date | Cat::Ord if !has_frac && !u.abbr => {
                let sg = sg_mask(u.mask);
                let ok = match noun.cat {
                    Cat::Date => sg.0 != 0,
                    _ => {
                        let non_gen = sg.case_bits() & !(1 << Case::Gen.idx()) != 0;
                        let gen_gov = gov.is_some_and(|p| p.primary == Case::Gen);
                        sg.0 != 0 && (non_gen || gen_gov)
                    }
                };
                if !ok {
                    return self.unit_generic(i, tok, u, gov);
                }
                let case = ordinal_case(gov, sg);
                self.tmp.clear();
                numerals::ordinal_digits(&mut self.tmp, int, case, noun.gender, false, omit);
                self.emit(Rule::Ordinal, i, tok.end, false);
                Some(tok.end)
            }
            Cat::Scale if u.abbr => {
                let case = resolve_case(gov, FormMask::default());
                let end1 = self.dot_end(u.end, u.has_dot);
                self.tmp.clear();
                self.write_number(tok, case, noun.gender);
                self.tmp.push(' ');
                self.tmp.push_str(if has_frac { noun.sg[1] } else { noun.count_form(quant_of(int), case) });
                let mut end = end1;
                if let Some(u2) = self.right_unit(end1, false) {
                    let n2 = &lex.nouns[u2.entry as usize];
                    if matches!(n2.cat, Cat::Money | Cat::Unit | Cat::Count) {
                        self.tmp.push(' ');
                        self.tmp.push_str(n2.pl[1]);
                        end = if u2.abbr { self.dot_end(u2.end, u2.has_dot) } else { u2.end };
                    }
                }
                self.emit(Rule::Unit, i, end, false);
                Some(end)
            }
            _ => self.unit_generic(i, tok, u, gov),
        }
    }

    /// Measures and counted nouns: "5 кг" -> "пять килограммов", "до 15 часов" -> "до пятнадцати часов".
    fn unit_generic(&mut self, i: usize, tok: &NumTok, u: &UnitTok, gov: Option<&'static Prep>) -> Option<usize> {
        let lex = self.lex;
        let noun = &lex.nouns[u.entry as usize];
        let has_frac = tok.frac.is_some();
        let mut case = resolve_case(gov, u.mask);
        // "уже 2 сутки" -> "вторые сутки" ("двое" needs the genitive: "двое суток")
        if !u.abbr && noun.lemma == "сутки" && !has_frac && gov.is_none() && !u.mask.has_case(Case::Gen) {
            let n = tok.int.as_str().parse::<u64>().unwrap_or(0);
            if (2..=4).contains(&(n % 10)) && !(12..=14).contains(&(n % 100)) && tok.int.len() <= 3 {
                self.tmp.clear();
                numerals::ordinal_digits(
                    &mut self.tmp,
                    tok.int.as_str(),
                    ordinal_case(gov, u.mask),
                    Gender::M,
                    true,
                    self.opts.omit_one_thousand,
                );
                self.emit(Rule::Ordinal, i, tok.end, false);
                return Some(tok.end);
            }
        }
        // "5 час. вечера": a dotted "час" is short for "часов", not a nominative singular
        let short_hours = u.has_dot && noun.lemma == "час" && self.text[..u.end].ends_with("час");
        if !u.abbr && !short_hours && noun.lemma != "сутки" {
            // the noun is written out: its form decides ("в 44 году", "на 27 неделю", "до 5 дня")
            let range = self.range_tail(tok.end) != tok.end || self.prev_is_range_dash(i);
            let ordinal_ok = !has_frac && !range && !self.short_measure(Some(u.entry), u.mask) && self.day_part_ok(tok.end, Some(u.entry));
            let q = if has_frac { Quant::Many } else { quant_of(tok.int.as_str()) };
            match agree_number(gov, q, u.mask, ordinal_ok && tok.int.len() <= 3) {
                Agreement::Ordinal(c) => {
                    self.tmp.clear();
                    numerals::ordinal_digits(&mut self.tmp, tok.int.as_str(), c, noun.gender, false, self.opts.omit_one_thousand);
                    self.emit(Rule::Ordinal, i, tok.end, false);
                    return Some(tok.end);
                }
                Agreement::Cardinal(c) => case = c,
            }
        }
        self.tmp.clear();
        if !self.write_tantum(tok, case, noun.lemma) {
            self.write_number(tok, case, noun.gender);
        }
        if u.abbr {
            self.tmp.push(' ');
            self.tmp.push_str(if has_frac { noun.sg[1] } else { count_form_for(noun, tok.int.as_str(), case) });
            let mut end = self.dot_end(u.end, u.has_dot);
            self.append_per_unit(noun.cat, &mut end);
            let rule = if noun.lemma == "процент" { Rule::Percent } else { Rule::Unit };
            self.emit(rule, i, end, false);
            Some(end)
        } else {
            // the noun is already in the text: replace the number only
            self.emit(if has_frac { Rule::Decimal } else { Rule::Cardinal }, i, tok.end, false);
            Some(tok.end)
        }
    }

    /// Case of the day in a date. With a governor: its case. A full date (with a year) and a date after a word
    /// ("было достигнуто 24 января") are adverbial: genitive. A date that opens a clause ("8 марта — праздник"): nominative.
    pub(crate) fn date_case(&mut self, i: usize, gov: Option<&Prep>, has_year: bool) -> Case {
        if gov.is_some() {
            return resolve_case(gov, FormMask::default());
        }
        if has_year {
            return Case::Gen;
        }
        let text = self.text;
        let mut k = i;
        while let Some(c) = prev_char(text, k) {
            if is_word_space(c) {
                k -= c.len_utf8();
            } else {
                break;
            }
        }
        if prev_char(text, k).is_some_and(is_cyr) { Case::Gen } else { Case::Nom }
    }

    /// Is the month name that follows `p` itself followed by a year ("5 мая 2026")?
    fn year_after_month(&mut self, p: usize) -> bool {
        let text = self.text;
        let b = self.b;
        let Some((_, e)) = next_word_span(text, p) else { return false };
        let q = e + sep_len_at(b, e);
        let mut d = q;
        while d < b.len() && b[d].is_ascii_digit() {
            d += 1;
        }
        d - q == 4
    }

    /// Case of the year noun written as "г." after a month or a quarter ("11 нояб. 2026 г." -> genitive).
    fn year_case_for_abbr(&mut self, i: usize, gov: Option<&Prep>) -> Case {
        if self.prev_word_matches_dot(i, year_follows_word) { Case::Gen } else { year_abbr_case(gov) }
    }

    /// Numerals before nouns that only exist in the plural ("сутки"): "одни сутки", "двое суток".
    fn write_tantum(&mut self, tok: &NumTok, case: Case, lemma: &str) -> bool {
        if lemma != "сутки" || tok.frac.is_some() {
            return false;
        }
        let Ok(n) = tok.int.as_str().parse::<u64>() else { return false };
        // "22 суток" -> "двадцать двое суток": the last digit decides, the rest is an ordinary cardinal
        let (head, last) = if n > 20 && !(11..=19).contains(&(n % 100)) { (n - n % 10, n % 10) } else { (0, n) };
        let word = match (last, case) {
            (1, Case::Nom | Case::Acc) => "одни",
            (1, Case::Gen | Case::Prep) => "одних",
            (2..=4, Case::Nom | Case::Acc) => numerals::collective(last).unwrap_or(""),
            _ => return false,
        };
        if head > 0 {
            numerals::cardinal(&mut self.tmp, head, case, Gender::M, self.opts.omit_one_thousand);
            self.tmp.push(' ');
        }
        self.tmp.push_str(word);
        true
    }

    /// Can the noun after the second number of a range stay as written next to "от N до M" (genitive plural, a unit,
    /// or no noun at all)? Returns that and the gender of the noun.
    fn range_noun_ok(&mut self, e2: usize, q: Quant) -> (bool, Gender) {
        let lex = self.lex;
        if let Some(u) = self.right_unit(e2, false) {
            let noun = &lex.nouns[u.entry as usize];
            return (u.abbr || u.mask.has(true, Case::Gen), noun.gender);
        }
        let n = self.right_noun(e2, q);
        match n.entry {
            Some(_) => (n.mask.has(true, Case::Gen), n.gender),
            None => match next_word_span(self.text, e2) {
                None => (true, Gender::M),
                Some((s, e)) => {
                    // an unknown word: a genitive plural does not end in a vowel typical of singular forms
                    let ok = !matches!(self.text[s..e].chars().next_back(), Some('а' | 'я' | 'ы' | 'и' | 'е' | 'о' | 'ю'));
                    (ok, n.gender)
                }
            },
        }
    }

    /// "10–15" -> "от десяти до пятнадцати", "от 90 — 97%" -> "от девяноста до девяноста семи процентов",
    /// a score "2-1" -> "два один". Ranges after another preposition keep the dash ("в течение пяти-десяти минут").
    fn try_numeric_range(&mut self, i: usize, tok: &NumTok, gov: Option<&'static Prep>) -> Option<usize> {
        let text = self.text;
        let b = self.b;
        if prev_char(text, i).is_some_and(|c| c.is_alphanumeric() || matches!(c, '-' | '/' | '.' | ',')) {
            return None;
        }
        let first = tok.int.as_str();
        if first.len() > 3 || (first.len() > 1 && first.starts_with('0')) {
            return None;
        }
        let mut p = tok.end + sep_len_at(b, tok.end);
        let spaced = p > tok.end;
        let dash = char_at(text, p).filter(|&c| is_dash(c))?;
        // a hyphen must be glued to both numbers ("3-5"); spaced dashes are en/em dashes ("90 — 97")
        if dash == '-' && spaced {
            return None;
        }
        p += dash.len_utf8();
        p += sep_len_at(b, p);
        if dash == '-' && p != tok.end + 1 {
            return None;
        }
        let s2 = p;
        let mut e2 = s2;
        while e2 < b.len() && b[e2].is_ascii_digit() {
            e2 += 1;
        }
        if e2 == s2 || e2 - s2 > 3 || (e2 - s2 > 1 && b[s2] == b'0') {
            return None;
        }
        // a longer chain ("1-2-3"), a decimal or a date is not a range
        if matches!(b.get(e2), Some(b'-' | b'/' | b'.' | b',' | b':')) && b.get(e2 + 1).is_some_and(|c| c.is_ascii_digit()) {
            return None;
        }
        let n1: u64 = first.parse().ok()?;
        let n2: u64 = text[s2..e2].parse().ok()?;
        let omit = self.opts.omit_one_thousand;
        if n1 >= n2 {
            // a score: both numbers are read as plain cardinals
            self.tmp.clear();
            numerals::cardinal(&mut self.tmp, n1, Case::Nom, Gender::M, omit);
            self.forced_gov = Some((s2, &PREP_NOM));
            self.emit(Rule::Cardinal, i, s2, false);
            return Some(s2);
        }
        if !(gov.is_none() || gov.is_some_and(|g| g.word == "от")) {
            return None;
        }
        let (ok, gender) = self.range_noun_ok(e2, quant(n2));
        if !ok {
            return None;
        }
        self.tmp.clear();
        if gov.is_none() {
            self.tmp.push_str("от ");
        }
        numerals::cardinal(&mut self.tmp, n1, Case::Gen, gender, omit);
        self.tmp.push_str(" до");
        self.forced_gov = Some((s2, &PREP_DO));
        self.emit(Rule::Cardinal, i, s2, false);
        Some(s2)
    }

    /// "3/1" (not a fraction) -> "три дробь один".
    fn try_slash_pair(&mut self, i: usize, tok: &NumTok) -> Option<usize> {
        let b = self.b;
        let text = self.text;
        if b.get(tok.end) != Some(&b'/') || !b.get(tok.end + 1).is_some_and(|c| c.is_ascii_digit()) {
            return None;
        }
        let first = tok.int.as_str();
        if first.len() > 4 || (first.len() > 1 && first.starts_with('0')) || prev_char(text, i) == Some('/') {
            return None;
        }
        let s2 = tok.end + 1;
        let mut e2 = s2;
        while e2 < b.len() && b[e2].is_ascii_digit() {
            e2 += 1;
        }
        if e2 - s2 > 4 || (e2 - s2 > 1 && b[s2] == b'0') {
            return None;
        }
        // a longer chain "1/2/2026" or a decimal "3/4.5" is not a pair
        if matches!(b.get(e2), Some(b'/') | Some(b'.') | Some(b',')) && b.get(e2 + 1).is_some_and(|c| c.is_ascii_digit()) {
            return None;
        }
        let omit = self.opts.omit_one_thousand;
        self.tmp.clear();
        numerals::cardinal_digits(&mut self.tmp, first, Case::Nom, Gender::M, omit);
        // "24/7" is "двадцать четыре на семь"
        self.tmp.push_str(if first == "24" && &text[s2..e2] == "7" { " на " } else { " дробь " });
        numerals::cardinal_digits(&mut self.tmp, &text[s2..e2], Case::Nom, Gender::M, omit);
        self.emit(Rule::Cardinal, i, e2, false);
        Some(e2)
    }

    /// Document numbers after "№" / "N": "№ 18-ТС/2025" -> "номер восемнадцать тэ эс слэш две тысячи двадцать пять".
    /// A plain "№ 5" is left to the address-number rule.
    pub(crate) fn try_number_sign(&mut self, i: usize, sign_len: usize, latin: bool) -> Option<usize> {
        let text = self.text;
        let b = self.b;
        if latin && (prev_char(text, i).is_some_and(|c| !is_word_space(c)) || char_at(text, i + sign_len).is_some_and(is_letter)) {
            return None;
        }
        let p = i + sign_len + sep_len_at(b, i + sign_len);
        if !b.get(p).is_some_and(|c| c.is_ascii_digit()) {
            return None;
        }
        // the token: digits, letters, '/', '-', '_' and '.' between alphanumerics
        let mut q = p;
        while let Some(c) = char_at(text, q) {
            let ok = c.is_ascii_digit()
                || is_letter(c)
                || matches!(c, '/' | '-' | '_')
                || (c == '.' && char_at(text, q + 1).is_some_and(|d| d.is_alphanumeric()));
            if !ok {
                break;
            }
            q += c.len_utf8();
        }
        while q > p && matches!(b[q - 1], b'/' | b'-' | b'_' | b'.') {
            q -= 1;
        }
        let token = &text[p..q];
        if !latin && token.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let omit = self.opts.omit_one_thousand;
        self.tmp.clear();
        let word = self.number_word(i);
        self.tmp.push_str(word);
        let mut it = token.char_indices().peekable();
        while let Some((off, c)) = it.next() {
            self.tmp.push(' ');
            if c.is_ascii_digit() {
                let mut e = off + 1;
                while let Some(&(o2, c2)) = it.peek() {
                    if c2.is_ascii_digit() {
                        e = o2 + 1;
                        it.next();
                    } else {
                        break;
                    }
                }
                let digits = &token[off..e];
                if digits.len() <= 4 && !(digits.len() > 1 && digits.starts_with('0')) {
                    numerals::cardinal_digits(&mut self.tmp, digits, Case::Nom, Gender::M, omit);
                } else {
                    numerals::spell_digits(&mut self.tmp, digits);
                }
            } else if is_letter(c) {
                let lc = c.to_lowercase().next().unwrap_or(c);
                let name = if is_cyr(c) { cyr_letter_name(lc) } else { latin_letter_name_addr(c) };
                self.tmp.push_str(name.unwrap_or(""));
            } else {
                self.tmp.push_str(match c {
                    '/' => "слэш",
                    '.' => "точка",
                    '_' => "нижнее подчёркивание",
                    _ => "",
                });
            }
        }
        // collapse the double spaces left by silent separators
        while self.tmp.contains("  ") {
            self.tmp = self.tmp.replace("  ", " ");
        }
        let trimmed = self.tmp.trim_end().len();
        self.tmp.truncate(trimmed);
        self.emit(Rule::Symbol, i, q, false);
        Some(q)
    }

    /// "5 грамм", "5 мегабайт": the short genitive plural of a measure is written like its nominative singular, so such
    /// a form after a number never makes it an ordinal.
    fn short_measure(&self, entry: Option<u32>, mask: FormMask) -> bool {
        let measure = entry.is_some_and(|e| matches!(self.lex.nouns[e as usize].cat, Cat::Unit | Cat::Money | Cat::Scale));
        measure && mask.has(false, Case::Nom)
    }

    /// If a range "5-10" / "5–10" continues after `end`, returns the end of its second number.
    /// "в 12 дня" is a time of day (12 p.m.), "до 5 дня болезни" an ordinal: after the noun "день" an ordinal needs a
    /// genitive complement. Also rules out pronoun forms that look like nouns ("лет 20 тому назад") and numbers after a
    /// month name ("января 29 сухим путём").
    fn day_part_ok(&mut self, after: usize, entry: Option<u32>) -> bool {
        let text = self.text;
        if let Some((s, e)) = next_word_span(text, after) {
            if crate::check::STOP.contains(&text[s..e].to_lowercase().as_str()) {
                return false;
            }
        }
        let num_start = {
            let mut k = after;
            while k > 0 && (self.b[k - 1].is_ascii_digit() || self.b[k - 1] == b' ') {
                k -= 1;
            }
            k
        };
        if let Some((s, e)) = prev_word_span(text, num_start, false) {
            if month_index(&text[s..e].to_lowercase()).is_some() {
                return false;
            }
        }
        let lex = self.lex;
        if !entry.is_some_and(|e| lex.nouns[e as usize].lemma == "день") {
            return true;
        }
        let text = self.text;
        let Some((s, e)) = next_word_span(text, after) else { return true };
        if &text[s..e] != "дня" {
            return true;
        }
        next_word_span(text, e).is_some_and(|(s2, _)| text[s2..].chars().next().is_some_and(|c| c.is_lowercase()))
    }

    /// Does an era ("до н. э.", "н. э.", "до нашей эры", "нашей эры") start at `p` (after spaces)?
    fn era_follows(&self, p: usize) -> bool {
        let rest = self.text[p..].trim_start();
        let rest = rest.strip_prefix("до ").map(str::trim_start).unwrap_or(rest);
        let compact: String = rest.chars().take(12).filter(|c| !c.is_whitespace()).collect();
        compact.starts_with("н.э") || rest.starts_with("нашей эры")
    }

    /// Is the number at `i` the second one of a range ("5-10", "5–10")?
    fn prev_is_range_dash(&self, i: usize) -> bool {
        let text = self.text;
        match prev_char(text, i) {
            Some(c) if matches!(c, '-' | '–' | '—') => prev_char(text, i - c.len_utf8()).is_some_and(|d| d.is_ascii_digit()),
            _ => false,
        }
    }

    fn range_tail(&self, end: usize) -> usize {
        let b = self.b;
        let dash = match char_at(self.text, end) {
            Some(c) if matches!(c, '-' | '–' | '—') => c.len_utf8(),
            _ => return end,
        };
        let mut q = end + dash;
        if !b.get(q).is_some_and(|c| c.is_ascii_digit()) {
            return end;
        }
        while q < b.len() && b[q].is_ascii_digit() {
            q += 1;
        }
        q
    }

    /// "2-комнатная" -> "двухкомнатная", "5-этажный" -> "пятиэтажный", "50-летие" -> "пятидесятилетие".
    fn try_compound(&mut self, i: usize, tok: &NumTok) -> Option<usize> {
        let text = self.text;
        if self.b.get(tok.end) != Some(&b'-') {
            return None;
        }
        let mut ws = tok.end + 1;
        // "17-ти-летняя", "3-х-дневный": the case ending inside the compound is dropped
        for ending in ["ти-", "х-", "ух-", "ех-", "ёх-", "ми-", "хъ-"] {
            if text[ws..].starts_with(ending) {
                ws += ending.len();
                break;
            }
        }
        let we = read_cyr_word(text, ws);
        let w = &text[ws..we];
        if w.chars().count() < 4 || w.contains(['-', '\u{2011}']) || !w.chars().all(|c| matches!(c, 'а'..='я' | 'ё')) {
            return None;
        }
        if char_at(text, we).is_some_and(is_letter) {
            return None;
        }
        let n: u32 = tok.int.as_str().parse().ok()?;
        if n == 0 || n >= 1000 {
            return None;
        }
        self.tmp.clear();
        numerals::compound_prefix(n, &mut self.tmp);
        self.tmp.push_str(w);
        self.emit(Rule::Cardinal, i, we, false);
        Some(we)
    }

    /// Composite units: "100 км/ч" -> "... километров в час", "5 руб./кВт·ч" -> "... рублей за киловатт-час".
    /// `end` points right after the first unit (and its dot); on success it moves past the second one.
    fn append_per_unit(&mut self, first: Cat, end: &mut usize) {
        if self.b.get(*end) != Some(&b'/') {
            return;
        }
        // "м/с", "Мбит/с.": a lone "с" after the slash is the second, never "с." (страница)
        let p = *end + 1;
        let second = char_at(self.text, p).filter(|&c| c == 'с' || c == 's');
        let u2 = if second.is_some_and(|c| !char_at(self.text, p + c.len_utf8()).is_some_and(is_letter)) {
            let e = p + second.map_or(0, char::len_utf8);
            UnitTok {
                entry: self.lex.sec,
                end: e,
                has_dot: self.b.get(e) == Some(&b'.'),
                abbr: true,
                mask: FormMask::default(),
                is_g: false,
            }
        } else {
            match self.right_unit(p, false) {
                Some(u) => u,
                None => return,
            }
        };
        let n2 = &self.lex.nouns[u2.entry as usize];
        let prep = if n2.cat == Cat::Time {
            "в"
        } else if first == Cat::Money {
            "за"
        } else {
            "на"
        };
        self.tmp.push(' ');
        self.tmp.push_str(prep);
        self.tmp.push(' ');
        self.tmp.push_str(n2.sg[Case::Acc.idx()]);
        *end = if u2.abbr { self.dot_end(u2.end, u2.has_dot) } else { u2.end };
        // "м/с²" — "метров в секунду в квадрате"
        if let Some(c) = char_at(self.text, *end).filter(|&c| c == '²') {
            self.tmp.push_str(" в квадрате");
            *end += c.len_utf8();
        }
    }

    /// A currency sign in front of the amount: "$5", "€100,50".
    pub(crate) fn try_currency_prefix(&mut self, i: usize, sym_len: usize, entry: u32) -> Option<usize> {
        if prev_char(self.text, i).is_some_and(|c| c.is_alphanumeric()) {
            return None;
        }
        let tok = self.scan_number(i + sym_len, true)?;
        if tok.int.len() == 0 {
            return None;
        }
        let lex = self.lex;
        let noun = &lex.nouns[entry as usize];
        let int = tok.int.as_str();
        let gov = self.governor(i);
        let case = resolve_case(gov, FormMask::default());
        let mut end = tok.end;
        // "$5 млн" -> "пять миллионов долларов", "$4,5 млрд" -> "четыре целых пять десятых миллиарда долларов"
        if let Some(u2) = self.right_unit(end, false) {
            let sn = &lex.nouns[u2.entry as usize];
            if sn.cat == Cat::Scale && u2.abbr {
                self.tmp.clear();
                self.write_number(&tok, case, sn.gender);
                self.tmp.push(' ');
                self.tmp.push_str(if tok.frac.is_some() { sn.sg[1] } else { sn.count_form(quant_of(int), case) });
                self.tmp.push(' ');
                self.tmp.push_str(noun.pl[1]);
                end = self.dot_end(u2.end, u2.has_dot);
                self.emit(Rule::Money, i, end, false);
                return Some(end);
            }
        }
        let sub_val = match tok.frac {
            Some((fs, fe)) if fe - fs <= 2 && lex.sub_unit(entry).is_some() => {
                let f: u64 = self.text[fs..fe].parse().ok()?;
                Some(if fe - fs == 1 { f * 10 } else { f })
            }
            Some(_) => return None,
            None => None,
        };
        self.write_money(int, sub_val, entry, noun.gender, case);
        self.emit(Rule::Money, i, end, false);
        Some(end)
    }

    /// Is a month name (or "по|до|и <number> <month>") right after `p`?
    fn month_or_chain_after(&mut self, p: usize) -> bool {
        let text = self.text;
        let b = self.b;
        let Some((s, e)) = next_word_span(text, p) else { return false };
        lowercase_into(&mut self.lower, &text[s..e]);
        if month_index(&self.lower).is_some() {
            return true;
        }
        if matches!(self.lower.as_str(), "по" | "до" | "и") {
            let mut q = e + sep_len_at(b, e);
            let ds = q;
            while q < b.len() && b[q].is_ascii_digit() {
                q += 1;
            }
            if q == ds || q - ds > 2 {
                return false;
            }
            let Some((s2, e2)) = next_word_span(text, q) else { return false };
            lowercase_into(&mut self.lower, &text[s2..e2]);
            return month_index(&self.lower).is_some() || matches!(self.lower.as_str(), "число" | "числа");
        }
        false
    }

    /// "5-й", "15-го", "40-е годы", "в 90-х".
    fn try_ord_suffix(&mut self, i: usize, tok: &NumTok, gov: Option<&'static Prep>) -> Option<usize> {
        let text = self.text;
        if self.b.get(tok.end) != Some(&b'-') {
            return None;
        }
        let ss = tok.end + 1;
        let mut se = ss;
        while let Some(c) = char_at(text, se) {
            if matches!(c, 'а'..='я' | 'ё') && se - ss < 6 {
                se += c.len_utf8();
            } else {
                break;
            }
        }
        if se == ss || char_at(text, se).is_some_and(is_letter) {
            return None;
        }
        let suffix = &text[ss..se];
        // "17-ти-летняя": the ending belongs to a compound adjective
        if self.b.get(se) == Some(&b'-') && char_at(text, se + 1).is_some_and(|c| matches!(c, 'а'..='я' | 'ё')) {
            return None;
        }
        let noun = self.right_noun_gov(se, Quant::One, gov);
        let omit = self.opts.omit_one_thousand;
        let n_val = tok.int.as_str().parse::<u64>().ok();

        // "5-ти дней", "3-х рабочих дней" are cardinals in the genitive (the "-х" of "в 90-х годах" is an ordinal);
        // "2-е суток" is the collective "двое суток"
        let lex = self.lex;
        let is_sutki = noun.entry.is_some_and(|e| lex.nouns[e as usize].lemma == "сутки");
        // "в 4-х томах" counts (cardinal); "в 90-х годах" names a decade (ordinal)
        let plural_noun =
            (noun.mask.has_plural() && !noun.mask.has_singular()) || noun.entry.is_some_and(|e| lex.nouns[e as usize].lemma == "сутки");
        let decade = n_val.is_some_and(|n| n >= 10 && n % 10 == 0);
        let countable = n_val.is_some_and(|n| (1..=100).contains(&n));
        // "2-е суток" -> "двое суток", but "2-е сутки" -> "вторые сутки"
        if suffix == "е" && is_sutki && noun.mask.has(true, Case::Gen) {
            if let Some(w) = n_val.and_then(numerals::collective) {
                self.tmp.clear();
                self.tmp.push_str(w);
                self.emit(Rule::Cardinal, i, se, false);
                return Some(se);
            }
        }
        // "2-х пицц": an unknown noun that looks like a genitive plural is counted too
        let gen_plural_guess =
            suffix == "х" && noun.entry.is_none() && next_word_span(text, se).is_some_and(|(s, e)| looks_like_genitive_plural(&text[s..e]));
        // "в 5-х классах" names the grade ("в пятых классах")
        let grade = noun.entry.is_some_and(|e| matches!(lex.nouns[e as usize].lemma, "класс" | "курс"));
        if (suffix == "ти" && countable) || (suffix == "х" && countable && (plural_noun || gen_plural_guess) && !decade && !grade) {
            let case = match resolve_case(gov, noun.mask) {
                Case::Nom | Case::Acc => Case::Gen,
                c => c,
            };
            self.tmp.clear();
            numerals::cardinal_digits(&mut self.tmp, tok.int.as_str(), case, noun.gender, omit);
            self.emit(Rule::Cardinal, i, se, false);
            return Some(se);
        }

        // cardinal case endings: "7-ми" (семи), "7-мя" (семью), "2-ух" (двух), "4-ёх", "5-тью" (пятью), "2-ум" (двум), "3-ём";
        // the ending must be the end of the cardinal itself ("90-ми годами" is the ordinal "девяностыми")
        if let Some(n) = n_val {
            let (probe, want): (Case, &[Case]) = match suffix {
                "ти" | "ми" | "ух" | "ех" | "ёх" => (Case::Gen, &[Case::Gen, Case::Prep, Case::Dat]),
                "мя" | "тью" | "ью" => (Case::Ins, &[Case::Ins]),
                "ум" | "ём" => (Case::Dat, &[Case::Dat]),
                // "20-ть": the written ending is the nominative itself
                "ть" => (Case::Nom, &[Case::Nom]),
                _ => (Case::Nom, &[]),
            };
            let gender = if noun.known { noun.gender } else { Gender::M };
            let form = |case: Case| {
                let mut w = String::new();
                numerals::cardinal(&mut w, n, case, gender, omit);
                w
            };
            let tail = suffix.replace('ё', "е");
            // "7-ми поездами" is the ordinal "седьмыми": the cardinal before an instrumental plural is written "7-ю"
            let ordinal_mi = suffix == "ми" && noun.mask.has(true, Case::Ins);
            // a colloquial "-ть" follows any numeral: "7-ть", "100-ть"
            let valid = suffix == "ть"
                || (!ordinal_mi
                    && !want.is_empty()
                    && (form(probe).replace('ё', "е").ends_with(&tail)
                        || (suffix == "мя" && matches!(n % 10, 7 | 8) && n % 100 / 10 != 1)));
            if valid {
                let pref = resolve_case(gov, noun.mask);
                // a known oblique noun form decides the case
                let oblique = noun.known && !matches!(pref, Case::Nom | Case::Acc) && suffix != "ть";
                let case = if oblique || want.contains(&pref) { pref } else { probe };
                self.tmp.clear();
                self.tmp.push_str(&form(case));
                self.emit(Rule::Cardinal, i, se, false);
                return Some(se);
            }
        }

        let noun_gender = if noun.entry.is_some() || noun.known { Some(noun.gender) } else { None };
        // "в лихие 90-е.": a decade that stands alone is plural
        let lone_decade = suffix == "е" && decade && next_word_span(text, se).is_none();
        let (mut case, mut gender, plural) = decode_ord_suffix(suffix, gov, noun_gender, plural_noun || lone_decade)?;
        if suffix == "й" && !plural && noun.entry.is_none() && !noun.known && self.feminine_oblique_follows(se) {
            gender = Gender::F;
            case = Case::Gen;
        }
        // "в 3-й главе", "штаб 4-й армии": the short "-й" also stands for the feminine oblique "-ой": the noun decides
        // "2-й сирота": a feminine noun that can only be nominative leaves the number masculine
        let oblique_possible =
            noun.gender != Gender::F || [Case::Gen, Case::Dat, Case::Ins, Case::Prep].iter().any(|&c| noun.mask.has(false, c));
        if suffix == "й" && !plural && (noun.entry.is_some() || noun.known) && noun.mask.has_singular() && oblique_possible {
            gender = noun.gender;
            case = ordinal_case(gov, sg_mask(noun.mask));
        }
        // "1930-х", "1961-м": a four-digit ordinal in the range of years reads like a year ("тысяча девятьсот тридцатых")
        let omit = omit || (tok.int.len() == 4 && matches!(n_val, Some(1000..=2999)));
        self.tmp.clear();
        numerals::ordinal_digits(&mut self.tmp, tok.int.as_str(), case, gender, plural, omit);
        self.emit(Rule::Ordinal, i, se, false);
        Some(se)
    }

    /// Numbers that are address elements: "д. 5", "кв.12", "д 2б", "№ 7", "д.5/2".
    fn number_after_head(&mut self, i: usize, tok: &NumTok) -> Option<usize> {
        if tok.frac.is_some() && !self.head_doc {
            return None;
        }
        let text = self.text;
        let b = self.b;
        let omit = self.opts.omit_one_thousand;
        let mut end = tok.end;

        // street names: "ул. 8 Марта" -> "улица восьмого Марта", "пл. 40 лет Октября" -> "площадь сорока лет Октября"
        if !self.head_doc {
            if let Some((s, e)) = next_word_span(text, tok.end) {
                lowercase_into(&mut self.lower, &text[s..e]);
                if tok.int.len() <= 2 && month_index(&self.lower).is_some() {
                    self.tmp.clear();
                    numerals::ordinal_digits(&mut self.tmp, tok.int.as_str(), Case::Gen, Gender::N, false, omit);
                    self.emit(Rule::Address, i, tok.end, false);
                    return Some(tok.end);
                }
                if self.opts.street_numerals_genitive {
                    // "40 лет Октября", "26 Бакинских Комиссаров": the number is part of a genitive name
                    let is_let = self.lower == "лет";
                    let is_plural_adjective = self.lower.ends_with("ых") || self.lower.ends_with("их");
                    let capital_after_let =
                        is_let && next_word_span(text, e).is_some_and(|(s2, _)| text[s2..].chars().next().is_some_and(is_cyr_upper));
                    let capital_adjective = is_plural_adjective && text[s..].chars().next().is_some_and(is_cyr_upper);
                    if capital_after_let || capital_adjective {
                        self.tmp.clear();
                        numerals::cardinal_digits(&mut self.tmp, tok.int.as_str(), Case::Gen, Gender::M, omit);
                        self.emit(Rule::Address, i, tok.end, false);
                        return Some(tok.end);
                    }
                }
            }
        }

        self.tmp.clear();
        if self.head_doc {
            // hierarchical numbers: "п. 3.2.1" -> "пункт три точка два точка один"
            let mut q = i;
            loop {
                let ds = q;
                while q < b.len() && b[q].is_ascii_digit() {
                    q += 1;
                }
                if q == ds || q - ds > 19 {
                    return None;
                }
                if ds > i {
                    self.tmp.push_str(" точка ");
                }
                numerals::cardinal_digits(&mut self.tmp, &text[ds..q], Case::Nom, Gender::M, omit);
                if b.get(q) == Some(&b'.') && b.get(q + 1).is_some_and(|c| c.is_ascii_digit()) {
                    q += 1;
                } else {
                    break;
                }
            }
            end = q;
        } else if tok.int.len() >= 9 {
            // registration numbers ("ОГРН № 1027700132195") are spelled digit by digit
            numerals::spell_digits(&mut self.tmp, tok.int.as_str());
        } else {
            numerals::cardinal_digits(&mut self.tmp, tok.int.as_str(), Case::Nom, Gender::M, omit);
        }
        // house letter glued to the number: "35А", "2б"
        if let Some(c) = char_at(text, end) {
            if is_letter(c) && !char_at(text, end + c.len_utf8()).is_some_and(is_letter) {
                let name = if is_cyr(c) { cyr_letter_name(c.to_lowercase().next().unwrap_or(c)) } else { latin_letter_name_addr(c) };
                if let Some(name) = name {
                    self.tmp.push(' ');
                    self.tmp.push_str(name);
                    end += c.len_utf8();
                }
            }
        }
        // "5/2" -> "пять дробь два"
        if b.get(end) == Some(&b'/') && b.get(end + 1).is_some_and(|d| d.is_ascii_digit()) {
            let mut q = end + 1;
            while q < b.len() && b[q].is_ascii_digit() {
                q += 1;
            }
            self.tmp.push_str(" дробь ");
            numerals::cardinal_digits(&mut self.tmp, &text[end + 1..q], Case::Nom, Gender::M, omit);
            end = q;
        }
        self.emit(Rule::Address, i, end, false);
        Some(end)
    }
}
