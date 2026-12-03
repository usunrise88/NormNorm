//! Python bindings: `import normnorm`.
//!
//! ```python
//! normnorm.process(text, *, core=True, grammar="off", grammar_threshold=0.8, orthoepy="off", restore_yo=True) -> dict
//! normnorm.abbreviations() -> list[str]
//! normnorm.version() -> str
//! ```
//!
//! `process` returns `{"text", "source_text", "edits", "skipped"}`. Every edit is
//! `{"stage": "core"|"grammar"|"orthoepy", "start", "end", "before", "after", "rule_id", "confidence"}` where `start` and
//! `end` are **character** (Unicode scalar) indices into the text *that stage received*: the input for `core`, the core's
//! output for `grammar`, `source_text` for `orthoepy`. The edits of a stage ascend and do not overlap, so replacing
//! `text[start:end]` by `after` for each of them, last to first, rebuilds the stage's output. Byte offsets are turned into
//! character indices here, so the Python side never meets an index inside a UTF-8 sequence.

use std::panic::{AssertUnwindSafe, catch_unwind};

use normnorm::{GrammarMode, Normalizer, Options, OrthoepyMode, Stage, StageEdit};
use pyo3::exceptions::{PyRuntimeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList};

fn stage_name(stage: Stage) -> &'static str {
    match stage {
        Stage::Core => "core",
        // off here: the binding does not expose the agreement stage, so it never reports an edit
        Stage::Agreement => "agreement",
        Stage::Grammar => "grammar",
        Stage::Orthoepy => "orthoepy",
    }
}

/// Byte offset -> character index for one text.
struct Chars {
    /// `table[b]` = number of characters that start before byte `b` (length: bytes + 1).
    table: Vec<u32>,
}

impl Chars {
    fn of(text: &str) -> Chars {
        let mut table = Vec::with_capacity(text.len() + 1);
        let mut n = 0u32;
        for (i, _) in text.char_indices() {
            while table.len() <= i {
                table.push(n);
            }
            n += 1;
        }
        while table.len() <= text.len() {
            table.push(n);
        }
        Chars { table }
    }

    fn at(&self, byte: usize) -> usize {
        self.table[byte.min(self.table.len() - 1)] as usize
    }
}

/// The text a stage produced, rebuilt from the edits it reports (byte ranges in `input`).
fn rebuild(input: &str, edits: &[&StageEdit]) -> String {
    let mut out = String::with_capacity(input.len() + 16);
    let mut pos = 0;
    for e in edits {
        let (s, t) = (e.span.start, e.span.end);
        if s < pos || t < s || t > input.len() || !input.is_char_boundary(s) || !input.is_char_boundary(t) {
            continue; // an edit that does not fit: the Python side sees that the stages do not rebuild the text and refuses it
        }
        out.push_str(&input[pos..s]);
        out.push_str(&e.after);
        pos = t;
    }
    out.push_str(&input[pos..]);
    out
}

fn edit_dict<'py>(py: Python<'py>, e: &StageEdit, chars: &Chars) -> PyResult<Bound<'py, PyDict>> {
    let d = PyDict::new(py);
    d.set_item("stage", stage_name(e.stage))?;
    d.set_item("start", chars.at(e.span.start))?;
    d.set_item("end", chars.at(e.span.end))?;
    d.set_item("before", &e.before)?;
    d.set_item("after", &e.after)?;
    d.set_item("rule_id", &e.rule_id)?;
    d.set_item("confidence", e.confidence)?;
    Ok(d)
}

fn edits_list<'py>(py: Python<'py>, edits: &[&StageEdit], input: &str) -> PyResult<Vec<Bound<'py, PyDict>>> {
    if edits.is_empty() {
        return Ok(Vec::new());
    }
    let chars = Chars::of(input);
    edits.iter().map(|e| edit_dict(py, e, &chars)).collect()
}

fn of_stage(edits: &[StageEdit], stage: Stage) -> Vec<&StageEdit> {
    edits.iter().filter(|e| e.stage == stage).collect()
}

/// Runs the pipeline. The keyword names are the contract with Forge and SecondChain.
#[pyfunction]
#[pyo3(signature = (text, *, core = true, grammar = "off", grammar_threshold = 0.8, orthoepy = "off", restore_yo = true))]
fn process<'py>(
    py: Python<'py>,
    text: &str,
    core: bool,
    grammar: &str,
    grammar_threshold: f32,
    orthoepy: &str,
    restore_yo: bool,
) -> PyResult<Bound<'py, PyDict>> {
    let grammar: GrammarMode = grammar.parse().map_err(PyValueError::new_err)?;
    let orthoepy: OrthoepyMode = orthoepy.parse().map_err(PyValueError::new_err)?;
    if !(0.0..=1.0).contains(&grammar_threshold) {
        return Err(PyValueError::new_err(format!("grammar_threshold must be between 0 and 1, not {grammar_threshold}")));
    }
    let opts = Options { core, grammar, grammar_fix_threshold: grammar_threshold, orthoepy, restore_yo, ..Options::default() };
    // A panic in the library must not take the interpreter's thread down as an exception nobody expects: it is an error like any other.
    let result = catch_unwind(AssertUnwindSafe(|| Normalizer::with_options(opts).process(text)))
        .map_err(|_| PyRuntimeError::new_err("normnorm panicked while processing the text"))?;

    let core_edits = of_stage(&result.edits, Stage::Core);
    let grammar_edits = of_stage(&result.edits, Stage::Grammar);
    let ortho_edits = of_stage(&result.edits, Stage::Orthoepy);
    let skipped_grammar = of_stage(&result.skipped, Stage::Grammar);
    let skipped_ortho = of_stage(&result.skipped, Stage::Orthoepy);
    let skipped_core = of_stage(&result.skipped, Stage::Core);
    // the grammar stage received the core's output, which the result does not carry: it is the input with the core's edits made
    let core_out = if grammar_edits.is_empty() && skipped_grammar.is_empty() { String::new() } else { rebuild(text, &core_edits) };

    let mut edits = edits_list(py, &core_edits, text)?;
    edits.extend(edits_list(py, &grammar_edits, &core_out)?);
    edits.extend(edits_list(py, &ortho_edits, &result.source_text)?);
    let mut skipped = edits_list(py, &skipped_core, text)?;
    skipped.extend(edits_list(py, &skipped_grammar, &core_out)?);
    skipped.extend(edits_list(py, &skipped_ortho, &result.source_text)?);

    let out = PyDict::new(py);
    out.set_item("text", &result.text)?;
    out.set_item("source_text", &result.source_text)?;
    out.set_item("edits", PyList::new(py, edits)?)?;
    out.set_item("skipped", PyList::new(py, skipped)?)?;
    Ok(out)
}

/// Written abbreviations (`["г.", "коп.", ...]`) for a sentence splitter.
#[pyfunction]
fn abbreviations() -> Vec<String> {
    normnorm::abbreviations()
}

/// The version of the library.
#[pyfunction]
fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[pymodule(name = "normnorm")]
fn normnorm_py(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(process, m)?)?;
    m.add_function(wrap_pyfunction!(abbreviations, m)?)?;
    m.add_function(wrap_pyfunction!(version, m)?)?;
    Ok(())
}
