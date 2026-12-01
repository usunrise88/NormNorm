//! Fractions ("3/4"), Roman numerals (centuries, chapters) and year ranges ("2020–2022 гг.").

use crate::engine::{Engine, Rule, ordinal_case, resolve_case};
use crate::grammar::{Case, FormMask, Gender};
use crate::lexicon::{A_DOC, Cat, Prep};
use crate::numerals::{self, Quant};
use crate::rules::number::{decode_ord_suffix, sg_mask, year_abbr_case};
use crate::text::*;

fn digit_run(b: &[u8], p: usize) -> usize {
    let mut q = p;
    while q < b.len() && b[q].is_ascii_digit() {
        q += 1;
    }
    q
}

fn roman_char(c: char) -> Option<(char, u32)> {
    Some(match c {
        'I' | 'І' => ('I', 1),
        'V' => ('V', 5),
        'X' | 'Х' => ('X', 10),
        'L' => ('L', 50),
        'C' | 'С' => ('C', 100),
        'D' => ('D', 500),
        'M' | 'М' => ('M', 1000),
        _ => return None,
    })
}

fn to_roman(mut v: u32, out: &mut [char; 16]) -> usize {
    const T: [(u32, &str); 13] = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    let mut n = 0;
    for (val, s) in T {
        while v >= val {
            for ch in s.chars() {
                if n < out.len() {
                    out[n] = ch;
                    n += 1;
                }
            }
            v -= val;
        }
    }
    n
}

/// Parses a canonical Roman numeral (Latin letters or Cyrillic look-alikes) at `i`:
/// returns its value and end. The token must not touch letters or digits.
pub(crate) fn scan_roman(text: &str, i: usize) -> Option<(u32, usize)> {
    if prev_char(text, i).is_some_and(|c| c.is_alphanumeric()) {
        return None;
    }
    let mut vals = [0u32; 16];
    let mut latin = ['\0'; 16];
    let mut n = 0;
    let mut end = i;
    for c in text[i..].chars() {
        match roman_char(c) {
            Some((l, v)) if n < 16 => {
                vals[n] = v;
                latin[n] = l;
                n += 1;
                end += c.len_utf8();
            }
            _ => break,
        }
    }
    if n == 0 || char_at(text, end).is_some_and(|c| c.is_alphanumeric()) {
        return None;
    }
    // value with subtractive notation
    let mut value: i64 = 0;
    for k in 0..n {
        if k + 1 < n && vals[k] < vals[k + 1] {
            value -= vals[k] as i64;
        } else {
            value += vals[k] as i64;
        }
    }
    if !(1..=3999).contains(&value) {
        return None;
    }
    // canonical form only: rejects "IIII", "VX", "IC", ...
    let mut canon = ['\0'; 16];
    let m = to_roman(value as u32, &mut canon);
    if m != n || canon[..m] != latin[..n] {
        return None;
    }
    Some((value as u32, end))
}

enum Marker {
    /// "в." / "вв." / "кв." — expanded to the noun "век" / "квартал".
    Abbr { plural: bool, quarter: bool, end: usize },
    /// A written form of "век" or "квартал".
    Word { mask: FormMask, end: usize },
}

impl<'t> Engine<'t> {
    /// "3/4" -> "три четвёртых", "1/2 часа" -> "одна вторая часа".
    pub(crate) fn try_fraction(&mut self, i: usize) -> Option<usize> {
        let b = self.b;
        let text = self.text;
        if prev_char(text, i).is_some_and(|c| c.is_alphanumeric() || matches!(c, '/' | '.' | ',' | '-')) {
            return None;
        }
        let e1 = digit_run(b, i);
        if e1 - i > 3 || b.get(e1) != Some(&b'/') {
            return None;
        }
        let e2 = digit_run(b, e1 + 1);
        if !(1..=4).contains(&(e2 - e1 - 1)) {
            return None;
        }
        // not "1/2/2026", "3/4.5"
        if matches!(b.get(e2), Some(b'/') | Some(b'.') | Some(b',')) && b.get(e2 + 1).is_some_and(|c| c.is_ascii_digit()) {
            return None;
        }
        let num: u64 = text[i..e1].parse().ok()?;
        let den: u64 = text[e1 + 1..e2].parse().ok()?;
        if num == 0 || den < 2 || num >= den || den > 1000 {
            return None;
        }
        if self.addr_head_before(i) {
            return None;
        }
        let gov = self.governor(i);
        let u = self.right_unit(e2, false);
        let case = resolve_case(gov, u.as_ref().map_or(FormMask::default(), |u| u.mask));
        let omit = self.opts.omit_one_thousand;
        self.tmp.clear();
        numerals::fraction(&mut self.tmp, num, den, case, omit);
        let mut end = e2;
        if let Some(u) = u {
            if u.abbr {
                self.tmp.push(' ');
                self.tmp.push_str(self.lex.nouns[u.entry as usize].sg[1]);
                end = self.dot_end(u.end, u.has_dot);
            }
        }
        self.emit(Rule::Decimal, i, end, false);
        Some(end)
    }

