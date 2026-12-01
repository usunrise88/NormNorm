//! A `Normalizer` from a list of settings written as text: `key=value`, one per line. This is the form in which another
//! program (a Python service, a configuration file of a robot) hands the options over, so it is strict: an unknown key or a
//! value that does not fit is an error that names what was meant, never a silent default.
//!
//! In a value `\n`, `\t` and `\\` stand for a newline, a tab and a backslash, so a multi-line dictionary fits on one line.

use crate::{AgreementMode, AgreementRules, Dictionary, GrammarMode, Normalizer, Options, OrthoLexicon, OrthoepyMode, SpeakerGender};

/// Every key, with its default and what it does; the order is the order of the documentation.
pub const SETTINGS: &[(&str, &str, &str)] = &[
    ("core", "true", "number, date, money, address and abbreviation normalization"),
    ("skip_markup", "false", "leave <tags> and {placeholders} exactly as written"),
    ("agreement", "off", "off | check | fix: case and gender endings over the dictionary"),
    ("agreement_rules", "all", "phrases,numerals,verbs,pronouns,predicates,relative"),
    ("speaker", "none", "female | male | none: the gender of the voice, for «я поняла»"),
    ("orthoepy", "off", "off | safe | full: respell words as they are spoken"),
    ("grammar", "off", "off | check | fix: the older, narrower agreement checks"),
    ("grammar_threshold", "0.8", "the least confidence of a grammar fix"),
    ("restore_yo", "true", "restore «ё» in the words of the dictionary"),
    ("expand_acronyms", "true", "ТЭЦ → «тэц», СГК → «эс гэ ка»"),
    ("phone_pauses", "true", "commas between the groups of a phone number"),
    ("translit_latin", "false", "transliterate Latin words that are not known"),
    ("omit_one_thousand", "false", "1753 → «тысяча семьсот...» instead of «одна тысяча...»"),
    ("unitless_money", "true", "«в размере 16286,82» → rubles and kopecks"),
    ("strict_dates", "false", "leave dates that do not exist (31.11.2026) alone"),
    ("street_numerals_genitive", "true", "«пл. 40 лет Октября» → «сорока лет»"),
    ("read_versions", "true", "«версия 1.10.12» is read, not left as written"),
    ("dictionary", "", "replacements, lines `source=reading`"),
    ("lexicon", "", "orthoepy lexicon, lines `word<TAB>respelling`"),
];

fn flag(key: &str, value: &str) -> Result<bool, String> {
    match value {
        "true" | "1" | "yes" | "on" => Ok(true),
        "false" | "0" | "no" | "off" => Ok(false),
        _ => Err(format!("{key}: expected true or false, got {value:?}")),
    }
}

fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        match (c, chars.clone().next()) {
            ('\\', Some('n')) => {
                out.push('\n');
                chars.next();
            }
            ('\\', Some('t')) => {
                out.push('\t');
                chars.next();
            }
            ('\\', Some('\\')) => {
                out.push('\\');
                chars.next();
            }
            _ => out.push(c),
        }
    }
    out
}

