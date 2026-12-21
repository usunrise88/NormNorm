//! Orthoepy mode: respells words into their spoken form for TTS engines that only see spelling
//! ("его" -> "ево", "что" -> "што", "учится" -> "учица").
//!
//! Order of precedence for a word: the user lexicon, the built-in lexicon (`data/orthoepy.tsv`),
//! then the rules. Precision first: a word the rules are not sure about is left alone and logged
//! as skipped.

use std::borrow::Cow;
use std::sync::OnceLock;

use crate::lexicon::FxMap;
use crate::morph::{analyze_adj, match_case};
use crate::pipeline::{Stage, StageEdit};
use crate::text::{is_cyr, is_cyr_upper, is_vowel, lowercase_into, read_cyr_word};

/// How much respelling to do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OrthoepyMode {
    /// No respelling.
    #[default]
    Off,
    /// The lexicon plus high-precision rules (-тся/-ться).
    Safe,
    /// Adds the morphology-dependent rules (-ого/-его of adjectives) and the hard-е loanwords.
    Full,
}

impl std::str::FromStr for OrthoepyMode {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "off" => Ok(OrthoepyMode::Off),
            "safe" => Ok(OrthoepyMode::Safe),
            "full" => Ok(OrthoepyMode::Full),
            _ => Err(format!("orthoepy mode must be off, safe or full, not {s:?}")),
        }
    }
}

#[derive(Clone, Debug)]
struct Entry {
    respelling: String,
    rule: String,
    full_only: bool,
}

/// A respelling lexicon: the built-in one, or a user override file.
#[derive(Clone, Debug, Default)]
pub struct OrthoLexicon {
    exact: FxMap<String, Entry>,
    /// Same keys with "ё" replaced by "е".
    plain: FxMap<String, Entry>,
}

const ADJ_HARD: [&str; 12] = ["ый", "ая", "ое", "ые", "ого", "ой", "ому", "ым", "ую", "ом", "ых", "ыми"];
const ADJ_SIB: [&str; 12] = ["ий", "ая", "ее", "ие", "его", "ей", "ему", "им", "ую", "ем", "их", "ими"];

impl OrthoLexicon {
    /// The built-in lexicon.
    pub fn builtin() -> &'static OrthoLexicon {
        static L: OnceLock<OrthoLexicon> = OnceLock::new();
        L.get_or_init(|| OrthoLexicon::parse(include_str!("../data/orthoepy.tsv"), true).expect("data/orthoepy.tsv"))
    }

    /// Parses a user lexicon: one entry per line, `word<TAB>respelling[<TAB>rule id]`; `#` starts a comment.
    /// A respelling equal to the word protects the word from every rule. `<stem>ый*` / `<stem>ий*`
    /// expand to all adjective forms.
    pub fn parse_user(tsv: &str) -> Result<OrthoLexicon, String> {
        OrthoLexicon::parse(tsv, false)
    }

    /// Reads a user lexicon file (UTF-8 TSV, see [`parse_user`](Self::parse_user)).
    pub fn from_file(path: impl AsRef<std::path::Path>) -> Result<OrthoLexicon, String> {
        let p = path.as_ref();
        let s = std::fs::read_to_string(p).map_err(|e| format!("cannot read {}: {e}", p.display()))?;
        OrthoLexicon::parse_user(&s).map_err(|e| format!("{}: {e}", p.display()))
    }

    fn parse(src: &str, builtin: bool) -> Result<OrthoLexicon, String> {
        let mut lex = OrthoLexicon::default();
        for (n, line) in src.lines().enumerate() {
            let line = line.trim_end_matches('\r');
            if line.trim().is_empty() || line.trim_start().starts_with('#') {
                continue;
            }
            let c: Vec<&str> = line.split('\t').map(str::trim).collect();
            if c.len() < 2 || c[0].is_empty() || c[1].is_empty() {
                return Err(format!("line {}: expected `word<TAB>respelling[<TAB>rule id]`", n + 1));
            }
            let rule = c.get(2).filter(|s| !s.is_empty()).map(|s| s.to_string()).unwrap_or_else(|| "user".to_string());
            let full_only = builtin && c.get(3) == Some(&"full");
            let word = c[0].to_lowercase();
            let resp = c[1].to_lowercase();
            let expand = |w: &str, ends: &[&str; 12], suffix: &str| -> Option<Vec<(String, String)>> {
                let ws = w.strip_suffix(suffix)?;
                let rs = resp.strip_suffix(suffix)?;
                Some(
                    ends.iter()
                        .map(|e| {
                            let mut r = format!("{rs}{e}");
                            if let Some(b) = r.strip_suffix("ого") {
                                r = format!("{b}ово");
                            } else if let Some(b) = r.strip_suffix("его") {
                                r = format!("{b}ево");
                            }
                            (format!("{ws}{e}"), r)
                        })
                        .collect(),
                )
            };
            let pairs = if word.ends_with("ый*") {
                expand(&word, &ADJ_HARD, "ый*").ok_or_else(|| format!("line {}: both sides must end in ый*", n + 1))?
            } else if word.ends_with("ий*") {
                expand(&word, &ADJ_SIB, "ий*").ok_or_else(|| format!("line {}: both sides must end in ий*", n + 1))?
            } else {
                vec![(word, resp.clone())]
            };
            for (w, r) in pairs {
                let e = Entry { respelling: r, rule: rule.clone(), full_only };
                lex.plain.entry(w.replace('ё', "е")).or_insert_with(|| e.clone());
                lex.exact.entry(w).or_insert(e);
            }
        }
        Ok(lex)
    }

    /// Is `lower` the output of a respelling in this lexicon?
    fn produces(&self, lower: &str) -> bool {
        static REV: OnceLock<std::collections::HashSet<String>> = OnceLock::new();
        let rev = REV.get_or_init(|| OrthoLexicon::builtin().exact.values().map(|e| e.respelling.clone()).collect());
        rev.contains(lower)
    }

    fn get(&self, lower: &str) -> Option<&Entry> {
        self.exact.get(lower).or_else(|| self.plain.get(&lower.replace('ё', "е")))
    }

    pub fn len(&self) -> usize {
        self.exact.len()
    }

    pub fn is_empty(&self) -> bool {
        self.exact.is_empty()
    }
}

