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
//! Two opt-in stages run after the core (see [`Normalizer::process`]):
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

mod check;
mod dictionary;
mod engine;
pub mod grammar;
mod lexicon;
pub mod morph;
pub mod names;
pub mod numerals;
mod orthoepy;
mod pipeline;
mod rules;
mod text;

use std::borrow::Cow;
use std::sync::Arc;

pub use dictionary::Dictionary;
use engine::Engine;
pub use engine::{Edit, Options, Report, Rule, Warning};
use lexicon::{Lexicon, default_lexicon};
pub use pipeline::{GrammarMode, Issue, NormResult, OrthoLexicon, OrthoepyMode, Stage, StageEdit};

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

    /// Normalizes `text` (core, then the grammar and orthoepy stages if enabled in the options).
    /// Returns the input unchanged (borrowed) if there was nothing to do.
    pub fn normalize<'a>(&self, text: &'a str) -> Cow<'a, str> {
        if self.opts.grammar == GrammarMode::Off && self.opts.orthoepy == OrthoepyMode::Off {
            let mut e = Engine::new(default_lexicon(), self.opts, text, false);
            e.dictionary = self.dictionary.clone();
            e.run();
            return e.finish().0;
        }
        let report = self.normalize_report(text);
        let r = self.post(&report.output, &report.edits);
        if r.text == text { Cow::Borrowed(text) } else { Cow::Owned(r.text) }
    }

    /// Runs the whole pipeline (core -> grammar -> orthoepy) and reports every edit of every stage.
    pub fn process(&self, text: &str) -> NormResult {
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

    /// Grammar and orthoepy on the core's output.
    fn post(&self, core: &str, core_edits: &[Edit]) -> NormResult {
        let frozen: Vec<std::ops::Range<usize>> = core_edits
            .iter()
            .filter(|e| matches!(e.rule, Rule::Acronym | Rule::Latin | Rule::Url | Rule::Phone | Rule::Symbol | Rule::Dictionary))
            .map(|e| e.out.clone())
            .collect();
        let (source, mut edits, issues) = check::run(core, self.opts.grammar, self.opts.grammar_fix_threshold, &frozen);
        let mut skipped = Vec::new();
        let text = orthoepy::apply(&source, self.opts.orthoepy, self.lexicon.as_deref(), &mut edits, &mut skipped).into_owned();
        NormResult { text, source_text: source, edits, issues, skipped, warnings: Vec::new() }
    }

    /// Like [`normalize`](Self::normalize) for the core stage only, but also reports every edit and warning.
    /// [`process`](Self::process) reports all stages.
    pub fn normalize_report(&self, text: &str) -> Report {
        let mut e = Engine::new(default_lexicon(), self.opts, text, true);
        e.dictionary = self.dictionary.clone();
        e.run();
        let (out, edits, warnings) = e.finish();
        Report { output: out.into_owned(), edits, warnings }
    }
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
