//! NormNorm — Russian text normalization for TTS.
//!
//! ```
//! let n = normnorm::Normalizer::new();
//! assert_eq!(
//!     n.normalize("в течение 2 часов"),
//!     "в течение двух часов"
//! );
//! ```
//!
//! The core is a single left-to-right pass: every number, abbreviation and
//! acronym is rewritten according to its context (governing preposition,
//! following noun, neighbouring month names, ...). It needs no external data
//! at run time — all dictionaries are embedded.
//!
//! Each part can be switched on its own: the core ([`Options::core`]), and the opt-in stages that run after it
//! (see [`Normalizer::process`]). **Agreement** ([`AgreementMode`]) corrects case and gender endings over the
//! OpenCorpora dictionary:
//!
//! ```
//! use normnorm::{AgreementMode, Normalizer, Options, SpeakerGender};
//! let n = Normalizer::with_options(Options {
//!     core: false,
//!     agreement: AgreementMode::Fix,
//!     speaker: Some(SpeakerGender::Female),
//!     ..Options::default()
//! });
//! assert_eq!(n.normalize("Понял, ваша заявка принят."), "Поняла, ваша заявка принята.");
//! ```
//!
//! Two more stages:
//! **grammar** (`off | check | fix`) checks case and ending agreement, and **orthoepy**
//! (`off | safe | full`) respells words into their spoken form for TTS engines that only see
//! spelling («его» → «ево», «что» → «што», «учится» → «учица»).
//!
//! ```
//! use normnorm::{Normalizer, Options, OrthoepyMode, GrammarMode};
//! let n = Normalizer::with_options(Options { orthoepy: OrthoepyMode::Safe, grammar: GrammarMode::Fix, ..Options::default() });
//! let r = n.process("Что у вас 5 задолженности?");
//! assert_eq!(r.source_text, "Что у вас пять задолженностей?");
//! assert_eq!(r.text, "Што у вас пять задолженностей?");
//! ```

mod agreement;
mod check;
mod dict;
mod dictionary;
mod engine;
pub mod grammar;
mod lexicon;
pub mod morph;
pub mod names;
pub mod numerals;
mod orthoepy;
mod pipeline;
mod protect;
mod rules;
mod settings;
mod split;
mod text;

use std::borrow::Cow;
use std::sync::Arc;

pub use agreement::{AgreementMode, AgreementRules, SpeakerGender};
pub use dictionary::Dictionary;
use engine::Engine;
pub use engine::{Edit, Options, Report, Rule, Warning};
use lexicon::{Lexicon, default_lexicon};
pub use pipeline::{GrammarMode, Issue, NormResult, OrthoLexicon, OrthoepyMode, Stage, StageEdit};
pub use protect::{find_spans, markup_spans};
pub use settings::SETTINGS;
pub use split::sentence_end;

/// A text normalizer. Cheap to create, `Send + Sync`, share it between threads.
#[derive(Clone, Debug)]
pub struct Normalizer {
    opts: Options,
    lexicon: Option<Arc<OrthoLexicon>>,
    dictionary: Option<Arc<Dictionary>>,
}

impl Default for Normalizer {
    fn default() -> Self {
        Self::new()
    }
}

impl Normalizer {
    pub fn new() -> Self {
        Self::with_options(Options::default())
    }

    pub fn with_options(opts: Options) -> Self {
        // Parse the embedded dictionaries now so the first `normalize` call is not slower.
        let _ = default_lexicon();
        if opts.agreement != AgreementMode::Off {
            dict::analyze("и");
        }
        if opts.orthoepy != OrthoepyMode::Off {
            let _ = OrthoLexicon::builtin();
        }
        Normalizer { opts, lexicon: None, dictionary: None }
    }

    /// Sets a user orthoepy lexicon; it is checked first and wins over every rule.
    pub fn with_lexicon(mut self, lexicon: OrthoLexicon) -> Self {
        self.lexicon = Some(Arc::new(lexicon));
        self
    }

    /// Adds the user's replacements: product names, brands, anything the rules cannot know how to read.
    ///
    /// ```
    /// let dict = normnorm::Dictionary::new([("1С:ЗУП", "один эс зуп")]);
    /// let n = normnorm::Normalizer::new().with_dictionary(dict);
    /// assert_eq!(n.normalize("Опыт в 1С:ЗУП"), "Опыт в один эс зуп");
    /// ```
    pub fn with_dictionary(mut self, dictionary: Dictionary) -> Self {
        self.dictionary = (!dictionary.is_empty()).then(|| Arc::new(dictionary));
        self
    }

    pub fn options(&self) -> &Options {
        &self.opts
    }

