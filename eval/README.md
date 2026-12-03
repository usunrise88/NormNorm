# Eval

How NormNorm is measured beyond its own golden tests. Three kinds of checks:

| What | Run | Gate |
|---|---|---|
| Reference sets (input → expected reading) | `cargo test --release --test eval -- --nocapture` | a case listed in `baseline.txt` must keep passing (a ratchet) |
| Public-domain book corpus (34M characters) | `python eval/corpus.py` | output hashes; a change must be looked at and accepted with `--update` |
| Golden files in `tests/golden/` | `cargo test --release` | every case must match exactly |

## Reference sets

| Set | Cases | Source and licence |
|---|---:|---|
| `ru-normalizr/modern.tsv` | 60 | authored paragraphs with manually reviewed readings (contracts, news, recipes, tech, software, addresses), MIT |
| `ru-normalizr/phones.tsv` | 26 | international phones and money that must not be read as phones, MIT |
| `ru-normalizr/regressions.tsv` | 1163 | end-to-end pairs of their pytest suite, MIT |
| `../tests/data/damga_set3.tsv` | 210 | [damga](https://github.com/mihu-ai/damga) `tests/golden/ru/tn.tsv`, Apache-2.0 |

The first three come from [ru-normalizr](https://github.com/NickZaitsev/ru-normalizr) (commit `7c76a6a`), © NickZaitsev, MIT, see
`ru-normalizr/LICENSE`. A pair of their parametrized tests was taken only when their own pipeline reproduces the expectation.

Two scores are printed: **exact** (letter for letter) and **loose** (words and digits only: case, "ё", punctuation, quotes and
dashes do not count). References marked `tts` are run with `translit_latin`, the conservative ones with `expand_acronyms = false`.

```bash
cargo test --release --test eval -- --nocapture          # scores per set and category
EVAL_REPORT=failures.tsv cargo test --release --test eval # every mismatch with the actual output
EVAL_UPDATE=1 cargo test --release --test eval            # accept the new state after an intentional change
```

A reference is not the truth. Part of the mismatches are style: they read "грамм" where we read "граммов", "девяти часов ноля
минут" where we read "девяти часов", and keep "с" after a number when it is ambiguous, where we decide between seconds and
pages. Chains like "123-45-67" and versions are read by us and left alone by damga (two cases moved out of its golden file).
Two of their references are deliberately not followed: "на 3 день" is read "на третий день" (they keep "три день"), and after
"стоят" the amount is accusative ("одну копейку").

### Scores

| Set | Before the import | Now (loose) |
|---|---:|---:|
| ru-normalizr modern (60) | 38 | 48 |
| ru-normalizr phones (26) | 12 | 14 |
| ru-normalizr regressions (1163) | 545 | 710 |
| damga (210) | 175 | 173 |

For comparison, ru-normalizr 1.3.0 itself scored 140 (loose) on damga; on its own sets it is the reference by construction.

### What is still missing

Classes of mismatches that remain (see `EVAL_REPORT`), roughly by size:

* book material: footnote numbers glued to words, the case and ordinals of page references ("на странице двадцать первой",
  "стр. 5–6" as "страницы с пятой по шестую"), old calendar years "7092 (1582)", pre-reform spelling,
  hyphenation across lines, CAPS headings, list markers "1)";
* Roman numerals in contexts not covered yet; abbreviations that need an agreeing adjective not in our list ("св.");
* measurements after a parameter noun or a landmark ("при температуре 660 °C", "в 200 м от реки"), cardinal case after
  "равно", times with seconds, degrees-minutes-seconds, mixed fractions "1 1/2";
* Latin words: we have a word list and rough spelling rules, they use a pronouncing dictionary (IPA);
* a real morphology (they use pymorphy3) instead of ending heuristics.

## Book corpus

`corpus.py` downloads the books ru-normalizr benchmarks on (Russian Wikisource, public domain; `corpus/MANIFEST.json`,
`corpus/DATA_LICENSE.md`) into `corpus/data/` (not committed), checks their SHA-256, normalizes each of them and compares the
SHA-256 of the output with `corpus/hashes.json`. It catches unintended changes, crashes and slowdowns on text nobody wrote as a
test case.

The whole corpus (34M characters) takes about one second on one core of a laptop CPU (i7-12700H). A jump in the time column
is as much a finding as a changed hash.