/// Does a lowercase word look like the output of orthoepy («ево», «красново», «што»)? Re-running the
/// pipeline on its own output must not "correct" such words.
pub(crate) fn is_respelled(lower: &str) -> bool {
    if OrthoLexicon::builtin().produces(lower) {
        return true;
    }
    for (resp, orig) in [("ово", "ого"), ("ево", "его")] {
        if let Some(stem) = lower.strip_suffix(resp) {
            let o = format!("{stem}{orig}");
            if analyze_adj(lower).is_empty() && !analyze_adj(&o).is_empty() {
                return true;
            }
        }
    }
    false
}

/// Words in -ого that are not genitive adjectives: adverbs, short forms, interjections.
const OGO_EXCLUDE: &[&str] = &[
    "много",
    "немного",
    "премного",
    "строго",
    "нестрого",
    "дорого",
    "недорого",
    "задорого",
    "убого",
    "полого",
    "отлого",
    "долго",
    "недолго",
    "туго",
    "ого",
    "эго",
    "лего",
    "того",
];

/// Is the word part of something that must stay verbatim (an e-mail, a URL, a code, mixed scripts)?
fn in_verbatim_chunk(text: &str, ws: usize, we: usize) -> bool {
    // a no-break space is two bytes: step over the whole character
    let start = text[..ws].char_indices().rev().find(|(_, c)| c.is_whitespace()).map_or(0, |(i, c)| i + c.len_utf8());
    let end = text[we..].find(char::is_whitespace).map_or(text.len(), |i| we + i);
    text[start..end]
        .chars()
        .any(|c| c.is_ascii_alphanumeric() || matches!(c, '@' | '/' | '\\' | '_' | '#' | '=' | '&' | '%' | '~' | '|' | '<' | '>'))
}

fn starts_sentence(text: &str, ws: usize) -> bool {
    let before = text[..ws].trim_end();
    before.is_empty() || before.ends_with(['.', '!', '?', '…', '\n', ':', '"', '«', '—', '-'])
}

