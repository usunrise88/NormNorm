//! Phone numbers and the "+" sign.

use crate::engine::{Engine, Rule};
use crate::grammar::{Case, Gender};
use crate::numerals;
use crate::text::*;

fn push_group(out: &mut String, digits: &str, sep: &str) {
    let zeros = digits.bytes().take_while(|&c| c == b'0').count();
    let mut first = out.is_empty() || out.ends_with(' ');
    let mut word_sep = |out: &mut String| {
        if !first {
            out.push(' ');
        }
        first = false;
    };
    for _ in 0..zeros {
        word_sep(out);
        out.push_str("ноль");
    }
    if zeros < digits.len() {
        word_sep(out);
        numerals::cardinal_digits(out, &digits[zeros..], Case::Nom, Gender::M, false);
    }
    out.push_str(sep);
}

impl<'t> Engine<'t> {
    pub(crate) fn rule_plus(&mut self, i: usize) -> Option<usize> {
        if let Some(e) = self.try_phone(i) {
            return Some(e);
        }
        let b = self.b;
        // arithmetic and "МСК+4": an operand (a digit or an upper-case letter) before, a digit after, the same spacing on both
        // sides: "1+1", "2 + 2", "МСК+4"
        let spaced_before = i > 0 && b[i - 1] == b' ';
        let spaced_after = b.get(i + 1) == Some(&b' ');
        let k = if spaced_before { i - 1 } else { i };
        let q = if spaced_after { i + 2 } else { i + 1 };
        let operand_before =
            k > 0 && (b[k - 1].is_ascii_digit() || (!spaced_before && prev_char(self.text, i).is_some_and(|c| c.is_uppercase())));
        if spaced_before == spaced_after && operand_before && b.get(q).is_some_and(|c| c.is_ascii_digit()) {
            self.tmp.clear();
            self.tmp.push_str("плюс");
            self.emit(Rule::Symbol, i, i + 1, false);
            return Some(i + 1);
        }
        let digit_next = b.get(i + 1).is_some_and(|c| c.is_ascii_digit());
        let alnum_prev = prev_char(self.text, i).is_some_and(|c| c.is_alphanumeric());
        if digit_next && !alnum_prev {
            self.tmp.clear();
            self.tmp.push_str("плюс");
            self.emit(Rule::Symbol, i, i + 1, false);
            return Some(i + 1);
        }
        None
    }

    /// An equals sign between two operands: "1+1=3", "2 = 2" -> "равно".
    pub(crate) fn rule_equals(&mut self, i: usize) -> Option<usize> {
        let text = self.text;
        let b = self.b;
        let k = if i > 0 && b[i - 1] == b' ' { i - 1 } else { i };
        let q = if b.get(i + 1) == Some(&b' ') { i + 2 } else { i + 1 };
        let before = prev_char(text, k).is_some_and(|c| c.is_alphanumeric());
        let after = char_at(text, q).is_some_and(|c| c.is_alphanumeric());
        if before && after {
            self.tmp.clear();
            self.tmp.push_str("равно");
            self.emit(Rule::Symbol, i, i + 1, false);
            return Some(i + 1);
        }
        None
    }

    /// Is one of the three words before `i` a phone word ("тел.", "по номеру", "факс:")?
    fn phone_context(&mut self, i: usize) -> bool {
        let text = self.text;
        let mut pos = i;
        for _ in 0..3 {
            while let Some(c) = prev_char(text, pos) {
                if is_word_space(c) || matches!(c, '.' | ':' | ',' | '(' | ')' | '-' | '–' | '—') {
                    pos -= c.len_utf8();
                } else {
                    break;
                }
            }
            let Some((s, e)) = prev_word_span(text, pos, false) else { return false };
            lowercase_into(&mut self.lower, &text[s..e]);
            if matches!(
                self.lower.as_str(),
                "тел"
                    | "телефон"
                    | "телефону"
                    | "телефона"
                    | "телефоны"
                    | "номер"
                    | "номеру"
                    | "номера"
                    | "факс"
                    | "факсу"
                    | "звоните"
                    | "звонить"
                    | "позвоните"
                    | "звонок"
                    | "моб"
                    | "мобильный"
                    | "ватсап"
                    | "вайбер"
            ) {
                return true;
            }
            pos = s;
        }
        false
    }

