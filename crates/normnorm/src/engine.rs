//! The single-pass normalization engine: scanning, context lookup (governing
//! preposition, following noun), case resolution and output assembly.

use std::borrow::Cow;
use std::sync::Arc;

use crate::dictionary::Dictionary;
use std::ops::Range;

use crate::grammar::{Case, FormMask, Gender};
use crate::lexicon::{HEAD_DOC, HEAD_DOT, Lexicon, Prep};
use crate::numerals::Quant;
use crate::text::*;

#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// Run the core (numbers, dates, money, addresses, abbreviations, acronyms, ё). Off: the core leaves the text
    /// alone, so that the grammar and orthoepy stages can run on their own. On by default.
    pub core: bool,
    /// Read 1000..1999 as "тысяча ..." instead of "одна тысяча ...".
    pub omit_one_thousand: bool,
    /// Read a bare decimal with two fraction digits after money-context words
    /// ("в размере 16286,82") as rubles and kopecks.
    pub unitless_money: bool,
    /// Do not touch dates that do not exist (31.11.2026).
    pub strict_dates: bool,
    /// Restore "ё" in words from the dictionary.
    pub restore_yo: bool,
    /// Expand upper-case acronyms (ТЭЦ -> тэц, СГК -> эс гэ ка).
    pub expand_acronyms: bool,
    /// Put commas between groups of digits in phone numbers.
    pub phone_pauses: bool,
    /// Roughly transliterate unknown Latin words into Cyrillic (known words, acronyms and
    /// addresses are always handled; the rest is left as is when this is off).
    pub translit_latin: bool,
    /// Numerals in street names are read in the genitive as navigators do:
    /// "пл. 40 лет Октября" -> "площадь Сорока лет Октября" (off: "сорок лет Октября").
    pub street_numerals_genitive: bool,
    /// Read version numbers after "версия"/"релиз" part by part ("версия два точка четырнадцать точка три");
    /// On by default; off: left as written. Other chains like "1.0.1" are always read.
    pub read_versions: bool,
    /// Leave tags (`<break time="1s"/>`) and placeholders (`{name}`) exactly as written, whatever the stages would make of
    /// the numbers and words inside them. Off by default.
    pub skip_markup: bool,
    /// Case and gender agreement, a stage of its own over a morphological dictionary. Off by default.
    pub agreement: crate::agreement::AgreementMode,
    /// Which checks of the agreement stage run (all by default).
    pub agreement_rules: crate::agreement::AgreementRules,
    /// The gender of the voice that speaks the text; the agreement stage makes "я понял" / "рада помочь" match it.
    pub speaker: Option<crate::agreement::SpeakerGender>,
    /// Grammar stage: check (and fix) case and ending agreement. Off by default.
    pub grammar: crate::check::GrammarMode,
    /// Minimal confidence for an auto-fix in `GrammarMode::Fix`.
    pub grammar_fix_threshold: f32,
    /// Orthoepy stage: respell words into their spoken form. Off by default.
    pub orthoepy: crate::orthoepy::OrthoepyMode,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            core: true,
            omit_one_thousand: false,
            unitless_money: true,
            strict_dates: false,
            restore_yo: true,
            expand_acronyms: true,
            phone_pauses: true,
            translit_latin: false,
            street_numerals_genitive: true,
            read_versions: true,
            skip_markup: false,
            agreement: crate::agreement::AgreementMode::Off,
            agreement_rules: crate::agreement::AgreementRules::ALL,
            speaker: None,
            grammar: crate::check::GrammarMode::Off,
            grammar_fix_threshold: 0.8,
            orthoepy: crate::orthoepy::OrthoepyMode::Off,
        }
    }
}

/// Which rule produced an edit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    Cardinal,
    Ordinal,
    Decimal,
    Money,
    Date,
    Time,
    Phone,
    Address,
    Unit,
    Percent,
    Year,
    Acronym,
    Abbreviation,
    Yo,
    Symbol,
    Latin,
    Url,
    /// A replacement from the user's dictionary.
    Dictionary,
}

#[derive(Clone, Debug)]
pub struct Edit {
    /// Byte range in the input.
    pub src: Range<usize>,
    /// Byte range in the output.
    pub out: Range<usize>,
    pub rule: Rule,
    /// The rule had to guess (e.g. unit-less money); a neural resolver may want to look at it.
    pub uncertain: bool,
}

#[derive(Clone, Debug)]
pub struct Warning {
    pub src: Range<usize>,
    pub message: String,
}

#[derive(Clone, Debug)]
pub struct Report {
    pub output: String,
    pub edits: Vec<Edit>,
    pub warnings: Vec<Warning>,
}

