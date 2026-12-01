//! Latin script: known words and brands, spelled acronyms, e-mail addresses and URLs.

use crate::engine::{Engine, Rule};
use crate::lexicon::Lexicon;
use crate::numerals;
use crate::text::*;

const TLDS: &[&str] =
    &["ru", "com", "org", "net", "su", "info", "biz", "io", "me", "by", "kz", "ua", "edu", "gov", "tv", "online", "site", "store", "tech"];

fn is_url_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-' | b'+' | b'%' | b'@' | b':' | b'/' | b'?' | b'=' | b'&' | b'#' | b'~')
}

/// Rough practical transliteration of a lowercase ASCII word into Cyrillic.
pub(crate) fn translit(out: &mut String, w: &str) {
    const DI: [(&str, &str); 23] = [
        ("tion", "шн"),
        ("igh", "ай"),
        ("ai", "ай"),
        ("th", "т"),
        ("wh", "в"),
        ("ea", "и"),
        ("ow", "оу"),
        ("shch", "щ"),
        ("sch", "щ"),
        ("zh", "ж"),
        ("kh", "х"),
        ("ts", "ц"),
        ("ch", "ч"),
        ("sh", "ш"),
        ("yu", "ю"),
        ("ya", "я"),
        ("yo", "ё"),
        ("ye", "е"),
        ("ck", "к"),
        ("ph", "ф"),
        ("qu", "кв"),
        ("oo", "у"),
        ("ee", "и"),
    ];
    let b = w.as_bytes();
    // a final "e" after a consonant is silent in English ("code", "mobile")
    let silent_e = b.len() > 3 && b[b.len() - 1] == b'e' && !matches!(b[b.len() - 2], b'a' | b'e' | b'i' | b'o' | b'u' | b'y');
    let n = if silent_e { b.len() - 1 } else { b.len() };
    let mut i = 0;
    'outer: while i < n {
        for (k, v) in DI {
            if w[i..].starts_with(k) {
                out.push_str(v);
                i += k.len();
                continue 'outer;
            }
        }
        let c = b[i] as char;
        let next = b.get(i + 1).map(|&x| x as char);
        let prev_vowel = i > 0 && matches!(b[i - 1], b'a' | b'e' | b'i' | b'o' | b'u' | b'y');
        out.push_str(match c {
            'a' => "а",
            'b' => "б",
            'c' => {
                if matches!(next, Some('e' | 'i' | 'y')) {
                    "с"
                } else {
                    "к"
                }
            }
            'd' => "д",
            'e' => {
                if i == 0 {
                    "э"
                } else {
                    "е"
                }
            }
            'f' => "ф",
            'g' => "г",
            'h' => "х",
            'i' => "и",
            'j' => "дж",
            'k' => "к",
            'l' => "л",
            'm' => "м",
            'n' => "н",
            'o' => "о",
            'p' => "п",
            'q' => "к",
            'r' => "р",
            's' => "с",
            't' => "т",
            'u' => "у",
            'v' => "в",
            'w' => "в",
            'x' => "кс",
            'y' => {
                if prev_vowel {
                    "й"
                } else {
                    "и"
                }
            }
            'z' => "з",
            _ => "",
        });
        i += 1;
    }
}

fn push_seg(out: &mut String, s: &str) {
    if !out.is_empty() {
        out.push(' ');
    }
    out.push_str(s);
}

/// Reading of one run of letters inside an address: dictionary word, spelled if it has no vowels, else transliterated.
fn read_label(out: &mut String, lex: &Lexicon, run: &str) {
    let lower = run.to_ascii_lowercase();
    if let Some(r) = lex.latin.get(lower.as_str()) {
        push_seg(out, r);
        return;
    }
    let has_vowel = lower.bytes().any(|c| matches!(c, b'a' | b'e' | b'i' | b'o' | b'u' | b'y'));
    if !has_vowel && lower.len() <= 4 {
        for c in lower.chars() {
            push_seg(out, latin_letter_name_en(c).unwrap_or(""));
        }
    } else {
        let mut t = String::new();
        translit(&mut t, &lower);
        push_seg(out, &t);
    }
}

fn read_url(out: &mut String, lex: &Lexicon, token: &str) {
    let mut rest = token;
    if let Some(p) = rest.find("://") {
        rest = &rest[p + 3..];
    }
    let b = rest.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_alphabetic() {
            let s = i;
            while i < b.len() && b[i].is_ascii_alphabetic() {
                i += 1;
            }
            read_label(out, lex, &rest[s..i]);
        } else if c.is_ascii_digit() {
            let s = i;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
            let mut d = String::new();
            numerals::spell_digits(&mut d, &rest[s..i]);
            push_seg(out, &d);
        } else {
            push_seg(
                out,
                match c {
                    b'.' => "точка",
                    b'@' => "собака",
                    b'/' => "слэш",
                    b'-' => "дефис",
                    b'_' => "нижнее подчёркивание",
                    b':' => "двоеточие",
                    b'?' => "вопросительный знак",
                    b'=' => "равно",
                    b'&' => "амперсанд",
                    b'#' => "решётка",
                    b'~' => "тильда",
                    b'+' => "плюс",
                    b'%' => "процент",
                    _ => "",
                },
            );
            i += 1;
        }
    }
}

