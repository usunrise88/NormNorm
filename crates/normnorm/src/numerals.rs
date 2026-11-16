//! Russian numerals: cardinals and ordinals declined by case, gender and number.
//!
//! All writers append to a `String` and separate words with a single space
//! *within the phrase they write*; they never add a leading or trailing space.

use crate::grammar::{Case, Gender};

type Forms = [&'static str; 6];

/// Pushes a word, preceded by a space if the phrase (which began at `start`) is non-empty.
#[inline]
fn word(out: &mut String, start: usize, w: &str) {
    if out.len() > start {
        out.push(' ');
    }
    out.push_str(w);
}

macro_rules! soft {
    ($s:literal) => {
        [concat!($s, "ь"), concat!($s, "и"), concat!($s, "и"), concat!($s, "ь"), concat!($s, "ью"), concat!($s, "и")]
    };
}

// Order of forms: Nom, Gen, Dat, Acc (inanimate), Ins, Prep.
static ZERO: Forms = ["ноль", "ноля", "нолю", "ноль", "нолём", "ноле"];
static ONE: [Forms; 3] = [
    ["один", "одного", "одному", "один", "одним", "одном"],
    ["одна", "одной", "одной", "одну", "одной", "одной"],
    ["одно", "одного", "одному", "одно", "одним", "одном"],
];
static TWO_M: Forms = ["два", "двух", "двум", "два", "двумя", "двух"];
static TWO_F: Forms = ["две", "двух", "двум", "две", "двумя", "двух"];
/// 3..=9
static UNITS: [Forms; 7] = [
    ["три", "трёх", "трём", "три", "тремя", "трёх"],
    ["четыре", "четырёх", "четырём", "четыре", "четырьмя", "четырёх"],
    soft!("пят"),
    soft!("шест"),
    soft!("сем"),
    ["восемь", "восьми", "восьми", "восемь", "восемью", "восьми"],
    soft!("девят"),
];
/// 10..=19
static TEENS: [Forms; 10] = [
    soft!("десят"),
    soft!("одиннадцат"),
    soft!("двенадцат"),
    soft!("тринадцат"),
    soft!("четырнадцат"),
    soft!("пятнадцат"),
    soft!("шестнадцат"),
    soft!("семнадцат"),
    soft!("восемнадцат"),
    soft!("девятнадцат"),
];
/// 20, 30, ..., 90
static TENS: [Forms; 8] = [
    soft!("двадцат"),
    soft!("тридцат"),
    ["сорок", "сорока", "сорока", "сорок", "сорока", "сорока"],
    ["пятьдесят", "пятидесяти", "пятидесяти", "пятьдесят", "пятьюдесятью", "пятидесяти"],
    ["шестьдесят", "шестидесяти", "шестидесяти", "шестьдесят", "шестьюдесятью", "шестидесяти"],
    ["семьдесят", "семидесяти", "семидесяти", "семьдесят", "семьюдесятью", "семидесяти"],
    ["восемьдесят", "восьмидесяти", "восьмидесяти", "восемьдесят", "восемьюдесятью", "восьмидесяти"],
    ["девяносто", "девяноста", "девяноста", "девяносто", "девяноста", "девяноста"],
];
/// 100, 200, ..., 900
static HUNDREDS: [Forms; 9] = [
    ["сто", "ста", "ста", "сто", "ста", "ста"],
    ["двести", "двухсот", "двумстам", "двести", "двумястами", "двухстах"],
    ["триста", "трёхсот", "трёмстам", "триста", "тремястами", "трёхстах"],
    ["четыреста", "четырёхсот", "четырёмстам", "четыреста", "четырьмястами", "четырёхстах"],
    ["пятьсот", "пятисот", "пятистам", "пятьсот", "пятьюстами", "пятистах"],
    ["шестьсот", "шестисот", "шестистам", "шестьсот", "шестьюстами", "шестистах"],
    ["семьсот", "семисот", "семистам", "семьсот", "семьюстами", "семистах"],
    ["восемьсот", "восьмисот", "восьмистам", "восемьсот", "восемьюстами", "восьмистах"],
    ["девятьсот", "девятисот", "девятистам", "девятьсот", "девятьюстами", "девятистах"],
];

static THOUSAND_SG: Forms = ["тысяча", "тысячи", "тысяче", "тысячу", "тысячей", "тысяче"];
static THOUSAND_PL: Forms = ["тысячи", "тысяч", "тысячам", "тысячи", "тысячами", "тысячах"];
/// Masculine scale words: stem + ending.
static SCALE_STEMS: [&str; 5] = ["миллион", "миллиард", "триллион", "квадриллион", "квинтиллион"];
static SCALE_SG: Forms = ["", "а", "у", "", "ом", "е"];
static SCALE_PL: Forms = ["ы", "ов", "ам", "ы", "ами", "ах"];

/// How a numeral governs the following noun.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quant {
    /// ...1 but not ...11: noun agrees as singular.
    One,
    /// ...2-4 but not ...12-14.
    Few,
    /// everything else (0, 5-20, ...).
    Many,
}