/// Output buffer that copies unchanged input in bulk and allocates only on the first edit.
pub(crate) struct Out<'t> {
    src: &'t str,
    buf: String,
    copied: usize,
    edited: bool,
}

impl<'t> Out<'t> {
    fn new(src: &'t str) -> Self {
        Out { src, buf: String::new(), copied: 0, edited: false }
    }

    /// Flushes unchanged input up to `at` and returns the buffer to append a replacement to.
    fn begin(&mut self, at: usize) -> &mut String {
        if !self.edited {
            self.edited = true;
            self.buf.reserve(self.src.len() + self.src.len() / 2 + 32);
        }
        debug_assert!(at >= self.copied);
        self.buf.push_str(&self.src[self.copied..at]);
        self.copied = at;
        &mut self.buf
    }

    /// Marks input up to `at` as consumed.
    fn end(&mut self, at: usize) {
        self.copied = at;
    }

    fn finish(mut self) -> Cow<'t, str> {
        if !self.edited {
            Cow::Borrowed(self.src)
        } else {
            self.buf.push_str(&self.src[self.copied..]);
            Cow::Owned(self.buf)
        }
    }
}

pub(crate) struct Engine<'t> {
    pub lex: &'static Lexicon,
    /// The user's replacements, applied before every rule.
    pub dictionary: Option<Arc<Dictionary>>,
    pub opts: Options,
    pub text: &'t str,
    pub b: &'t [u8],
    out: Out<'t>,
    /// Scratch: lowercase word.
    pub lower: String,
    /// Scratch: replacement being built.
    pub tmp: String,
    pub edits: Option<Vec<Edit>>,
    pub warnings: Vec<Warning>,
    /// Set by `addr_head_before`: the head of the number is a document reference ("п. 3.2").
    pub head_doc: bool,
    /// The last expanded address abbreviation (its nominative form, case, position): a list
    /// "по ул. A, ул. B и ул. C" keeps one case.
    pub last_addr: Option<(&'static str, Case, usize)>,
    /// A governor imposed on the number at the given position by the rule that has just rewritten the number before it.
    pub forced_gov: Option<(usize, &'static Prep)>,
}

/// "с" after "в соответствии", "в связи", ... governs the instrumental.
static PREP_WITH_INS: Prep = Prep { word: "с", primary: Case::Ins, alt: None, addr: Case::Ins };
/// Governors injected by the range rule: the second number of "от N до M" is genitive, of a score "2-1" nominative.
pub(crate) static PREP_DO: Prep = Prep { word: "до", primary: Case::Gen, alt: None, addr: Case::Gen };
pub(crate) static PREP_NOM: Prep = Prep { word: "", primary: Case::Nom, alt: None, addr: Case::Nom };

/// Start of the number that ends right before `pos` (skipping spaces), including "1 234" groups.
pub(crate) fn number_start_before(text: &str, pos: usize) -> Option<usize> {
    let mut k = pos;
    while let Some(c) = prev_char(text, k) {
        if is_word_space(c) {
            k -= c.len_utf8();
        } else {
            break;
        }
    }
    if !prev_char(text, k).is_some_and(|c| c.is_ascii_digit()) {
        return None;
    }
    loop {
        let mut len = 0;
        while prev_char(text, k).is_some_and(|c| c.is_ascii_digit()) {
            k -= 1;
            len += 1;
        }
        if len == 3 {
            if let Some(c) = prev_char(text, k) {
                if is_word_space(c) {
                    let k2 = k - c.len_utf8();
                    if prev_char(text, k2).is_some_and(|d| d.is_ascii_digit()) {
                        k = k2;
                        continue;
                    }
                }
            }
        }
        break;
    }
    Some(k)
}

/// Case a numeral takes, given the governing preposition and the following noun's form.
pub(crate) fn resolve_case(gov: Option<&Prep>, mask: FormMask) -> Case {
    match gov {
        Some(p) => {
            // a noun form that only fits an oblique case contradicts a verb-like governor
            // ("погасить 3 платежами"): the noun wins
            let oblique_only = !mask.is_empty() && !(mask.has_case(Case::Nom) || mask.has_case(Case::Acc) || mask.has_case(Case::Gen));
            if oblique_only && !mask.has_case(p.primary) && !p.alt.is_some_and(|a| mask.has_case(a)) {
                for c in [Case::Ins, Case::Dat, Case::Prep] {
                    if mask.has_case(c) {
                        return c;
                    }
                }
            }
            match p.alt {
                Some(alt) if mask.has_case(alt) && !mask.has_case(p.primary) => alt,
                _ => p.primary,
            }
        }
        None => {
            let direct = mask.has_case(Case::Nom) || mask.has_case(Case::Acc) || mask.has_case(Case::Gen);
            if !direct && !mask.is_empty() {
                for c in [Case::Ins, Case::Dat, Case::Prep] {
                    if mask.has_case(c) {
                        return c;
                    }
                }
            }
            Case::Nom
        }
    }
}

/// Case an *ordinal* takes: it agrees with the noun itself (not with its counting form).
pub(crate) fn ordinal_case(gov: Option<&Prep>, mask: FormMask) -> Case {
    let bits = mask.case_bits();
    if bits == 0 {
        return gov.map_or(Case::Nom, |p| p.primary);
    }
    let has = |c: Case| bits & (1 << c.idx()) != 0;
    if let Some(p) = gov {
        if has(p.primary) {
            return p.primary;
        }
        if let Some(a) = p.alt {
            if has(a) {
                return a;
            }
        }
    }
    for c in Case::ALL {
        if has(c) {
            return c;
        }
    }
    Case::Nom
}

/// How an integer agrees with the noun form that follows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Agreement {
    Cardinal(Case),
    /// The noun is singular where a count would need the plural: "в 44 году", "на 27 неделю", "до 5 дня болезни".
    Ordinal(Case),
}