/// Applies orthoepic respelling to `text`.
pub(crate) fn apply<'a>(
    text: &'a str,
    mode: OrthoepyMode,
    user: Option<&OrthoLexicon>,
    edits: &mut Vec<StageEdit>,
    skipped: &mut Vec<StageEdit>,
) -> Cow<'a, str> {
    if mode == OrthoepyMode::Off {
        return Cow::Borrowed(text);
    }
    let builtin = OrthoLexicon::builtin();
    let mut out = String::new();
    let mut copied = 0;
    let mut lower = String::new();
    let mut i = 0;
    while i < text.len() {
        let c = match text[i..].chars().next() {
            Some(c) => c,
            None => break,
        };
        if !is_cyr(c) {
            i += c.len_utf8();
            continue;
        }
        let ws = i;
        let we = read_cyr_word(text, ws);
        i = we;
        // a word glued to Latin letters or digits ("Wi-Fi-роутер", "5кг") is not ours
        let prev = text[..ws].chars().next_back();
        let next = text[we..].chars().next();
        if prev.is_some_and(|p| p.is_alphanumeric() && !is_cyr(p)) || next.is_some_and(|n| n.is_alphanumeric() && !is_cyr(n)) {
            continue;
        }
        if in_verbatim_chunk(text, ws, we) {
            continue;
        }
        let word = &text[ws..we];
        lowercase_into(&mut lower, word);
        // the whole word first: the lexicon knows some compounds ("кое-что", "что-то")
        let whole = lookup(text, ws, word, &lower, true, mode, user, builtin, skipped);
        let parts: Vec<(usize, usize, Option<(String, String, f32)>)> = match whole {
            Lookup::Protected => continue,
            Lookup::Rep(r) => vec![(ws, we, Some(r))],
            Lookup::None if !word.contains('-') => continue,
            // a compound the lexicon does not know ("интернет-магазин", "бизнес-ланч", "чего-то"):
            // every part is a word of its own
            Lookup::None => {
                let mut v = Vec::new();
                let mut ps = ws;
                for (k, part) in word.split('-').enumerate() {
                    let pe = ps + part.len();
                    lowercase_into(&mut lower, part);
                    if let Lookup::Rep(r) = lookup(text, ps, part, &lower, k == 0, mode, user, builtin, skipped) {
                        v.push((ps, pe, Some(r)));
                    }
                    ps = pe + 1;
                }
                v
            }
        };
        for (ps, pe, rep) in parts {
            let Some((r, rule, conf)) = rep else { continue };
            let piece = &text[ps..pe];
            let r = match_case(piece, &r);
            if r == piece {
                continue;
            }
            out.push_str(&text[copied..ps]);
            out.push_str(&r);
            copied = pe;
            edits.push(StageEdit {
                stage: Stage::Orthoepy,
                span: ps..pe,
                rule_id: rule,
                before: piece.to_string(),
                after: r,
                confidence: conf,
            });
        }
    }
    if copied == 0 {
        return Cow::Borrowed(text);
    }
    out.push_str(&text[copied..]);
    Cow::Owned(out)
}

enum Lookup {
    /// the user lexicon keeps the word as it is
    Protected,
    Rep((String, String, f32)),
    None,
}

/// What to read instead of `word` (`lower` is its lowercase): the user lexicon, the built-in one, then the rules.
/// `head` is false for the second and later parts of a compound: a capital letter there is a name, not the start
/// of a sentence, so the rules leave it alone.
#[allow(clippy::too_many_arguments)]
fn lookup(
    text: &str,
    ws: usize,
    word: &str,
    lower: &str,
    head: bool,
    mode: OrthoepyMode,
    user: Option<&OrthoLexicon>,
    builtin: &OrthoLexicon,
    skipped: &mut Vec<StageEdit>,
) -> Lookup {
    if let Some(e) = user.and_then(|u| u.get(lower)) {
        if e.respelling != lower {
            return Lookup::Rep((e.respelling.clone(), e.rule.clone(), 1.0));
        }
        return Lookup::Protected;
    }
    if let Some(e) = builtin.get(lower) {
        if !e.full_only || mode == OrthoepyMode::Full {
            return Lookup::Rep((e.respelling.clone(), e.rule.clone(), 0.99));
        }
    }
    if lower.contains('-') || (!head && word.chars().next().is_some_and(is_cyr_upper)) {
        return Lookup::None;
    }
    match rules(text, ws, word, lower, mode, skipped) {
        Some(r) => Lookup::Rep(r),
        None => Lookup::None,
    }
}