#[inline]
pub fn quant(n: u64) -> Quant {
    let d1 = n % 10;
    let d2 = n % 100;
    if d1 == 1 && d2 != 11 {
        Quant::One
    } else if (2..=4).contains(&d1) && !(12..=14).contains(&d2) {
        Quant::Few
    } else {
        Quant::Many
    }
}

#[inline]
fn unit(d: u32, ci: usize, gender: Gender) -> &'static str {
    match d {
        1 => ONE[gender.idx()][ci],
        2 => {
            if gender == Gender::F {
                TWO_F[ci]
            } else {
                TWO_M[ci]
            }
        }
        _ => UNITS[(d - 3) as usize][ci],
    }
}

fn write_group(out: &mut String, start: usize, g: u32, case: Case, gender: Gender) {
    let ci = case.idx();
    let h = (g / 100) as usize;
    let t = g % 100;
    if h > 0 {
        word(out, start, HUNDREDS[h - 1][ci]);
    }
    if t >= 20 {
        word(out, start, TENS[(t / 10 - 2) as usize][ci]);
        let u = t % 10;
        if u > 0 {
            word(out, start, unit(u, ci, gender));
        }
    } else if t >= 10 {
        word(out, start, TEENS[(t - 10) as usize][ci]);
    } else if t > 0 {
        word(out, start, unit(t, ci, gender));
    }
}

/// Scale word (тысяча, миллион, ...) for group value `g` in `case`.
fn write_scale(out: &mut String, start: usize, idx: usize, g: u32, case: Case) {
    let q = quant(g as u64);
    // (case of the form, plural?)
    let (fc, plural) = if case.is_direct() {
        match q {
            Quant::One => (case, false),
            Quant::Few => (Case::Gen, false),
            Quant::Many => (Case::Gen, true),
        }
    } else {
        (case, q != Quant::One)
    };
    let ci = fc.idx();
    if idx == 1 {
        word(out, start, if plural { THOUSAND_PL[ci] } else { THOUSAND_SG[ci] });
    } else {
        word(out, start, SCALE_STEMS[idx - 2]);
        out.push_str(if plural { SCALE_PL[ci] } else { SCALE_SG[ci] });
    }
}

/// Years are read without "одна" before "тысяча" whatever the options say: "в тысяча девятьсот шестьдесят первом году".
pub const YEAR_OMIT_ONE: bool = true;

/// Writes `n` as a cardinal numeral.
pub fn cardinal(out: &mut String, n: u64, case: Case, gender: Gender, omit_one_thousand: bool) {
    let start = out.len();
    cardinal_at(out, start, n, case, gender, omit_one_thousand);
}

fn cardinal_at(out: &mut String, start: usize, n: u64, case: Case, gender: Gender, omit_one_thousand: bool) {
    if n == 0 {
        word(out, start, ZERO[case.idx()]);
        return;
    }
    let mut groups = [0u32; 7];
    let mut m = n;
    let mut count = 0;
    while m > 0 {
        groups[count] = (m % 1000) as u32;
        m /= 1000;
        count += 1;
    }
    for idx in (0..count).rev() {
        let g = groups[idx];
        if g == 0 {
            continue;
        }
        if idx == 0 {
            write_group(out, start, g, case, gender);
        } else {
            let scale_gender = if idx == 1 { Gender::F } else { Gender::M };
            if !(g == 1 && idx == 1 && omit_one_thousand) {
                write_group(out, start, g, case, scale_gender);
            }
            write_scale(out, start, idx, g, case);
        }
    }
}

