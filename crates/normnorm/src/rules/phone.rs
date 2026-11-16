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
        let digit_next = self.b.get(i + 1).is_some_and(|c| c.is_ascii_digit());
        let alnum_prev = prev_char(self.text, i).is_some_and(|c| c.is_alphanumeric());
        if digit_next && !alnum_prev {
            self.tmp.clear();
            self.tmp.push_str("плюс");
            self.emit(Rule::Symbol, i, i + 1, false);
            return Some(i + 1);
        }
        None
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
            let local = !plus && only_hyphens && matches!(lens.as_slice(), [2, 2, 2] | [3, 2, 2] | [1, 2, 2]);
            if !local {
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
