//! Rules that start at a Cyrillic word: address abbreviations, "т.д." family,
//! acronyms and ё restoration.

use crate::engine::{Engine, Rule, number_start_before, resolve_case};
use crate::grammar::{Case, FormMask};
use crate::lexicon::{A_CAP, A_DOC, A_DOT, A_LETTER, A_NUM, A_PREVCAP, AB_ADDR, AB_AFTER_I, AB_DOT, AB_EAT, Lexicon};
use crate::rules::misc::scan_roman;
use crate::text::*;

/// "см. стр. 5", "на стр. 12", "там же, стр. 3", "выше (стр. 5)": here "стр." is a page, not a building ("д. 3, стр. 1").
fn page_cue_before(head: &str) -> bool {
    let head = head.trim_end();
    if let Some(outer) = head.strip_suffix('(') {
        // "д. 3 (стр. 2)" is still a building
        return !outer.trim_end().ends_with(|c: char| c.is_ascii_digit());
    }
    // only the last words are looked at: lower-casing the whole head would make long texts quadratic
    let head = head.trim_end_matches([',', '.']);
    let mut words = head.rsplit(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty()).map(str::to_lowercase);
    match words.next().as_deref() {
        Some("см" | "смотри" | "смотрите" | "на") => true,
        Some("же") => words.next().as_deref() == Some("там"),
        _ => false,
    }
}

impl<'t> Engine<'t> {
    /// Tries all word rules for the word `text[ws..we]`; returns the new position if one fired.
    pub(crate) fn rule_word(&mut self, ws: usize, we: usize) -> Option<usize> {
        let text = self.text;
        let word = &text[ws..we];
        let first = word.chars().next()?;
        let nchars = word.chars().count();

        if nchars == 1 && matches!(first, 'т' | 'Т' | 'н' | 'Н') && self.b.get(we) == Some(&b'.') {
            if let Some(e) = self.try_phrase(ws, we) {
                return Some(e);
            }
        }
        if (2..=5).contains(&nchars) && self.b.get(we) == Some(&b'.') {
            if let Some(e) = self.try_month_abbr(ws, we) {
                return Some(e);
            }
        }
        if nchars == 2 {
            if let Some(e) = self.try_weekday(ws, we) {
                return Some(e);
            }
        }
        if (3..=8).contains(&nchars) && self.b.get(we) == Some(&b'.') {
            if let Some(e) = self.try_adj_abbr(ws, we) {
                return Some(e);
            }
        }
        if nchars <= 6 {
            if let Some(e) = self.try_abbr(ws, we, nchars) {
                return Some(e);
            }
        }
        if nchars <= 5 {
            if let Some(e) = self.try_addr(ws, we) {
                return Some(e);
            }
        }
        if nchars == 1 && is_cyr_upper(first) {
            if let Some(e) = self.try_initials(ws, we) {
                return Some(e);
            }
        }
        if self.opts.expand_acronyms && nchars >= 2 && is_cyr_upper(first) {
            if let Some(e) = self.try_acronym(ws, we) {
                return Some(e);
            }
        }
        if self.opts.restore_yo {
            return self.try_yo(ws, we);
        }
        None
    }