fn rules(
    text: &str,
    ws: usize,
    word: &str,
    lower: &str,
    mode: OrthoepyMode,
    skipped: &mut Vec<StageEdit>,
) -> Option<(String, String, f32)> {
    let n = lower.chars().count();
    // tsya: -тся / -ться after a vowel are verb endings, read [ца]
    for suf in ["ться", "тся"] {
        if let Some(stem) = lower.strip_suffix(suf) {
            if n >= 5 && stem.chars().next_back().is_some_and(is_vowel) {
                return Some((format!("{stem}ца"), "tsya".to_string(), 0.95));
            }
        }
    }
    if mode != OrthoepyMode::Full {
        return None;
    }
    // gen_ogo: genitive/accusative of adjectives, participles and ordinal numerals
    let (stem, rep) = if let Some(s) = lower.strip_suffix("ого") {
        (s, "ово")
    } else {
        let s = lower.strip_suffix("его")?;
        (s, "ево")
    };
    if n < 5 || OGO_EXCLUDE.contains(&lower) {
        return None;
    }
    let adj = analyze_adj(lower).iter().any(|r| matches!(r.case, crate::grammar::Case::Gen | crate::grammar::Case::Acc));
    if !adj {
        return None;
    }
    let skip = |reason: &str, skipped: &mut Vec<StageEdit>| {
        skipped.push(StageEdit {
            stage: Stage::Orthoepy,
            span: ws..ws + word.len(),
            rule_id: format!("gen_ogo: {reason}"),
            before: word.to_string(),
            after: word.to_string(),
            confidence: 0.5,
        });
    };
    if word.chars().next().is_some_and(is_cyr_upper) {
        // a capitalized word may be a surname (Живаго, Толстого); only the lexicon may touch it
        if !starts_sentence(text, ws) || word.chars().skip(1).any(is_cyr_upper) {
            skip("capitalized, may be a surname", skipped);
            return None;
        }
    }
    Some((format!("{stem}{rep}"), "gen_ogo".to_string(), 0.85))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(s: &str, mode: OrthoepyMode) -> String {
        let mut e = Vec::new();
        let mut k = Vec::new();
        apply(s, mode, None, &mut e, &mut k).into_owned()
    }

    #[test]
    fn basics() {
        assert_eq!(run("Что его нет сегодня?", OrthoepyMode::Safe), "Што ево нет севодня?");
        assert_eq!(run("Он учится, ему нравится учиться", OrthoepyMode::Safe), "Он учица, ему нравица учица");
        assert_eq!(run("красного цвета и много строго", OrthoepyMode::Full), "красново цвета и много строго");
        assert_eq!(run("красного цвета", OrthoepyMode::Safe), "красного цвета");
        assert_eq!(run("тест кафе", OrthoepyMode::Safe), "тест кафе");
        assert_eq!(run("тест кафе", OrthoepyMode::Full), "тэст кафэ");
        assert_eq!(run("info@что.рф что", OrthoepyMode::Safe), "info@что.рф што");
        assert_eq!(run("Доктор Живаго и Толстого", OrthoepyMode::Full), "Доктор Живаго и Толстого");
    }

    #[test]
    fn hyphen_compounds() {
        assert_eq!(run("интернет-магазин", OrthoepyMode::Full), "интэрнэт-магазин");
        assert_eq!(run("Интернет-магазин", OrthoepyMode::Full), "Интэрнэт-магазин");
        assert_eq!(run("кафе-бар и тест-драйв", OrthoepyMode::Full), "кафэ-бар и тэст-драйв");
        assert_eq!(run("чего-то красно-белого", OrthoepyMode::Full), "чево-то красно-белово");
        assert_eq!(run("Что-то, кое-что", OrthoepyMode::Safe), "Што-то, кое-што");
        // a capital after the hyphen is a name: only the lexicon may touch it
        assert_eq!(run("Иванова-Толстого", OrthoepyMode::Full), "Иванова-Толстого");
        assert_eq!(run("интернет-магазин", OrthoepyMode::Safe), "интернет-магазин");
        // one edit per changed part, spans inside the word
        let mut e = Vec::new();
        let mut k = Vec::new();
        let s = "в интернет-кафе";
        assert_eq!(apply(s, OrthoepyMode::Full, None, &mut e, &mut k), "в интэрнэт-кафэ");
        assert_eq!(e.len(), 2);
        assert_eq!(&s[e[0].span.clone()], "интернет");
        assert_eq!(&s[e[1].span.clone()], "кафе");
    }

    #[test]
    fn user_lexicon() {
        let u = OrthoLexicon::parse_user("что\tчто\nдождь\tдошть\tcustom\n").unwrap();
        let mut e = Vec::new();
        let mut k = Vec::new();
        assert_eq!(apply("что дождь", OrthoepyMode::Safe, Some(&u), &mut e, &mut k), "что дошть");
        assert_eq!(e[0].rule_id, "custom");
    }
}
