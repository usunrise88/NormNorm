//! The OpenCorpora morphological dictionary, compiled by `tools/build_morph.py` into `data/morph.bin` (CC BY-SA, see
//! `data/LICENSE-opencorpora.md`) and read in place: analysis of a word form and generation of other forms of its lexeme.
//!
//! Stems are sorted, so a word is analysed without an index of forms: for every split into stem and ending the stem is found
//! by binary search and the ending is looked up in its paradigm.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::grammar::{Case, Gender};

static DATA: &[u8] = include_bytes!("../data/morph.bin");

/// Part of speech (the values of `tools/build_morph.py`).
pub(crate) mod pos {
    pub const NOUN: u8 = 1;
    pub const ADJF: u8 = 2;
    pub const ADJS: u8 = 3;
    pub const COMP: u8 = 4;
    pub const VERB: u8 = 5;
    pub const INFN: u8 = 6;
    pub const PRTF: u8 = 7;
    pub const PRTS: u8 = 8;
    pub const GRND: u8 = 9;
    pub const NUMR: u8 = 10;
    pub const ADVB: u8 = 11;
    pub const NPRO: u8 = 12;
    pub const PRED: u8 = 13;
    pub const PREP: u8 = 14;
    pub const CONJ: u8 = 15;
    pub const PRCL: u8 = 16;
    pub const INTJ: u8 = 17;
}

/// The grammatical features of one word form, packed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Tag(pub u32);

impl Tag {
    fn field(self, shift: u32, width: u32) -> u8 {
        ((self.0 >> shift) & ((1 << width) - 1)) as u8
    }

    pub fn pos(self) -> u8 {
        self.field(0, 5)
    }

    /// The case, with the second genitive, accusative and locative folded into the main ones; `None` for the vocative.
    pub fn case(self) -> Option<Case> {
        match self.field(5, 4) {
            1 => Some(Case::Nom),
            2 | 8 => Some(Case::Gen),
            3 => Some(Case::Dat),
            4 | 9 => Some(Case::Acc),
            5 => Some(Case::Ins),
            6 | 10 => Some(Case::Prep),
            _ => None,
        }
    }

    /// A "second" case ("в лесу", "чаю"): recognized, but not generated.
    pub fn second_case(self) -> bool {
        self.field(5, 4) >= 7
    }

    pub fn plural(self) -> Option<bool> {
        match self.field(9, 2) {
            1 => Some(false),
            2 => Some(true),
            _ => None,
        }
    }

    pub fn gender(self) -> Option<Gender> {
        match self.field(11, 3) {
            1 => Some(Gender::M),
            2 => Some(Gender::F),
            3 => Some(Gender::N),
            _ => None,
        }
    }

    /// "сирота", "коллега": agrees with either gender.
    pub fn common_gender(self) -> bool {
        self.field(11, 3) == 4
    }

    pub fn animate(self) -> Option<bool> {
        match self.field(14, 2) {
            1 => Some(true),
            2 => Some(false),
            _ => None,
        }
    }

    /// 1, 2 or 3; 0 when the form has no person.
    pub fn person(self) -> u8 {
        self.field(16, 2)
    }

    pub fn past(self) -> bool {
        self.field(18, 2) == 1
    }

    pub fn tense(self) -> u8 {
        self.field(18, 2)
    }

    pub fn imperative(self) -> bool {
        self.field(20, 2) == 2
    }

    pub fn transitive(self) -> bool {
        self.field(22, 2) == 1
    }

    /// A name, surname, patronymic, place or organisation.
    pub fn proper(self) -> bool {
        self.0 & (1 << 25) != 0
    }

    /// Colloquial, archaic, distorted or variant forms: recognized, never preferred.
    pub fn rare(self) -> bool {
        self.0 & (1 << 27) != 0
    }

    pub fn abbreviation(self) -> bool {
        self.0 & (1 << 28) != 0
    }

    /// An ordinal numeral ("третий") or a possessive adjective.
    pub fn ordinal(self) -> bool {
        self.0 & (1 << 31) != 0
    }
}

/// One reading of a word form.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Analysis {
    lexeme: u32,
    pub tag: Tag,
}

struct Dict {
    n_suffix: usize,
    suffix_offsets: usize,
    suffix_bytes: usize,
    tags: usize,
    n_paradigm: usize,
    paradigm_offsets: usize,
    entries: usize,
    n_lexeme: usize,
    stem_offsets: usize,
    lexeme_paradigm: usize,
    stem_bytes: usize,
}

fn u32_at(at: usize) -> usize {
    u32::from_le_bytes([DATA[at], DATA[at + 1], DATA[at + 2], DATA[at + 3]]) as usize
}

fn u16_at(at: usize) -> usize {
    u16::from_le_bytes([DATA[at], DATA[at + 1]]) as usize
}

