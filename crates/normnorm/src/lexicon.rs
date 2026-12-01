//! Embedded dictionaries (parsed once, at first use).

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::OnceLock;

use crate::grammar::{Case, FormMask, Gender};
use crate::numerals::Quant;

/// Small, fast, non-cryptographic hasher (FxHash) — keys are short trusted strings.
#[derive(Default, Clone, Copy)]
pub struct FxHasher {
    hash: u64,
}

impl Hasher for FxHasher {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.hash = (self.hash.rotate_left(5) ^ b as u64).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
    }
    #[inline]
    fn finish(&self) -> u64 {
        self.hash
    }
}

pub type FxMap<K, V> = HashMap<K, V, BuildHasherDefault<FxHasher>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cat {
    Money,
    Unit,
    Time,
    Count,
    Scale,
    /// A numeral before this noun is an ordinal agreeing with it ("5 этаж").
    Ord,
    /// Same, but always (even in genitive): "15 числа".
    Date,
    /// A Roman numeral *after* this noun is an ordinal agreeing with it ("глава IV").
    OrdPre,
}

#[derive(Debug)]
pub struct Noun {
    pub lemma: &'static str,
    pub gender: Gender,
    pub sg: [&'static str; 6],
    pub pl: [&'static str; 6],
    pub cat: Cat,
    /// The form counted by 2-4 in a direct case: the genitive singular, except for adjective + noun
    /// ("квадратный километр": "два квадратных километра").
    pub few: &'static str,
}

impl Noun {
    /// Form of the noun counted by a numeral of class `q` standing in `case`.
    #[inline]
    pub fn count_form(&self, q: Quant, case: Case) -> &'static str {
        let ci = case.idx();
        match (case.is_direct(), q) {
            (_, Quant::One) => self.sg[ci],
            (true, Quant::Few) => self.few,
            (true, Quant::Many) => self.pl[1],
            (false, _) => self.pl[ci],
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct FormInfo {
    pub entry: u32,
    pub mask: FormMask,
}

pub const A_NUM: u8 = 1;
pub const A_CAP: u8 = 2;
pub const A_PREVCAP: u8 = 4;
pub const A_DOT: u8 = 8;
/// A document reference: the number after it may be hierarchical ("п. 3.2").
pub const A_DOC: u8 = 16;
/// A single capital letter after the abbreviation is read by its name ("лит. Б").
pub const A_LETTER: u8 = 32;

/// Values of `Lexicon::addr_heads`.
pub const HEAD_DOT: u8 = 1;
pub const HEAD_DOC: u8 = 2;

#[derive(Debug)]
pub struct AddrEntry {
    pub flags: u8,
    #[allow(dead_code)] // reserved for agreement with a following adjective
    pub gender: Gender,
    pub forms: [&'static str; 6],
}

pub const AB_DOT: u8 = 1;
pub const AB_AFTER_I: u8 = 2;
pub const AB_EAT: u8 = 4;
pub const AB_ADDR: u8 = 8;

/// A stand-alone abbreviation with a fixed expansion ("тел." -> "телефон").
#[derive(Debug)]
pub struct Abbr {
    pub flags: u8,
    /// The expansion (the nominative form when `forms` is set).
    pub text: &'static str,
    /// Case forms (nom, gen, dat, acc, ins, prep) for abbreviations that decline.
    pub forms: Option<[&'static str; 6]>,
}

#[derive(Debug)]
pub struct Prep {
    pub word: &'static str,
    pub primary: Case,
    pub alt: Option<Case>,
    pub addr: Case,
}

pub struct Lexicon {
    pub nouns: Vec<Noun>,
    /// Single-word surface forms of `nouns`.
    pub forms: FxMap<&'static str, FormInfo>,
    /// Abbreviations (case-sensitive) -> noun index.
    pub unit_abbr: FxMap<&'static str, u32>,
    pub addr: FxMap<&'static str, Vec<AddrEntry>>,
    /// Words after which a number is read in the nominative as an address element;
    /// the value is a combination of `HEAD_DOT` (counts only when written with a dot: "к. 2", but not
    /// "к 2") and `HEAD_DOC` (document reference).
    pub addr_heads: FxMap<&'static str, u8>,
    pub preps: FxMap<&'static str, Prep>,
    pub acronyms: FxMap<&'static str, &'static str>,
    pub abbr: FxMap<&'static str, Abbr>,
    /// Latin word (lowercase) -> Russian reading.
    pub latin: FxMap<&'static str, &'static str>,
    /// ё-less lowercase form -> form with ё.
    pub yo: FxMap<String, String>,
    pub rub: u32,
    pub kop: u32,
    pub usd: u32,
    pub eur: u32,
    pub gbp: u32,
    pub sec: u32,
    pub cent: u32,
    pub year: u32,
}

fn six(s: &'static str) -> [&'static str; 6] {
    let mut it = s.split(',');
    let mut a = [""; 6];
    for slot in a.iter_mut() {
        let part = it.next().unwrap_or_else(|| panic!("lexicon: expected 6 forms in {s:?}"));
        // "часе|часу": the first form is generated, the others are recognized too
        *slot = part.split('|').next().unwrap_or(part);
    }
    a
}

fn data_lines(src: &'static str) -> impl Iterator<Item = &'static str> {
    src.lines().map(|l| l.trim_end_matches('\r')).filter(|l| !l.is_empty() && !l.starts_with('#'))
}

impl Lexicon {
    pub fn builtin() -> Lexicon {
        let mut lex = Lexicon {
            nouns: Vec::new(),
            forms: FxMap::default(),
            unit_abbr: FxMap::default(),
            addr: FxMap::default(),
            addr_heads: FxMap::default(),
            preps: FxMap::default(),
            acronyms: FxMap::default(),
            abbr: FxMap::default(),
            latin: FxMap::default(),
            yo: FxMap::default(),
            rub: u32::MAX,
            kop: u32::MAX,
            usd: u32::MAX,
            eur: u32::MAX,
            gbp: u32::MAX,
            sec: u32::MAX,
            cent: u32::MAX,
            year: u32::MAX,
        };
        lex.load_units(include_str!("../data/units.tsv"));
        lex.load_addr(include_str!("../data/addr.tsv"));
        lex.load_preps(include_str!("../data/preps.tsv"));
        lex.load_acronyms(include_str!("../data/acronyms.tsv"));
        lex.load_abbr(include_str!("../data/abbr.tsv"));
        lex.load_latin(include_str!("../data/latin.tsv"));
        lex.load_yo(include_str!("../data/yo.txt"));
        lex.addr_heads.insert("номер", 0);
        lex.addr_heads.insert("з/у", 0);
        lex
    }

    fn load_units(&mut self, src: &'static str) {
        for line in data_lines(src) {
            let mut c = line.split('\t');
            let lemma = c.next().expect("units: lemma");
            let gender = Gender::from_char(c.next().expect("units: gender").chars().next().unwrap()).expect("units: gender char");
            let sg_src = c.next().expect("units: singular");
            let pl_src = c.next().expect("units: plural");
            let sg = six(sg_src);
            let pl = six(pl_src);
            let abbr = c.next().unwrap_or("");
            let cat = match c.next().unwrap_or("count") {
                "money" => Cat::Money,
                "unit" => Cat::Unit,
                "time" => Cat::Time,
                "scale" => Cat::Scale,
                "ord" => Cat::Ord,
                "date" => Cat::Date,
                "ordpre" => Cat::OrdPre,
                _ => Cat::Count,
            };
            let idx = self.nouns.len() as u32;
            for (plural, forms) in [(false, &sg), (true, &pl)] {
                for case in Case::ALL {
                    let w = forms[case.idx()];
                    if w.contains(' ') {
                        continue;
                    }
                    let e = self.forms.entry(w).or_insert(FormInfo { entry: idx, mask: FormMask::default() });
                    if e.entry == idx {
                        e.mask.add(plural, case);
                    }
                }
            }
            for (plural, src) in [(false, sg_src), (true, pl_src)] {
                for (ci, part) in src.split(',').enumerate() {
                    for alt in part.split('|').skip(1) {
                        let e = self.forms.entry(alt).or_insert(FormInfo { entry: idx, mask: FormMask::default() });
                        if e.entry == idx {
                            e.mask.add(plural, Case::ALL[ci]);
                        }
                    }
                }
            }
            for a in abbr.split(',').filter(|a| !a.is_empty()) {
                self.unit_abbr.insert(a, idx);
            }
            match lemma {
                "рубль" => self.rub = idx,
                "копейка" => self.kop = idx,
                "доллар" => self.usd = idx,
                "евро" => self.eur = idx,
                "фунт" => self.gbp = idx,
                "секунда" => self.sec = idx,
                "цент" => self.cent = idx,
                "год" => self.year = idx,
                _ => {}
            }
            let first_word = sg[0].split(' ').next().unwrap_or("");
            let few: &'static str =
                if sg[0].contains(' ') && (first_word.ends_with("ый") || first_word.ends_with("ий") || first_word.ends_with("ой")) {
                    // adjective first: the adjective is genitive plural, the noun genitive singular
                    let adjective = pl[1].split(' ').next().unwrap_or("");
                    let noun_part = sg[1].split_once(' ').map_or("", |(_, rest)| rest);
                    Box::leak(format!("{adjective} {noun_part}").into_boxed_str())
                } else if sg[0].contains(' ') && (first_word.ends_with("ая") || first_word.ends_with("яя")) {
                    // feminine adjective first: "две лошадиные силы" (nominative plural of the whole phrase)
                    pl[0]
                } else {
                    sg[1]
                };
            self.nouns.push(Noun { lemma, gender, sg, pl, cat, few });
        }
    }

    fn load_addr(&mut self, src: &'static str) {
        for line in data_lines(src) {
            let mut c = line.split('\t');
            let abbrs = c.next().expect("addr: abbreviations");
            let mut flags = 0u8;
            for f in c.next().expect("addr: flags").split(',') {
                flags |= match f {
                    "num" => A_NUM,
                    "cap" => A_CAP,
                    "prevcap" => A_PREVCAP,
                    "dot" => A_DOT,
                    "doc" => A_DOC,
                    "letter" => A_LETTER,
                    other => panic!("addr: unknown flag {other:?}"),
                };
            }
            let gender = Gender::from_char(c.next().expect("addr: gender").chars().next().unwrap()).expect("addr: gender char");
            let forms = six(c.next().expect("addr: forms"));
            for a in abbrs.split(',') {
                self.addr.entry(a).or_default().push(AddrEntry { flags, gender, forms });
                if flags & A_NUM != 0 {
                    let doc = if flags & A_DOC != 0 { HEAD_DOC } else { 0 };
                    self.addr_heads.insert(a, doc | if flags & A_DOT != 0 { HEAD_DOT } else { 0 });
                    self.addr_heads.insert(forms[0], doc);
                }
            }
        }
    }

    fn load_preps(&mut self, src: &'static str) {
        for line in data_lines(src) {
            let mut c = line.split('\t');
            let word = c.next().expect("preps: word");
            let case = |s: Option<&str>| s.and_then(|s| s.chars().next()).and_then(Case::from_char);
            let primary = case(c.next()).expect("preps: primary");
            let alt = case(c.next());
            let addr = case(c.next()).unwrap_or(primary);
            self.preps.insert(word, Prep { word, primary, alt, addr });
        }
    }

    fn load_acronyms(&mut self, src: &'static str) {
        for line in data_lines(src) {
            let mut c = line.split('\t');
            let k = c.next().expect("acronyms: key");
            let v = c.next().expect("acronyms: reading");
            self.acronyms.insert(k, v);
        }
    }

    fn load_latin(&mut self, src: &'static str) {
        for line in data_lines(src) {
            let mut c = line.split('\t');
            let k = c.next().expect("latin: key");
            let v = c.next().expect("latin: reading");
            self.latin.insert(k, v);
        }
    }

    fn load_abbr(&mut self, src: &'static str) {
        for line in data_lines(src) {
            let mut c = line.split('\t');
            let key = c.next().expect("abbr: key");
            let mut flags = 0u8;
            for f in c.next().expect("abbr: flags").split(',') {
                flags |= match f {
                    "dot" => AB_DOT,
                    "i" => AB_AFTER_I,
                    "eat" => AB_EAT,
                    "addr" => AB_ADDR,
                    "-" => 0,
                    other => panic!("abbr: unknown flag {other:?}"),
                };
            }
            let text = c.next().expect("abbr: expansion");
            let (text, forms) = if text.contains(',') {
                let f = six(text);
                (f[0], Some(f))
            } else {
                (text, None)
            };
            self.abbr.insert(key, Abbr { flags, text, forms });
        }
    }

    fn load_yo(&mut self, src: &'static str) {
        const ADJ: [&str; 12] = ["ый", "ая", "ое", "ые", "ого", "ой", "ому", "ым", "ую", "ом", "ых", "ыми"];
        for line in data_lines(src) {
            for entry in line.split_whitespace() {
                if let Some(stem) = entry.strip_suffix("ый*") {
                    for e in ADJ {
                        self.add_yo(&format!("{stem}{e}"));
                    }
                } else {
                    self.add_yo(entry);
                }
            }
        }
    }

    fn add_yo(&mut self, with_yo: &str) {
        let key = with_yo.replace('ё', "е");
        self.yo.insert(key, with_yo.to_string());
    }

    /// Subunit (kopeck, cent) of a currency noun.
    pub fn sub_unit(&self, entry: u32) -> Option<u32> {
        if entry == self.rub {
            Some(self.kop)
        } else if entry == self.usd || entry == self.eur {
            Some(self.cent)
        } else {
            // a few more currencies with a common subunit; the others read their decimals as a number
            let sub = match self.nouns[entry as usize].lemma {
                "фунт" => "пенс",
                "гривна" => "копейка",
                _ => return None,
            };
            self.nouns.iter().position(|n| n.lemma == sub).map(|i| i as u32)
        }
    }
}

/// The process-wide default lexicon.
pub fn default_lexicon() -> &'static Lexicon {
    static LEX: OnceLock<Lexicon> = OnceLock::new();
    LEX.get_or_init(Lexicon::builtin)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_loads() {
        let l = Lexicon::builtin();
        assert!(l.rub != u32::MAX && l.kop != u32::MAX && l.year != u32::MAX);
        assert!(l.forms.contains_key("часов"));
        assert_eq!(l.nouns[l.forms["лет"].entry as usize].lemma, "год");
        assert!(l.addr.contains_key("пр-т"));
        assert!(l.preps.contains_key("размере"));
        assert_eq!(l.yo.get("зеленый").map(String::as_str), Some("зелёный"));
        assert_eq!(l.yo.get("расчетным").map(String::as_str), Some("расчётным"));
    }
}
