//! A user dictionary: whole-word (or whole-phrase) replacements applied before every rule.
//!
//! The file format is one `source=replacement` pair per line (tab works too), `#` starts a comment — compatible with the
//! plain lines of `.dic` files used by other Russian normalizers (wildcards are not supported).
//! A source written entirely in lower case matches regardless of case; otherwise the match is exact.

use std::collections::HashMap;

#[derive(Clone, Debug, Default)]
pub struct Dictionary {
    /// Entries by the lower-cased first character of the source, longest source first.
    by_first: HashMap<char, Vec<Entry>>,
}

#[derive(Clone, Debug)]
struct Entry {
    from: String,
    to: String,
    any_case: bool,
}

fn lower(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

impl Dictionary {
    pub fn new<I, S, T>(pairs: I) -> Self
    where
        I: IntoIterator<Item = (S, T)>,
        S: Into<String>,
        T: Into<String>,
    {
        let mut dict = Dictionary::default();
        for (from, to) in pairs {
            let (from, to) = (from.into(), to.into());
            let Some(first) = from.chars().next() else { continue };
            let any_case = from.chars().all(|c| !c.is_uppercase());
            dict.by_first.entry(lower(first)).or_default().push(Entry { from, to, any_case });
        }
        for entries in dict.by_first.values_mut() {
            entries.sort_by_key(|e| std::cmp::Reverse(e.from.chars().count()));
        }
        dict
    }

    /// Parses `source=replacement` lines (see the module documentation). Lines without a separator are errors.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut pairs = Vec::new();
        for (n, line) in text.lines().enumerate() {
            let line = line.trim_end_matches('\r');
            if line.trim().is_empty() || line.starts_with('#') {
                continue;
            }
            let (from, to) = line
                .split_once('\t')
                .or_else(|| line.split_once('='))
                .ok_or_else(|| format!("dictionary line {}: expected `source=replacement`, got {line:?}", n + 1))?;
            pairs.push((from.trim().to_string(), to.trim().to_string()));
        }
        Ok(Dictionary::new(pairs))
    }

    pub fn is_empty(&self) -> bool {
        self.by_first.is_empty()
    }

    /// The longest entry that matches a whole word (or phrase) of `text` at byte `i`: its length and replacement.
    pub(crate) fn lookup(&self, text: &str, i: usize) -> Option<(usize, String)> {
        let first = text[i..].chars().next()?;
        let entries = self.by_first.get(&lower(first))?;
        for e in entries {
            let Some(len) = matched_len(&text[i..], e) else { continue };
            if text[i + len..].chars().next().is_some_and(char::is_alphanumeric) {
                continue;
            }
            let mut to = e.to.clone();
            if e.any_case && first.is_uppercase() {
                let mut chars = to.chars();
                if let Some(c) = chars.next() {
                    to = c.to_uppercase().chain(chars).collect();
                }
            }
            return Some((len, to));
        }
        None
    }
}

fn matched_len(rest: &str, e: &Entry) -> Option<usize> {
    if !e.any_case {
        return rest.starts_with(&e.from).then_some(e.from.len());
    }
    let mut len = 0;
    let mut have = rest.chars();
    for want in e.from.chars() {
        let c = have.next()?;
        if lower(c) != want {
            return None;
        }
        len += c.len_utf8();
    }
    Some(len)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_words_case_and_longest_first() {
        let d = Dictionary::parse("# brands\nsale2026=сейл двадцать шесть\n1С:ЗУП\tодин эс зуп\nзуп=суп\nWB=вайлдберриз\n").unwrap();
        assert_eq!(d.lookup("SALE2026 скидки", 0), Some((8, "Сейл двадцать шесть".to_string())));
        assert_eq!(d.lookup("1С:ЗУП 3.1", 0).map(|(_, to)| to), Some("один эс зуп".to_string()));
        assert_eq!(d.lookup("зупа", 0), None, "a part of a word is not replaced");
        assert_eq!(d.lookup("wb", 0), None, "a source with capitals matches exactly");
        assert!(Dictionary::parse("no separator").is_err());
    }
}
