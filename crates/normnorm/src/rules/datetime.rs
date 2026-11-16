//! Numeric dates (31.12.2026, 2026-12-31) and times (15:30).

use crate::engine::{Engine, Rule, resolve_case};
use crate::grammar::{Case, FormMask, Gender};
use crate::numerals::{self, quant};
use crate::text::*;

fn digit_run(b: &[u8], p: usize) -> usize {
    let mut q = p;
    while q < b.len() && b[q].is_ascii_digit() {
        q += 1;
    }
    q
}

fn parse(text: &str, s: usize, e: usize) -> u32 {
    text[s..e].parse().unwrap_or(0)
}

impl<'t> Engine<'t> {
    pub(crate) fn try_date(&mut self, i: usize) -> Option<usize> {
        let b = self.b;
        let text = self.text;
        if let Some(c) = prev_char(text, i) {
            // "до15.12.2026": digits glued to a preposition are fine
            if (c.is_alphanumeric() && !(is_cyr(c) && self.glued_to_prep(i))) || matches!(c, '.' | '-' | '/') {
                return None;
            }
        }
        let e1 = digit_run(b, i);
        let (day, month, year, end): (u32, u32, Option<u32>, usize) = if e1 - i <= 2 && b.get(e1) == Some(&b'.') {
            let m_end = digit_run(b, e1 + 1);
            if !(1..=2).contains(&(m_end - e1 - 1)) {
                return None;
            }
            if b.get(m_end) == Some(&b'.') && b.get(m_end + 1).is_some_and(|c| c.is_ascii_digit()) {
                // D.M.Y
                let y_end = digit_run(b, m_end + 1);
                let ylen = y_end - m_end - 1;
                if ylen != 4 && ylen != 2 {
                    return None;
                }
                let mut y = parse(text, m_end + 1, y_end);
                if ylen == 2 {
                    y += if y < 70 { 2000 } else { 1900 };
                }
                (parse(text, i, e1), parse(text, e1 + 1, m_end), Some(y), y_end)
            } else {
                // D.M without a year: right after a date preposition ("с 01.03 по 15.03")
                // or before a time phrase ("18.12 с 10:00 до 16:00")
                let by_gov = self
                    .governor(i)
                    .is_some_and(|g| matches!(g.word, "до" | "с" | "со" | "от" | "после" | "к" | "ко" | "по" | "на" | "перед"));
                if !by_gov && !self.time_phrase_after(m_end) {
                    return None;
                }
                // "до 3.5 кг" / "от 2.5 до 3" are decimals: a date needs a two-digit month and no unit
                if m_end - e1 - 1 != 2 || self.right_unit(m_end, false).is_some() {
                    return None;
                }
                (parse(text, i, e1), parse(text, e1 + 1, m_end), None, m_end)
            }
        } else if e1 - i == 4 && b.get(e1) == Some(&b'-') {
            // ISO: Y-M-D
            let m_end = digit_run(b, e1 + 1);
            if m_end - e1 - 1 != 2 || b.get(m_end) != Some(&b'-') {
                return None;
            }
            let d_end = digit_run(b, m_end + 1);
            if d_end - m_end - 1 != 2 {
                return None;
            }
            (parse(text, m_end + 1, d_end), parse(text, e1 + 1, m_end), Some(parse(text, i, e1)), d_end)
        } else {
            return None;
        };
        if matches!(b.get(end), Some(b'.') | Some(b'-')) && b.get(end + 1).is_some_and(|c| c.is_ascii_digit()) {
            return None;
        }
        if !(1..=31).contains(&day) || !(1..=12).contains(&month) {
            return None;
        }
        if day > days_in_month(month as u8, year.unwrap_or(2000)) as u32 {
            if self.opts.strict_dates {
                return None;
            }
            self.warn(i, end, format!("non-existent date {}", &text[i..end]));
        }
        let gov = self.governor(i);
        let case = resolve_case(gov, FormMask::default());
        let omit = self.opts.omit_one_thousand;
        self.tmp.clear();
        numerals::ordinal(&mut self.tmp, day as u64, case, Gender::N, false, omit);
        self.tmp.push(' ');
        self.tmp.push_str(MONTHS_GEN[month as usize - 1]);
        let mut e = end;
        if let Some(year) = year {
            self.tmp.push(' ');
            numerals::ordinal(&mut self.tmp, year as u64, Case::Gen, Gender::M, false, omit);
            self.tmp.push_str(" года");
            // swallow a following "г." / "года"
            if let Some((s, we)) = next_word_span(text, end) {
                lowercase_into(&mut self.lower, &text[s..we]);
                match self.lower.as_str() {
                    "г" => e = self.dot_end(we, b.get(we) == Some(&b'.')),
                    "года" => e = we,
                    _ => {}
                }
            }
        }
        self.emit(Rule::Date, i, e, false);
        Some(e)
    }

    /// Is there "с|в|до|после|около <h>:<mm>" right after `p`?
    fn time_phrase_after(&mut self, p: usize) -> bool {
        let text = self.text;
        let b = self.b;
        let Some((s, e)) = next_word_span(text, p) else { return false };
        lowercase_into(&mut self.lower, &text[s..e]);
        if !matches!(self.lower.as_str(), "с" | "в" | "до" | "после" | "около") {
            return false;
        }
        let q = e + sep_len_at(b, e);
        let de = digit_run(b, q);
        de > q && de - q <= 2 && matches!(b.get(de), Some(b':') | Some(b'.'))
    }

    /// "15:30" -> "пятнадцать тридцать", "15:00" -> "пятнадцать часов".
    pub(crate) fn try_time(&mut self, i: usize) -> Option<usize> {
        let b = self.b;
        let text = self.text;
        if let Some(c) = prev_char(text, i) {
            if (c.is_alphanumeric() && !(is_cyr(c) && self.glued_to_prep(i))) || matches!(c, ':' | '.' | ',') {
                return None;
            }
        }
        let e1 = digit_run(b, i);
        if !(1..=2).contains(&(e1 - i)) {
            return None;
        }
        let gov = self.governor(i);
        match b.get(e1) {
            Some(b':') => {}
            // "с 9.00 до 18.00": a dot as the separator, only right after a time preposition
            Some(b'.')
                if gov.is_some_and(|p| matches!(p.word, "в" | "с" | "со" | "до" | "к" | "ко" | "около" | "после" | "от" | "по" | "на")) =>
                {}
            _ => return None,
        }
        let e2 = digit_run(b, e1 + 1);
        if e2 - e1 - 1 != 2 {
            return None;
        }
        if matches!(b.get(e2), Some(b':') | Some(b'.') | Some(b',')) && b.get(e2 + 1).is_some_and(|c| c.is_ascii_digit()) {
            return None;
        }
        let h = parse(text, i, e1);
        let m = parse(text, e1 + 1, e2);
        if h > 24 || m > 59 {
            return None;
        }
        let case = resolve_case(gov, FormMask::default());
        let omit = self.opts.omit_one_thousand;
        self.tmp.clear();
        numerals::cardinal(&mut self.tmp, h as u64, case, Gender::M, omit);
        self.tmp.push(' ');
        if m == 0 {
            let hour = self.lex.forms.get("часов").map(|f| &self.lex.nouns[f.entry as usize])?;
            self.tmp.push_str(hour.count_form(quant(h as u64), case));
        } else {
            if m < 10 {
                self.tmp.push_str("ноль ");
            }
            numerals::cardinal(&mut self.tmp, m as u64, case, Gender::F, omit);
        }
        self.emit(Rule::Time, i, e2, false);
        Some(e2)
    }
}