    /// Abbreviated adjectives agree with the word that follows (after ru-normalizr):
    /// "гос. учреждение" -> "государственное учреждение", "в гос. учреждении" -> "в государственном учреждении",
    /// "наградили гос. служащего" -> "государственного служащего".
    fn try_adj_abbr(&mut self, ws: usize, we: usize) -> Option<usize> {
        use crate::morph::{Slot, analyze_adj, inflect_adj};
        const ADJ_ABBR: &[(&str, &str)] = &[
            ("гос", "государственный"),
            ("офиц", "официальный"),
            ("междунар", "международный"),
            ("полит", "политический"),
            ("юрид", "юридический"),
            ("юридич", "юридический"),
            ("муниц", "муниципальный"),
            ("экон", "экономический"),
            ("федер", "федеральный"),
            ("нац", "национальный"),
            ("мед", "медицинский"),
            ("техн", "технический"),
            ("соц", "социальный"),
            ("коммун", "коммунальный"),
        ];
        let text = self.text;
        lowercase_into(&mut self.lower, &text[ws..we]);
        let lemma = ADJ_ABBR.iter().find(|(k, _)| *k == self.lower)?.1;
        let (ns, ne) = next_word_span(text, we + 1)?;
        let next = &text[ns..ne];
        if !next.chars().next().is_some_and(|c| c.is_lowercase()) {
            return None;
        }
        let nl = next.to_lowercase();
        // readings of the next word: an adjective/participle ("служащего") or a noun
        let gov = self.governor(ws);
        let mut readings: Vec<(Slot, Case, bool)> = Vec::new();
        let adj = analyze_adj(&nl);
        let strong_noun = crate::morph::analyze_noun(&nl).iter().any(|a| a.paradigm.prior >= 85);
        if !adj.is_empty() && (crate::check::distinct_adj(&nl) || !strong_noun) {
            readings.extend(adj.iter().map(|r| (r.slot, r.case, r.animate_acc == Some(true))));
            // "гос. часовой службы": an adjective agrees with the noun after it too
            if let Some((s2, e2)) = next_word_span(text, ne) {
                let w2 = text[s2..e2].to_lowercase();
                if text[s2..].chars().next().is_some_and(|c| c.is_lowercase()) && analyze_adj(&w2).is_empty() {
                    if let Some(nr) = crate::engine::noun_agreement_readings(&w2, gov) {
                        let both: Vec<(Slot, Case, bool)> =
                            readings.iter().copied().filter(|r| nr.iter().any(|n| n.0 == r.0 && n.1 == r.1)).collect();
                        if !both.is_empty() {
                            readings = both;
                        }
                    }
                }
            }
        } else {
            readings = crate::engine::noun_agreement_readings(&nl, gov)?;
        }
        let mut order: Vec<Case> = Vec::new();
        if let Some(p) = gov {
            order.push(p.primary);
            order.extend(p.alt);
        }
        order.extend([Case::Nom, Case::Acc, Case::Gen, Case::Dat, Case::Ins, Case::Prep]);
        // the first case (by preference) the next word can be in; its readings must agree on the slot
        let case = order.iter().copied().find(|&c| readings.iter().any(|r| r.1 == c))?;
        let slots: Vec<(Slot, bool)> = readings.iter().filter(|r| r.1 == case).map(|r| (r.0, r.2)).collect();
        if slots.iter().any(|s| s.0 != slots[0].0) {
            return None;
        }
        let (slot, anim) = slots[0];
        let form = inflect_adj(lemma, slot, case, anim)?;
        self.tmp.clear();
        self.tmp.push_str(&form);
        if text[ws..].chars().next().is_some_and(is_cyr_upper) {
            capitalize_first(&mut self.tmp, 0);
        }
        self.emit(Rule::Abbreviation, ws, we + 1, false);
        Some(we + 1)
    }

    /// "т.д." -> "так далее", "т.е." -> "то есть", ...
    fn try_phrase(&mut self, ws: usize, we: usize) -> Option<usize> {
        let text = self.text;
        let b = self.b;
        let mut p = we + 1;
        p += sep_len_at(b, p);
        let c = char_at(text, p)?;
        let first = text[ws..].chars().next()?.to_lowercase().next()?;
        let rep = match (first, c) {
            ('т', 'д') => "так далее",
            ('т', 'е') => "то есть",
            ('т', 'п') => "тому подобное",
            ('т', 'к') => "так как",
            ('т', 'н') => "так называемый",
            ('т', 'ч') => "том числе",
            ('н', 'э') => "нашей эры",
            _ => return None,
        };
        p += c.len_utf8();
        if char_at(text, p).is_some_and(is_letter) {
            return None;
        }
        let end = self.dot_end(p, b.get(p) == Some(&b'.'));
        self.tmp.clear();
        self.tmp.push_str(rep);
        if text[ws..].starts_with(['Т', 'Н']) {
            capitalize_first(&mut self.tmp, 0);
        }
        self.emit(Rule::Abbreviation, ws, end, false);
        Some(end)
    }

