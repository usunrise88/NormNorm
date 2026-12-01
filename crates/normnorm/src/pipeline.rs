//! The full pipeline: core -> agreement -> grammar -> orthoepy, and its traceable result.

use std::ops::Range;

pub use crate::check::{GrammarMode, Issue};
use crate::engine::{Rule, Warning};
pub use crate::orthoepy::{OrthoLexicon, OrthoepyMode};

/// Pipeline stage that produced an edit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Numbers, dates, abbreviations (the existing normalizer).
    Core,
    /// Case and gender agreement.
    Agreement,
    Grammar,
    Orthoepy,
}

/// One change, traceable to its stage and rule.
#[derive(Clone, Debug, PartialEq)]
pub struct StageEdit {
    pub stage: Stage,
    /// Byte range in the text this stage received: the input for `Core`, the core's output for
    /// `Agreement`, the output of `Agreement` for `Grammar`, [`NormResult::source_text`] for `Orthoepy`.
    pub span: Range<usize>,
    pub rule_id: String,
    pub before: String,
    pub after: String,
    /// 0..=1; core edits that had to guess are 0.5.
    pub confidence: f32,
}

/// Result of [`Normalizer::process`](crate::Normalizer::process).
#[derive(Clone, Debug)]
pub struct NormResult {
    /// The string for TTS.
    pub text: String,
    /// After grammar, before orthoepy: the reference for ASR checks (never score ASR against `text`,
    /// or «ево» counts as an error).
    pub source_text: String,
    /// Applied edits of every stage, in pipeline order.
    pub edits: Vec<StageEdit>,
    /// Grammar findings that were not auto-fixed.
    pub issues: Vec<Issue>,
    /// Places a rule looked at and deliberately left alone (uncertain or ambiguous).
    pub skipped: Vec<StageEdit>,
    /// Core warnings (non-existent dates, ...).
    pub warnings: Vec<Warning>,
}

pub(crate) fn rule_id(r: Rule) -> &'static str {
    match r {
        Rule::Cardinal => "cardinal",
        Rule::Ordinal => "ordinal",
        Rule::Decimal => "decimal",
        Rule::Money => "money",
        Rule::Date => "date",
        Rule::Time => "time",
        Rule::Phone => "phone",
        Rule::Address => "address",
        Rule::Unit => "unit",
        Rule::Percent => "percent",
        Rule::Year => "year",
        Rule::Acronym => "acronym",
        Rule::Abbreviation => "abbreviation",
        Rule::Yo => "yo",
        Rule::Symbol => "symbol",
        Rule::Latin => "latin",
        Rule::Url => "url",
        Rule::Dictionary => "dictionary",
    }
}
