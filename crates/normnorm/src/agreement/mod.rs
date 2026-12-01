//! Case and gender agreement: an opt-in stage of its own, independent of number normalization. It is meant for text that
//! is mostly right already (replies of a language model), so precision comes first:
//!
//! * a construction is an error only when **no** combination of dictionary readings makes it right;
//! * it is fixed only when **one** correction stands out; otherwise it is reported with the candidates;
//! * words the dictionary does not know, names in the middle of a sentence, markup and stressed words are not rewritten.
//!
//! The rules look at neighbouring words and simple clauses, there is no full parse: noun phrases (with the case their
//! preposition asks for), numerals, verb government, pronouns after prepositions, subject and predicate, a genitive
//! after nouns such as "конец" or "срок", "который", and the gender of a speaker's own forms.

mod words;

use std::ops::Range;

use crate::check::Issue;
use crate::dict::{self, Analysis, Tag, pos};
use crate::grammar::{Case, Gender};
use crate::pipeline::{Stage, StageEdit};
use words::*;

/// What the agreement stage does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AgreementMode {
    #[default]
    Off,
    /// Report findings, change nothing.
    Check,
    /// Apply the corrections that have a single candidate.
    Fix,
}

impl std::str::FromStr for AgreementMode {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "off" => Ok(Self::Off),
            "check" => Ok(Self::Check),
            "fix" => Ok(Self::Fix),
            _ => Err(format!("agreement mode must be off, check or fix, got {s:?}")),
        }
    }
}

/// The gender of the voice that speaks the text: its own "я понял" / "рада помочь" must agree with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpeakerGender {
    Female,
    Male,
}

impl SpeakerGender {
    fn gender(self) -> Gender {
        match self {
            Self::Female => Gender::F,
            Self::Male => Gender::M,
        }
    }
}

impl std::str::FromStr for SpeakerGender {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "female" | "f" => Ok(Self::Female),
            "male" | "m" => Ok(Self::Male),
            _ => Err(format!("speaker must be female or male, got {s:?}")),
        }
    }
}

/// Which checks of the agreement stage run. Every rule is on by default; a rollout may start with a few.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AgreementRules(u8);

impl AgreementRules {
    /// Adjective and noun, preposition and noun: "новый квартира", "к директор".
    pub const PHRASES: Self = Self(1);
    /// A number and its noun: "5 задолженности".
    pub const NUMERALS: Self = Self(2);
    /// What a verb asks for: "благодарим вам", "позвоните оператора".
    pub const VERBS: Self = Self(4);
    /// A personal pronoun after a preposition: "к вы".
    pub const PRONOUNS: Self = Self(8);
    /// Subject and predicate: "специалист приедут", "заявка принят".
    pub const PREDICATES: Self = Self(16);
    /// "который" and the noun it refers to.
    pub const RELATIVE: Self = Self(32);
    pub const ALL: Self = Self(63);

    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

impl Default for AgreementRules {
    fn default() -> Self {
        Self::ALL
    }
}

impl std::ops::BitOr for AgreementRules {
    type Output = Self;
    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

/// A comma-separated list: `phrases,numerals,verbs,pronouns,predicates,relative`, or `all`.
impl std::str::FromStr for AgreementRules {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        let mut rules = Self(0);
        for name in s.split(',').map(str::trim).filter(|n| !n.is_empty()) {
            rules = rules
                | match name {
                    "all" => Self::ALL,
                    "phrases" => Self::PHRASES,
                    "numerals" => Self::NUMERALS,
                    "verbs" => Self::VERBS,
                    "pronouns" => Self::PRONOUNS,
                    "predicates" => Self::PREDICATES,
                    "relative" => Self::RELATIVE,
                    _ => {
                        return Err(format!(
                            "unknown agreement rule {name:?}: phrases, numerals, verbs, pronouns, predicates, relative or all"
                        ));
                    }
                };
        }
        Ok(rules)
    }
}

const SURE: f32 = 0.9;
const UNSURE: f32 = 0.6;

struct Tok {
    start: usize,
    end: usize,
    /// A number written with digits.
    number: bool,
    /// Lowercase, without stress marks; replaced when the word is corrected.
    form: String,
    reads: Vec<Analysis>,
    /// The dictionary form of every reading.
    lemmas: Vec<String>,
    cap: bool,
    /// A word of a spelled-out number (a numeral, an ordinal, a fraction): the core wrote it, it is not prose.
    numeric: bool,
    /// Never rewritten: a protected span, a word with stress marks, a name in the middle of a sentence.
    locked: bool,
    changed: bool,
}

/// Words between two punctuation marks.
struct Clause {
    words: Range<usize>,
    /// Index of the sentence.
    sentence: usize,
    /// The mark before it: ',' ':' '«' ... or '.' at the start of a sentence.
    after: char,
}

/// New forms for some words of a phrase.
type Change = Vec<(usize, String)>;

/// What the words of a sentence say about the prepositions in it.
#[derive(Default, Clone, Copy)]
struct Sentence {
    start: usize,
    end: usize,
    motion: bool,
    location: bool,
    with: bool,
    from: bool,
    hit: bool,
    /// An animate noun that can be a subject.
    someone: bool,
}

struct Doc<'t> {
    text: &'t str,
    toks: Vec<Tok>,
    clauses: Vec<Clause>,
    sentences: Vec<Sentence>,
    issues: Vec<Issue>,
    edits: Vec<StageEdit>,
    apply: bool,
    keep_yo: bool,
}

pub(crate) struct Outcome {
    pub text: String,
    pub edits: Vec<StageEdit>,
    pub issues: Vec<Issue>,
    /// The protected spans, moved to their places in `text`.
    pub frozen: Vec<Range<usize>>,
}

/// Runs the stage. `frozen`: byte ranges that must not be rewritten (spelled-out acronyms, URLs, the user's replacements).
pub(crate) fn run(
    text: &str,
    mode: AgreementMode,
    rules: AgreementRules,
    speaker: Option<SpeakerGender>,
    yo: bool,
    frozen: &[Range<usize>],
) -> Outcome {
    if mode == AgreementMode::Off {
        return Outcome { text: text.to_string(), edits: Vec::new(), issues: Vec::new(), frozen: frozen.to_vec() };
    }
    let (toks, clauses) = tokenize(text, frozen);
    let apply = mode == AgreementMode::Fix;
    let mut doc = Doc { text, toks, clauses, sentences: Vec::new(), issues: Vec::new(), edits: Vec::new(), apply, keep_yo: yo };
    doc.index_sentences();
    if let Some(speaker) = speaker {
        doc.speaker(speaker.gender());
    }
    for c in 0..doc.clauses.len() {
        if rules.contains(AgreementRules::PRONOUNS) {
            doc.pronouns(c);
        }
        if rules.contains(AgreementRules::VERBS) {
            doc.government(c);
        }
        // the nouns after numbers are looked at once, whichever of the two rules does it
        let counted = if rules.contains(AgreementRules::NUMERALS) { doc.numerals(c) } else { doc.counted(c) };
        if rules.contains(AgreementRules::PHRASES) {
            doc.phrases(c, &counted);
        }
        if rules.contains(AgreementRules::RELATIVE) {
            doc.relative(c);
        }
        if rules.contains(AgreementRules::PREDICATES) {
            doc.predicate(c);
        }
    }
    let out = if doc.apply { doc.render(0, text.len()) } else { text.to_string() };
    doc.issues.sort_by_key(|i| i.span.start);
    // a protected span is never rewritten, only shifted by what changed before it
    let mut shifts: Vec<(usize, isize)> = Vec::new();
    let mut total = 0isize;
    for (i, t) in doc.toks.iter().enumerate().filter(|(_, t)| doc.apply && t.changed) {
        total += doc.replacement(i, &t.form).len() as isize - (t.end - t.start) as isize;
        shifts.push((t.end, total));
    }
    let moved = |at: usize| {
        let n = shifts.partition_point(|&(end, _)| end <= at);
        n.checked_sub(1).map_or(at, |k| at.saturating_add_signed(shifts[k].1))
    };
    let frozen = frozen.iter().map(|r| moved(r.start)..moved(r.end)).collect();
    Outcome { text: out, edits: doc.edits, issues: doc.issues, frozen }
}

// ---------------------------------------------------------------- tokens

fn is_ru(c: char) -> bool {
    matches!(c, 'а'..='я' | 'А'..='Я' | 'ё' | 'Ё')
}

/// The end of a tag or a placeholder that opens at `at`.
fn markup_end(text: &str, at: usize) -> Option<usize> {
    let close = match text[at..].chars().next()? {
        '<' => '>',
        '{' => '}',
        _ => return None,
    };
    let rest = &text[at + 1..];
    let n = rest.find(['\n', close])?;
    (n <= 300 && rest[n..].starts_with(close)).then_some(at + 1 + n + 1)
}