    /// Stand-alone abbreviations with a fixed expansion: "тел.", "им.", "л/с", "кол-во", "и др.".
    fn try_abbr(&mut self, ws: usize, we: usize, nchars: usize) -> Option<usize> {
        let lex = self.lex;
        let text = self.text;
        let b = self.b;
        lowercase_into(&mut self.lower, &text[ws..we]);
        let mut end = we;
        // "л/с", "р/с", "к/с"
        if nchars <= 2 && b.get(we) == Some(&b'/') {
            if let Some(c) = char_at(text, we + 1) {
                if is_cyr(c) {
                    let e2 = read_cyr_word(text, we + 1);
                    if e2 - (we + 1) <= 4 {
                        self.lower.push('/');
                        self.lower.extend(text[we + 1..e2].chars().flat_map(|c| c.to_lowercase()));
                        end = e2;
                    }
                }
            }
        }
        let ab = lex.abbr.get(self.lower.as_str())?;
        let has_dot = b.get(end) == Some(&b'.');
        if ab.flags & AB_DOT != 0 && !has_dot {
            return None;
        }
        if ab.flags & AB_AFTER_I != 0 && !self.prev_word_matches(ws, |w| w == "и") {
            return None;
        }
        let after = match (has_dot, ab.flags & AB_EAT != 0) {
            (false, _) => end,
            (true, true) => end + 1,
            (true, false) => self.dot_end(end, true),
        };
        let gov = if ab.forms.is_some() { self.governor(ws) } else { None };
        self.tmp.clear();
        match ab.forms {
            Some(forms) => {
                let case = gov.map_or(Case::Nom, |p| if ab.flags & AB_ADDR != 0 { p.addr } else { p.primary });
                self.tmp.push_str(forms[case.idx()]);
            }
            None => self.tmp.push_str(ab.text),
        }
        if text[ws..].chars().next().is_some_and(is_cyr_upper) {
            capitalize_first(&mut self.tmp, 0);
        }
        self.emit(Rule::Abbreviation, ws, after, false);
        Some(after)
    }

    /// "11 нояб. 2026" -> "11 ноября 2026": a month abbreviation right after a day number.
    fn try_month_abbr(&mut self, ws: usize, we: usize) -> Option<usize> {
        let text = self.text;
        lowercase_into(&mut self.lower, &text[ws..we]);
        let m = month_abbr_index(&self.lower)?;
        let mut q = ws;
        while let Some(c) = prev_char(text, q) {
            if is_word_space(c) {
                q -= c.len_utf8();
            } else {
                break;
            }
        }
        if !prev_char(text, q).is_some_and(|c| c.is_ascii_digit()) {
            return None;
        }
        let end = self.dot_end(we, true);
        self.tmp.clear();
        self.tmp.push_str(MONTHS_GEN[m as usize - 1]);
        self.emit(Rule::Abbreviation, ws, end, false);
        Some(end)
    }

    /// Weekday abbreviations: "пн–пт" -> "с понедельника по пятницу", "сб, вс" -> "суббота, воскресенье".
    fn try_weekday(&mut self, ws: usize, we: usize) -> Option<usize> {
        let text = self.text;
        lowercase_into(&mut self.lower, &text[ws..we]);
        let a = weekday_index(&self.lower)?;
        let capital = text[ws..].chars().next().is_some_and(is_cyr_upper);
        // a range "пн–пт"
        if let Some(d) = char_at(text, we).filter(|c| matches!(c, '-' | '–' | '—')) {
            let s2 = we + d.len_utf8();
            if let Some((b2, e2)) = weekday_word_at(text, s2) {
                let after_s = self.prev_word_matches(ws, |w| w == "с" || w == "со");
                let end = if self.b.get(e2) == Some(&b'.') { self.dot_end(e2, true) } else { e2 };
                self.tmp.clear();
                if !after_s {
                    self.tmp.push_str("с ");
                }
                self.tmp.push_str(WEEKDAYS[a][1]);
                self.tmp.push_str(" по ");
                self.tmp.push_str(WEEKDAYS[b2][3]);
                if capital {
                    capitalize_first(&mut self.tmp, 0);
                }
                self.emit(Rule::Abbreviation, ws, end, false);
                return Some(end);
            }
        }
        // a single weekday: only next to a preposition or another weekday ("сб, вс")
        let prep_before = self
            .prev_word_matches(ws, |w| matches!(w, "в" | "во" | "с" | "со" | "по" | "до" | "на" | "к" | "ко" | "от" | "перед" | "после"));
        if !prep_before && !adjacent_weekday(text, ws, we) {
            return None;
        }
        let gov = self.governor(ws);
        let case = resolve_case(gov, FormMask::default());
        let end = if self.b.get(we) == Some(&b'.') { self.dot_end(we, true) } else { we };
        self.tmp.clear();
        self.tmp.push_str(WEEKDAYS[a][case.idx()]);
        if capital {
            capitalize_first(&mut self.tmp, 0);
        }
        self.emit(Rule::Abbreviation, ws, end, false);
        Some(end)
    }

