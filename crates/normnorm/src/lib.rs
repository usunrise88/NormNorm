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

mod engine;
pub mod grammar;
mod lexicon;
pub mod numerals;
mod rules;
mod text;

use std::borrow::Cow;

use engine::Engine;
pub use engine::{Edit, Options, Report, Rule, Warning};
use lexicon::{Lexicon, default_lexicon};

/// A text normalizer. Cheap to create, `Send + Sync`, share it between threads.
#[derive(Clone, Debug)]
pub struct Normalizer {
    opts: Options,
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
        Normalizer { opts }
    }

    pub fn options(&self) -> &Options {
        &self.opts
    }

    /// Normalizes `text`. Returns the input unchanged (borrowed) if there was nothing to do.
    pub fn normalize<'a>(&self, text: &'a str) -> Cow<'a, str> {
        let mut e = Engine::new(default_lexicon(), self.opts, text, false);
        e.run();
        e.finish().0
    }

    /// Like [`normalize`](Self::normalize), but also reports every edit and warning.
    pub fn normalize_report(&self, text: &str) -> Report {
        let mut e = Engine::new(default_lexicon(), self.opts, text, true);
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