/// Spells a digit string digit by digit (for numbers beyond `u64`, ids, etc.).
pub fn spell_digits(out: &mut String, digits: &str) {
    let start = out.len();
    for b in digits.bytes() {
        if b.is_ascii_digit() {
            let d = (b - b'0') as u32;
            word(out, start, if d == 0 { ZERO[0] } else { unit(d, 0, Gender::M) });
        }
    }
}

/// Cardinal from a digit string; falls back to digit-by-digit for huge values.
pub fn cardinal_digits(out: &mut String, digits: &str, case: Case, gender: Gender, omit_one_thousand: bool) {
    match digits.parse::<u64>() {
        Ok(n) => cardinal(out, n, case, gender, omit_one_thousand),
        Err(_) => spell_digits(out, digits),
    }
}

// ---------------------------------------------------------------- ordinals --

#[derive(Clone, Copy, PartialEq, Eq)]
enum OKind {
    /// первый, пятый
    Hard,
    /// второй, шестой (stressed -ой in masculine nominative)
    Oy,
    /// третий
    Soft,
}

use OKind::{Hard, Oy, Soft};

static ORD_UNITS: [(&str, OKind); 9] = [
    ("перв", Hard),
    ("втор", Oy),
    ("трет", Soft),
    ("четвёрт", Hard),
    ("пят", Hard),
    ("шест", Oy),
    ("седьм", Oy),
    ("восьм", Oy),
    ("девят", Hard),
];
static ORD_TEENS: [(&str, OKind); 10] = [
    ("десят", Hard),
    ("одиннадцат", Hard),
    ("двенадцат", Hard),
    ("тринадцат", Hard),
    ("четырнадцат", Hard),
    ("пятнадцат", Hard),
    ("шестнадцат", Hard),
    ("семнадцат", Hard),
    ("восемнадцат", Hard),
    ("девятнадцат", Hard),
];
static ORD_TENS: [(&str, OKind); 8] = [
    ("двадцат", Hard),
    ("тридцат", Hard),
    ("сороков", Oy),
    ("пятидесят", Hard),
    ("шестидесят", Hard),
    ("семидесят", Hard),
    ("восьмидесят", Hard),
    ("девяност", Hard),
];
static ORD_HUNDREDS: [(&str, OKind); 9] = [
    ("сот", Hard),
    ("двухсот", Hard),
    ("трёхсот", Hard),
    ("четырёхсот", Hard),
    ("пятисот", Hard),
    ("шестисот", Hard),
    ("семисот", Hard),
    ("восьмисот", Hard),
    ("девятисот", Hard),
];
static ORD_SCALES: [&str; 6] = ["тысячн", "миллионн", "миллиардн", "триллионн", "квадриллионн", "квинтиллионн"];

static HARD_M: Forms = ["ый", "ого", "ому", "ый", "ым", "ом"];
static OY_M: Forms = ["ой", "ого", "ому", "ой", "ым", "ом"];
static HARD_F: Forms = ["ая", "ой", "ой", "ую", "ой", "ой"];
static HARD_N: Forms = ["ое", "ого", "ому", "ое", "ым", "ом"];
static HARD_PL: Forms = ["ые", "ых", "ым", "ые", "ыми", "ых"];
static SOFT_M: Forms = ["ий", "ьего", "ьему", "ий", "ьим", "ьем"];
static SOFT_F: Forms = ["ья", "ьей", "ьей", "ью", "ьей", "ьей"];
static SOFT_N: Forms = ["ье", "ьего", "ьему", "ье", "ьим", "ьем"];
static SOFT_PL: Forms = ["ьи", "ьих", "ьим", "ьи", "ьими", "ьих"];

fn ord_word(out: &mut String, start: usize, stem: &str, kind: OKind, case: Case, gender: Gender, plural: bool) {
    let ci = case.idx();
    let ending = if plural {
        if kind == Soft { SOFT_PL[ci] } else { HARD_PL[ci] }
    } else {
        match (kind, gender) {
            (Hard, Gender::M) => HARD_M[ci],
            (Oy, Gender::M) => OY_M[ci],
            (Soft, Gender::M) => SOFT_M[ci],
            (Soft, Gender::F) => SOFT_F[ci],
            (Soft, Gender::N) => SOFT_N[ci],
            (_, Gender::F) => HARD_F[ci],
            (_, Gender::N) => HARD_N[ci],
        }
    };
    word(out, start, stem);
    out.push_str(ending);
}