/// Is `token` an e-mail address, a URL or a bare domain?
fn is_address(token: &str) -> bool {
    let lower = token.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("ftp://") || lower.starts_with("www.") {
        return lower.len() > 6;
    }
    let host_ok = |host: &str| -> bool {
        let host = host.split(['/', '?', '#', ':']).next().unwrap_or("");
        let labels: Vec<&str> = host.split('.').collect();
        labels.len() >= 2
            && labels.iter().all(|l| !l.is_empty() && l.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'))
            && TLDS.contains(labels.last().unwrap())
    };
    if let Some((local, host)) = lower.split_once('@') {
        return !local.is_empty() && !host.contains('@') && host_ok(host);
    }
    host_ok(&lower)
}

impl<'t> Engine<'t> {
    /// Called at the start of an ASCII letter.
    pub(crate) fn rule_latin(&mut self, i: usize) -> Option<usize> {
        if prev_char(self.text, i).is_some_and(|c| c.is_alphanumeric()) {
            return None;
        }
        // a Windows path "C:\data\report_2025.txt" is left exactly as written
        if self.b.get(i + 1) == Some(&b':') && self.b.get(i + 2) == Some(&b'\\') {
            let end = self.text[i..].find(char::is_whitespace).map_or(self.text.len(), |n| i + n);
            return Some(end);
        }
        if let Some(e) = self.try_iban(i) {
            return Some(e);
        }
        if let Some(e) = self.try_url(i) {
            return Some(e);
        }
        self.try_latin_word(i)
    }

    /// "RU02 0445 2560 ...", "RU0204452560...": country letters, the check digits and groups of four digits.
    fn try_iban(&mut self, i: usize) -> Option<usize> {
        let b = self.b;
        let n = b.len();
        if !(b.get(i).is_some_and(u8::is_ascii_uppercase) && b.get(i + 1).is_some_and(u8::is_ascii_uppercase)) {
            return None;
        }
        if !(b.get(i + 2).is_some_and(u8::is_ascii_digit) && b.get(i + 3).is_some_and(u8::is_ascii_digit)) {
            return None;
        }
        let mut digits = [0u8; 40];
        let mut nd = 0;
        let mut p = i + 2;
        loop {
            let gs = p;
            while p < n && b[p].is_ascii_digit() {
                if nd == digits.len() {
                    return None;
                }
                digits[nd] = b[p];
                nd += 1;
                p += 1;
            }
            if p == gs {
                break;
            }
            if b.get(p) == Some(&b' ') && b.get(p + 1).is_some_and(|c| c.is_ascii_digit()) {
                p += 1;
            } else {
                break;
            }
        }
        if !(13..=32).contains(&nd) || char_at(self.text, p).is_some_and(is_letter) {
            return None;
        }
        let ds = std::str::from_utf8(&digits[..nd]).ok()?;
        self.tmp.clear();
        for (k, c) in self.text[i..i + 2].chars().enumerate() {
            if k > 0 {
                self.tmp.push(' ');
            }
            self.tmp.push_str(latin_letter_name_en(c).unwrap_or(""));
        }
        self.tmp.push(' ');
        numerals::spell_digits(&mut self.tmp, &ds[..2]);
        for chunk in ds.as_bytes()[2..].chunks(4) {
            self.tmp.push_str(", ");
            numerals::spell_digits(&mut self.tmp, std::str::from_utf8(chunk).ok()?);
        }
        self.emit(Rule::Cardinal, i, p, true);
        Some(p)
    }

    fn try_url(&mut self, i: usize) -> Option<usize> {
        let b = self.b;
        let mut j = i;
        while j < b.len() && is_url_char(b[j]) {
            j += 1;
        }
        // trailing sentence punctuation is not part of the address
        while j > i && matches!(b[j - 1], b'.' | b',' | b';' | b':' | b'!' | b'?' | b'-' | b'_') {
            j -= 1;
        }
        let token = &self.text[i..j];
        if !token.contains(['.', '@']) || !is_address(token) {
            return None;
        }
        self.tmp.clear();
        read_url(&mut self.tmp, self.lex, token);
        self.emit(Rule::Url, i, j, true);
        Some(j)
    }

    fn try_latin_word(&mut self, i: usize) -> Option<usize> {
        let text = self.text;
        let b = self.b;
        let mut we = i;
        while we < b.len() {
            let inner_hyphen = b[we] == b'-' && we > i && b.get(we + 1).is_some_and(|c| c.is_ascii_alphabetic());
            if b[we].is_ascii_alphabetic() || inner_hyphen {
                we += 1;
            } else {
                break;
            }
        }
        let word = &text[i..we];
        if word.len() < 2 {
            return None;
        }
        let lex = self.lex;
        self.lower.clear();
        self.lower.push_str(&word.to_ascii_lowercase());
        let all_upper = !word.bytes().any(|c| c.is_ascii_lowercase());
        let mut uncertain = false;
        self.tmp.clear();
        if let Some(r) = lex.latin.get(self.lower.as_str()) {
            self.tmp.push_str(r);
            if word.as_bytes()[0].is_ascii_uppercase() && !all_upper {
                capitalize_first(&mut self.tmp, 0);
            }
        } else if all_upper && word.len() <= 5 && !word.contains('-') {
            for (k, c) in word.chars().enumerate() {
                if k > 0 {
                    self.tmp.push(' ');
                }
                self.tmp.push_str(latin_letter_name_en(c).unwrap_or(""));
            }
        } else if self.opts.translit_latin {
            let mut t = String::new();
            for (k, part) in self.lower.split('-').enumerate() {
                if k > 0 {
                    t.push('-');
                }
                translit(&mut t, part);
            }
            self.tmp.push_str(&t);
            if word.as_bytes()[0].is_ascii_uppercase() {
                capitalize_first(&mut self.tmp, 0);
            }
            uncertain = true;
        } else {
            return None;
        }
        self.emit(Rule::Latin, i, we, uncertain);
        Some(we)
    }
}