fn dict() -> &'static Dict {
    static D: OnceLock<Dict> = OnceLock::new();
    D.get_or_init(|| {
        assert_eq!(&DATA[..4], b"NNMD", "data/morph.bin: not a dictionary");
        assert_eq!(u32_at(4), 1, "data/morph.bin: unknown version");
        let mut at = 8;
        let n_suffix = u32_at(at);
        let suffix_offsets = at + 4;
        at = suffix_offsets + 4 * (n_suffix + 1);
        let suffix_bytes = at + 4;
        at = suffix_bytes + u32_at(at);
        let n_tags = u32_at(at);
        let tags = at + 4;
        at = tags + 4 * n_tags;
        let n_paradigm = u32_at(at);
        let paradigm_offsets = at + 4;
        at = paradigm_offsets + 4 * (n_paradigm + 1);
        let entries = at + 4;
        at = entries + 4 * u32_at(at);
        let n_lexeme = u32_at(at);
        let stem_offsets = at + 4;
        let lexeme_paradigm = stem_offsets + 4 * (n_lexeme + 1);
        let stem_bytes = lexeme_paradigm + 2 * n_lexeme + 4;
        Dict {
            n_suffix,
            suffix_offsets,
            suffix_bytes,
            tags,
            n_paradigm,
            paradigm_offsets,
            entries,
            n_lexeme,
            stem_offsets,
            lexeme_paradigm,
            stem_bytes,
        }
    })
}

/// The byte of "е" and of "ё"; "ё" is searched as "е".
const YE: u8 = 6;
const YO: u8 = 33;
const HYPHEN: u8 = 34;

fn fold(b: u8) -> u8 {
    if b == YO { YE } else { b }
}

/// The dictionary's one-byte letters of a lowercase word, folded; `None` if it has anything but Russian letters and hyphens.
fn encode(word: &str, out: &mut Vec<u8>) -> Option<()> {
    out.clear();
    for c in word.chars() {
        out.push(match c {
            'а'..='я' => fold((c as u32 - 'а' as u32 + 1) as u8),
            'ё' => YE,
            '-' => HYPHEN,
            _ => return None,
        });
    }
    Some(())
}

fn decode(bytes: &[u8], out: &mut String) {
    for &b in bytes {
        out.push(match b {
            YO => 'ё',
            HYPHEN => '-',
            _ => char::from_u32('а' as u32 + u32::from(b) - 1).unwrap_or('?'),
        });
    }
}