    /// Initials are read by letter names: "А.С. Пушкин" -> "а эс Пушкин".
    fn try_initials(&mut self, ws: usize, we: usize) -> Option<usize> {
        let text = self.text;
        let b = self.b;
        if b.get(we) != Some(&b'.') {
            return None;
        }
        let first = text[ws..].chars().next()?;
        let mut letters = ['\0'; 3];
        letters[0] = first;
        let mut n = 1;
        let mut end = we + 1;
        while n < letters.len() {
            let p = end + sep_len_at(b, end);
            match char_at(text, p) {
                Some(c) if is_cyr_upper(c) && char_at(text, p + c.len_utf8()) == Some('.') => {
                    letters[n] = c;
                    n += 1;
                    end = p + c.len_utf8() + 1;
                }
                _ => break,
            }
        }
        if n == 1 {
            // a single initial must be followed by a Capitalized surname; "Г." is more likely a city
            if first == 'Г' {
                return None;
            }
            let p = end + sep_len_at(b, end);
            let c1 = char_at(text, p)?;
            let c2 = char_at(text, p + c1.len_utf8())?;
            if !(is_cyr_upper(c1) && matches!(c2, 'а'..='я' | 'ё')) {
                return None;
            }
        }
        self.tmp.clear();
        for (k, c) in letters[..n].iter().enumerate() {
            if k > 0 {
                self.tmp.push(' ');
            }
            let lc = c.to_lowercase().next().unwrap_or(*c);
            self.tmp.push_str(cyr_letter_name(lc)?);
        }
        self.emit(Rule::Abbreviation, ws, end, false);
        Some(end)
    }

    /// Address abbreviations: "г. Кемерово", "пр-т Мира", "д.5", "кв. 12", "Загородное ш".
    fn try_addr(&mut self, ws: usize, we: usize) -> Option<usize> {
        let lex = self.lex;
        let text = self.text;
        let word = &text[ws..we];
        lowercase_into(&mut self.lower, word);
        let entries = lex.addr.get(self.lower.as_str())?;
        let first = word.chars().next()?;
        let has_dot = self.b.get(we) == Some(&b'.');
        let after_dot = if has_dot { we + 1 } else { we };
        let entries = if has_dot && self.lower == "стр" && page_cue_before(&text[..ws]) { lex.addr.get("с")? } else { entries };
        // "Т. II", "кн. IV": a Roman numeral of two letters or more counts as a number after a reference abbreviation
        let roman_after = has_dot && {
            let p = after_dot + sep_len_at(self.b, after_dot);
            // "С. М. Соловьёв": a letter followed by a dot is an initial, not a numeral
            scan_roman(text, p).is_some_and(|(_, e)| text[p..e].chars().count() >= 2 && self.b.get(e) != Some(&b'.'))
        };
        // "Д." / "А." — an initial, not an abbreviation
        if word.chars().count() == 1 && is_upper_letter(first) && !roman_after {
            return None;
        }
        let nc = next_nonspace_char(text, after_dot);
        let next_num = roman_after || nc.is_some_and(|c| c.is_ascii_digit() || c == '№');
        let next_cap = nc.is_some_and(is_upper_letter);
        let prev_cap = prev_word_span(text, ws, false).is_some_and(|(s, _)| text[s..].chars().next().is_some_and(is_upper_letter));
        let entry = entries.iter().find(|e| {
            (e.flags & A_DOT == 0 || has_dot)
                && ((e.flags & A_NUM != 0 && next_num) || (e.flags & A_CAP != 0 && next_cap) || (e.flags & A_PREVCAP != 0 && prev_cap))
        })?;
        // the dot belongs to the abbreviation when a name/number follows; a postfix "Кирпичный пер." may end a sentence
        let by_next = (entry.flags & A_NUM != 0 && next_num) || (entry.flags & A_CAP != 0 && next_cap);
        let after = if has_dot && !by_next { self.dot_end(we, true) } else { after_dot };
        let gov = self.governor(ws);
        let mut case = gov.map_or(Case::Nom, |p| p.addr);
        // "ч. 14 ст. 155": the second reference of a chain is genitive ("части четырнадцать статьи ...")
        let mut doc_chain = false;
        if gov.is_none() && entry.flags & A_DOC != 0 {
            if let Some(ns) = number_start_before(text, ws) {
                if self.addr_head_before(ns) && self.head_doc {
                    case = Case::Gen;
                    doc_chain = true;
                }
            }
        }
        // a list "по ул. A, ул. B и ул. C" keeps the case of its first item
        if gov.is_none() && !doc_chain {
            if let Some((key, c, pos)) = self.last_addr {
                if key == entry.forms[0] && ws > pos && ws - pos <= 160 && !sentence_break_between(text, pos, ws) {
                    case = c;
                }
            }
        }
        self.last_addr = Some((entry.forms[0], case, ws));
        self.tmp.clear();
        self.tmp.push_str(entry.forms[case.idx()]);
        if is_upper_letter(first) {
            capitalize_first(&mut self.tmp, 0);
        }
        let mut end = after;
        // "лит. Б": the capital letter is read by its name
        if entry.flags & A_LETTER != 0 {
            let p = after + sep_len_at(self.b, after);
            if let Some(c) = char_at(text, p) {
                if is_cyr_upper(c) && !char_at(text, p + c.len_utf8()).is_some_and(is_letter) {
                    if let Some(name) = c.to_lowercase().next().and_then(cyr_letter_name) {
                        self.tmp.push(' ');
                        self.tmp.push_str(name);
                        end = p + c.len_utf8();
                    }
                }
            }
        }
        self.emit(Rule::Address, ws, end, false);
        Some(end)
    }