/// Reading of an integer of class `q` before a noun with the surface form `mask` (from a confident analysis).
/// `allow_ordinal`: the caller has ruled out ranges, decimals and abbreviations.
pub(crate) fn agree_number(gov: Option<&Prep>, q: crate::numerals::Quant, mask: FormMask, allow_ordinal: bool) -> Agreement {
    use crate::numerals::Quant;
    let base = resolve_case(gov, mask);
    if mask.is_empty() {
        return Agreement::Cardinal(base);
    }
    if allow_ordinal && q != Quant::One && mask.has_singular() && !mask.has_plural() {
        let counted = q == Quant::Few && mask.has(false, Case::Gen) && matches!(base, Case::Nom | Case::Acc | Case::Gen);
        if !counted {
            return Agreement::Ordinal(ordinal_case(gov, mask));
        }
    }
    if matches!(base, Case::Nom | Case::Acc) {
        match q {
            // "21 книгу": the noun is accusative only
            Quant::One if !mask.has(false, Case::Nom) && mask.has(false, Case::Acc) => return Agreement::Cardinal(Case::Acc),
            // "волосы 94 женщин": 2-4 count the genitive singular; a genitive plural means the numeral is genitive too
            Quant::Few if !mask.has(false, Case::Gen) && mask.has(true, Case::Gen) && !mask.has_case(Case::Nom) => {
                return Agreement::Cardinal(Case::Gen);
            }
            _ => {}
        }
    }
    Agreement::Cardinal(base)
}

/// What follows a number: the noun it counts (skipping adjectives).
pub(crate) struct NounCtx {
    pub entry: Option<u32>,
    pub mask: FormMask,
    pub gender: Gender,
    /// The form and gender come from a dictionary or a confident morphological analysis, not a guess.
    pub known: bool,
    /// The noun is in a dictionary (the core's units or `nouns.tsv`), not guessed from its ending.
    pub dict: bool,
    /// A plural adjective stands between the number and the noun ("35 червонных переводчику"): the noun is not counted.
    pub adj_plural: bool,
}

/// (slot, case, animate) readings of a lowercase noun for agreement of a word before it; the gender may differ
/// between readings ("меры": *мер / мера, both plural). `None` unless the analysis is reasonably sure.
pub(crate) fn noun_agreement_readings(w: &str, gov: Option<&Prep>) -> Option<Vec<(crate::morph::Slot, Case, bool)>> {
    if crate::check::STOP.contains(&w) {
        return None;
    }
    let all = crate::morph::analyze_noun(w);
    let best = all.iter().map(|a| a.paradigm.prior).max()?;
    if best < 70 {
        return None;
    }
    let mut top: Vec<&crate::morph::NounAnalysis> = all.iter().filter(|a| a.paradigm.prior + 10 > best).collect();
    if let Some(p) = gov {
        let fits = |a: &&crate::morph::NounAnalysis| a.readings.iter().any(|&(_, c)| c == p.primary || Some(c) == p.alt);
        if top.iter().any(fits) {
            top.retain(fits);
        }
    }
    let mut v = Vec::new();
    for a in top {
        for &(pl, c) in &a.readings {
            let r = (crate::morph::Slot::of(a.paradigm.gender, pl), c, a.paradigm.animate == Some(true));
            if !v.contains(&r) {
                v.push(r);
            }
        }
    }
    Some(v)
}