fn ord_component(last: u64) -> (&'static str, OKind) {
    match last {
        1..=9 => ORD_UNITS[(last - 1) as usize],
        10..=19 => ORD_TEENS[(last - 10) as usize],
        20..=99 => ORD_TENS[(last / 10 - 2) as usize],
        _ => ORD_HUNDREDS[(last / 100 - 1) as usize],
    }
}

/// Compound form of a 1..=999 group used as a prefix, e.g. 23 -> "двадцатитрёх".
pub fn compound_prefix(g: u32, s: &mut String) {
    static H: [&str; 10] = ["", "сто", "двухсот", "трёхсот", "четырёхсот", "пятисот", "шестисот", "семисот", "восьмисот", "девятисот"];
    static T: [&str; 8] = ["двадцати", "тридцати", "сорока", "пятидесяти", "шестидесяти", "семидесяти", "восьмидесяти", "девяносто"];
    static TE: [&str; 10] = [
        "десяти",
        "одиннадцати",
        "двенадцати",
        "тринадцати",
        "четырнадцати",
        "пятнадцати",
        "шестнадцати",
        "семнадцати",
        "восемнадцати",
        "девятнадцати",
    ];
    static U: [&str; 10] = ["", "одно", "двух", "трёх", "четырёх", "пяти", "шести", "семи", "восьми", "девяти"];
    let h = (g / 100) as usize;
    let t = g % 100;
    s.push_str(H[h]);
    if t >= 20 {
        s.push_str(T[(t / 10 - 2) as usize]);
        s.push_str(U[(t % 10) as usize]);
    } else if t >= 10 {
        s.push_str(TE[(t - 10) as usize]);
    } else {
        s.push_str(U[t as usize]);
    }
}

/// Writes `n` as an ordinal numeral agreeing with the given case/gender/number.
pub fn ordinal(out: &mut String, n: u64, case: Case, gender: Gender, plural: bool, omit_one_thousand: bool) {
    let start = out.len();
    if n == 0 {
        ord_word(out, start, "нулев", Hard, case, gender, plural);
        return;
    }
    let r = n % 1000;
    if r != 0 {
        let last = if r % 100 == 0 {
            r
        } else if r % 100 < 20 || r % 10 == 0 {
            r % 100
        } else {
            r % 10
        };
        let prefix = n - last;
        if prefix > 0 {
            cardinal_at(out, start, prefix, Case::Nom, Gender::M, omit_one_thousand);
        }
        let (stem, kind) = ord_component(last);
        ord_word(out, start, stem, kind, case, gender, plural);
    } else {
        // n is a multiple of 1000: "двухтысячный", "миллионный", ...
        let mut scale_idx = 1usize;
        let mut s = 1000u64;
        while (n / s) % 1000 == 0 {
            s *= 1000;
            scale_idx += 1;
        }
        let g = ((n / s) % 1000) as u32;
        let prefix = n - g as u64 * s;
        if prefix > 0 {
            cardinal_at(out, start, prefix, Case::Nom, Gender::M, omit_one_thousand);
        }
        let mut stem = String::new();
        if !(g == 1 && prefix == 0) {
            compound_prefix(g, &mut stem);
        }
        stem.push_str(ORD_SCALES[scale_idx - 1]);
        ord_word(out, start, &stem, Hard, case, gender, plural);
    }
}

pub fn ordinal_digits(out: &mut String, digits: &str, case: Case, gender: Gender, plural: bool, omit_one_thousand: bool) {
    match digits.parse::<u64>() {
        Ok(n) => ordinal(out, n, case, gender, plural, omit_one_thousand),
        Err(_) => spell_digits(out, digits),
    }
}

// ---------------------------------------------------------------- decimals --

static ZEL_SG: Forms = ["целая", "целой", "целой", "целую", "целой", "целой"];
static ZEL_PL: Forms = ["целых", "целых", "целым", "целых", "целыми", "целых"];
static DENOMINATORS: [&str; 9] =
    ["десят", "сот", "тысячн", "десятитысячн", "стотысячн", "миллионн", "десятимиллионн", "стомиллионн", "миллиардн"];