    /// "ТЭЦ" -> "тэц", "СГК-Алтай" -> "эс гэ ка Алтай".
    fn try_acronym(&mut self, ws: usize, we: usize) -> Option<usize> {
        let lex = self.lex;
        let text = self.text;
        let word = &text[ws..we];
        if !word.split(['-', '\u{2011}']).any(is_acronym) {
            return None;
        }
        // a shouted sentence ("ПРОСИМ СРОЧНО ПОГАСИТЬ ДОЛГ") is not a row of acronyms
        let long_caps = |w: &str| w.chars().count() >= 6 && w.chars().all(is_cyr_upper);
        let shout_before = prev_word_span(text, ws, false).is_some_and(|(s, e)| long_caps(&text[s..e]));
        let shout_after = next_word_span(text, we).is_some_and(|(s, e)| long_caps(&text[s..e]));
        if shout_before || shout_after {
            return None;
        }
        // "Ханты-Мансийский АО" is an autonomous okrug; "АО «Теплосбыт»" stays "а о"
        if word == "АО" {
            if let Some((s, e)) = prev_word_span(text, ws, false) {
                let w = &text[s..e];
                if text[s..].chars().next().is_some_and(is_cyr_upper) {
                    let form = match () {
                        _ if w.ends_with("ий") || w.ends_with("ый") || w.ends_with("ой") => Some("автономный округ"),
                        _ if w.ends_with("ого") || w.ends_with("его") => Some("автономного округа"),
                        _ if w.ends_with("ому") || w.ends_with("ему") => Some("автономному округу"),
                        _ if w.ends_with("ым") || w.ends_with("им") => Some("автономным округом"),
                        _ if w.ends_with("ом") || w.ends_with("ем") => Some("автономном округе"),
                        _ => None,
                    };
                    if let Some(f) = form {
                        self.tmp.clear();
                        self.tmp.push_str(f);
                        self.emit(Rule::Acronym, ws, we, false);
                        return Some(we);
                    }
                }
            }
        }
        self.tmp.clear();
        for (k, part) in word.split(['-', '\u{2011}']).enumerate() {
            if k > 0 {
                self.tmp.push(' ');
            }
            if is_acronym(part) {
                push_acronym(&mut self.tmp, lex, part);
            } else {
                self.tmp.push_str(part);
            }
        }
        self.emit(Rule::Acronym, ws, we, false);
        Some(we)
    }

