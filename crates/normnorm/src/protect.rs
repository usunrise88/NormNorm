//! Protected spans: parts of the text that no stage may touch (markup, placeholders, replacements made by somebody else).
//!
//! The spans are cut out and replaced by single characters of a private-use area. For every stage such a character is a
//! symbol that is neither a letter nor a digit, exactly like markup, so no rule reaches across it and none reads it; the
//! original text goes back in place after the stages have run.

use std::collections::HashMap;
use std::ops::Range;

use crate::pipeline::NormResult;

/// The text with its protected spans replaced.
pub(crate) struct Masked {
    pub text: String,
    holes: HashMap<char, String>,
}

/// Sorted, merged, non-empty spans that start and end on character boundaries.
fn clean(text: &str, spans: &[Range<usize>]) -> Vec<Range<usize>> {
    let mut spans: Vec<Range<usize>> = spans
        .iter()
        .filter(|r| r.start < r.end && r.end <= text.len() && text.is_char_boundary(r.start) && text.is_char_boundary(r.end))
        .cloned()
        .collect();
    spans.sort_by_key(|r| (r.start, r.end));
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(spans.len());
    for r in spans {
        match merged.last_mut() {
            Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
            _ => merged.push(r),
        }
    }
    merged
}

/// The first of three private-use areas that has no character in `text` and room for `count` placeholders.
fn free_base(text: &str, count: u32) -> Option<u32> {
    [(0xE000u32, 0xF8FFu32), (0xF0000, 0xFFFFD), (0x100000, 0x10FFFD)]
        .into_iter()
        .find(|&(first, last)| last - first + 1 >= count && !text.chars().any(|c| (first..=last).contains(&(c as u32))))
        .map(|(first, _)| first)
}

/// Cuts the spans out of `text`. `None` when there is nothing to protect or no free placeholder range was found.
pub(crate) fn mask(text: &str, spans: &[Range<usize>]) -> Option<Masked> {
    let spans = clean(text, spans);
    if spans.is_empty() {
        return None;
    }
    let mut distinct: Vec<&str> = spans.iter().map(|r| &text[r.clone()]).collect();
    distinct.sort_unstable();
    distinct.dedup();
    let base = free_base(text, distinct.len() as u32)?;
    let ids: HashMap<&str, char> = distinct.iter().enumerate().filter_map(|(k, s)| Some((*s, char::from_u32(base + k as u32)?))).collect();
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    for r in &spans {
        out.push_str(&text[copied..r.start]);
        out.push(*ids.get(&text[r.clone()])?);
        copied = r.end;
    }
    out.push_str(&text[copied..]);
    Some(Masked { text: out, holes: ids.into_iter().map(|(s, c)| (c, s.to_string())).collect() })
}

impl Masked {
    /// `s` with every placeholder replaced by the text it stands for.
    pub fn restore(&self, s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        for c in s.chars() {
            match self.holes.get(&c) {
                Some(original) => out.push_str(original),
                None => out.push(c),
            }
        }
        out
    }

    /// Puts the original text back into every string of a result. Spans stay as they were: they are positions in the
    /// text the stages saw, the one with placeholders.
    pub fn restore_result(&self, r: &mut NormResult) {
        r.text = self.restore(&r.text);
        r.source_text = self.restore(&r.source_text);
        for e in r.edits.iter_mut().chain(r.skipped.iter_mut()) {
            e.before = self.restore(&e.before);
            e.after = self.restore(&e.after);
        }
        for issue in &mut r.issues {
            issue.suggestion = issue.suggestion.take().map(|s| self.restore(&s));
            for c in &mut issue.candidates {
                *c = self.restore(c);
            }
        }
    }
}

/// SSML elements whose content is not text to normalize.
const OPAQUE: &[&str] = &["say-as", "phoneme", "sub", "audio", "mark"];

/// Every occurrence of every needle in `text`. Overlaps are merged by the callers.
pub fn find_spans(text: &str, needles: &[&str]) -> Vec<Range<usize>> {
    let mut spans = Vec::new();
    for needle in needles.iter().filter(|n| !n.is_empty()) {
        let mut from = 0;
        while let Some(at) = text[from..].find(needle) {
            spans.push(from + at..from + at + needle.len());
            from += at + needle.len();
        }
    }
    spans
}

/// Tags (`<break time="300ms"/>`, `</b>`) and placeholders (`{client_name}`): what SSML and templates leave in a text.
/// A `<` followed by a digit or a space ("a <5", "x < y") is not a tag. The elements whose content is meant for the speech
/// engine and not for us (`<say-as>`, `<phoneme>`, `<sub>`, `<audio>`) are protected together with it.
pub fn markup_spans(text: &str) -> Vec<Range<usize>> {
    let bytes = text.as_bytes();
    let mut spans = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let (open, close, limit, ok) = match bytes[i] {
            b'<' => (b'<', b'>', 400, bytes.get(i + 1).is_some_and(|c| c.is_ascii_alphabetic() || matches!(c, b'/' | b'!' | b'?'))),
            b'{' => (b'{', b'}', 120, true),
            _ => {
                i += 1;
                continue;
            }
        };
        debug_assert!(bytes[i] == open);
        let end = ok.then(|| bytes[i + 1..].iter().take(limit).take_while(|&&c| c != b'\n').position(|&c| c == close)).flatten();
        match end {
            Some(n) => {
                let mut stop = i + n + 2;
                if open == b'<' && !text[i..stop].ends_with("/>") {
                    let name: String = text[i + 1..stop - 1].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
                    if OPAQUE.contains(&name.as_str()) {
                        if let Some(close) = text[stop..].find(&format!("</{name}>")) {
                            stop += close + name.len() + 3;
                        }
                    }
                }
                spans.push(i..stop);
                i = stop;
            }
            None => i += 1,
        }
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_and_restores() {
        let text = "Ваш <b>заказ</b> на 5 руб. {name}, 5 руб.";
        let spans = markup_spans(text);
        assert_eq!(spans.iter().map(|r| &text[r.clone()]).collect::<Vec<_>>(), ["<b>", "</b>", "{name}"]);
        let m = mask(text, &spans).unwrap();
        assert!(!m.text.contains('<') && !m.text.contains('{'));
        assert_eq!(m.restore(&m.text), text);
    }

    #[test]
    fn overlapping_and_invalid_spans_are_handled() {
        let text = "абвгд";
        // the second span cuts a two-byte letter; the third is out of range
        let m = mask(text, &[0..4, 2..6, 3..4, 1..1, 9..11]).unwrap();
        assert_eq!(m.restore(&m.text), text);
        assert!(mask(text, &[1..1, 20..30]).is_none());
    }

    #[test]
    fn a_placeholder_never_clashes_with_the_text() {
        let text = "\u{e000} ab";
        let span = text.len() - 2..text.len();
        let m = mask(text, std::slice::from_ref(&span)).unwrap();
        assert!(!m.text.ends_with('\u{e000}'));
        assert_eq!(m.restore(&m.text), text);
    }

    #[test]
    fn comparisons_are_not_tags() {
        assert!(markup_spans("если a <5 и b > 3, то x < y").is_empty());
        assert_eq!(markup_spans("<break time=\"1s\"/>").len(), 1);
        let text = r#"читай <say-as interpret-as="digits">1234</say-as> и <b>5</b>"#;
        let found: Vec<&str> = markup_spans(text).iter().map(|r| &text[r.clone()]).collect();
        assert_eq!(found, [r#"<say-as interpret-as="digits">1234</say-as>"#, "<b>", "</b>"]);
        assert!(markup_spans("{незакрытая скобка и длинный текст без конца").is_empty());
    }
}