    /// "2020–2022 гг." -> "две тысячи двадцатом – две тысячи двадцать втором годах".
    pub(crate) fn try_year_range(&mut self, i: usize) -> Option<usize> {
        let b = self.b;
        let text = self.text;
        if prev_char(text, i).is_some_and(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '/')) {
            return None;
        }
        let e1 = digit_run(b, i);
        if e1 - i != 4 {
            return None;
        }
        // the dash may have a space on either side: "1738 -1741", "2001 —2003", "1824 — 1910"
        let mut p = e1 + sep_len_at(b, e1);
        let dash = char_at(text, p).filter(|&c| is_dash(c))?;
        p += dash.len_utf8();
        p += sep_len_at(b, p);
        let s2 = p;
        let e2 = digit_run(b, s2);
        let y1: u64 = text[i..e1].parse().ok()?;
        let y2: u64 = match e2 - s2 {
            4 => text[s2..e2].parse().ok()?,
            // "1997 -98": the short second year takes the century of the first
            2 => y1 / 100 * 100 + text[s2..e2].parse::<u64>().ok()?,
            _ => return None,
        };
        if !(1000..=2999).contains(&y1) || !(1000..=2999).contains(&y2) || y1 >= y2 || y2 - y1 >= 100 {
            return None;
        }
        // a longer chain "2001-2003-2005" or a decimal is not a range
        if matches!(b.get(e2), Some(b'-') | Some(b'.') | Some(b',')) && b.get(e2 + 1).is_some_and(|c| c.is_ascii_digit()) {
            return None;
        }
        // marker: "гг." or a plural form of "год" (optional)
        let lex = self.lex;
        let year = &lex.nouns[lex.year as usize];
        let mut is_abbr = false;
        let mut mask = FormMask::default();
        let mut we = e2;
        let mut marker = false;
        if let Some((s, e)) = next_word_span(text, e2) {
            lowercase_into(&mut self.lower, &text[s..e]);
            if self.lower == "гг" {
                is_abbr = true;
                marker = true;
                we = e;
            } else if let Some(fi) = lex.forms.get(self.lower.as_str()) {
                if lex.nouns[fi.entry as usize].lemma == "год" && fi.mask.has_plural() && !fi.mask.has_singular() {
                    mask = fi.mask;
                    marker = true;
                }
            }
        }
        // "2000-2005 руб." is a range of amounts, not of years
        if !marker && self.right_unit(e2, false).is_some() {
            return None;
        }
        let gov = self.governor(i);
        let case = if is_abbr {
            year_abbr_case(gov)
        } else if marker {
            ordinal_case(gov, mask)
        } else if gov.is_some() {
            year_abbr_case(gov)
        } else {
            Case::Nom
        };
        self.tmp.clear();
        if marker || gov.is_some() {
            numerals::ordinal(&mut self.tmp, y1, case, Gender::M, false, numerals::YEAR_OMIT_ONE);
            self.tmp.push_str(" — ");
            numerals::ordinal(&mut self.tmp, y2, case, Gender::M, false, numerals::YEAR_OMIT_ONE);
        } else {
            // "1914-1918": plain numbers
            numerals::cardinal(&mut self.tmp, y1, Case::Nom, Gender::M, numerals::YEAR_OMIT_ONE);
            self.tmp.push_str(" — ");
            numerals::cardinal(&mut self.tmp, y2, Case::Nom, Gender::M, numerals::YEAR_OMIT_ONE);
        }
        let end = if is_abbr {
            self.tmp.push(' ');
            // "годов" rather than the counting form "лет"
            self.tmp.push_str(if case == Case::Gen { "годов" } else { year.pl[case.idx()] });
            self.dot_end(we, b.get(we) == Some(&b'.'))
        } else {
            e2
        };
        self.emit(Rule::Year, i, end, false);
        Some(end)
    }

    /// Is there "по|до|и <year> год(а)|г." right after `p` ("с 2020 по 2022 год")?
    pub(crate) fn year_chain_after(&mut self, p: usize) -> bool {
        let text = self.text;
        let b = self.b;
        let Some((s, e)) = next_word_span(text, p) else { return false };
        lowercase_into(&mut self.lower, &text[s..e]);
        if !matches!(self.lower.as_str(), "по" | "до" | "и") {
            return false;
        }
        let q = e + sep_len_at(b, e);
        let qe = digit_run(b, q);
        if qe - q != 4 {
            return false;
        }
        let Some((s2, e2)) = next_word_span(text, qe) else { return false };
        lowercase_into(&mut self.lower, &text[s2..e2]);
        if matches!(self.lower.as_str(), "г" | "гг") {
            return true;
        }
        let lex = self.lex;
        lex.forms.get(self.lower.as_str()).is_some_and(|fi| lex.nouns[fi.entry as usize].lemma == "год")
    }

    /// Roman numerals: "XXI век", "XIX–XX вв.", "глава IV".
    pub(crate) fn try_roman(&mut self, i: usize) -> Option<usize> {
        let text = self.text;
        let lex = self.lex;
        let omit = self.opts.omit_one_thousand;
        let (v1, e1) = scan_roman(text, i)?;
        // a lone Cyrillic "С" or "М" is the preposition or a letter, not a numeral
        if matches!(&text[i..e1], "С" | "М") {
            return None;
        }
        let mut vals = [v1, 0];
        let mut nv = 1;
        let mut end = e1;
        let mut dash = "";
        if let Some(c) = char_at(text, e1).filter(|&c| is_dash(c)) {
            let s2 = e1 + c.len_utf8();
            if let Some((v2, e2)) = scan_roman(text, s2) {
                vals[1] = v2;
                nv = 2;
                dash = &text[e1..s2];
                end = e2;
            }
        }
        let gov = self.governor(i);

        // century: "XXI век", "в XX в.", "XIX–XX вв."
        let marker = self.century_marker(end);
        if let Some(m) = marker {
            let unit_lemma = if matches!(m, Marker::Abbr { quarter: true, .. }) { "квартал" } else { "век" };
            let vek = &lex.nouns[lex.forms.get(unit_lemma)?.entry as usize];
            let (case, stop) = match &m {
                Marker::Abbr { end: me, .. } => (year_abbr_case(gov), *me),
                // "XX века": the form is genitive singular (not the nominative plural): prefer the singular reading
                Marker::Word { mask, end: me } => (ordinal_case(gov, if mask.has_singular() { sg_mask(*mask) } else { *mask }), *me),
            };
            self.tmp.clear();
            numerals::ordinal(&mut self.tmp, vals[0] as u64, case, Gender::M, false, omit);
            if nv == 2 {
                self.tmp.push_str(dash);
                numerals::ordinal(&mut self.tmp, vals[1] as u64, case, Gender::M, false, omit);
            }
            let stop = match m {
                Marker::Abbr { plural, .. } => {
                    self.tmp.push(' ');
                    let plural = plural || nv == 2;
                    self.tmp.push_str(if plural { vek.pl[case.idx()] } else { vek.sg[case.idx()] });
                    stop
                }
                Marker::Word { .. } => end,
            };
            self.emit(Rule::Ordinal, i, stop, false);
            return Some(stop);
        }

        // "X-го съезда", "XX-й"
        if nv == 1 {
            if let Some(stop) = self.roman_with_suffix(i, v1, e1, gov) {
                return Some(stop);
            }
        }
        // "XX съезд", "IV–VI главах", "I или II квартале", "XII книге"
        if let Some(stop) = self.roman_before_noun(i, &vals[..nv], dash, end, gov) {
            return Some(stop);
        }
        if nv != 1 {
            return None;
        }
        // "Прошло XX лет" counts
        if next_word_span(text, e1).is_some_and(|(s, e)| matches!(&text[s..e], "лет" | "раз" | "человек")) {
            self.tmp.clear();
            numerals::cardinal(&mut self.tmp, v1 as u64, resolve_case(gov, FormMask::default()), Gender::M, omit);
            self.emit(Rule::Cardinal, i, e1, false);
            return Some(e1);
        }
        let (s, e) = prev_word_span(text, i, false).or_else(|| prev_word_span(text, i, true))?;
        lowercase_into(&mut self.lower, &text[s..e]);
        // "Петра I", "Людовик XIV", "Екатерине II": an ordinal agreeing with the monarch's name
        if let Some((gender, case)) = monarch_case(&self.lower) {
            if text[s..].chars().next().is_some_and(is_cyr_upper) && v1 <= 30 {
                self.tmp.clear();
                numerals::ordinal(&mut self.tmp, v1 as u64, case, gender, false, omit);
                self.emit(Rule::Ordinal, i, e1, false);
                return Some(e1);
            }
        }
        // "Т. II", "Гл. VIII", "кн. IV": a reference abbreviation names the noun
        let doc = lex.addr.get(self.lower.as_str()).and_then(|entries| entries.iter().find(|e| e.flags & A_DOC != 0));
        if let Some(entry) = doc {
            if let Some(fi) = lex.forms.get(entry.forms[0]) {
                let gender = lex.nouns[fi.entry as usize].gender;
                let case = self.governor(s).map_or(Case::Nom, |g| g.addr);
                self.tmp.clear();
                numerals::ordinal(&mut self.tmp, v1 as u64, case, gender, false, omit);
                self.emit(Rule::Ordinal, i, e1, false);
                return Some(e1);
            }
        }
        let (s, e) = prev_word_span(text, i, false)?;
        lowercase_into(&mut self.lower, &text[s..e]);
        // after a noun like "глава", "том", "раздел": "глава IV" -> "глава четвёртая"
        if let Some(fi) = lex.forms.get(self.lower.as_str()) {
            let noun = &lex.nouns[fi.entry as usize];
            if noun.cat == Cat::OrdPre {
                let case = ordinal_case(None, sg_mask(fi.mask));
                self.tmp.clear();
                numerals::ordinal(&mut self.tmp, v1 as u64, case, noun.gender, false, omit);
                self.emit(Rule::Ordinal, i, e1, false);
                return Some(e1);
            }
        }
        // a street named after a monarch: "ул. Петра I" -> "улица Петра первого"
        if v1 <= 20 && text[s..].chars().next().is_some_and(is_cyr_upper) {
            if let Some((s2, e2)) = prev_word_span(text, s, true) {
                lowercase_into(&mut self.lower, &text[s2..e2]);
                if lex.addr.contains_key(self.lower.as_str()) || lex.addr_heads.contains_key(self.lower.as_str()) {
                    self.tmp.clear();
                    numerals::ordinal(&mut self.tmp, v1 as u64, Case::Gen, Gender::M, false, omit);
                    self.emit(Rule::Ordinal, i, e1, false);
                    return Some(e1);
                }
            }
        }
        None
    }

    /// "X-го", "XX-й": the written ending decides the form.
    fn roman_with_suffix(&mut self, i: usize, value: u32, end: usize, gov: Option<&'static Prep>) -> Option<usize> {
        let text = self.text;
        if self.b.get(end) != Some(&b'-') {
            return None;
        }
        let ss = end + 1;
        let se = ss + text[ss..].find(|c: char| !matches!(c, 'а'..='я' | 'ё')).unwrap_or(text.len() - ss);
        let suffix = &text[ss..se];
        if suffix.is_empty() || suffix.chars().count() > 3 {
            return None;
        }
        let noun = self.right_noun(se, Quant::One);
        let (case, gender, plural) = decode_ord_suffix(suffix, gov, noun.entry.map(|_| noun.gender), false)?;
        self.tmp.clear();
        numerals::ordinal(&mut self.tmp, value as u64, case, gender, plural, self.opts.omit_one_thousand);
        self.emit(Rule::Ordinal, i, se, false);
        Some(se)
    }

    /// A Roman numeral in front of an event or a book part ("XX съезд", "IV конференции") is an ordinal agreeing with it.
    fn roman_before_noun(&mut self, i: usize, vals: &[u32], dash: &str, end: usize, gov: Option<&'static Prep>) -> Option<usize> {
        let text = self.text;
        let b = self.b;
        // "Часть XX съезд ...": a part word right before the numeral owns it ("часть двадцатая")
        if let Some((s, e)) = prev_word_span(text, i, false) {
            lowercase_into(&mut self.lower, &text[s..e]);
            if self
                .lex
                .forms
                .get(self.lower.as_str())
                .is_some_and(|fi| matches!(self.lex.nouns[fi.entry as usize].lemma, "часть" | "глава" | "том" | "раздел"))
            {
                return None;
            }
        }
        // "I или II квартале": the noun stands after the second numeral
        let mut look = end;
        if let Some((s, e)) = next_word_span(text, end) {
            if matches!(&text[s..e], "и" | "или") {
                let q = e + sep_len_at(b, e);
                if let Some((_, e2)) = scan_roman(text, q) {
                    look = e2;
                }
            }
        }
        let noun = self.right_noun(look, Quant::One);
        let entry = &self.lex.nouns[noun.entry? as usize];
        if !ROMAN_BEFORE.contains(&entry.lemma) {
            return None;
        }
        let case = ordinal_case(gov, if noun.mask.has_singular() { sg_mask(noun.mask) } else { noun.mask });
        let omit = self.opts.omit_one_thousand;
        self.tmp.clear();
        numerals::ordinal(&mut self.tmp, vals[0] as u64, case, entry.gender, false, omit);
        if vals.len() == 2 {
            self.tmp.push_str(dash);
            numerals::ordinal(&mut self.tmp, vals[1] as u64, case, entry.gender, false, omit);
        }
        self.emit(Rule::Ordinal, i, end, false);
        Some(end)
    }

    fn century_marker(&mut self, end: usize) -> Option<Marker> {
        let text = self.text;
        let b = self.b;
        let lex = self.lex;
        let (s, e) = next_word_span(text, end)?;
        lowercase_into(&mut self.lower, &text[s..e]);
        let has_dot = b.get(e) == Some(&b'.');
        match self.lower.as_str() {
            "вв" => return Some(Marker::Abbr { plural: true, quarter: false, end: self.dot_end(e, has_dot) }),
            "в" if has_dot => return Some(Marker::Abbr { plural: false, quarter: false, end: self.dot_end(e, true) }),
            "кв" if has_dot => return Some(Marker::Abbr { plural: false, quarter: true, end: self.dot_end(e, true) }),
            _ => {}
        }
        let fi = lex.forms.get(self.lower.as_str())?;
        if matches!(lex.nouns[fi.entry as usize].lemma, "век" | "квартал") {
            return Some(Marker::Word { mask: fi.mask, end: e });
        }
        None
    }
}

