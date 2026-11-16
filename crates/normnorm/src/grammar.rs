//! Basic grammatical categories shared by all modules.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Case {
    Nom = 0,
    Gen = 1,
    Dat = 2,
    Acc = 3,
    Ins = 4,
    Prep = 5,
}

impl Case {
    pub const ALL: [Case; 6] = [Case::Nom, Case::Gen, Case::Dat, Case::Acc, Case::Ins, Case::Prep];

    #[inline]
    pub fn idx(self) -> usize {
        self as usize
    }

    /// Nominative or accusative: the "direct" cases, where Russian numerals
    /// govern the noun (2-4 + genitive singular, 5+ + genitive plural).
    #[inline]
    pub fn is_direct(self) -> bool {
        matches!(self, Case::Nom | Case::Acc)
    }

    pub fn from_char(c: char) -> Option<Case> {
        Some(match c {
            'n' => Case::Nom,
            'g' => Case::Gen,
            'd' => Case::Dat,
            'a' => Case::Acc,
            'i' => Case::Ins,
            'p' => Case::Prep,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Gender {
    M = 0,
    F = 1,
    N = 2,
}

impl Gender {
    #[inline]
    pub fn idx(self) -> usize {
        self as usize
    }

    pub fn from_char(c: char) -> Option<Gender> {
        Some(match c {
            'm' => Gender::M,
            'f' => Gender::F,
            'n' => Gender::N,
            _ => return None,
        })
    }
}

/// Set of (number, case) combinations a surface form can stand for.
/// Bits 0..6 are singular Nom..Prep, bits 6..12 are plural Nom..Prep.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct FormMask(pub u16);

impl FormMask {
    #[inline]
    pub fn add(&mut self, plural: bool, case: Case) {
        self.0 |= 1 << (case.idx() + if plural { 6 } else { 0 });
    }

    #[inline]
    pub fn has(self, plural: bool, case: Case) -> bool {
        self.0 & (1 << (case.idx() + if plural { 6 } else { 0 })) != 0
    }

    #[inline]
    pub fn has_case(self, case: Case) -> bool {
        self.has(false, case) || self.has(true, case)
    }

    #[inline]
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    #[inline]
    pub fn has_plural(self) -> bool {
        self.0 >> 6 != 0
    }

    #[inline]
    pub fn has_singular(self) -> bool {
        self.0 & 0x3f != 0
    }

    /// Cases the form can take, ignoring number (bit per `Case::idx`).
    #[inline]
    pub fn case_bits(self) -> u8 {
        ((self.0 | (self.0 >> 6)) & 0x3f) as u8
    }

    pub fn union(self, other: FormMask) -> FormMask {
        FormMask(self.0 | other.0)
    }
}