    /// Normalizes `text` (the core, then the agreement, grammar and orthoepy stages enabled in the options).
    /// Returns the input unchanged (borrowed) if there was nothing to do.
    pub fn normalize<'a>(&self, text: &'a str) -> Cow<'a, str> {
        if self.opts.skip_markup {
            return self.normalize_protected(text, &[]);
        }
        self.normalize_plain(text)
    }

    /// Like [`normalize`](Self::normalize), but the byte ranges `protected` (and the markup, with
    /// [`Options::skip_markup`]) come out exactly as they went in: no stage reads, rewrites or looks through them.
    ///
    /// ```
    /// let n = normnorm::Normalizer::new();
    /// let text = "Долг 5 руб. по {contract}, срок 2 дня";
    /// let keep = normnorm::find_spans(text, &["{contract}"]);
    /// assert_eq!(n.normalize_protected(text, &keep), "Долг пять рублей по {contract}, срок два дня");
    /// ```
    pub fn normalize_protected<'a>(&self, text: &'a str, protected: &[std::ops::Range<usize>]) -> Cow<'a, str> {
        let mut spans = protected.to_vec();
        if self.opts.skip_markup {
            spans.extend(markup_spans(text));
        }
        match protect::mask(text, &spans) {
            None => self.normalize_plain(text),
            Some(masked) => {
                let restored = masked.restore(&self.normalize_plain(&masked.text));
                if restored == text { Cow::Borrowed(text) } else { Cow::Owned(restored) }
            }
        }
    }

    fn normalize_plain<'a>(&self, text: &'a str) -> Cow<'a, str> {
        let core_only =
            self.opts.agreement == AgreementMode::Off && self.opts.grammar == GrammarMode::Off && self.opts.orthoepy == OrthoepyMode::Off;
        if core_only {
            if !self.opts.core {
                return Cow::Borrowed(text);
            }
            let mut e = Engine::new(default_lexicon(), self.opts, text, false);
            e.dictionary = self.dictionary.clone();
            e.run();
            return e.finish().0;
        }
        let report = self.normalize_report(text);
        let r = self.post(&report.output, &report.edits);
        if r.text == text { Cow::Borrowed(text) } else { Cow::Owned(r.text) }
    }

    /// Runs the whole pipeline (core -> agreement -> grammar -> orthoepy) and reports every edit of every stage.
    pub fn process(&self, text: &str) -> NormResult {
        if self.opts.skip_markup {
            return self.process_protected(text, &[]);
        }
        self.process_plain(text)
    }

    /// [`process`](Self::process) with protected byte ranges (see [`normalize_protected`](Self::normalize_protected)).
    /// The texts of the result have the originals in place; the `span`s are positions in the text the stages saw, in
    /// which every protected piece is one character.
    pub fn process_protected(&self, text: &str, protected: &[std::ops::Range<usize>]) -> NormResult {
        let mut spans = protected.to_vec();
        if self.opts.skip_markup {
            spans.extend(markup_spans(text));
        }
        match protect::mask(text, &spans) {
            None => self.process_plain(text),
            Some(masked) => {
                let mut r = self.process_plain(&masked.text);
                masked.restore_result(&mut r);
                r
            }
        }
    }

    fn process_plain(&self, text: &str) -> NormResult {
        let report = self.normalize_report(text);
        let mut edits: Vec<StageEdit> = report
            .edits
            .iter()
            .map(|e| StageEdit {
                stage: Stage::Core,
                span: e.src.clone(),
                rule_id: pipeline::rule_id(e.rule).to_string(),
                before: text[e.src.clone()].to_string(),
                after: report.output[e.out.clone()].to_string(),
                confidence: if e.uncertain { 0.5 } else { 1.0 },
            })
            .collect();
        let mut r = self.post(&report.output, &report.edits);
        edits.append(&mut r.edits);
        r.edits = edits;
        r.warnings = report.warnings;
        r
    }

    /// Agreement, grammar and orthoepy on the core's output.
    fn post(&self, core: &str, core_edits: &[Edit]) -> NormResult {
        let frozen: Vec<std::ops::Range<usize>> = core_edits
            .iter()
            .filter(|e| matches!(e.rule, Rule::Acronym | Rule::Latin | Rule::Url | Rule::Phone | Rule::Symbol | Rule::Dictionary))
            .map(|e| e.out.clone())
            .collect();
        let agreed = agreement::run(core, self.opts.agreement, self.opts.agreement_rules, self.opts.speaker, self.opts.restore_yo, &frozen);
        let (source, grammar_edits, grammar_issues) =
            check::run(&agreed.text, self.opts.grammar, self.opts.grammar_fix_threshold, &agreed.frozen);
        let mut edits = agreed.edits;
        edits.extend(grammar_edits);
        let mut issues = agreed.issues;
        issues.extend(grammar_issues);
        let mut skipped = Vec::new();
        let text = orthoepy::apply(&source, self.opts.orthoepy, self.lexicon.as_deref(), &mut edits, &mut skipped).into_owned();
        NormResult { text, source_text: source, edits, issues, skipped, warnings: Vec::new() }
    }

    /// Like [`normalize`](Self::normalize) for the core stage only, but also reports every edit and warning.
    /// [`process`](Self::process) reports all stages.
    /// With `Options::core` off the report is the input itself, with no edits.
    pub fn normalize_report(&self, text: &str) -> Report {
        if !self.opts.core {
            return Report { output: text.to_string(), edits: Vec::new(), warnings: Vec::new() };
        }
        let mut e = Engine::new(default_lexicon(), self.opts, text, true);
        e.dictionary = self.dictionary.clone();
        e.run();
        let (out, edits, warnings) = e.finish();
        Report { output: out.into_owned(), edits, warnings }
    }
}

/// Written abbreviations the core knows (units, addresses, stand-alone ones), lowercase, each with a trailing dot,
/// sorted and without duplicates: `["г.", "коп.", "руб.", "тел.", ...]`. A sentence splitter that is going to feed the
/// normalizer must not cut after them (`1753 р. 35 к.`). Keys with a space inside and symbols (`$`, `%`, `°`) are left out.
pub fn abbreviations() -> Vec<String> {
    let lex = default_lexicon();
    let mut out: Vec<String> = lex
        .abbr
        .keys()
        .chain(lex.unit_abbr.keys())
        .chain(lex.addr.keys())
        .filter(|k| k.chars().any(char::is_alphabetic) && !k.chars().any(char::is_whitespace))
        .map(|k| {
            let k = k.to_lowercase();
            if k.ends_with('.') { k } else { format!("{k}.") }
        })
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Normalizes `text` with default options.
pub fn normalize(text: &str) -> Cow<'_, str> {
    Normalizer::new().normalize(text)
}

#[allow(dead_code)]
fn _assert_lexicon_is_sync() {
    fn is_sync<T: Sync>() {}
    is_sync::<Lexicon>();
}