    /// Account and card numbers written in groups ("40702 810 4 0000 0012345"): every group is spelled digit by digit.
    pub(crate) fn try_digit_groups(&mut self, i: usize) -> Option<usize> {
        let b = self.b;
        let n = b.len();
        if prev_char(self.text, i).is_some_and(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '/' | ',')) {
            return None;
        }
        let mut groups = [(0usize, 0usize); 12];
        let mut ng = 0;
        let mut p = i;
        loop {
            let gs = p;
            while p < n && b[p].is_ascii_digit() {
                p += 1;
            }
            if p == gs || p - gs > 20 || ng == groups.len() {
                break;
            }
            groups[ng] = (gs, p);
            ng += 1;
            if b.get(p) == Some(&b' ') && b.get(p + 1).is_some_and(|c| c.is_ascii_digit()) {
                p += 1;
            } else {
                break;
            }
        }
        let total: usize = groups[..ng].iter().map(|g| g.1 - g.0).sum();
        if ng < 3 || total < 15 || groups[0].1 - groups[0].0 < 3 {
            return None;
        }
        let end = groups[ng - 1].1;
        if matches!(b.get(end), Some(b'.') | Some(b',')) && b.get(end + 1).is_some_and(|c| c.is_ascii_digit()) {
            return None;
        }
        let text = self.text;
        self.tmp.clear();
        for (k, g) in groups[..ng].iter().enumerate() {
            if k > 0 {
                self.tmp.push_str(", ");
            }
            numerals::spell_digits(&mut self.tmp, &text[g.0..g.1]);
        }
        self.emit(Rule::Cardinal, i, end, true);
        Some(end)
    }

    /// "+7 (913) 123-45-67", "8-800-555-35-35", "23-04-21".
    pub(crate) fn try_phone(&mut self, i: usize) -> Option<usize> {
        let b = self.b;
        let n = b.len();
        if let Some(c) = prev_char(self.text, i) {
            if c.is_alphanumeric() || matches!(c, '.' | '-' | '/') {
                return None;
            }
        }
        let mut p = i;
        let plus = b[p] == b'+';
        if plus {
            p += 1;
        }
        let mut groups = [(0usize, 0usize); 8];
        let mut ng = 0;
        let mut only_hyphens = true;
        loop {
            let gs = p;
            while p < n && b[p].is_ascii_digit() {
                p += 1;
            }
            if p == gs || ng == groups.len() {
                break;
            }
            groups[ng] = (gs, p);
            ng += 1;
            let mut q = p;
            let mut plain_hyphen = false;
            if b.get(q) == Some(&b')') {
                q += 1;
            }
            match b.get(q) {
                Some(b' ') => q += 1,
                Some(b'-') => {
                    plain_hyphen = q == p;
                    q += 1;
                }
                _ => {}
            }
            if b.get(q) == Some(&b'(') {
                q += 1;
            }
            if q > p && q < n && b[q].is_ascii_digit() {
                if !plain_hyphen {
                    only_hyphens = false;
                }
                p = q;
            } else {
                break;
            }
        }
        if ng == 0 {
            return None;
        }
        let end = groups[ng - 1].1;
        // not a prefix of a longer hyphen/slash/decimal chain
        if matches!(b.get(end), Some(b'-') | Some(b'/')) && b.get(end + 1).is_some_and(|c| c.is_ascii_digit()) {
            return None;
        }
        let total: usize = groups[..ng].iter().map(|g| g.1 - g.0).sum();
        let sep = if self.opts.phone_pauses { ", " } else { " " };
        let text = self.text;
        self.tmp.clear();
        let is_full = total == 11 && {
            let first = b[groups[0].0];
            if plus { first == b'7' } else { first == b'7' || first == b'8' }
        };
        if is_full {
            let mut d = [0u8; 11];
            let mut k = 0;
            for g in &groups[..ng] {
                for &c in &b[g.0..g.1] {
                    d[k] = c;
                    k += 1;
                }
            }
            let ds = std::str::from_utf8(&d).ok()?;
            if plus {
                self.tmp.push_str("плюс ");
            }
            self.tmp.push_str(if d[0] == b'8' { "восемь" } else { "семь" });
            self.tmp.push_str(sep);
            // keep the author's grouping ("8 (3842) 36-60-60") when the country prefix stands
            // alone and no group is long; otherwise regroup as 3-3-2-2
            let source_grouping = ng >= 3 && groups[0].1 - groups[0].0 == 1 && groups[1..ng].iter().all(|g| g.1 - g.0 <= 4);
            if source_grouping {
                let text = self.text;
                for (k, g) in groups[1..ng].iter().enumerate() {
                    let s = &text[g.0..g.1];
                    let tail = if k + 2 < ng { sep } else { "" };
                    // long groups (city codes) are read in pieces: 3842 -> "38 42", 34522 -> "345 22"
                    match s.len() {
                        4 => {
                            push_group(&mut self.tmp, &s[..2], " ");
                            push_group(&mut self.tmp, &s[2..], tail);
                        }
                        5 => {
                            push_group(&mut self.tmp, &s[..3], " ");
                            push_group(&mut self.tmp, &s[3..], tail);
                        }
                        _ => push_group(&mut self.tmp, s, tail),
                    }
                }
            } else {
                push_group(&mut self.tmp, &ds[1..4], sep);
                push_group(&mut self.tmp, &ds[4..7], sep);
                push_group(&mut self.tmp, &ds[7..9], sep);
                push_group(&mut self.tmp, &ds[9..11], "");
            }
        } else {
            let lens: Vec<usize> = groups[..ng].iter().map(|g| g.1 - g.0).collect();
            // an international number with the "00" exit prefix: "007 495 123 45 67", "0049 30 123 45 67"
            let intl = !plus
                && ng >= 3
                && (3..=4).contains(&lens[0])
                && text[groups[0].0..].starts_with("00")
                && (10..=15).contains(&total)
                && lens[1..].iter().all(|&l| l <= 4);
            let local = !plus && only_hyphens && matches!(lens.as_slice(), [2, 2, 2] | [3, 2, 2] | [1, 2, 2]);
            // a bare "123-45-67" is only a phone number where the text says so ("тел.", "по номеру", "факс:")
            if !intl && !(local && self.phone_context(i)) {
                return None;
            }
            for (k, g) in groups[..ng].iter().enumerate() {
                push_group(&mut self.tmp, &text[g.0..g.1], if k + 1 < ng { sep } else { "" });
            }
        }
        self.emit(Rule::Phone, i, end, false);
        Some(end)
    }
}