/// "3,5" -> "три целых пять десятых". The noun that follows (if any) must be
/// in the genitive singular regardless of `case`.
pub fn decimal(out: &mut String, int: &str, frac: &str, case: Case, omit_one_thousand: bool) {
    let start = out.len();
    let int_val = int.parse::<u64>().ok();
    let frac_val = frac.parse::<u64>().ok();
    let (Some(int_val), Some(frac_val), true) = (int_val, frac_val, (1..=9).contains(&frac.len())) else {
        // Unusual shapes: "<int> запятая <digits>".
        cardinal_digits(out, int, case, Gender::M, omit_one_thousand);
        word(out, start, "запятая");
        let mut tmp = String::new();
        spell_digits(&mut tmp, frac);
        word(out, start, &tmp);
        return;
    };
    cardinal_at(out, start, int_val, case, Gender::F, omit_one_thousand);
    let ci = case.idx();
    let q = quant(int_val);
    let zel = if q == Quant::One {
        ZEL_SG[ci]
    } else if case.is_direct() {
        ZEL_PL[1]
    } else {
        ZEL_PL[ci]
    };
    word(out, start, zel);
    cardinal_at(out, start, frac_val, case, Gender::F, omit_one_thousand);
    let stem = DENOMINATORS[frac.len() - 1];
    match quant(frac_val) {
        Quant::One => ord_word(out, start, stem, Hard, case, Gender::F, false),
        _ => {
            let dc = if case.is_direct() { Case::Gen } else { case };
            ord_word(out, start, stem, Hard, dc, Gender::F, true)
        }
    }
}

/// Collective numerals for nouns that only have a plural ("двое суток").
pub fn collective(n: u64) -> Option<&'static str> {
    Some(match n {
        2 => "двое",
        3 => "трое",
        4 => "четверо",
        _ => return None,
    })
}