fn tokenize(text: &str, frozen: &[Range<usize>]) -> (Vec<Tok>, Vec<Clause>) {
    let mut toks: Vec<Tok> = Vec::new();
    let mut clauses: Vec<Clause> = Vec::new();
    let (mut first, mut sentence, mut after) = (0, 0, '.');
    let mut sentence_has_words = false;
    let mut i = 0;
    while let Some(c) = text[i..].chars().next() {
        let at = i;
        i += c.len_utf8();
        if let Some(end) = markup_end(text, at) {
            i = end;
            continue;
        }
        let stress = |c: char| c == '+' || c == '\u{301}';
        if is_ru(c) || (c == '+' && text[i..].chars().next().is_some_and(is_ru)) {
            while let Some(d) = text[i..].chars().next() {
                let inner_hyphen = d == '-' && text[i + 1..].chars().next().is_some_and(is_ru);
                if !(is_ru(d) || stress(d) || inner_hyphen) {
                    break;
                }
                i += d.len_utf8();
            }
            let raw = &text[at..i];
            let form: String = raw.chars().filter(|&c| !stress(c)).flat_map(char::to_lowercase).collect();
            let cap = raw.chars().find(|c| is_ru(*c)).is_some_and(char::is_uppercase);
            let glued = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '\\' | '@' | '_'));
            let latin_hyphen = text[..at].ends_with('-') && glued(text[..at - 1].chars().next_back());
            let locked = raw.chars().any(stress)
                || latin_hyphen
                || (cap && sentence_has_words)
                || frozen.iter().any(|r| r.start < i && at < r.end)
                || glued(text[..at].chars().next_back())
                || glued(text[i..].chars().next());
            let (reads, lemmas) = readings(&form, cap);
            let listed = |list: &[&str]| lemmas.iter().any(|l| list.contains(&l.as_str()));
            let ordinal = reads
                .iter()
                .zip(&lemmas)
                .any(|(a, l)| a.tag.pos() == pos::ADJF && a.tag.ordinal() && (l.ends_with("ый") || l.ends_with("ой") || l.ends_with("ий")));
            let numeric = ordinal
                || listed(NUMERALS_ONE)
                || listed(NUMERALS_FEW)
                || listed(NUMERALS_MANY)
                || listed(FRACTIONS)
                || listed(NUMBER_PARTS);
            sentence_has_words = true;
            toks.push(Tok {
                start: at,
                end: i,
                number: false,
                form,
                reads,
                lemmas,
                cap,
                numeric,
                locked: locked || numeric,
                changed: false,
            });
        } else if c.is_ascii_digit() {
            let b = text.as_bytes();
            let digit = |k: usize| b.get(k).is_some_and(u8::is_ascii_digit);
            while digit(i)
                || (matches!(b.get(i), Some(b'.' | b',')) && digit(i + 1))
                || (b.get(i) == Some(&b' ') && digit(i + 1) && digit(i + 2) && digit(i + 3) && !digit(i + 4))
            {
                i += 1;
            }
            sentence_has_words = true;
            let form = text[at..i].replace(' ', "");
            let (reads, lemmas) = (Vec::new(), Vec::new());
            toks.push(Tok {
                start: at,
                end: i,
                number: true,
                form,
                reads,
                lemmas,
                cap: false,
                numeric: true,
                locked: true,
                changed: false,
            });
        } else {
            let ends_sentence = matches!(c, '.' | '!' | '?' | '…' | '\n');
            let breaks = ends_sentence
                || matches!(c, ',' | ';' | ':' | '(' | ')' | '«' | '»' | '"' | '“' | '”' | '—' | '–')
                || (c == '-' && text[..at].ends_with(' ') && text[i..].starts_with(' '));
            if !breaks {
                continue;
            }
            if toks.len() > first {
                clauses.push(Clause { words: first..toks.len(), sentence, after });
                first = toks.len();
                after = c;
            }
            if ends_sentence {
                if sentence_has_words {
                    sentence += 1;
                    sentence_has_words = false;
                }
                after = '.';
            } else if toks.len() == first {
                after = if after == '.' { after } else { c };
            }
        }
    }
    if toks.len() > first {
        clauses.push(Clause { words: first..toks.len(), sentence, after });
    }
    (toks, clauses)
}

/// The dictionary readings of a word and their lemmas. Abbreviations, and names of lowercase words, are left out.
fn readings(form: &str, cap: bool) -> (Vec<Analysis>, Vec<String>) {
    let mut reads = dict::analyze(form);
    reads.retain(|a| !a.tag.abbreviation() && (cap || !a.tag.proper()));
    let lemmas = reads.iter().map(Analysis::lemma).collect();
    (reads, lemmas)
}

// ---------------------------------------------------------------- features

/// Does a modifier form agree with a noun form?
fn agrees(modifier: Tag, noun: Tag) -> bool {
    let (Some(case), Some(plural)) = (noun.case(), noun.plural()) else { return false };
    modifier.case() == Some(case)
        && modifier.plural() == Some(plural)
        && (plural || noun.gender().is_none() || modifier.gender() == noun.gender())
        && (case != Case::Acc || modifier.animate().is_none() || noun.animate().is_none() || modifier.animate() == noun.animate())
}

/// The candidate closest to the current word: the longest common beginning ("человек" before "людей" for "человека",
/// "ближайшее" before "близкое" for "ближайший"), then an ordinary form before a rare one, then the nearest length.
fn closest(current: &str, forms: Vec<(String, bool)>) -> Option<String> {
    let length = current.chars().count();
    forms
        .into_iter()
        .min_by_key(|(f, rare)| {
            let shared = f.chars().zip(current.chars()).take_while(|(a, b)| a == b || (*a == 'ё' && *b == 'е')).count();
            (usize::MAX - shared, *rare, f.chars().count().abs_diff(length))
        })
        .map(|(f, _)| f)
}

fn same(a: &str, b: &str) -> bool {
    a.chars().map(|c| if c == 'ё' { 'е' } else { c }).eq(b.chars().map(|c| if c == 'ё' { 'е' } else { c }))
}

fn match_case(original: &str, word: &str) -> String {
    let mut letters = original.chars().filter(|c| is_ru(*c));
    let first = letters.next().is_some_and(char::is_uppercase);
    if first && original.chars().count() > 1 && letters.all(char::is_uppercase) {
        return word.to_uppercase();
    }
    let mut chars = word.chars();
    match chars.next() {
        Some(c) if first => c.to_uppercase().chain(chars).collect(),
        _ => word.to_string(),
    }
}

/// Personal pronouns: lemma, forms by case, the forms after a preposition.
const PRONOUNS: &[(&str, [&str; 6], [&str; 6])] = &[
    ("я", ["я", "меня", "мне", "меня", "мной", "мне"], ["я", "меня", "мне", "меня", "мной", "мне"]),
    ("ты", ["ты", "тебя", "тебе", "тебя", "тобой", "тебе"], ["ты", "тебя", "тебе", "тебя", "тобой", "тебе"]),
    ("он", ["он", "его", "ему", "его", "им", "нём"], ["он", "него", "нему", "него", "ним", "нём"]),
    ("она", ["она", "её", "ей", "её", "ей", "ней"], ["она", "неё", "ней", "неё", "ней", "ней"]),
    ("мы", ["мы", "нас", "нам", "нас", "нами", "нас"], ["мы", "нас", "нам", "нас", "нами", "нас"]),
    ("вы", ["вы", "вас", "вам", "вас", "вами", "вас"], ["вы", "вас", "вам", "вас", "вами", "вас"]),
    ("они", ["они", "их", "им", "их", "ими", "них"], ["они", "них", "ним", "них", "ними", "них"]),
];

fn case_index(c: Case) -> usize {
    ALL_CASES.iter().position(|&x| x == c).unwrap_or(0)
}

/// (pronoun row, case, whether it is the form used after a preposition) for every reading of a pronoun form.
fn pronoun(form: &str) -> Vec<(usize, Case, bool)> {
    let mut found = Vec::new();
    for (row, (_, bare, after)) in PRONOUNS.iter().enumerate() {
        for (k, &case) in ALL_CASES.iter().enumerate() {
            for (table, prepositional) in [(bare, false), (after, true)] {
                if same(table[k], form) {
                    found.push((row, case, prepositional));
                }
            }
        }
    }
    found
}

/// The context a noun phrase stands in: the cases it may be in, and the cases a correction may produce.
struct Context {
    allowed: Vec<Case>,
    produce: Vec<Case>,
    preposition: Option<&'static str>,
    /// The case comes from a noun ("конец месяца"), a weaker sign than a preposition.
    after_noun: Option<usize>,
}

impl Context {
    fn of(case: Case) -> Context {
        Context { allowed: vec![case], produce: vec![case], preposition: None, after_noun: None }
    }
}