/// Nouns that take a Roman ordinal in front of them.
const ROMAN_BEFORE: [&str; 17] = [
    "съезд",
    "конференция",
    "конгресс",
    "олимпиада",
    "пятилетка",
    "армия",
    "дивизия",
    "книга",
    "глава",
    "том",
    "часть",
    "раздел",
    "этап",
    "квартал",
    "век",
    "степень",
    "созыв",
];

/// (stem, gender) of monarch names that are followed by a Roman ordinal.
const MONARCHS: [(&str, Gender); 23] = [
    ("пётр", Gender::M),
    ("петр", Gender::M),
    ("людовик", Gender::M),
    ("карл", Gender::M),
    ("никола", Gender::M),
    ("александр", Gender::M),
    ("павел", Gender::M),
    ("павл", Gender::M),
    ("иоанн", Gender::M),
    ("иван", Gender::M),
    ("генрих", Gender::M),
    ("фридрих", Gender::M),
    ("вильгельм", Gender::M),
    ("георг", Gender::M),
    ("эдуард", Gender::M),
    ("ричард", Gender::M),
    ("филипп", Gender::M),
    ("франц", Gender::M),
    ("наполеон", Gender::M),
    ("васили", Gender::M),
    ("фёдор", Gender::M),
    ("екатерин", Gender::F),
    ("елизавет", Gender::F),
];

/// The case of a monarch name by its ending (`name` is lower case).
fn monarch_case(name: &str) -> Option<(Gender, Case)> {
    for (stem, gender) in MONARCHS {
        let Some(ending) = name.strip_prefix(stem) else { continue };
        let case = match (gender, ending) {
            (Gender::M, "" | "й" | "ий") => Case::Nom,
            (Gender::M, "а" | "я" | "ия") => Case::Gen,
            (Gender::M, "у" | "ю" | "ию") => Case::Dat,
            (Gender::M, "ом" | "ем" | "ём" | "ием") => Case::Ins,
            (Gender::M, "е" | "ии") => Case::Prep,
            (Gender::F, "а") => Case::Nom,
            (Gender::F, "ы") => Case::Gen,
            (Gender::F, "е") => Case::Dat,
            (Gender::F, "у") => Case::Acc,
            (Gender::F, "ой") => Case::Ins,
            _ => continue,
        };
        return Some((gender, case));
    }
    None
}