/// "3/4" -> "три четвёртых", "1/2" -> "одна вторая" (numerator and denominator inflected by `case`).
pub fn fraction(out: &mut String, num: u64, den: u64, case: Case, omit_one_thousand: bool) {
    let start = out.len();
    cardinal_at(out, start, num, case, Gender::F, omit_one_thousand);
    out.push(' ');
    match quant(num) {
        Quant::One => ordinal(out, den, case, Gender::F, false, omit_one_thousand),
        _ => {
            let dc = if case.is_direct() { Case::Gen } else { case };
            ordinal(out, den, dc, Gender::F, true, omit_one_thousand)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Case::*;
    use Gender::*;

    fn card(n: u64, c: Case, g: Gender) -> String {
        let mut s = String::new();
        cardinal(&mut s, n, c, g, false);
        s
    }
    fn ord(n: u64, c: Case, g: Gender) -> String {
        let mut s = String::new();
        ordinal(&mut s, n, c, g, false, false);
        s
    }

    #[test]
    fn cardinals_nominative() {
        assert_eq!(card(0, Nom, M), "ноль");
        assert_eq!(card(1, Nom, F), "одна");
        assert_eq!(card(2, Nom, F), "две");
        assert_eq!(card(2, Nom, M), "два");
        assert_eq!(card(12, Nom, M), "двенадцать");
        assert_eq!(card(175, Nom, M), "сто семьдесят пять");
        assert_eq!(card(539, Nom, M), "пятьсот тридцать девять");
        assert_eq!(card(21766, Nom, M), "двадцать одна тысяча семьсот шестьдесят шесть");
        assert_eq!(card(33851, Nom, M), "тридцать три тысячи восемьсот пятьдесят один");
        assert_eq!(card(1742, Nom, M), "одна тысяча семьсот сорок два");
        assert_eq!(card(35936, Nom, M), "тридцать пять тысяч девятьсот тридцать шесть");
        assert_eq!(card(1_000_000, Nom, M), "один миллион");
        assert_eq!(card(2_000_005, Nom, M), "два миллиона пять");
        assert_eq!(card(5_000_000_000, Nom, M), "пять миллиардов");
        assert_eq!(card(11_000, Nom, M), "одиннадцать тысяч");
    }

    #[test]
    fn cardinals_oblique() {
        assert_eq!(card(15, Gen, M), "пятнадцати");
        assert_eq!(card(2, Gen, M), "двух");
        assert_eq!(card(3, Gen, M), "трёх");
        assert_eq!(card(20, Gen, M), "двадцати");
        assert_eq!(card(1753, Gen, M), "одной тысячи семисот пятидесяти трёх");
        assert_eq!(card(16286, Gen, M), "шестнадцати тысяч двухсот восьмидесяти шести");
        assert_eq!(card(82, Gen, F), "восьмидесяти двух");
        assert_eq!(card(35, Gen, F), "тридцати пяти");
        assert_eq!(card(21, Dat, M), "двадцати одному");
        assert_eq!(card(200, Dat, M), "двумстам");
        assert_eq!(card(50, Ins, M), "пятьюдесятью");
        assert_eq!(card(22_000, Ins, M), "двадцатью двумя тысячами");
        assert_eq!(card(500, Prep, M), "пятистах");
        assert_eq!(card(1_000_000, Gen, M), "одного миллиона");
        assert_eq!(card(2_000_000, Gen, M), "двух миллионов");
        assert_eq!(card(21, Acc, F), "двадцать одну");
    }

    #[test]
    fn ordinals() {
        assert_eq!(ord(1, Nom, N), "первое");
        assert_eq!(ord(3, Gen, N), "третьего");
        assert_eq!(ord(15, Gen, N), "пятнадцатого");
        assert_eq!(ord(30, Gen, N), "тридцатого");
        assert_eq!(ord(31, Gen, N), "тридцать первого");
        assert_eq!(ord(2026, Gen, M), "две тысячи двадцать шестого");
        assert_eq!(ord(2027, Gen, M), "две тысячи двадцать седьмого");
        assert_eq!(ord(2026, Prep, M), "две тысячи двадцать шестом");
        assert_eq!(ord(2, Nom, M), "второй");
        assert_eq!(ord(2, Nom, F), "вторая");
        assert_eq!(ord(40, Nom, N), "сороковое");
        assert_eq!(ord(100, Gen, M), "сотого");
        assert_eq!(ord(125, Nom, M), "сто двадцать пятый");
        assert_eq!(ord(200, Nom, M), "двухсотый");
        assert_eq!(ord(2000, Nom, M), "двухтысячный");
        assert_eq!(ord(1000, Gen, M), "тысячного");
        assert_eq!(ord(1_000_000, Nom, M), "миллионный");
        assert_eq!(ord(23, Ins, M), "двадцать третьим");
        assert_eq!(ord(6, Gen, F), "шестой");
    }

    #[test]
    fn plural_ordinals() {
        let mut s = String::new();
        ordinal(&mut s, 90, Gen, M, true, false);
        assert_eq!(s, "девяностых");
        s.clear();
        ordinal(&mut s, 40, Acc, M, true, false);
        assert_eq!(s, "сороковые");
    }

    #[test]
    fn decimals() {
        let mut s = String::new();
        decimal(&mut s, "3", "5", Nom, false);
        assert_eq!(s, "три целых пять десятых");
        s.clear();
        decimal(&mut s, "1", "1", Nom, false);
        assert_eq!(s, "одна целая одна десятая");
        s.clear();
        decimal(&mut s, "2", "25", Gen, false);
        assert_eq!(s, "двух целых двадцати пяти сотых");
        s.clear();
        decimal(&mut s, "0", "05", Nom, false);
        assert_eq!(s, "ноль целых пять сотых");
    }

    #[test]
    fn fractions() {
        let mut s = String::new();
        fraction(&mut s, 1, 2, Nom, false);
        assert_eq!(s, "одна вторая");
        s.clear();
        fraction(&mut s, 3, 4, Nom, false);
        assert_eq!(s, "три четвёртых");
        s.clear();
        fraction(&mut s, 2, 3, Gen, false);
        assert_eq!(s, "двух третьих");
        s.clear();
        fraction(&mut s, 1, 2, Gen, false);
        assert_eq!(s, "одной второй");
    }

    #[test]
    fn omit_one_thousand() {
        let mut s = String::new();
        cardinal(&mut s, 1753, Nom, M, true);
        assert_eq!(s, "тысяча семьсот пятьдесят три");
    }

    #[test]
    fn quant_rules() {
        assert_eq!(quant(1), Quant::One);
        assert_eq!(quant(21), Quant::One);
        assert_eq!(quant(11), Quant::Many);
        assert_eq!(quant(2), Quant::Few);
        assert_eq!(quant(14), Quant::Many);
        assert_eq!(quant(22), Quant::Few);
        assert_eq!(quant(0), Quant::Many);
        assert_eq!(quant(100), Quant::Many);
    }
}