/// Form mask and gender of a lowercase noun the core's own lexicon does not know, from `morph`.
/// `None` unless the analysis is confident (a dictionary word or a strong declension class).
pub(crate) fn morph_noun(w: &str, gov: Option<&Prep>) -> Option<(FormMask, Gender)> {
    const ADVERBS: &[&str] = &[
        "внизу",
        "вверху",
        "наверху",
        "сбоку",
        "сверху",
        "снизу",
        "вдали",
        "вблизи",
        "вдвое",
        "втрое",
        "вкратце",
        "вслух",
        "всерьёз",
        "наизусть",
        "навстречу",
        "наверх",
        "вниз",
        "вперёд",
        "назад",
        "подряд",
        "сразу",
        "вовремя",
        "впервые",
        "напротив",
        "далее",
    ];
    if crate::check::STOP.contains(&w) || ADVERBS.contains(&w) {
        return None;
    }
    let all = crate::morph::analyze_noun(w);
    let best = all.iter().map(|a| a.paradigm.prior).max()?;
    let mut top: Vec<&crate::morph::NounAnalysis> = all.iter().filter(|a| a.paradigm.prior + 10 > best).collect();
    // "21 книгу": a reading in a direct case (книга, acc.) beats one that is only oblique (*книг, dat.)
    let direct = |a: &&crate::morph::NounAnalysis| a.readings.iter().any(|&(_, c)| matches!(c, Case::Nom | Case::Acc | Case::Gen));
    match gov {
        // "у 4-й квартиры": a reading in a case the preposition governs beats one that is not
        Some(p) => {
            let fits = |a: &&crate::morph::NounAnalysis| a.readings.iter().any(|&(_, c)| c == p.primary || Some(c) == p.alt);
            if top.iter().any(fits) {
                top.retain(fits);
            }
        }
        None => {
            if top.iter().any(direct) {
                top.retain(direct);
            }
        }
    }
    // a strong class, or a single plausible lemma of a regular class
    if best < 85 && !(best >= 80 && top.len() == 1) {
        return None;
    }
    let mut mask = FormMask::default();
    let mut gender: Option<Gender> = None;
    for a in top {
        for &(pl, c) in &a.readings {
            mask.add(pl, c);
        }
        match gender {
            None => gender = Some(a.paradigm.gender),
            Some(g) if g != a.paradigm.gender => return None,
            _ => {}
        }
    }
    // a singular-only reading makes a number an ordinal ("в 44 году"): only if no plausible analysis is plural
    // ("800000 войска": *войск, gen. sg., but also войско, gen. sg. / nom. pl.)
    if !mask.has_plural() {
        for a in all.iter().filter(|a| a.paradigm.prior >= 50) {
            for &(pl, c) in &a.readings {
                if pl {
                    mask.add(true, c);
                }
            }
        }
    }
    Some((mask, gender?))
}

impl<'t> Engine<'t> {
    pub fn new(lex: &'static Lexicon, opts: Options, text: &'t str, record: bool) -> Self {
        Engine {
            lex,
            dictionary: None,
            opts,
            text,
            b: text.as_bytes(),
            out: Out::new(text),
            lower: String::with_capacity(32),
            tmp: String::with_capacity(128),
            edits: if record { Some(Vec::new()) } else { None },
            warnings: Vec::new(),
            head_doc: false,
            last_addr: None,
            forced_gov: None,
        }
    }

    pub fn finish(self) -> (Cow<'t, str>, Vec<Edit>, Vec<Warning>) {
        let edits = self.edits.unwrap_or_default();
        (self.out.finish(), edits, self.warnings)
    }