impl Dict {
    fn suffix(&self, id: usize) -> &'static [u8] {
        debug_assert!(id < self.n_suffix);
        &DATA[self.suffix_bytes + u32_at(self.suffix_offsets + 4 * id)..self.suffix_bytes + u32_at(self.suffix_offsets + 4 * id + 4)]
    }

    fn stem(&self, lexeme: usize) -> &'static [u8] {
        &DATA[self.stem_bytes + u32_at(self.stem_offsets + 4 * lexeme)..self.stem_bytes + u32_at(self.stem_offsets + 4 * lexeme + 4)]
    }

    /// The entries of the lexeme's paradigm; the first is the lemma, the rest are sorted by suffix.
    fn entry_range(&self, lexeme: usize) -> std::ops::Range<usize> {
        let p = u16_at(self.lexeme_paradigm + 2 * lexeme);
        debug_assert!(p < self.n_paradigm);
        u32_at(self.paradigm_offsets + 4 * p)..u32_at(self.paradigm_offsets + 4 * p + 4)
    }

    fn entry_suffix(&self, entry: usize) -> &'static [u8] {
        self.suffix(u16_at(self.entries + 4 * entry))
    }

    fn entry_tag(&self, entry: usize) -> Tag {
        Tag(u32_at(self.tags + 4 * u16_at(self.entries + 4 * entry + 2)) as u32)
    }

    /// (suffix, tag) of every form of the lexeme.
    fn paradigm(&self, lexeme: usize) -> impl Iterator<Item = (&'static [u8], Tag)> + '_ {
        self.entry_range(lexeme).map(move |e| (self.entry_suffix(e), self.entry_tag(e)))
    }

    /// Calls `found` for every form of the lexeme whose folded suffix is `ending`.
    fn forms_ending(&self, lexeme: usize, ending: &[u8], mut found: impl FnMut(Tag)) {
        let range = self.entry_range(lexeme);
        let folded = |e: usize| self.entry_suffix(e).iter().map(|&b| fold(b));
        if folded(range.start).eq(ending.iter().copied()) {
            found(self.entry_tag(range.start));
        }
        let (mut lo, mut hi) = (range.start + 1, range.end);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if folded(mid).lt(ending.iter().copied()) {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        while lo < range.end && folded(lo).eq(ending.iter().copied()) {
            found(self.entry_tag(lo));
            lo += 1;
        }
    }

    fn stem_is(&self, lexeme: usize, key: &[u8]) -> bool {
        self.stem(lexeme).len() == key.len() && self.stem(lexeme).iter().map(|&b| fold(b)).eq(key.iter().copied())
    }

    /// The first lexeme whose folded stem is not less than `key`.
    fn lower_bound(&self, key: &[u8], from: usize) -> usize {
        let (mut lo, mut hi) = (from, self.n_lexeme);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if self.stem(mid).iter().map(|&b| fold(b)).lt(key.iter().copied()) {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo
    }
}

/// All readings of a lowercase word form; none if the dictionary does not know it.
pub(crate) fn analyze(word: &str) -> Vec<Analysis> {
    let mut key = Vec::with_capacity(word.len() / 2);
    let mut found = Vec::new();
    if encode(word, &mut key).is_none() || key.is_empty() {
        return found;
    }
    let d = dict();
    if let Some(readings) = stemless().get(&key) {
        found.extend_from_slice(readings);
    }
    for split in 1..=key.len() {
        let (stem, ending) = key.split_at(split);
        let mut lexeme = d.lower_bound(stem, 0);
        while lexeme < d.n_lexeme && d.stem_is(lexeme, stem) {
            d.forms_ending(lexeme, ending, |tag| found.push(Analysis { lexeme: lexeme as u32, tag }));
            lexeme += 1;
        }
    }
    found
}

/// The forms of the lexemes whose forms share no stem ("человек" / "люди", pronouns): every word would have to walk
/// through all of them, so they are indexed once.
fn stemless() -> &'static HashMap<Vec<u8>, Vec<Analysis>> {
    static MAP: OnceLock<HashMap<Vec<u8>, Vec<Analysis>>> = OnceLock::new();
    MAP.get_or_init(|| {
        let d = dict();
        let mut map: HashMap<Vec<u8>, Vec<Analysis>> = HashMap::new();
        let mut lexeme = 0;
        while lexeme < d.n_lexeme && d.stem(lexeme).is_empty() {
            for (suffix, tag) in d.paradigm(lexeme) {
                let form: Vec<u8> = suffix.iter().map(|&b| fold(b)).collect();
                map.entry(form).or_default().push(Analysis { lexeme: lexeme as u32, tag });
            }
            lexeme += 1;
        }
        map
    })
}

impl Analysis {
    fn spell(&self, suffix: &[u8]) -> String {
        let d = dict();
        let stem = d.stem(self.lexeme as usize);
        let mut s = String::with_capacity(2 * (stem.len() + suffix.len()));
        decode(stem, &mut s);
        decode(suffix, &mut s);
        s
    }

    /// The dictionary form ("приехать", "квартира").
    pub fn lemma(&self) -> String {
        let suffix = dict().paradigm(self.lexeme as usize).next().map_or(&[][..], |(s, _)| s);
        self.spell(suffix)
    }

    /// Every form of the same lexeme the predicate accepts, with whether it is a rare one (colloquial, a variant, a
    /// superlative). Second cases ("в лесу", "чаю") are given only when there is nothing else.
    pub fn forms(&self, want: impl Fn(Tag) -> bool) -> Vec<(String, bool)> {
        let (mut main, mut second) = (Vec::new(), Vec::new());
        for (suffix, tag) in dict().paradigm(self.lexeme as usize) {
            if want(tag) {
                let list = if tag.second_case() { &mut second } else { &mut main };
                list.push((self.spell(suffix), tag.rare()));
            }
        }
        if main.is_empty() { second } else { main }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noun(word: &str) -> Analysis {
        analyze(word).into_iter().find(|a| a.tag.pos() == pos::NOUN).unwrap_or_else(|| panic!("no noun {word}"))
    }

    #[test]
    fn analyses_and_inflects() {
        let a = noun("квартире");
        assert_eq!(a.lemma(), "квартира");
        assert_eq!(a.tag.gender(), Some(Gender::F));
        let ins = a.forms(|t| t.case() == Some(Case::Ins) && t.plural() == Some(false));
        assert!(ins.contains(&("квартирой".to_string(), false)) && ins.contains(&("квартирою".to_string(), true)), "{ins:?}");
        assert!(analyze("квартир").iter().all(|a| a.lemma() == "квартира"), "no invented «квартир»");
        // "ё" is found when written as "е" and kept in what is generated
        let a = noun("счет");
        assert_eq!(a.forms(|t| t.case() == Some(Case::Prep) && t.plural() == Some(false)), [("счёте".to_string(), false)]);
        assert!(analyze("приедут").iter().any(|a| a.tag.pos() == pos::VERB && a.tag.plural() == Some(true) && a.tag.person() == 3));
        assert!(analyze("hello").is_empty() && analyze("").is_empty());
    }

    #[test]
    fn suppletive_stems() {
        assert!(analyze("людей").iter().any(|a| a.lemma() == "человек"));
        assert!(analyze("шёл").iter().any(|a| a.lemma() == "идти"));
    }
}