impl Doc<'_> {
    fn form(&self, i: usize) -> &str {
        &self.toks[i].form
    }

    fn has(&self, i: usize, part: u8) -> bool {
        self.toks[i].reads.iter().any(|a| a.tag.pos() == part)
    }

    fn reads(&self, i: usize, parts: &[u8]) -> Vec<Analysis> {
        self.toks[i].reads.iter().filter(|a| parts.contains(&a.tag.pos())).copied().collect()
    }

    fn nouns(&self, i: usize) -> Vec<Analysis> {
        self.reads(i, &[pos::NOUN])
    }

    fn modifiers_of(&self, i: usize) -> Vec<Analysis> {
        self.reads(i, &[pos::ADJF, pos::PRTF])
    }

    fn lemma_in(&self, i: usize, list: &[&str]) -> bool {
        self.toks[i].lemmas.iter().any(|l| list.contains(&l.as_str()))
    }

    /// Only spaces and tags between the two words.
    fn adjacent(&self, i: usize, j: usize) -> bool {
        if j != i + 1 || j >= self.toks.len() {
            return false;
        }
        let (mut at, end) = (self.toks[i].end, self.toks[j].start);
        while at < end {
            let Some(c) = self.text[at..].chars().next() else { break };
            match markup_end(self.text, at).filter(|&e| c == '<' && e <= end) {
                Some(e) => at = e,
                None if c == ' ' || c == '\u{a0}' || c == '\u{202f}' => at += c.len_utf8(),
                None => return false,
            }
        }
        true
    }

    fn is_modifier(&self, i: usize) -> bool {
        let t = &self.toks[i];
        !t.number
            && !NOT_MODIFIERS.contains(&t.form.as_str())
            && preposition(&t.form).is_none()
            && !self.modifiers_of(i).is_empty()
            && !self.lemma_in(i, &["который"])
    }

    fn is_head(&self, i: usize) -> bool {
        let t = &self.toks[i];
        !t.number
            && preposition(&t.form).is_none()
            && !NOT_MODIFIERS.contains(&t.form.as_str())
            && pronoun(&t.form).is_empty()
            && t.form.chars().count() > 1
            && !PREDICATIVES.contains(&t.form.as_str())
            && !t.reads.iter().any(|a| a.tag.pos() == pos::NPRO)
            && !self.lemma_in(i, DETERMINERS)
            && !self.has(i, pos::CONJ)
            && !self.has(i, pos::PRCL)
            && self.has(i, pos::NOUN)
    }

    /// Modifiers and the noun they precede, starting at `i`.
    fn noun_phrase(&self, i: usize, end: usize) -> Option<(Vec<usize>, usize)> {
        let mut modifiers = Vec::new();
        let mut k = i;
        while k + 1 < end
            && modifiers.len() < 4
            && self.is_modifier(k)
            && self.adjacent(k, k + 1)
            && (self.is_head(k + 1) || self.is_modifier(k + 1))
        {
            modifiers.push(k);
            k += 1;
        }
        (k < end && self.is_head(k)).then_some((modifiers, k))
    }

    fn index_sentences(&mut self) {
        let count = self.clauses.last().map_or(0, |c| c.sentence + 1);
        let mut all = vec![Sentence { start: usize::MAX, ..Sentence::default() }; count];
        for clause in &self.clauses {
            let s = &mut all[clause.sentence];
            s.start = s.start.min(clause.words.start);
            s.end = s.end.max(clause.words.end);
            for i in clause.words.clone() {
                s.motion |= self.lemma_in(i, MOTION);
                s.location |= self.lemma_in(i, LOCATION);
                s.with |= self.lemma_in(i, WITH);
                s.from |= self.lemma_in(i, FROM);
                s.hit |= self.lemma_in(i, HIT_VERBS);
                s.someone |=
                    self.is_head(i) && self.nouns(i).iter().any(|n| n.tag.case() == Some(Case::Nom) && n.tag.animate() == Some(true));
            }
        }
        self.sentences = all;
    }

    fn sentence(&self, c: usize) -> Sentence {
        self.sentences.get(self.clauses[c].sentence).copied().unwrap_or_default()
    }

    /// The cases a preposition allows here, and the ones a correction would use.
    fn after_preposition(&self, c: usize, p: &'static Preposition, noun: Option<usize>) -> Context {
        use Case::{Acc, Dat, Gen, Ins, Prep};
        let lemma_in = |list: &[&str]| noun.is_some_and(|h| self.lemma_in(h, list));
        let allowed: Vec<Case> = p
            .cases
            .iter()
            .copied()
            .filter(|&case| match (p.word, case) {
                ("по", Acc) => lemma_in(PO_ACC),
                ("по", Prep) => lemma_in(PO_PREP),
                ("о" | "об" | "обо", Acc) => self.sentence(c).hit,
                ("с" | "со", Acc) => lemma_in(MEASURE_NOUNS),
                _ => true,
            })
            .collect();
        let sentence = self.sentence(c);
        let produce = match p.word {
            "в" | "во" | "на" => vec![if sentence.motion { Acc } else { Prep }],
            "за" | "под" => vec![if sentence.location { Ins } else { Acc }],
            "с" | "со" if sentence.with => vec![Ins],
            "с" | "со" if sentence.from => vec![Gen],
            "с" | "со" => vec![Gen, Ins],
            "по" => vec![Dat],
            "о" | "об" | "обо" => vec![Prep],
            "между" => vec![Ins],
            _ => p.cases.to_vec(),
        };
        Context { allowed, produce, preposition: Some(p.word), after_noun: None }
    }

    /// The words ending just before `start` form one of the compound prepositions.
    fn compound_before(&self, start: usize) -> Option<Case> {
        COMPOUND_PREPOSITIONS.iter().find_map(|(words, case)| {
            let first = start.checked_sub(words.len())?;
            let fits = words.iter().enumerate().all(|(k, w)| self.form(first + k) == *w && self.adjacent(first + k, first + k + 1));
            fits.then_some(*case)
        })
    }

    /// What governs a noun phrase that starts at `start`.
    fn context(&self, c: usize, start: usize, head: usize) -> Option<Context> {
        if let Some(case) = self.compound_before(start) {
            return Some(Context::of(case));
        }
        let prev = start.checked_sub(1).filter(|&p| self.adjacent(p, start))?;
        if let Some(p) = preposition(self.form(prev)) {
            return Some(self.after_preposition(c, p, Some(head)));
        }
        if self.is_head(prev) && self.lemma_in(prev, GENITIVE_HEADS) && !self.has(prev, pos::VERB) {
            return Some(Context { after_noun: Some(prev), ..Context::of(Case::Gen) });
        }
        None
    }

    // ------------------------------------------------------------ findings

    fn replacement(&self, i: usize, form: &str) -> String {
        let original = &self.text[self.toks[i].start..self.toks[i].end];
        let word = match_case(original, form);
        if self.keep_yo { word } else { word.replace('ё', "е").replace('Ё', "Е") }
    }

    /// The text between two byte offsets with the corrections made so far.
    fn render(&self, from: usize, to: usize) -> String {
        self.render_with(from, to, &Vec::new())
    }

    fn render_with(&self, from: usize, to: usize, change: &Change) -> String {
        let mut out = String::with_capacity(to - from);
        let mut copied = from;
        let first = self.toks.partition_point(|t| t.start < from);
        for (i, t) in self.toks.iter().enumerate().skip(first) {
            if t.end > to {
                break;
            }
            let new = change.iter().find(|(k, _)| *k == i).map(|(_, f)| f.as_str()).or(t.changed.then_some(t.form.as_str()));
            if let Some(form) = new {
                out.push_str(&self.text[copied..t.start]);
                out.push_str(&self.replacement(i, form));
                copied = t.end;
            }
        }
        out.push_str(&self.text[copied..to]);
        out
    }

    /// Files a finding about the words `first..=last`. A single candidate that touches no locked word is applied.
    fn found(&mut self, rule: &'static str, first: usize, last: usize, candidates: Vec<Change>, message: &str, sure: bool) {
        let mut texts: Vec<String> = Vec::new();
        let mut distinct: Vec<Change> = Vec::new();
        for mut change in candidates {
            change.retain(|(i, f)| !same(f, &self.toks[*i].form));
            if change.is_empty() || change.iter().any(|(i, _)| self.toks[*i].locked) {
                continue;
            }
            let first = change.iter().map(|c| c.0).fold(first, usize::min);
            let last = change.iter().map(|c| c.0).fold(last, usize::max);
            let text = self.render_with(self.toks[first].start, self.toks[last].end, &change);
            if !texts.iter().any(|t| same(&t.to_lowercase(), &text.to_lowercase())) {
                texts.push(text);
                distinct.push(change);
            }
        }
        if distinct.is_empty() {
            return;
        }
        let first = distinct.iter().flatten().map(|c| c.0).fold(first, usize::min);
        let last = distinct.iter().flatten().map(|c| c.0).fold(last, usize::max);
        let span = self.toks[first].start..self.toks[last].end;
        let sure = sure && distinct.len() == 1;
        let confidence = if sure { SURE } else { UNSURE };
        if sure {
            if self.apply {
                self.edits.push(StageEdit {
                    stage: Stage::Agreement,
                    span: span.clone(),
                    rule_id: rule.to_string(),
                    before: self.render(span.start, span.end),
                    after: texts[0].clone(),
                    confidence,
                });
            }
            for (i, form) in &distinct[0] {
                let t = &mut self.toks[*i];
                t.form = form.clone();
                (t.reads, t.lemmas) = readings(form, t.cap);
                t.changed = true;
            }
        }
        if !sure || !self.apply {
            let suggestion = (texts.len() == 1).then(|| texts[0].clone());
            self.issues.push(Issue { span, rule_id: rule, message: message.to_string(), suggestion, candidates: texts, confidence });
        }
    }

    // ------------------------------------------------------------ noun phrases

    /// The noun of `head` in a case and number.
    fn noun_form(&self, head: usize, base: &Analysis, case: Case, plural: bool) -> Option<String> {
        closest(self.form(head), base.forms(|t| t.pos() == pos::NOUN && t.case() == Some(case) && t.plural() == Some(plural)))
    }

    /// The word `m` made to agree with a noun form.
    fn modifier_form(&self, m: usize, case: Case, plural: bool, gender: Option<Gender>, animate: Option<bool>) -> Option<String> {
        let reads = self.modifiers_of(m);
        reads.iter().find_map(|a| {
            closest(
                self.form(m),
                a.forms(|t| {
                    t.pos() == a.tag.pos()
                        && t.tense() == a.tag.tense()
                        && t.case() == Some(case)
                        && t.plural() == Some(plural)
                        && (plural || gender.is_none() || t.gender() == gender)
                        && (case != Case::Acc || t.animate().is_none() || animate.is_none() || t.animate() == animate)
                }),
            )
        })
    }

    /// Changes that make every modifier agree with the noun form `noun`; `None` if some modifier cannot.
    fn align(&self, modifiers: &[usize], noun: Tag, plural: bool, case: Case) -> Option<Change> {
        let mut change = Change::new();
        for &m in modifiers {
            let fits =
                self.modifiers_of(m).iter().any(|a| a.tag.case() == Some(case) && agrees(a.tag, noun) && a.tag.plural() == Some(plural));
            if !fits {
                let gender = noun.gender().or_else(|| self.modifiers_of(m).iter().find_map(|a| a.tag.gender()));
                change.push((m, self.modifier_form(m, case, plural, gender, noun.animate())?));
            }
        }
        Some(change)
    }

    fn phrases(&mut self, c: usize, counted: &[usize]) {
        let words = self.clauses[c].words.clone();
        let mut i = words.start;
        while i < words.end {
            let Some((modifiers, head)) = self.noun_phrase(i, words.end) else {
                i += 1;
                continue;
            };
            let start = i;
            i = head + 1;
            let after_number = start > words.start && self.adjacent(start - 1, start) && self.toks[start - 1].numeric;
            if counted.contains(&head) || self.toks[head].numeric || after_number {
                continue;
            }
            let context = self.context(c, start, head);
            self.phrase(c, &modifiers, head, context);
        }
    }

    /// Constructions whose agreement does not follow from the neighbouring words.
    fn special(&self, modifiers: &[usize], head: usize) -> bool {
        let t = &self.toks[head];
        // a name or code word, a number word of a compound ("в тысяча пятьсот"), an abbreviation, an adverb
        t.locked
            || LETTER_NAMES.contains(&t.form.as_str())
            || (modifiers.is_empty() && self.is_modifier(head))
            || self.abbreviation_dot(t.end) && t.form.chars().count() <= 4
            || modifiers.iter().any(|&m| self.toks[m].numeric)
            || (head + 1 < self.toks.len() && self.adjacent(head, head + 1) && self.numeral_word(head) && self.numeral_word(head + 1))
            || ABBREVIATIONS.contains(&t.form.as_str())
            || self.has(head, pos::ADVB)
            || (t.form == "тому" && head + 1 < self.toks.len() && self.form(head + 1) == "назад")
            || self.lemma_in(head, &["ноль", "нуль", "точка", "слэш", "дробь", "запятая"])
            // dates: "первое декабря", "по пятнадцатое марта"
            || (MONTHS.contains(&t.form.as_str()) && modifiers.iter().any(|&m| self.is_ordinal(m)))
            // spelled fractions, ranges of ordinals ("в четвёртой — шестой главах"), nouns made of adjectives
            || modifiers.iter().any(|&m| {
                self.lemma_in(m, FRACTIONS)
                    || self.lemma_in(m, SUBSTANTIVES)
                    || (self.is_ordinal(m) && self.nouns(head).iter().all(|n| n.tag.plural() == Some(true)))
                    || (self.is_ordinal(m) && m > 0 && self.numeral_word(m - 1) && self.adjacent(m - 1, m) && self.toks[m - 1].lemmas.iter().any(|l| NUMERALS_ONE.contains(&l.as_str()) || NUMERALS_FEW.contains(&l.as_str())))
            })
    }

    /// A dot at `at` followed by a lowercase letter or a digit ("5 час. вечера"): not the end of a sentence.
    fn abbreviation_dot(&self, at: usize) -> bool {
        self.text[at..]
            .strip_prefix('.')
            .is_some_and(|rest| rest.trim_start().chars().next().is_some_and(|c| c.is_lowercase() || c.is_ascii_digit()))
    }

    fn is_ordinal(&self, i: usize) -> bool {
        self.toks[i].reads.iter().any(|a| a.tag.pos() == pos::ADJF && a.tag.ordinal())
    }

    fn numeral_word(&self, i: usize) -> bool {
        self.toks[i].numeric || self.has(i, pos::NUMR)
    }

    fn phrase(&mut self, c: usize, modifiers: &[usize], head: usize, context: Option<Context>) {
        if modifiers.is_empty() && context.is_none() || self.special(modifiers, head) {
            return;
        }
        let all = self.nouns(head);
        // "в гости", "записаться в клиенты": the accusative of this idiom looks like the nominative plural
        let idiom = |n: &Analysis| {
            context.as_ref().is_some_and(|x| matches!(x.preposition, Some("в" | "во")))
                && n.tag.case() == Some(Case::Nom)
                && n.tag.plural() == Some(true)
                && n.tag.animate() == Some(true)
        };
        let technical = |n: &Analysis| {
            context.as_ref().is_some_and(|x| x.allowed.contains(&Case::Acc))
                && n.tag.case() == Some(Case::Nom)
                && n.tag.plural() == Some(false)
                && n.tag.gender() == Some(Gender::M)
                && n.tag.animate() == Some(true)
        };
        let fits = |n: &Analysis| {
            context.as_ref().is_none_or(|x| n.tag.case().is_some_and(|k| x.allowed.contains(&k)) || idiom(n) || technical(n))
                && modifiers.iter().all(|&m| self.modifiers_of(m).iter().any(|a| agrees(a.tag, n.tag)))
        };
        if all.iter().any(fits) {
            return;
        }
        let disagrees = |m: usize| !all.iter().any(|n| self.modifiers_of(m).iter().any(|a| agrees(a.tag, n.tag)));
        let function_like = |m: usize| [pos::ADVB, pos::COMP, pos::PRCL, pos::CONJ, pos::INTJ].iter().any(|&p| self.has(m, p));
        if modifiers.iter().any(|&m| disagrees(m) && function_like(m)) {
            return;
        }
        // "до этого агент", "до этого отдельные ходы", "у каждого свой словарь": a pronoun that stands alone, then a
        // phrase of its own
        if let Some(&first) = modifiers.first() {
            // "этого" is also an accusative, but not a nominative: it does not name the subject
            let oblique = self.modifiers_of(first).iter().all(|a| a.tag.case() != Some(Case::Nom));
            let rest = &modifiers[1..];
            let rest_agrees =
                !rest.is_empty() && all.iter().any(|n| rest.iter().all(|&m| self.modifiers_of(m).iter().any(|a| agrees(a.tag, n.tag))));
            let nominative = all.iter().any(|n| n.tag.case() == Some(Case::Nom));
            if self.lemma_in(first, DEMONSTRATIVES) && oblique && (nominative || rest_agrees) {
                return;
            }
            // "в остальном настройки", "что такое субъект"
            if IDIOMS.contains(&self.form(first)) || self.form(first) == "такое" && modifiers.len() == 1 {
                return;
            }
        }
        // "проверка наблюдателем", "оплата картой": an instrumental or dative after a noun is an adjunct, not a slip
        if context.as_ref().is_some_and(|x| x.after_noun.is_some())
            && all.iter().any(|n| matches!(n.tag.case(), Some(Case::Dat | Case::Ins | Case::Prep)))
        {
            return;
        }
        // "пропорциональной ходам", "довольный результатом": an adjective with a complement, not a noun phrase
        if context.is_none() && !all.iter().any(|n| matches!(n.tag.case(), Some(Case::Nom | Case::Acc | Case::Gen))) {
            return;
        }
        // "знавший русскую жизнь", "фиксирующий новое поведение": a participle has an object of its own
        if modifiers.iter().any(|&m| disagrees(m) && self.has(m, pos::PRTF)) {
            return;
        }
        // "богатые дорогими мехами": only the first adjective stands apart, and the noun is in a case it may govern
        if modifiers.len() > 1
            && disagrees(modifiers[0])
            && !modifiers[1..].iter().any(|&m| disagrees(m))
            && all.iter().all(|n| !matches!(n.tag.case(), Some(Case::Nom | Case::Acc)))
        {
            return;
        }
        // "рабочий завода": the first word is the noun, the second its genitive
        if modifiers.iter().any(|&m| !self.nouns(m).is_empty()) {
            return;
        }
        // "подписанный клиентом договор", "полный воды стакан": the next word completes the modifier
        let oblique_only = all.iter().all(|n| !matches!(n.tag.case(), Some(Case::Nom | Case::Acc)));
        let words = self.clauses[c].words.clone();
        if context.is_none() && oblique_only && head + 1 < words.end && self.adjacent(head, head + 1) && !self.nouns(head + 1).is_empty() {
            return;
        }
        // "считать клиента активным пользователем", "остаётся доступной услуга": a predicative instrumental
        let instrumental = !modifiers.is_empty()
            && modifiers.iter().all(|&m| self.modifiers_of(m).iter().all(|a| a.tag.case() == Some(Case::Ins)))
            && context.is_none();
        if instrumental && !all.iter().any(|n| n.tag.case() == Some(Case::Ins)) {
            return;
        }
        if let Some(x) = &context {
            if let Some(prev) = x.after_noun {
                if self.not_an_attribute(c, prev, head) {
                    return;
                }
            }
        }

        let words = self.clauses[c].words.clone();
        let coordinated = head + 2 < words.end
            && self.adjacent(head, head + 1)
            && matches!(self.form(head + 1), "и" | "или" | "да")
            && all.iter().all(|n| n.tag.plural() == Some(false));
        if coordinated
            && !modifiers.is_empty()
            && modifiers.iter().all(|&m| self.modifiers_of(m).iter().any(|a| a.tag.plural() == Some(true)))
        {
            return;
        }
        let numbers: Vec<bool> = [false, true].into_iter().filter(|&p| all.iter().any(|n| n.tag.plural() == Some(p))).collect();
        let produce: Option<&[Case]> = context.as_ref().map(|x| x.produce.as_slice());
        let in_case = |k: Case| produce.is_none_or(|p| p.contains(&k));
        let stands = |k: Case| context.as_ref().is_none_or(|x| x.allowed.contains(&k));
        // (changes, whether the noun keeps its number)
        let mut options: Vec<(Change, bool)> = Vec::new();
        // keep the noun, change the modifiers
        for n in &all {
            let (Some(case), Some(plural)) = (n.tag.case(), n.tag.plural()) else { continue };
            if stands(case) && !n.tag.second_case() {
                if let Some(change) = self.align(modifiers, n.tag, plural, case) {
                    options.push((change, true));
                }
            }
        }
        // keep the modifiers, change the noun
        if let Some(&m0) = modifiers.first() {
            for a in self.modifiers_of(m0) {
                let (Some(case), Some(plural)) = (a.tag.case(), a.tag.plural()) else { continue };
                if !in_case(case) {
                    continue;
                }
                for n in &all {
                    if !(plural || n.tag.gender().is_none() || n.tag.gender() == a.tag.gender()) {
                        continue;
                    }
                    if case == Case::Acc && a.tag.animate().is_some() && a.tag.animate() != n.tag.animate() {
                        continue;
                    }
                    let Some(form) = self.noun_form(head, n, case, plural) else { continue };
                    let target = dict::analyze(&form);
                    let agree = modifiers.iter().all(|&m| {
                        self.modifiers_of(m)
                            .iter()
                            .any(|b| target.iter().any(|t| t.tag.pos() == pos::NOUN && t.tag.case() == Some(case) && agrees(b.tag, t.tag)))
                    });
                    if agree {
                        options.push((vec![(head, form)], numbers.contains(&plural)));
                    }
                }
            }
        }
        // the context rules out what is written: change everything
        if let Some(cases) = produce {
            for &case in cases {
                for n in &all {
                    for &plural in &numbers {
                        let Some(form) = self.noun_form(head, n, case, plural) else { continue };
                        let Some(target) = dict::analyze(&form)
                            .into_iter()
                            .find(|t| t.tag.pos() == pos::NOUN && t.tag.case() == Some(case) && t.tag.plural() == Some(plural))
                        else {
                            continue;
                        };
                        let Some(mut change) = self.align(modifiers, target.tag, plural, case) else { continue };
                        change.push((head, form));
                        options.push((change, true));
                    }
                }
            }
        }
        for (change, _) in &mut options {
            change.retain(|(i, f)| !same(f, &self.toks[*i].form));
        }
        options.retain(|(change, _)| !change.is_empty() && change.iter().all(|(i, _)| !self.toks[*i].locked));
        let Some(fewest) = options.iter().map(|o| o.0.len()).min() else { return };
        options.retain(|o| o.0.len() == fewest);
        // "на свободный оператора": the noun already stands in a case the preposition allows, so it is not the error
        let keeps_noun = |change: &Change| change.iter().all(|(i, _)| *i != head);
        let settled = !all.iter().any(|n| n.tag.case() == Some(Case::Nom));
        if context.is_some() && settled && options.iter().any(|o| keeps_noun(&o.0)) {
            options.retain(|o| keeps_noun(&o.0));
        }

        // several corrections: prefer the number the predicate confirms, or, for a noun of either number, the modifiers'
        if options.len() > 1 {
            let confirmed = numbers.len() == 1 && self.predicate_number(c, head) == Some(numbers[0]);
            if confirmed && options.iter().any(|o| o.1) {
                options.retain(|o| o.1);
            } else if numbers.len() == 2 {
                if let Some(plural) = self.modifier_number(modifiers) {
                    let keeps = |change: &Change| {
                        change.iter().all(|(i, f)| *i != head || dict::analyze(f).iter().any(|a| a.tag.plural() == Some(plural)))
                    };
                    if options.iter().any(|o| keeps(&o.0)) {
                        options.retain(|o| keeps(&o.0));
                    }
                }
            }
        }
        let start = modifiers.first().copied().unwrap_or(head);
        let message = match &context {
            Some(x) if x.after_noun.is_some() => "a noun after this word stands in the genitive",
            Some(x) if x.preposition.is_some() => "the preposition asks for another case",
            Some(_) => "this phrase asks for another case",
            None => "the words of the phrase do not agree",
        };
        let rule = if context.is_some() { "government" } else { "agreement" };
        self.found(rule, start, head, options.into_iter().map(|o| o.0).collect(), message, true);
    }

    fn modifier_number(&self, modifiers: &[usize]) -> Option<bool> {
        let mut number = None;
        for &m in modifiers {
            let reads = self.modifiers_of(m);
            let first = reads.first()?.tag.plural()?;
            if reads.iter().any(|a| a.tag.plural() != Some(first)) || number.is_some_and(|n| n != first) {
                return None;
            }
            number = Some(first);
        }
        number
    }

    /// The number of a finite verb that follows the noun in its clause.
    fn predicate_number(&self, c: usize, head: usize) -> Option<bool> {
        let verb = (head + 1..self.clauses[c].words.end).find(|&i| self.is_predicate(i))?;
        let reads = self.reads(verb, &[pos::VERB, pos::ADJS, pos::PRTS]);
        let first = reads.first()?.tag.plural()?;
        reads.iter().all(|a| a.tag.plural() == Some(first)).then_some(first)
    }

    /// "после оплаты услуга будет активна", "номер клиент не называл": the noun after `prev` is not its attribute but a
    /// subject of its own.
    fn not_an_attribute(&self, c: usize, prev: usize, head: usize) -> bool {
        let words = self.clauses[c].words.clone();
        let Some(verb) = (head + 1..words.end).find(|&i| self.is_predicate(i)) else { return false };
        let verbs = self.reads(verb, &[pos::VERB, pos::ADJS, pos::PRTS]);
        let subject = self.nouns(head).iter().any(|n| {
            n.tag.case() == Some(Case::Nom)
                && verbs.iter().any(|v| {
                    v.tag.plural() == n.tag.plural()
                        && (v.tag.plural() == Some(true) || v.tag.gender().is_none() || v.tag.gender() == n.tag.gender())
                })
        });
        if !subject {
            return false;
        }
        let after_preposition = prev > words.start && preposition(self.form(prev - 1)).is_some();
        let nominative = self.nouns(prev).iter().any(|n| n.tag.case() == Some(Case::Nom));
        let object = verbs.iter().any(|v| v.tag.pos() == pos::VERB && v.tag.transitive());
        after_preposition || !nominative || object
    }

    // ------------------------------------------------------------ numerals

    /// The class of a numeral: 1 takes "один дом", 2 "два дома", 5 "пять домов".
    fn numeral_class(&self, i: usize) -> Option<u8> {
        let t = &self.toks[i];
        if t.number {
            if t.form.contains(['.', ',']) {
                return Some(2);
            }
            let tail: u32 = t.form[t.form.len().saturating_sub(2)..].parse().ok()?;
            return Some(match (tail / 10, tail % 10) {
                (1, _) => 5,
                (_, 1) => 1,
                (_, 2..=4) => 2,
                _ => 5,
            });
        }
        if self.lemma_in(i, NUMERALS_ONE) {
            Some(1)
        } else if self.lemma_in(i, NUMERALS_FEW) {
            Some(2)
        } else if self.lemma_in(i, NUMERALS_MANY) {
            Some(5)
        } else {
            None
        }
    }

    /// The nouns that follow numbers, without checking them.
    fn counted(&self, c: usize) -> Vec<usize> {
        let words = self.clauses[c].words.clone();
        words
            .clone()
            .filter(|&i| {
                i + 1 < words.end && self.adjacent(i, i + 1) && self.numeral_class(i).is_some() && self.numeral_class(i + 1).is_none()
            })
            .filter_map(|i| self.noun_phrase(i + 1, words.end).map(|(_, head)| head))
            .collect()
    }

    /// Checks the nouns that follow numbers; returns the nouns it has looked at.
    fn numerals(&mut self, c: usize) -> Vec<usize> {
        use Case::{Acc, Dat, Gen, Ins, Nom, Prep};
        let words = self.clauses[c].words.clone();
        let mut counted = Vec::new();
        for i in words.clone() {
            let Some(class) = self.numeral_class(i) else { continue };
            if i + 1 >= words.end || !self.adjacent(i, i + 1) || self.numeral_class(i + 1).is_some() {
                continue;
            }
            let mut first = i;
            while first > words.start && self.adjacent(first - 1, first) && self.numeral_class(first - 1).is_some() {
                first -= 1;
            }
            let Some((modifiers, head)) = self.noun_phrase(i + 1, words.end) else { continue };
            counted.push(head);
            // "слот 0 моста", "том пять издания": the number names the noun before it; "5.1" after a Latin name is a
            // version, "~4" and "≥ 4" are estimates
            let before_number = self.text[..self.toks[first].start].trim_end();
            let abbreviated = before_number.strip_suffix('.').is_some_and(|w| {
                let word: Vec<char> = w.chars().rev().take_while(|c| c.is_alphabetic()).collect();
                !word.is_empty() && word.len() <= 4
            });
            // "девяносто один — девяносто два своего сочинения": the second number of a range
            let ranged = before_number.ends_with(['—', '–', '-']) && first > 0 && self.toks[first - 1].numeric;
            let label = abbreviated
                || ranged
                || first > words.start
                    && self.adjacent(first - 1, first)
                    && (self.lemma_in(first - 1, LABELS) || self.is_head(first - 1) && self.compound_before(first).is_none());
            let before = self.text[..self.toks[first].start].trim_end();
            let marked = before.ends_with(|c: char| c.is_ascii_alphabetic() || "~≈<>≤≥=/×*+§№#".contains(c));
            let after = &self.text[self.toks[i].end..];
            // "D-26", "SHA-256", "Д1": a number joined to a letter or a digit by a hyphen, or to a letter, names it
            let glued = self.text[..self.toks[first].start].chars().next_back().is_some_and(char::is_alphabetic)
                || before_number.strip_suffix('-').is_some_and(|b| {
                    !self.text[..self.toks[first].start].ends_with(" -") && b.chars().next_back().is_some_and(char::is_alphanumeric)
                });
            if label || (self.toks[first].number && (marked || glued)) || after.starts_with('/') {
                continue;
            }
            // "третье декабря", "пятых годах", "десятых литра": ordinals and fractions are not counted nouns
            if self.special(&modifiers, head) || modifiers.iter().any(|&m| self.is_ordinal(m)) || MONTHS.contains(&self.form(head)) {
                continue;
            }
            // "10 вечера" is "десять часов вечера"; "5 этаж" and "в 2024 году" are ordinals
            let time_of_day = modifiers.is_empty() && matches!(self.form(head), "вечера" | "утра" | "ночи" | "дня" | "числа");
            if time_of_day || self.lemma_in(head, ORDINAL_NOUNS) {
                continue;
            }
            let big = !self.toks[i].number && self.lemma_in(i, &["тысяча", "миллион", "миллиард"]);
            let preposition = match self.compound_before(first) {
                Some(case) => Some(Context::of(case)),
                None => (first > words.start && self.adjacent(first - 1, first))
                    .then(|| preposition(self.form(first - 1)))
                    .flatten()
                    .map(|p| self.after_preposition(c, p, Some(head))),
            };
            // `None` is the direct form ("пять домов"), `Some(case)` an oblique one ("к пяти домам")
            let mut modes: Vec<Option<Case>> = Vec::new();
            if big {
                modes.push(None);
            } else if self.toks[i].number {
                match &preposition {
                    Some(x) => {
                        let po = x.preposition == Some("по");
                        if po || x.allowed.contains(&Acc) {
                            modes.push(None);
                        }
                        modes.extend(x.produce.iter().chain(&x.allowed).filter(|&&k| k != Acc && k != Nom).map(|&k| Some(k)));
                    }
                    None => modes.push(None),
                }
            } else {
                let cases: Vec<Case> = self.toks[i].reads.iter().filter_map(|a| a.tag.case()).collect();
                let allowed = |k: Case| preposition.as_ref().is_none_or(|x| x.allowed.contains(&k) || x.preposition == Some("по"));
                if cases.iter().any(|&k| matches!(k, Nom | Acc))
                    && preposition.as_ref().is_none_or(|x| x.allowed.contains(&Acc) || x.preposition == Some("по"))
                {
                    modes.push(None);
                }
                modes.extend([Gen, Dat, Ins, Prep].into_iter().filter(|&k| cases.contains(&k) && allowed(k)).map(Some));
            }
            if modes.is_empty() {
                continue;
            }
            let all = self.nouns(head);
            let noun_wants = |mode: Option<Case>| -> (Case, bool) {
                match mode {
                    Some(case) => (case, class != 1),
                    None => match class {
                        1 => (Nom, false),
                        2 => (Gen, false),
                        _ => (Gen, true),
                    },
                }
            };
            // "меньше 4 букв" asks for the genitive; "на трёх лошадей" is the accusative of living things; "20 тысяч
            // конницы" counts a mass noun
            let compared = first > words.start && COMPARATIVES.contains(&self.form(first - 1));
            let genitive_plural = all.iter().any(|n| n.tag.case() == Some(Gen) && n.tag.plural() == Some(true));
            let living = !self.toks[i].number
                && self.toks[i].reads.iter().any(|a| a.tag.case() == Some(Acc))
                && all.iter().any(|n| n.tag.animate() == Some(true))
                && genitive_plural;
            let mass = big && all.iter().any(|n| n.tag.case() == Some(Gen));
            let listed = (words.start..first).rev().take(6).any(|k| self.toks[k].numeric);
            let plural_one = class == 1
                && self.toks[i].reads.iter().any(|a| a.tag.plural() == Some(true))
                && all.iter().any(|n| n.tag.plural() == Some(true));
            if (compared && genitive_plural) || living || mass || plural_one || (listed && class == 1) {
                continue;
            }
            let satisfied = modes.iter().any(|&mode| {
                let (case, plural) = noun_wants(mode);
                let direct_one = mode.is_none() && class == 1;
                all.iter().any(|n| {
                    let noun_ok = n.tag.plural() == Some(plural) && n.tag.case().is_some_and(|k| k == case || (direct_one && k == Acc));
                    noun_ok
                        && modifiers.iter().all(|&m| {
                            self.modifiers_of(m).iter().any(|a| {
                                if mode.is_none() && class == 2 {
                                    a.tag.plural() == Some(true) && matches!(a.tag.case(), Some(Gen | Nom | Acc))
                                } else if mode.is_none() && class == 5 {
                                    a.tag.plural() == Some(true) && a.tag.case() == Some(Gen)
                                } else {
                                    agrees(a.tag, n.tag)
                                }
                            })
                        })
                })
            });
            // with no preposition a verb may ask for an oblique case ("помогли 5 клиентам"), or the noun is an adjunct
            // of the whole phrase ("семь тиражом три тысячи"); in a list of numerals ("одному, двум и двадцати
            // одному участникам") one noun serves them all
            let oblique_plural =
                preposition.is_none() && !all.is_empty() && all.iter().all(|n| matches!(n.tag.case(), Some(Dat | Ins | Prep)));
            if satisfied || oblique_plural {
                continue;
            }
            let mode = if modes.contains(&None) { None } else { modes[0] };
            let (case, plural) = noun_wants(mode);
            let mut options = Vec::new();
            for n in &all {
                let Some(form) = self.noun_form(head, n, case, plural) else { continue };
                let modifier_case = if mode.is_none() && class == 2 { Gen } else { case };
                let modifier_plural = plural || (mode.is_none() && class == 2);
                let mut change: Change = vec![(head, form)];
                let mut possible = true;
                for &m in &modifiers {
                    let fits = self.modifiers_of(m).iter().any(|a| {
                        a.tag.plural() == Some(modifier_plural)
                            && (a.tag.case() == Some(modifier_case) || (mode.is_none() && class == 2 && a.tag.case() == Some(Nom)))
                            && (modifier_plural || a.tag.gender() == n.tag.gender())
                    });
                    if !fits {
                        match self.modifier_form(m, modifier_case, modifier_plural, n.tag.gender(), n.tag.animate()) {
                            Some(f) => change.push((m, f)),
                            None => possible = false,
                        }
                    }
                }
                if possible {
                    options.push(change);
                }
            }
            self.found("numeral", i + 1, head, options, "the noun does not agree with the number", true);
        }
        counted
    }

    // ------------------------------------------------------------ pronouns and verbs

    /// A form of "его", "её", "их" used as a possessive: a noun phrase follows.
    fn possessive(&self, i: usize) -> bool {
        // anything but the end of the clause after it may be what it belongs to ("по его {x}", "на их же 22 парах")
        matches!(self.form(i), "его" | "ее" | "её" | "их") && {
            let rest = &self.text[self.toks[i].end..];
            let stop = rest.find(['.', '!', '?', ',', ';', ':', '\n']).unwrap_or(rest.len());
            !rest[..stop].trim().is_empty()
        }
    }

    fn pronouns(&mut self, c: usize) {
        let words = self.clauses[c].words.clone();
        for i in words.clone() {
            let Some(p) = preposition(self.form(i)) else { continue };
            let j = i + 1;
            if j >= words.end || !self.adjacent(i, j) || self.possessive(j) {
                continue;
            }
            let readings = pronoun(self.form(j));
            if readings.is_empty() || readings.iter().any(|&(_, case, after)| after && p.cases.contains(&case)) {
                continue;
            }
            let context = self.after_preposition(c, p, None);
            let options = context.produce.iter().map(|&k| vec![(j, PRONOUNS[readings[0].0].2[case_index(k)].to_string())]).collect();
            self.found("pronoun", j, j, options, "the preposition asks for another form of the pronoun", true);
        }
    }

    /// Words that may stand between a verb and its object without breaking the link.
    fn is_adverb_or_particle(&self, i: usize) -> bool {
        FILLERS.contains(&self.form(i))
            || preposition(self.form(i)).is_none()
                && pronoun(self.form(i)).is_empty()
                && (self.has(i, pos::ADVB) || self.has(i, pos::PRCL))
                && !self.has(i, pos::NOUN)
    }

    /// The words after a noun that are its genitives: "заявка на подключение услуги".
    fn skip_genitives(&self, mut j: usize, end: usize) -> usize {
        while j < end && self.adjacent(j - 1, j) {
            let Some((_, head)) = self.noun_phrase(j, end) else { break };
            if !self.nouns(head).iter().any(|n| n.tag.case() == Some(Case::Gen)) {
                break;
            }
            j = head + 1;
        }
        j
    }

    fn government(&mut self, c: usize) {
        let words = self.clauses[c].words.clone();
        for v in words.clone() {
            let t = &self.toks[v];
            let Some(&(_, cases, nouns_too)) = t.reads.iter().zip(&t.lemmas).find_map(|(a, lemma)| {
                matches!(a.tag.pos(), pos::VERB | pos::INFN | pos::GRND).then(|| GOVERNMENT.iter().find(|g| g.0 == lemma)).flatten()
            }) else {
                continue;
            };
            // the object after the verb
            let mut j = v + 1;
            while j < words.end && self.adjacent(j - 1, j) && self.is_adverb_or_particle(j) {
                j += 1;
            }
            if j < words.end && self.adjacent(j - 1, j) && preposition(self.form(j)).is_none() {
                if !pronoun(self.form(j)).is_empty() {
                    if !self.possessive(j) && !self.followed_by_object(j, words.end) {
                        self.object_pronoun(j, cases);
                    }
                } else if nouns_too {
                    if let Some((modifiers, head)) = self.noun_phrase(j, words.end) {
                        let all = self.nouns(head);
                        // a nominative after the verb is its subject: "вам позвонит менеджер"
                        let subject = all.iter().any(|n| n.tag.case() == Some(Case::Nom));
                        let person = all.iter().any(|n| n.tag.animate() == Some(true));
                        if person && !subject && !all.iter().any(|n| n.tag.case().is_some_and(|k| cases.contains(&k))) {
                            let context = Context { allowed: cases.to_vec(), produce: cases.to_vec(), preposition: None, after_noun: None };
                            self.phrase(c, &modifiers, head, Some(context));
                        }
                    }
                }
            }
            // a pronoun before the verb: "мы вас перезвоним"
            let mut k = v;
            while k > words.start && self.adjacent(k - 1, k) && self.is_adverb_or_particle(k - 1) {
                k -= 1;
            }
            let infinitive_follows = (v + 1..words.end).any(|i| self.has(i, pos::INFN));
            if k > words.start && self.adjacent(k - 1, k) && !infinitive_follows {
                let p = k - 1;
                let governed_by_preposition = p > words.start && preposition(self.form(p - 1)).is_some();
                if !pronoun(self.form(p)).is_empty() && !governed_by_preposition && !self.possessive(p) {
                    self.object_pronoun(p, cases);
                }
            }
        }
    }

    /// "сообщим вам номер": after the pronoun comes the thing, so the pronoun is the person and may be in the dative.
    fn followed_by_object(&self, j: usize, end: usize) -> bool {
        j + 1 < end
            && self.adjacent(j, j + 1)
            && self.noun_phrase(j + 1, end).is_some_and(|(_, h)| self.nouns(h).iter().any(|n| n.tag.case() == Some(Case::Acc)))
    }

    fn object_pronoun(&mut self, j: usize, cases: &[Case]) {
        let readings = pronoun(self.form(j));
        // a nominative is a subject, whatever the verb
        if readings.is_empty() || readings.iter().any(|&(_, k, _)| k == Case::Nom || cases.contains(&k)) {
            return;
        }
        let form = PRONOUNS[readings[0].0].1[case_index(cases[0])].to_string();
        self.found("government", j, j, vec![vec![(j, form)]], "the verb asks for another case", true);
    }

    // ------------------------------------------------------------ relative pronoun

    fn relative(&mut self, c: usize) {
        if c == 0 || self.clauses[c].after != ',' || self.clauses[c - 1].sentence != self.clauses[c].sentence {
            return;
        }
        let words = self.clauses[c].words.clone();
        let (which, prep) = match words.start {
            i if self.lemma_in(i, &["который"]) => (i, None),
            i if i + 1 < words.end && preposition(self.form(i)).is_some() && self.lemma_in(i + 1, &["который"]) => {
                (i + 1, preposition(self.form(i)))
            }
            _ => return,
        };
        let nouns: Vec<usize> = self.clauses[c - 1].words.clone().filter(|&i| self.is_head(i)).collect();
        let Some(&antecedent) = nouns.last() else { return };
        let gap = &self.text[self.toks[antecedent].end..self.toks[words.start].start];
        if antecedent + 1 != self.clauses[c - 1].words.end || !gap.trim_matches(|k: char| k == ',' || k.is_whitespace()).is_empty() {
            return;
        }
        let reads = self.modifiers_of(which);
        let matches = |n: &Analysis| {
            reads.iter().any(|r| {
                r.tag.plural() == n.tag.plural()
                    && (r.tag.plural() == Some(true) || n.tag.gender().is_none() || r.tag.gender() == n.tag.gender())
            })
        };
        if reads.is_empty() || nouns.iter().any(|&i| self.nouns(i).iter().any(matches)) {
            return;
        }
        // "правки" is a genitive singular and a nominative plural: both are candidates
        let mut targets: Vec<(bool, Option<Gender>, Option<bool>)> = Vec::new();
        for n in self.nouns(antecedent) {
            if let Some(plural) = n.tag.plural() {
                let key = (plural, n.tag.gender(), n.tag.animate());
                if !targets.contains(&key) {
                    targets.push(key);
                }
            }
        }
        let rest = which + 1..words.end;
        let subject = rest.clone().any(|i| pronoun(self.form(i)).iter().any(|&(_, k, _)| k == Case::Nom));
        let transitive = rest.clone().any(|i| self.reads(i, &[pos::VERB]).iter().any(|a| a.tag.transitive()));
        let cases: Vec<Case> = match prep {
            Some(p) => self.after_preposition(c, p, None).produce,
            None if subject && transitive => vec![Case::Acc],
            None if !subject => vec![Case::Nom],
            None => return,
        };
        let options = targets
            .iter()
            .flat_map(|&(plural, gender, animate)| cases.iter().map(move |&k| (k, plural, gender, animate)))
            .filter_map(|(k, plural, gender, animate)| self.modifier_form(which, k, plural, gender, animate))
            .map(|f| vec![(which, f)])
            .collect();
        self.found("relative", which, which, options, "«который» does not agree with the noun it refers to", true);
    }

    // ------------------------------------------------------------ subject and predicate

    fn is_predicate(&self, i: usize) -> bool {
        let t = &self.toks[i];
        if PREDICATIVES.contains(&t.form.as_str()) {
            return true;
        }
        // "архитектурно", "побайтно": a neuter short adjective with nothing verbal is an adverb
        let adverb_like = t.form.ends_with(['о', 'е']) && !t.reads.iter().any(|a| matches!(a.tag.pos(), pos::VERB | pos::PRTS));
        // "есть" has no number; "быстро", "стали" are also adverbs and nouns
        t.form != "есть"
            && !adverb_like
            && t.reads.iter().any(|a| matches!(a.tag.pos(), pos::VERB | pos::ADJS | pos::PRTS) && !a.tag.imperative())
            && !t.reads.iter().any(|a| matches!(a.tag.pos(), pos::NOUN | pos::ADVB | pos::PRED | pos::PRCL | pos::CONJ | pos::PREP))
    }

    /// The subject at the start of a clause.
    fn subject(&self, c: usize) -> Option<Subject> {
        let words = self.clauses[c].words.clone();
        let mut i = words.start;
        while i < words.end {
            if preposition(self.form(i)).is_some() {
                i += 1;
                // its object is the next word only when nothing (a Latin name, a number, a placeholder) stands between
                if i < words.end && self.adjacent(i - 1, i) {
                    if let Some((_, head)) = self.noun_phrase(i, words.end) {
                        i = head + 1;
                    } else {
                        return None;
                    }
                }
            } else if matches!(self.form(i), "и" | "или" | "да" | "либо" | "плюс") {
                // the subject may be one of several
                return None;
            } else if !self.is_head(i)
                && !self.is_modifier(i)
                && pronoun(self.form(i)).is_empty()
                && (self.has(i, pos::CONJ) || self.has(i, pos::PRCL) || self.has(i, pos::ADVB) || self.has(i, pos::INTJ))
            {
                i += 1;
            } else {
                break;
            }
        }
        if i >= words.end || (i > words.start && self.toks[i - 1].numeric) || self.toks[i].numeric {
            return None;
        }
        let personal = |plural, person, gender| Some(Subject { head: i, next: i + 1, plural, person, gender, noun: false, animate: true });
        match self.form(i) {
            "я" => return personal(false, 1, None),
            "ты" => return personal(false, 2, None),
            "он" => return personal(false, 3, Some(Gender::M)),
            "она" => return personal(false, 3, Some(Gender::F)),
            "оно" => return personal(false, 3, Some(Gender::N)),
            "мы" => return personal(true, 1, None),
            "вы" => return personal(true, 2, None),
            "они" => return personal(true, 3, None),
            _ => {}
        }
        let (modifiers, head) = self.noun_phrase(i, words.end)?;
        // "тут", "там": adverbs that are also nouns
        let function_word = [pos::ADVB, pos::PRCL, pos::CONJ, pos::INTJ, pos::PRED].iter().any(|&p| self.has(head, p));
        if self.lemma_in(head, QUANTIFIERS) || self.form(i) == "это" || function_word || self.toks[head].numeric {
            return None;
        }
        // "год собрано мало": an accusative of time, not a subject
        if self.lemma_in(head, TIME_WORDS) {
            return None;
        }
        let all = self.nouns(head);
        let nominative: Vec<&Analysis> = all
            .iter()
            .filter(|n| {
                n.tag.case() == Some(Case::Nom) && modifiers.iter().all(|&m| self.modifiers_of(m).iter().any(|a| agrees(a.tag, n.tag)))
            })
            .collect();
        let first = nominative.first()?;
        let plural = first.tag.plural()?;
        if nominative.iter().any(|n| n.tag.plural() != Some(plural)) {
            return None;
        }
        let gender = if first.tag.common_gender() { None } else { first.tag.gender() };
        let animate = first.tag.animate() == Some(true);
        Some(Subject { head, next: head + 1, plural, person: 3, gender, noun: true, animate })
    }

    fn predicate(&mut self, c: usize) {
        let words = self.clauses[c].words.clone();
        // a list of subjects cut by commas ends with the clause that has the predicate: "экран, панель, поле описаны"
        let list = c > 0
            && self.clauses[c].after == ','
            && self.clauses[c - 1].sentence == self.clauses[c].sentence
            && self.clauses[c - 1].words.clone().any(|i| self.is_head(i) || (self.toks[i].cap && self.toks[i].locked))
            && self.clauses[c - 1]
                .words
                .clone()
                .all(|i| self.is_head(i) || self.is_modifier(i) || (self.toks[i].cap && self.toks[i].locked));
        if matches!(self.form(words.start), "и" | "или" | "да" | "либо" | "плюс")
            || list
            || self.text[..self.toks[words.start].start].trim_end().ends_with(['}', '>'])
        {
            return;
        }
        let Some(subject) = self.subject(c) else {
            self.passive_before_subject(c);
            return;
        };
        let mut j = subject.next;
        while j < words.end && !self.is_predicate(j) {
            let form = self.form(j);
            if let Some(p) = preposition(form) {
                // "мама с папой пришли": together they are plural
                if matches!(p.word, "с" | "со") {
                    return;
                }
                j += 1;
                match self.noun_phrase(j, words.end) {
                    Some((_, head)) => j = self.skip_genitives(head + 1, words.end),
                    None => j += 1,
                }
                continue;
            }
            let attribute = (self.is_head(j) || self.is_modifier(j))
                && self.toks[j].reads.iter().any(|a| a.tag.case() == Some(Case::Gen))
                && !self.toks[j].reads.iter().any(|a| a.tag.case() == Some(Case::Nom));
            let oblique_pronoun = !pronoun(form).is_empty() && pronoun(form).iter().all(|&(_, k, _)| k != Case::Nom);
            let filler = self.is_adverb_or_particle(j) && !matches!(form, "и" | "или" | "а");
            if !(attribute || oblique_pronoun || filler) {
                return;
            }
            j += 1;
        }
        if j >= words.end || self.text[self.toks[subject.head].end..self.toks[j].start].contains(['{', '}']) {
            return;
        }
        if self.sentence(c).start < words.start && (self.sentence(c).start..j).any(|i| self.form(i) == "ни")
            || words.clone().any(|i| self.form(i) == "ни" && i < j)
        {
            return;
        }
        if self.lemma_in(j, &["быть"]) {
            let mut k = j + 1;
            while k < words.end && self.is_adverb_or_particle(k) {
                k += 1;
            }
            if let Some((_, head)) = (k < words.end).then(|| self.noun_phrase(k, words.end)).flatten() {
                if self.nouns(head).iter().any(|n| n.tag.case() == Some(Case::Nom)) && !self.agrees_with(j, &subject) {
                    return;
                }
            }
        }
        let negated = words.clone().any(|i| self.form(i) == "не");
        let auxiliary = self.lemma_in(j, &["быть", "стать"]);
        // "будет проведены": the participle after the auxiliary
        let participle = auxiliary
            .then(|| {
                let mut k = j + 1;
                while k < words.end && self.is_adverb_or_particle(k) {
                    k += 1;
                }
                (k < words.end && (self.has(k, pos::PRTS) || self.has(k, pos::ADJS)) && self.is_predicate(k)).then_some(k)
            })
            .flatten();
        let confirmed = participle.is_some_and(|k| self.agrees_with(k, &subject));
        self.agree_predicate(&subject, j, negated, confirmed);
        if let Some(k) = participle {
            self.agree_predicate(&subject, k, negated, self.agrees_with(j, &subject));
        }
    }

    fn agrees_with(&self, v: usize, subject: &Subject) -> bool {
        self.reads(v, &[pos::VERB, pos::ADJS, pos::PRTS]).iter().any(|a| subject.accepts(a.tag))
    }

    fn agree_predicate(&mut self, subject: &Subject, v: usize, negated: bool, confirmed: bool) {
        let reads = self.reads(v, &[pos::VERB, pos::ADJS, pos::PRTS]);
        if reads.is_empty() || reads.iter().any(|a| subject.accepts(a.tag)) {
            return;
        }
        let mut sure = true;
        if subject.noun {
            // "тесты мигрируем": a noun does not take the first or second person; the noun is a fronted object
            if reads.iter().any(|a| a.tag.pos() == pos::VERB && matches!(a.tag.person(), 1 | 2)) {
                return;
            }
            let nouns = self.nouns(subject.head);
            // "письмо отправили": the noun may be the object of an impersonal plural
            let object = nouns.iter().any(|n| n.tag.case() == Some(Case::Acc))
                && reads.iter().any(|a| a.tag.pos() == pos::VERB && a.tag.transitive());
            if object {
                return;
            }
            // "работы будет проведено": a genitive singular or a nominative plural
            if subject.plural && nouns.iter().any(|n| n.tag.case() == Some(Case::Gen) && n.tag.plural() == Some(false)) {
                if negated {
                    return;
                }
                sure = confirmed;
            }
        }
        // "сохранён" is a participle and, written with "е", also a short adjective: prefer the verbal readings
        let current = [pos::VERB, pos::PRTS, pos::ADJS].iter().find_map(|&p| reads.iter().find(|a| a.tag.pos() == p));
        let Some(first) = current.map(|a| a.tag) else { return };
        let gendered = !subject.plural && (first.pos() != pos::VERB || first.past());
        let genders: Vec<Option<Gender>> = match (gendered, subject.gender, first.gender()) {
            (false, ..) => vec![None],
            (true, Some(g), _) => vec![Some(g)],
            (true, None, Some(g)) => vec![Some(g)],
            // "я пришли": the gender of the speaker is unknown
            (true, None, None) => vec![Some(Gender::M), Some(Gender::F)],
        };
        let mut options = Vec::new();
        for gender in genders {
            let forms: Vec<(String, bool)> = reads
                .iter()
                .filter(|a| a.tag.pos() == first.pos())
                .flat_map(|a| {
                    let current = a.tag;
                    a.forms(|t| {
                        t.pos() == current.pos()
                            && t.tense() == current.tense()
                            && !t.imperative()
                            && t.plural() == Some(subject.plural)
                            && (gender.is_none() || t.gender() == gender)
                            && (t.person() == 0 || t.person() == subject.person)
                    })
                })
                .collect();
            if let Some(f) = closest(self.form(v), forms) {
                options.push(vec![(v, f)]);
            }
        }
        self.found("predicate", v, v, options, "the predicate does not agree with the subject", sure);
    }

    /// "принят ваша заявка": a short participle before its subject.
    fn passive_before_subject(&mut self, c: usize) {
        let words = self.clauses[c].words.clone();
        let mut v = words.start;
        while v < words.end && self.is_adverb_or_particle(v) {
            v += 1;
        }
        if v + 1 >= words.end || !self.adjacent(v, v + 1) || !self.has(v, pos::PRTS) || self.has(v, pos::VERB) || !self.is_predicate(v) {
            return;
        }
        let Some((modifiers, head)) = self.noun_phrase(v + 1, words.end) else { return };
        if self.lemma_in(head, QUANTIFIERS) {
            return;
        }
        let all = self.nouns(head);
        let Some(noun) = all.iter().find(|n| {
            n.tag.case() == Some(Case::Nom) && modifiers.iter().all(|&m| self.modifiers_of(m).iter().any(|a| agrees(a.tag, n.tag)))
        }) else {
            return;
        };
        let Some(plural) = noun.tag.plural() else { return };
        if all.iter().any(|n| n.tag.case() == Some(Case::Nom) && n.tag.plural() != Some(plural)) {
            return;
        }
        let subject = Subject { head, next: head + 1, plural, person: 3, gender: noun.tag.gender(), noun: false, animate: false };
        self.agree_predicate(&subject, v, false, true);
    }

    // ------------------------------------------------------------ the speaker's own gender

    fn speaker(&mut self, gender: Gender) {
        for c in 0..self.clauses.len() {
            let words = self.clauses[c].words.clone();
            // quoted words are somebody else's
            if matches!(self.clauses[c].after, ':' | '«' | '"' | '“') {
                continue;
            }
            if let Some(me) = words.clone().find(|&i| self.form(i) == "я") {
                for i in me + 1..words.end {
                    if self.has(i, pos::NOUN) && !PREDICATIVES.contains(&self.form(i)) {
                        break;
                    }
                    if self.is_predicate(i) || self.form(i) == "сам" || self.form(i) == "сама" {
                        self.regender(i, gender);
                    }
                }
                continue;
            }
            // "Понял вас", "Да, рад помочь": a reply that starts with the speaker's own verb
            let opens = self.clauses[c].after == '.'
                || (c > 0
                    && self.clauses[c - 1].sentence == self.clauses[c].sentence
                    && self.clauses[c - 1].words.clone().all(|i| INTERJECTIONS.contains(&self.form(i))));
            if !opens {
                continue;
            }
            let mut i = words.start;
            while i < words.end && (INTERJECTIONS.contains(&self.form(i)) || matches!(self.form(i), "очень" | "тоже" | "уже" | "не"))
            {
                i += 1;
            }
            if i >= words.end || !SPEAKER_WORDS.contains(&self.form(i)) {
                continue;
            }
            // "принял оператор", "должен быть оплачен" are about somebody else
            if !self.sentence(c).someone && !(i + 1 < words.end && self.form(i + 1) == "быть") {
                self.regender(i, gender);
            }
        }
    }

    fn regender(&mut self, i: usize, gender: Gender) {
        let reads = self.reads(i, &[pos::VERB, pos::ADJS, pos::PRTS, pos::ADJF]);
        let Some(a) = reads.iter().find(|a| {
            a.tag.plural() == Some(false)
                && a.tag.gender().is_some()
                && (a.tag.pos() != pos::VERB || a.tag.past())
                && (a.tag.pos() != pos::ADJF || a.tag.case() == Some(Case::Nom))
        }) else {
            return;
        };
        if reads.iter().any(|a| a.tag.plural() == Some(false) && a.tag.gender() == Some(gender)) {
            return;
        }
        let current = a.tag;
        let forms = a.forms(|t| {
            t.pos() == current.pos()
                && t.tense() == current.tense()
                && t.plural() == Some(false)
                && t.gender() == Some(gender)
                && t.case() == current.case()
        });
        if let Some(f) = closest(self.form(i), forms) {
            self.found("speaker", i, i, vec![vec![(i, f)]], "the form does not match the gender of the speaker", true);
        }
    }
}

struct Subject {
    head: usize,
    /// The word after the subject.
    next: usize,
    plural: bool,
    person: u8,
    gender: Option<Gender>,
    noun: bool,
    animate: bool,
}

impl Subject {
    fn accepts(&self, t: Tag) -> bool {
        if t.imperative() {
            return true;
        }
        let person = t.pos() != pos::VERB || t.past() || t.person() == self.person;
        if t.plural() != Some(self.plural) || !person {
            return false;
        }
        let gendered = !self.plural && (t.pos() != pos::VERB || t.past());
        // "врач пришла": a woman in a masculine profession
        !gendered
            || self.gender.is_none()
            || t.gender() == self.gender
            || (self.noun && self.animate && self.gender == Some(Gender::M) && t.gender() == Some(Gender::F) && t.pos() == pos::VERB)
    }
}