    /// "номер" in the case the preposition before "№" asks for: "к № 3" is "к номеру", "до № 15" is "до номера".
    ///
    /// Only a preposition that settles the case is believed: "в", "на", "за", "под" may ask for the accusative or for
    /// another case ("на № 5" is a phone to call as often as a place to stand on), and "с" may ask for the genitive or
    /// the instrumental; there the nominative, which is also the accusative, is kept.
    pub(crate) fn number_word(&mut self, i: usize) -> &'static str {
        let gov = self.governor(i);
        let case = match gov.map(|p| p.word) {
            Some("по") => Case::Dat,
            Some("в" | "на" | "за" | "под") => Case::Nom,
            Some("с") if resolve_case(gov, FormMask::default()) != Case::Ins => Case::Nom,
            _ => resolve_case(gov, FormMask::default()),
        };
        match case {
            Case::Gen => "номера",
            Case::Dat => "номеру",
            Case::Ins => "номером",
            Case::Prep => "номере",
            _ => "номер",
        }
    }

    /// Does a sentence start at `s` (after "слово." / "!" / "?")? The start of the text does not count.
    fn starts_sentence(&self, s: usize) -> bool {
        let text = self.text;
        let mut k = s;
        while let Some(c) = prev_char(text, k) {
            if is_word_space(c) {
                k -= c.len_utf8();
            } else {
                break;
            }
        }
        match prev_char(text, k) {
            Some('!' | '?') => true,
            // "корп. 2", "нояб. 2026": the word before the dot must be long and not a known abbreviation
            Some('.') => {
                let word: String = {
                    let w: Vec<char> = text[..k - 1].chars().rev().take_while(|c| is_letter(*c)).collect();
                    w.iter().rev().flat_map(|c| c.to_lowercase()).collect()
                };
                let lex = self.lex;
                word.chars().count() >= 4
                    && month_abbr_index(&word).is_none()
                    && !lex.abbr.contains_key(word.as_str())
                    && !lex.addr.contains_key(word.as_str())
                    && !lex.unit_abbr.contains_key(word.as_str())
            }
            _ => false,
        }
    }

    /// Replaces `text[s..e]` with the contents of `self.tmp`.
    pub fn emit(&mut self, rule: Rule, s: usize, e: usize, uncertain: bool) {
        // a number-word that opens a sentence is capitalized: "Здравствуйте. Восемнадцатое декабря ..."
        if matches!(
            rule,
            Rule::Cardinal
                | Rule::Ordinal
                | Rule::Decimal
                | Rule::Money
                | Rule::Date
                | Rule::Time
                | Rule::Year
                | Rule::Phone
                | Rule::Unit
                | Rule::Percent
        ) && self.starts_sentence(s)
        {
            capitalize_first(&mut self.tmp, 0);
        }
        let need_after = char_at(self.text, e).is_some_and(|c| c.is_alphanumeric());
        let starts_vt = self.tmp.starts_with("втор") || self.tmp.starts_with("Втор");
        // the output from here up to `s` repeats the input from `verbatim_in` on
        let (verbatim_out, verbatim_in) = (self.out.buf.len(), self.out.copied);
        let w = self.out.begin(s);
        // "в 2-й день" -> "во второй день", "с 2-го" -> "со второго", "к 2-му" -> "ко второму"
        // The spaces this edit puts around its words belong to it, and so does a preposition it changes: the edit is
        // then the whole difference between input and output.
        let (mut src_from, mut o0) = (s, w.len());
        if starts_vt {
            let t = w.trim_end_matches(' ').len();
            if t < w.len() {
                let word_start =
                    w[..t].rfind(|c: char| !c.is_alphabetic()).map_or(0, |k| k + w[k..].chars().next().map_or(1, char::len_utf8));
                // only a preposition no earlier edit has written
                if word_start >= verbatim_out && matches!(&w[word_start..t], "в" | "В" | "с" | "С" | "к" | "К") {
                    src_from = verbatim_in + (word_start - verbatim_out);
                    o0 = word_start;
                    w.insert(t, 'о');
                }
            }
        }
        if w.chars().next_back().is_some_and(|c| c.is_alphanumeric()) && self.tmp.chars().next().is_some_and(|c| c.is_alphanumeric()) {
            w.push(' ');
        }
        w.push_str(&self.tmp);
        if need_after {
            w.push(' ');
        }
        let o1 = w.len();
        self.out.end(e);
        if let Some(v) = &mut self.edits {
            v.push(Edit { src: src_from..e, out: o0..o1, rule, uncertain });
        }
    }

    pub fn warn(&mut self, s: usize, e: usize, message: impl Into<String>) {
        self.warnings.push(Warning { src: s..e, message: message.into() });
    }

    /// Main loop: dispatches on the character class and lets rules claim spans.
    pub fn run(&mut self) {
        let text = self.text;
        let b = self.b;
        let n = b.len();
        let mut i = 0;
        let dictionary = self.dictionary.clone();
        while i < n {
            let c = b[i];
            if let Some(dict) = &dictionary {
                // only at the start of a word; continuation bytes of a UTF-8 character are never a start
                if (c & 0xC0) != 0x80 && !text[..i].chars().next_back().is_some_and(char::is_alphanumeric) {
                    if let Some((len, to)) = dict.lookup(text, i) {
                        self.tmp.clear();
                        self.tmp.push_str(&to);
                        self.emit(Rule::Dictionary, i, i + len, false);
                        i += len;
                        continue;
                    }
                }
            }
            if c.is_ascii_digit() {
                match self.rule_digits(i) {
                    Some(e) => i = e,
                    None => {
                        while i < n && b[i].is_ascii_digit() {
                            i += 1;
                        }
                    }
                }
                continue;
            }
            if c < 0x80 {
                if c == b'+' {
                    if let Some(e) = self.rule_plus(i) {
                        i = e;
                        continue;
                    }
                } else if c == b'=' {
                    if let Some(e) = self.rule_equals(i) {
                        i = e;
                        continue;
                    }
                } else if c == b'-' && self.is_minus_sign(i, 1) {
                    self.tmp.clear();
                    self.tmp.push_str("минус");
                    self.emit(Rule::Symbol, i, i + 1, false);
                } else if c == b'$' && b.get(i + 1).is_some_and(|d| d.is_ascii_digit()) {
                    if let Some(e) = self.try_currency_prefix(i, 1, self.lex.usd) {
                        i = e;
                        continue;
                    }
                } else if c.is_ascii_alphabetic() {
                    if c == b'N' {
                        if let Some(e) = self.try_number_sign(i, 1, true) {
                            i = e;
                            continue;
                        }
                    }
                    if matches!(c, b'I' | b'V' | b'X' | b'L' | b'C' | b'D' | b'M') {
                        if let Some(e) = self.try_roman(i) {
                            i = e;
                            continue;
                        }
                    }
                    if let Some(e) = self.rule_latin(i) {
                        i = e;
                        continue;
                    }
                    // the rules fire only at the start of a word: skip the rest of its letters
                    while i < n && b[i].is_ascii_alphabetic() {
                        i += 1;
                    }
                    continue;
                }
                i += 1;
                continue;
            }
            let ch = text[i..].chars().next().unwrap();
            if is_cyr(ch) {
                // "ХХI век": Cyrillic look-alikes of Roman digits
                if matches!(ch, 'Х' | 'С' | 'М' | 'І') {
                    if let Some(e) = self.try_roman(i) {
                        i = e;
                        continue;
                    }
                }
                let we = read_cyr_word(text, i);
                i = self.rule_word(i, we).unwrap_or(we);
                continue;
            }
            if ch == 'І' {
                if let Some(e) = self.try_roman(i) {
                    i = e;
                    continue;
                }
            }
            let len = ch.len_utf8();
            if ch == '№' {
                if let Some(e) = self.try_number_sign(i, len, false) {
                    i = e;
                    continue;
                }
                self.tmp.clear();
                let word = self.number_word(i);
                self.tmp.push_str(word);
                self.emit(Rule::Symbol, i, i + len, false);
            } else if ch == '§' {
                if let Some(e) = self.rule_section_sign(i, len) {
                    i = e;
                    continue;
                }
            } else if ch == '−' && self.is_minus_sign(i, len) {
                self.tmp.clear();
                self.tmp.push_str("минус");
                self.emit(Rule::Symbol, i, i + len, false);
            } else if matches!(ch, '€' | '₽' | '£') && b.get(i + len).is_some_and(|d| d.is_ascii_digit()) {
                let entry = match ch {
                    '€' => self.lex.eur,
                    '£' => self.lex.gbp,
                    _ => self.lex.rub,
                };
                if let Some(e) = self.try_currency_prefix(i, len, entry) {
                    i = e;
                    continue;
                }
            }
            i += len;
        }
    }

    /// "§ 3" -> "параграф три": the sign agrees with the governing preposition, the number stays a label.
    fn rule_section_sign(&mut self, i: usize, len: usize) -> Option<usize> {
        const FORMS: [&str; 6] = ["параграф", "параграфа", "параграфу", "параграф", "параграфом", "параграфе"];
        let b = self.b;
        let mut s = i + len;
        s += crate::text::sep_len_at(b, s);
        let mut e = s;
        while b.get(e).is_some_and(u8::is_ascii_digit) {
            e += 1;
        }
        if e == s || e - s > 6 {
            return None;
        }
        let case = resolve_case(self.governor(i), FormMask::default());
        self.tmp.clear();
        self.tmp.push_str(FORMS[case.idx()]);
        self.tmp.push(' ');
        crate::numerals::cardinal_digits(
            &mut self.tmp,
            &self.text[s..e],
            crate::grammar::Case::Nom,
            crate::grammar::Gender::M,
            self.opts.omit_one_thousand,
        );
        self.emit(Rule::Symbol, i, e, false);
        Some(e)
    }

    // ------------------------------------------------------------- context --

    /// Preposition (or governing noun like "размере") before position `i`, if any.
    pub fn governor(&mut self, i: usize) -> Option<&'static Prep> {
        self.governor_at(i, 0)
    }

    /// `depth` bounds the chain "A и B и C ..." so that hostile input cannot overflow the stack.
    fn governor_at(&mut self, i: usize, depth: u8) -> Option<&'static Prep> {
        if let Some((pos, p)) = self.forced_gov {
            if pos == i {
                return Some(p);
            }
        }
        let lex = self.lex;
        let text = self.text;
        let mut pos = i;
        if let Some(c) = prev_char(text, pos) {
            if matches!(c, '-' | '–' | '—' | '−' | '+') {
                let k = pos - c.len_utf8();
                if prev_char(text, k).is_some_and(|d| d.is_ascii_digit()) {
                    // a range "5-10 минут": the second number is governed like the first
                    pos = k;
                    while prev_char(text, pos).is_some_and(|d| d.is_ascii_digit()) {
                        pos -= 1;
                    }
                } else {
                    // a sign in front of the number: "-5", "+5"
                    pos = k;
                }
            }
        }
        // "между 5 000 и 20 000": a number joined by "и"/"или" is governed like the previous one
        if let Some((ws, we)) = prev_word_span(text, pos, false) {
            lowercase_into(&mut self.lower, &text[ws..we]);
            if matches!(self.lower.as_str(), "и" | "или" | "либо") {
                if let Some(start) = number_start_before(text, ws) {
                    if start < i && depth < 6 {
                        return self.governor_at(start, depth + 1);
                    }
                }
            }
        }
        for hop in 0..2 {
            // "ок. 1475": the abbreviation "ок." (около) governs the genitive although a dot follows it
            let (ws, we) = match prev_word_span(text, pos, false) {
                Some(span) => span,
                None => match prev_word_span(text, pos, true) {
                    Some((s, e)) if &text[s..e] == "ок" => (s, e),
                    _ => return None,
                },
            };
            // "з/у 112", "л/с": the word is part of a slash abbreviation, not a preposition
            if prev_char(text, ws) == Some('/') {
                return None;
            }
            lowercase_into(&mut self.lower, &text[ws..we]);
            if let Some(p) = lex.preps.get(self.lower.as_str()) {
                if matches!(p.word, "с" | "со") {
                    if let Some((s2, e2)) = prev_word_span(text, ws, false) {
                        lowercase_into(&mut self.lower, &text[s2..e2]);
                        if matches!(
                            self.lower.as_str(),
                            "соответствии"
                                | "связи"
                                | "сравнении"
                                | "сравнению"
                                | "сочетании"
                                | "вместе"
                                | "совместно"
                                | "наряду"
                        ) {
                            return Some(&PREP_WITH_INS);
                        }
                    }
                }
                return Some(p);
            }
            // "в течение последних 3 дней": skip one plural adjective
            if hop == 0 && (self.lower.ends_with("ых") || self.lower.ends_with("их")) {
                pos = ws;
                continue;
            }
            return None;
        }
        None
    }

    /// Is the previous word (lowercase) accepted by `pred`?
    pub fn prev_word_matches(&mut self, i: usize, pred: impl Fn(&str) -> bool) -> bool {
        match prev_word_span(self.text, i, false) {
            Some((s, e)) => {
                lowercase_into(&mut self.lower, &self.text[s..e]);
                pred(&self.lower)
            }
            None => false,
        }
    }

    /// Like `prev_word_matches`, but the word may be followed by a dot ("нояб. 2026").
    pub fn prev_word_matches_dot(&mut self, i: usize, pred: impl Fn(&str) -> bool) -> bool {
        match prev_word_span(self.text, i, true) {
            Some((s, e)) => {
                lowercase_into(&mut self.lower, &self.text[s..e]);
                pred(&self.lower)
            }
            None => false,
        }
    }

    /// Is the number at `i` written right after a Cyrillic preposition without a space ("до15.12.2026")?
    pub fn glued_to_prep(&mut self, i: usize) -> bool {
        match prev_char(self.text, i) {
            Some(c) if is_cyr(c) => {}
            _ => return false,
        }
        match prev_word_span(self.text, i, false) {
            Some((s, e)) if e == i => {
                lowercase_into(&mut self.lower, &self.text[s..e]);
                self.lex.preps.contains_key(self.lower.as_str())
            }
            _ => false,
        }
    }

    /// Is the dash/minus of byte length `len` at `i` a minus sign ("-5°C"), as opposed to a hyphen or dash?
    pub fn is_minus_sign(&self, i: usize, len: usize) -> bool {
        if !self.b.get(i + len).is_some_and(|c| c.is_ascii_digit()) {
            return false;
        }
        match prev_char(self.text, i) {
            None => true,
            Some(c) => is_word_space(c) || matches!(c, '(' | ':' | '=' | ';') || c == '\n',
        }
    }

    /// Is the number at `i` an address element ("д. 5", "кв.12", "№ 7")?
    pub fn addr_head_before(&mut self, i: usize) -> bool {
        let text = self.text;
        self.head_doc = false;
        // '№' (with optional spaces) right before the number
        let mut k = i;
        while let Some(c) = prev_char(text, k) {
            if is_word_space(c) {
                k -= c.len_utf8();
            } else {
                break;
            }
        }
        if prev_char(text, k) == Some('№') {
            return true;
        }
        let Some((mut s, e)) = prev_word_span(text, i, true) else { return false };
        // "з/у 112": a head written with a slash
        if prev_char(text, s) == Some('/') {
            if let Some((s2, _)) = prev_word_span(text, s - 1, false) {
                s = s2;
            }
        }
        lowercase_into(&mut self.lower, &text[s..e]);
        let Some(&flags) = self.lex.addr_heads.get(self.lower.as_str()) else { return false };
        if flags & HEAD_DOT != 0 && self.b.get(e) != Some(&b'.') {
            return false;
        }
        // "18 ч. 30 мин.": a head that is also a unit abbreviation right after a number is a unit
        if self.lex.unit_abbr.contains_key(self.lower.as_str()) {
            let mut q = s;
            while let Some(c) = prev_char(text, q) {
                if is_word_space(c) {
                    q -= c.len_utf8();
                } else {
                    break;
                }
            }
            if prev_char(text, q).is_some_and(|c| c.is_ascii_digit()) {
                return false;
            }
        }
        self.head_doc = flags & HEAD_DOC != 0;
        true
    }

    /// The noun counted by a number ending at `after` (skipping up to two adjectives).
    /// `q` is the class of the numeral, used to guess the gender of unknown nouns.
    pub fn right_noun(&mut self, after: usize, q: Quant) -> NounCtx {
        self.right_noun_gov(after, q, None)
    }

    /// Like [`right_noun`](Self::right_noun), with the preposition that governs the number.
    pub fn right_noun_gov(&mut self, after: usize, q: Quant, gov: Option<&Prep>) -> NounCtx {
        let lex = self.lex;
        let text = self.text;
        let mut p = after;
        let mut adj_gender: Option<Gender> = None;
        let mut adj_plural = false;
        for hop in 0..3 {
            let Some((s, e)) = next_word_span(text, p) else { break };
            lowercase_into(&mut self.lower, &text[s..e]);
            // pronouns and other function words are not the counted noun ("лет 20 тому назад")
            // "IX тому" is the dative of "том", not the pronoun of "20 тому назад"
            let volume = self.lower == "тому" && !text[e..].trim_start().starts_with("назад");
            if !volume && crate::check::STOP.contains(&self.lower.as_str()) {
                break;
            }
            if let Some(fi) = lex.forms.get(self.lower.as_str()) {
                return NounCtx {
                    entry: Some(fi.entry),
                    mask: fi.mask,
                    gender: lex.nouns[fi.entry as usize].gender,
                    known: true,
                    dict: true,
                    adj_plural,
                };
            }
            let w = self.lower.as_str();
            let lowercase = text[s..e].chars().next().is_some_and(|c| c.is_lowercase());
            // a dictionary noun in -ей/-ой ("платежей") is not an adjective
            let dict_noun = lowercase && crate::morph::is_dictionary_form(w);
            // "по 30 четвертей человеку": a word that only looks like an adjective is the noun
            if hop < 2 && is_adjective_like(w) && !dict_noun && !crate::morph::analyze_adj(w).is_empty() {
                if adj_gender.is_none() {
                    adj_gender = Some(guess_gender(w, q, true));
                }
                adj_plural |= ["ых", "их", "ые", "ие", "ыми", "ими"].iter().any(|e| w.ends_with(e));
                p = e;
                continue;
            }
            // Function words and short words are not nouns.
            if w.chars().count() <= 2 || lex.preps.contains_key(w) {
                break;
            }
            // "3 раб. дня": an abbreviation is not analysed
            // (a dot that ends the sentence does not make an abbreviation)
            let abbreviated = self.b.get(e) == Some(&b'.') && next_nonspace_char(text, e + 1).is_some_and(|c| c.is_lowercase());
            if lowercase && !abbreviated {
                // an unambiguous plural ending ("межам", "лошадьми") outweighs an analysis that disagrees with it
                let ending = guess_mask(w);
                if let Some((mask, gender)) = morph_noun(w, gov).filter(|(m, _)| ending.is_empty() || m.0 & ending.0 != 0) {
                    return NounCtx { entry: None, mask, gender, known: true, dict: dict_noun, adj_plural };
                }
            }
            return NounCtx { entry: None, mask: guess_mask(w), gender: guess_gender(w, q, false), known: false, dict: false, adj_plural };
        }
        NounCtx { entry: None, mask: FormMask::default(), gender: adj_gender.unwrap_or(Gender::M), known: false, dict: false, adj_plural }
    }

    /// Should the dot after an abbreviation ending at `tok_end` be swallowed?
    /// It is kept when it most likely ends a sentence.
    pub fn dot_end(&self, tok_end: usize, has_dot: bool) -> usize {
        if !has_dot {
            return tok_end;
        }
        let p = tok_end + 1;
        match next_nonspace_char(self.text, p) {
            Some(c) if c.is_lowercase() || c.is_ascii_digit() || matches!(c, ',' | ';' | ':' | ')' | '-' | '–' | '—' | '/') => p,
            _ => tok_end,
        }
    }
}