impl Normalizer {
    /// Builds a normalizer from `key=value` lines, see [`SETTINGS`] for the keys. Blank lines and lines that start with `#`
    /// are skipped.
    ///
    /// ```
    /// let n = normnorm::Normalizer::from_settings("agreement=fix\ncore=false\nspeaker=female").unwrap();
    /// assert_eq!(n.normalize("Я понял, заявка принят."), "Я поняла, заявка принята.");
    /// assert!(normnorm::Normalizer::from_settings("agrement=fix").unwrap_err().contains("agreement"));
    /// ```
    pub fn from_settings(text: &str) -> Result<Normalizer, String> {
        let mut opts = Options::default();
        let (mut dictionary, mut lexicon) = (None, None);
        let mut seen: Vec<&str> = Vec::new();
        for (n, line) in text.lines().enumerate() {
            let line = line.trim_end_matches('\r');
            if line.trim().is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, raw)) = line.split_once('=') else {
                return Err(format!("settings line {}: expected key=value, got {line:?}", n + 1));
            };
            let key = key.trim();
            let value = raw.trim();
            if seen.contains(&key) {
                return Err(format!("{key}: given twice"));
            }
            seen.push(key);
            match key {
                "core" => opts.core = flag(key, value)?,
                "skip_markup" => opts.skip_markup = flag(key, value)?,
                "agreement" => opts.agreement = value.parse::<AgreementMode>()?,
                "agreement_rules" => opts.agreement_rules = value.parse::<AgreementRules>()?,
                "speaker" => {
                    opts.speaker = match value {
                        "" | "none" => None,
                        _ => Some(value.parse::<SpeakerGender>()?),
                    }
                }
                "orthoepy" => opts.orthoepy = value.parse::<OrthoepyMode>()?,
                "grammar" => opts.grammar = value.parse::<GrammarMode>()?,
                "grammar_threshold" => {
                    opts.grammar_fix_threshold = value
                        .parse::<f32>()
                        .ok()
                        .filter(|v| (0.0..=1.0).contains(v))
                        .ok_or_else(|| format!("grammar_threshold: expected a number from 0 to 1, got {value:?}"))?
                }
                "restore_yo" => opts.restore_yo = flag(key, value)?,
                "expand_acronyms" => opts.expand_acronyms = flag(key, value)?,
                "phone_pauses" => opts.phone_pauses = flag(key, value)?,
                "translit_latin" => opts.translit_latin = flag(key, value)?,
                "omit_one_thousand" => opts.omit_one_thousand = flag(key, value)?,
                "unitless_money" => opts.unitless_money = flag(key, value)?,
                "strict_dates" => opts.strict_dates = flag(key, value)?,
                "street_numerals_genitive" => opts.street_numerals_genitive = flag(key, value)?,
                "read_versions" => opts.read_versions = flag(key, value)?,
                "dictionary" => dictionary = Some(Dictionary::parse(&unescape(raw.trim_start()))?),
                "lexicon" => lexicon = Some(OrthoLexicon::parse_user(&unescape(raw.trim_start()))?),
                _ => {
                    let valid: Vec<&str> = SETTINGS.iter().map(|s| s.0).collect();
                    let close = valid.iter().find(|v| v.starts_with(&key[..key.len().min(4)]) || key.starts_with(&v[..v.len().min(4)]));
                    return Err(match close {
                        Some(v) => format!("unknown setting {key:?}; did you mean {v:?}? valid: {}", valid.join(", ")),
                        None => format!("unknown setting {key:?}; valid: {}", valid.join(", ")),
                    });
                }
            }
        }
        let mut n = Normalizer::with_options(opts);
        if let Some(d) = dictionary {
            n = n.with_dictionary(d);
        }
        if let Some(l) = lexicon {
            n = n.with_lexicon(l);
        }
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_from_text() {
        let n = Normalizer::from_settings("# a robot\ncore=false\nagreement = fix\nagreement_rules=phrases,numerals\n\nspeaker=none\n")
            .unwrap();
        assert_eq!(n.options().agreement, AgreementMode::Fix);
        assert!(!n.options().core);
        assert_eq!(n.normalize("к директор"), "к директору");
        assert_eq!(n.normalize("заявка принят"), "заявка принят", "the predicates rule is off");
    }

    #[test]
    fn dictionary_and_lexicon_fit_on_a_line() {
        let n = Normalizer::from_settings("dictionary=1С:ЗУП=один эс зуп\\nWB=вайлдберриз\nskip_markup=true").unwrap();
        assert_eq!(n.normalize("в 1С:ЗУП и WB {x}"), "в один эс зуп и вайлдберриз {x}");
        let n = Normalizer::from_settings("orthoepy=safe\nlexicon=что\\tчто").unwrap();
        assert_eq!(n.normalize("Что? Его."), "Что? Ево.", "a word that maps to itself is protected");
    }

    #[test]
    fn mistakes_are_named() {
        for (text, needle) in [
            ("agrement=fix", "agreement"),
            ("agreement=fixx", "off, check or fix"),
            ("core=maybe", "true or false"),
            ("speaker=robot", "female or male"),
            ("grammar_threshold=2", "0 to 1"),
            ("core=true\ncore=false", "twice"),
            ("just words", "key=value"),
            ("agreement_rules=phrases,nothing", "unknown agreement rule"),
            ("dictionary=no separator", "expected `source=replacement`"),
        ] {
            let err = Normalizer::from_settings(text).unwrap_err();
            assert!(err.contains(needle), "{text:?}: {err}");
        }
    }

    #[test]
    fn every_documented_key_is_accepted() {
        let all: String = SETTINGS.iter().filter(|s| !s.1.is_empty() && s.0 != "speaker").map(|s| format!("{}={}\n", s.0, s.1)).collect();
        Normalizer::from_settings(&all).unwrap();
    }
}