    /// Restores "ё": "Зеленый" -> "Зелёный".
    fn try_yo(&mut self, ws: usize, we: usize) -> Option<usize> {
        let word = &self.text[ws..we];
        if !word.contains(['е', 'Е']) {
            return None;
        }
        lowercase_into(&mut self.lower, word);
        let rep = self.lex.yo.get(self.lower.as_str())?;
        self.tmp.clear();
        let all_upper = word.chars().count() > 1 && word.chars().all(|c| !c.is_lowercase());
        if all_upper {
            self.tmp.extend(rep.chars().flat_map(|c| c.to_uppercase()));
        } else {
            self.tmp.push_str(rep);
            if word.chars().next().is_some_and(is_cyr_upper) {
                capitalize_first(&mut self.tmp, 0);
            }
        }
        self.emit(Rule::Yo, ws, we, false);
        Some(we)
    }
}

/// 2..=5 upper-case Cyrillic letters.
fn is_acronym(part: &str) -> bool {
    let n = part.chars().count();
    (2..=5).contains(&n) && part.chars().all(is_cyr_upper)
}

/// Is there a sentence boundary ("слово. Новое", "!", "?") in `text[a..b]`?
fn sentence_break_between(text: &str, a: usize, b: usize) -> bool {
    let bytes = text.as_bytes();
    for k in a..b {
        match bytes[k] {
            b'!' | b'?' => return true,
            b'.' => {
                let letters = text[a..k].chars().rev().take_while(|c| is_letter(*c)).count();
                if letters >= 4 && next_nonspace_char(text, k + 1).is_some_and(is_upper_letter) {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

/// Reads a two-letter weekday abbreviation at `p`.
fn weekday_word_at(text: &str, p: usize) -> Option<(usize, usize)> {
    let e = read_cyr_word(text, p);
    if text[p..e].chars().count() != 2 {
        return None;
    }
    let mut lower = String::new();
    lowercase_into(&mut lower, &text[p..e]);
    weekday_index(&lower).map(|i| (i, e))
}

/// Is the weekday abbreviation `text[ws..we]` part of an enumeration ("сб, вс", "пн и пт")?
fn adjacent_weekday(text: &str, ws: usize, we: usize) -> bool {
    let b = text.as_bytes();
    // next item: ", вс" / " и вс" / " по вс"
    let mut p = we;
    if b.get(p) == Some(&b'.') {
        p += 1;
    }
    p += sep_len_at(b, p);
    if b.get(p) == Some(&b',') {
        p += 1;
        p += sep_len_at(b, p);
    } else if let Some((s, e)) = next_word_span(text, p.saturating_sub(0)) {
        if matches!(&text[s..e], "и" | "по" | "до") {
            p = e + sep_len_at(b, e);
        }
    }
    if weekday_word_at(text, p).is_some() {
        return true;
    }
    // previous item
    let mut k = ws;
    while let Some(c) = prev_char(text, k) {
        if is_word_space(c) {
            k -= c.len_utf8();
        } else {
            break;
        }
    }
    if prev_char(text, k) == Some(',') {
        k -= 1;
    } else if let Some((s, e)) = prev_word_span(text, k, false) {
        if matches!(&text[s..e], "и" | "по" | "до") {
            k = s;
        } else {
            return false;
        }
    } else {
        return false;
    }
    prev_word_span(text, k, true).is_some_and(|(s, e)| weekday_word_at(text, s).is_some_and(|(_, we2)| we2 == e))
}

fn pronounceable(part: &str) -> bool {
    // two consonants at the start ("ТКО", "СНТ") — spelled, unless the dictionary knows the word
    let mut it = part.chars();
    if let (Some(a), Some(b)) = (it.next(), it.next()) {
        if !is_vowel(a) && !is_vowel(b) {
            return false;
        }
    }
    let len = part.chars().count();
    let mut vowels = 0;
    let mut run = 0;
    let mut max_run = 0;
    for c in part.chars() {
        if is_vowel(c) {
            vowels += 1;
            run = 0;
        } else {
            run += 1;
            max_run = max_run.max(run);
        }
    }
    len >= 3 && vowels >= 1 && vowels < len && max_run <= 2
}

fn push_acronym(out: &mut String, lex: &Lexicon, part: &str) {
    if let Some(reading) = lex.acronyms.get(part) {
        out.push_str(reading);
    } else if pronounceable(part) {
        out.extend(part.chars().flat_map(|c| c.to_lowercase()));
    } else {
        for (k, c) in part.chars().enumerate() {
            if k > 0 {
                out.push(' ');
            }
            let lc = c.to_lowercase().next().unwrap_or(c);
            out.push_str(cyr_letter_name(lc).unwrap_or(""));
        }
    }
}
