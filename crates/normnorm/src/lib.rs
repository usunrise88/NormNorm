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
//! Two opt-in stages run after the core (see [`Normalizer::process`]); the core itself can be switched off
//! (`Options::core`) so that each of the three stages works on its own:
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

use engine::Engine;
pub use engine::{Edit, Options, Report, Rule, Warning};
use lexicon::{Lexicon, default_lexicon};
pub use pipeline::{GrammarMode, Issue, NormResult, OrthoLexicon, OrthoepyMode, Stage, StageEdit};

/// A text normalizer. Cheap to create, `Send + Sync`, share it between threads.
#[derive(Clone, Debug)]
pub struct Normalizer {
    opts: Options,
    lexicon: Option<Arc<OrthoLexicon>>,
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
        Normalizer { opts, lexicon: None }
    }

    /// Sets a user orthoepy lexicon; it is checked first and wins over every rule.
    pub fn with_lexicon(mut self, lexicon: OrthoLexicon) -> Self {
        self.lexicon = Some(Arc::new(lexicon));
        self
    }

    pub fn options(&self) -> &Options {
        &self.opts
    }

    /// Normalizes `text` (core, then the grammar and orthoepy stages if enabled in the options).
    /// Returns the input unchanged (borrowed) if there was nothing to do.
    pub fn normalize<'a>(&self, text: &'a str) -> Cow<'a, str> {
        if self.opts.grammar == GrammarMode::Off && self.opts.orthoepy == OrthoepyMode::Off {
            if !self.opts.core {
                return Cow::Borrowed(text);
            }
            let mut e = Engine::new(default_lexicon(), self.opts, text, false);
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
            .filter(|e| matches!(e.rule, Rule::Acronym | Rule::Latin | Rule::Url | Rule::Phone | Rule::Symbol))
            .map(|e| e.out.clone())
            .collect();
        let (source, mut edits, issues) = check::run(core, self.opts.grammar, self.opts.grammar_fix_threshold, &frozen);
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
