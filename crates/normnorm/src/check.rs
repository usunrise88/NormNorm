//! Grammar mode: agreement checks on free text, with optional auto-fix.
//!
//! Rules (all work on the core's output, where numbers are already words):
//! * `num_noun`  — numeral–noun government: "пять услуги" -> "пять услуг", "две документа" -> "два документа";
//! * `prep_case` — preposition–case government: "к новой услуга" -> "к новой услуге";
//! * `adj_noun`  — adjective–noun agreement: "новый задолженность" (gender, number, case);
//! * `pron_verb` — pronoun–verb person/number/gender: "мы пошёл" -> "мы пошли";
//! * `gen_attr`  — a street after a noun of place that governs a genitive attribute: "на углу улица Пушкина" -> "на углу улицы Пушкина";
//! * `coord`     — the next street of a list takes the case of the first: "около улицы Мира и проспект Победы" -> "…и проспекта Победы";
//! * `num_case`  — a numeral agrees with its noun in an oblique case: "с двадцати одного гостем" -> "с двадцатью одним гостем",
//!   and the noun with the numeral: "к пяти гостей" -> "к пяти гостям".
//!
//! `prep_case` also knows that a street after a preposition is an address ("на улица Пушкина" -> "на улице Пушкина"; with a
//! verb of motion before it, "доставим на улица Пушкина" -> "на улицу Пушкина") and that a person after "с" is in the instrumental.
//!
//! Morphology is rule-based (see `morph`), so a rule speaks only about words it understands, and
//! a finding is fixed only when it has a single suggestion above the confidence threshold.

use std::ops::Range;

use crate::grammar::{Case, Gender};
use crate::lexicon::default_lexicon;
use crate::morph::{AdjReading, NounAnalysis, Slot, adj_form, analyze_adj, analyze_noun, analyze_noun_dict, match_case};
use crate::numerals::quant;
use crate::pipeline::{Stage, StageEdit};
use crate::text::{is_cyr, is_cyr_upper, read_cyr_word};

/// What to do with grammar findings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GrammarMode {
    /// Do not check.
    #[default]
    Off,
    /// Report findings in `NormResult::issues`, change nothing.
    Check,
    /// Apply findings that have a single suggestion above the threshold; report the rest.
    Fix,
}

impl std::str::FromStr for GrammarMode {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "off" => Ok(GrammarMode::Off),
            "check" => Ok(GrammarMode::Check),
            "fix" => Ok(GrammarMode::Fix),
            _ => Err(format!("grammar mode must be off, check or fix, not {s:?}")),
        }
    }
}

/// A grammar finding.
#[derive(Clone, Debug, PartialEq)]
pub struct Issue {
    /// Byte range in the text the grammar stage received (the core's output).
    pub span: Range<usize>,
    pub rule_id: &'static str,
    pub message: String,
    /// The replacement for `span`, when there is exactly one candidate.
    pub suggestion: Option<String>,
    /// Every candidate replacement (more than one: the finding is not auto-fixed).
    pub candidates: Vec<String>,
    pub confidence: f32,
}

#[derive(Clone, Debug)]
struct Tok {
    s: usize,
    e: usize,
    lower: String,
    /// Only spaces between the previous token and this one.
    joined: bool,
    cap: bool,
    sent_start: bool,
    /// Produced by a core rule that spells things out (acronyms, Latin, URLs, phones): not prose.
    frozen: bool,
}

/// Words that are never the noun or adjective of a phrase.
pub(crate) const STOP: &[&str] = &[
    "я",
    "ты",
    "он",
    "она",
    "оно",
    "мы",
    "вы",
    "они",
    "меня",
    "тебя",
    "его",
    "её",
    "ее",
    "нас",
    "вас",
    "их",
    "мне",
    "тебе",
    "ему",
    "ей",
    "нам",
    "вам",
    "им",
    "мной",
    "мною",
    "тобой",
    "ним",
    "ней",
    "нею",
    "нами",
    "вами",
    "ними",
    "нём",
    "нем",
    "них",
    "себя",
    "себе",
    "собой",
    "это",
    "этот",
    "эта",
    "эти",
    "этого",
    "этой",
    "этому",
    "этим",
    "этом",
    "этих",
    "этими",
    "эту",
    "тот",
    "та",
    "то",
    "те",
    "того",
    "той",
    "тому",
    "тем",
    "том",
    "тех",
    "теми",
    "ту",
    "весь",
    "вся",
    "всё",
    "все",
    "всего",
    "всей",
    "всему",
    "всем",
    "всех",
    "всеми",
    "всю",
    "сам",
    "сама",
    "само",
    "сами",
    "самого",
    "самой",
    "самому",
    "самим",
    "самом",
    "самих",
    "мой",
    "моя",
    "моё",
    "мое",
    "мои",
    "моего",
    "моей",
    "моему",
    "моим",
    "моём",
    "моем",
    "моих",
    "моими",
    "мою",
    "твой",
    "твоя",
    "твоё",
    "твои",
    "твоего",
    "твоей",
    "твоему",
    "твоим",
    "твоём",
    "твоих",
    "твою",
    "свой",
    "своя",
    "своё",
    "свое",
    "свои",
    "своего",
    "своей",
    "своему",
    "своим",
    "своём",
    "своем",
    "своих",
    "своими",
    "свою",
    "наш",
    "наша",
    "наше",
    "наши",
    "нашего",
    "нашей",
    "нашему",
    "нашим",
    "нашем",
    "наших",
    "нашими",
    "нашу",
    "ваш",
    "ваша",
    "ваше",
    "ваши",
    "вашего",
    "вашей",
    "вашему",
    "вашим",
    "вашем",
    "ваших",
    "вашими",
    "вашу",
    "чей",
    "чья",
    "чьё",
    "чьи",
    "кто",
    "что",
    "кого",
    "чего",
    "кому",
    "чему",
    "кем",
    "чем",
    "ком",
    "чём",
    "никто",
    "ничто",
    "ничего",
    "никого",
    "сегодня",
    "завтра",
    "вчера",
    "сейчас",
    "теперь",
    "потом",
    "здесь",
    "там",
    "тут",
    "туда",
    "сюда",
    "оттуда",
    "отсюда",
    "долго",
    "скоро",
    "рано",
    "поздно",
    "всегда",
    "никогда",
    "иногда",
    "тогда",
    "когда",
    "где",
    "куда",
    "откуда",
    "почему",
    "зачем",
    "как",
    "так",
    "уже",
    "ещё",
    "еще",
    "очень",
    "только",
    "тоже",
    "также",
    "даже",
    "лишь",
    "ли",
    "же",
    "бы",
    "не",
    "ни",
    "и",
    "а",
    "но",
    "или",
    "либо",
    "чтобы",
    "если",
    "хотя",
    "потому",
    "поэтому",
    "вообще",
    "более",
    "менее",
    "много",
    "мало",
    "немного",
    "несколько",
    "сколько",
    "столько",
    "можно",
    "нужно",
    "надо",
    "нельзя",
    "пожалуйста",
    "спасибо",
    "да",
    "нет",
    "вот",
    "вон",
    "около",
    "назад",
    "вперёд",
    "вперед",
    "вместе",
    "сразу",
    "опять",
    "снова",
    "почти",
    "совсем",
    "просто",
    "именно",
    "примерно",
    "около",
    "свыше",
    "ровно",
    "дома",
    "минимум",
    "максимум",
    "итого",
    "далее",
    "ранее",
    "позже",
    "раньше",
    "больше",
    "меньше",
    "лучше",
    "хуже",
    "выше",
    "ниже",
    "дальше",
    "ближе",
    "внутри",
    "снаружи",
    "впереди",
    "сзади",
    "наверху",
    "внизу",
    "ли",
    "сих",
    "пор",
    "такой",
    "такая",
    "такое",
    "такие",
    "какой",
    "какая",
    "какое",
    "какие",
    "который",
    "которая",
    "которое",
    "которые",
    "каждый",
    "каждая",
    "каждое",
    "каждые",
    "один",
    "одна",
    "одно",
    "одни",
    "одного",
    "одной",
    "одному",
    "одним",
    "одном",
    "одних",
    "одними",
    "одну",
    "сию",
    "вследствие",
    "ввиду",
    "насчёт",
    "насчет",
    "посредством",
    "наподобие",
    "прочим",
    "некоторые",
    "некоторых",
    "некоторым",
    "некоторыми",
    "которого",
    "которому",
    "которым",
    "котором",
    "которых",
    "которыми",
    "которую",
    "которой",
    "нее",
    "неё",
    "нею",
    "собою",
    "тобою",
    "мною",
    "сем",
    "сём",
    "сей",
    "сия",
    "сие",
    "сего",
    "сему",
    "сим",
    "тою",
    "этою",
    "всею",
    "своею",
    "моею",
    "твоею",
    "разве",
    "было",
    "будет",
    "будут",
    "быть",
    "есть",
    "нет",
    "мол",
    "якобы",
    "будто",
    "вроде",
    "чуть",
    "едва",
    "уж",
    "другой",
    "другая",
    "другое",
    "другие",
    "самый",
    "любой",
    "иной",
    "какую",
    "такую",
    "ту",
    "свыше",
    "справа",
    "слева",
    "сначала",
    "сперва",
    "сверху",
    "снизу",
    "издалека",
    "домой",
    "навсегда",
    "вдвоём",
    "втроём",
    "сегодняшний",
    "надо",
    "должен",
    "должна",
    "должно",
    "должны",
    "согласен",
    "согласна",
    "рад",
    "рада",
    "готов",
    "готова",
    "нужен",
    "нужна",
    "нужны",
];

/// Stems of time nouns: after a number they also form dates and ordinals ("16 дня", "6 года").
const TIME_NOUNS: &[&str] = &["дн", "день", "год", "лет", "месяц", "недел", "час", "минут", "секунд", "сут", "век", "числ"];

/// Nouns of common gender: an adjective of either gender agrees with them.
const COMMON_GENDER: &[&str] = &[
    "глава",
    "главы",
    "главе",
    "главу",
    "главой",
    "судья",
    "судьи",
    "судье",
    "судью",
    "судьёй",
    "коллега",
    "коллеги",
    "коллеге",
    "коллегу",
    "коллегой",
    "сирота",
    "сироты",
    "сироте",
    "сироту",
    "сиротой",
    "староста",
    "старосты",
    "старосте",
    "старосту",
    "старостой",
    "владыка",
    "владыки",
    "владыке",
    "владыку",
    "владыкой",
    "голова",
    "головы",
    "голове",
    "голову",
    "головой",
    "умница",
    "бедняга",
    "левша",
    "правша",
    "задира",
];

/// Prepositions and the cases they govern (n g d a i p).
const PREPS: &[(&str, &str)] = &[
    ("без", "g"),
    ("для", "g"),
    ("до", "g"),
    ("из", "g"),
    ("от", "g"),
    ("у", "g"),
    ("около", "g"),
    ("после", "g"),
    ("кроме", "g"),
    ("против", "g"),
    ("вокруг", "g"),
    ("среди", "g"),
    ("мимо", "g"),
    ("возле", "g"),
    ("вместо", "g"),
    ("ради", "g"),
    ("из-за", "g"),
    ("из-под", "g"),
    ("вдоль", "g"),
    ("вне", "g"),
    ("к", "d"),
    ("ко", "d"),
    ("благодаря", "d"),
    ("согласно", "d"),
    ("вопреки", "d"),
    ("по", "dap"),
    ("про", "a"),
    ("через", "a"),
    ("сквозь", "a"),
    ("в", "ap"),
    ("во", "ap"),
    ("на", "ap"),
    ("о", "ap"),
    ("об", "ap"),
    ("обо", "ap"),
    ("при", "p"),
    ("с", "gai"),
    ("со", "gai"),
    ("за", "ai"),
    ("под", "ai"),
    ("подо", "ai"),
    ("над", "i"),
    ("перед", "i"),
    ("передо", "i"),
    ("между", "ig"),
];

/// Adverbs as often as prepositions in running prose ("после мать прислала" is "later the mother sent"): the rule for a
/// noun phrase after a preposition skips them, the rules for streets and numerals, which know what follows, do not.
const OFTEN_ADVERBS: &[&str] = &["около", "после", "вокруг", "мимо", "возле"];

fn prep_cases(w: &str) -> Option<Vec<Case>> {
    PREPS.iter().find(|(p, _)| *p == w).map(|(_, c)| c.chars().filter_map(Case::from_char).collect())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Q {
    One(Gender),
    /// gender: None = два/три/четыре (any)
    Few(Option<Gender>),
    Many,
}

fn numeral(w: &str) -> Option<Q> {
    Some(match w {
        "один" => Q::One(Gender::M),
        "одна" => Q::One(Gender::F),
        "одно" => Q::One(Gender::N),
        "два" | "оба" => Q::Few(Some(Gender::M)),
        "две" | "обе" => Q::Few(Some(Gender::F)),
        "три" | "четыре" => Q::Few(None),
        "пять"
        | "шесть"
        | "семь"
        | "восемь"
        | "девять"
        | "десять"
        | "одиннадцать"
        | "двенадцать"
        | "тринадцать"
        | "четырнадцать"
        | "пятнадцать"
        | "шестнадцать"
        | "семнадцать"
        | "восемнадцать"
        | "девятнадцать"
        | "двадцать"
        | "тридцать"
        | "сорок"
        | "пятьдесят"
        | "шестьдесят"
        | "семьдесят"
        | "восемьдесят"
        | "девяносто"
        | "сто"
        | "двести"
        | "триста"
        | "четыреста"
        | "пятьсот"
        | "шестьсот"
        | "семьсот"
        | "восемьсот"
        | "девятьсот"
        | "тысяч"
        | "миллионов"
        | "миллиардов" => Q::Many,
        _ => return None,
    })
}

struct NumberWords {
    cardinal: std::collections::HashSet<String>,
    ordinal: std::collections::HashSet<String>,
}

fn number_words() -> &'static NumberWords {
    static W: std::sync::OnceLock<NumberWords> = std::sync::OnceLock::new();
    W.get_or_init(|| {
        let mut ns: Vec<u64> = (0..=20).collect();
        ns.extend((3..=9).map(|t| t * 10));
        ns.extend((1..=9).map(|h| h * 100));
        ns.extend([1000, 2000, 5000, 1_000_000, 2_000_000, 5_000_000, 1_000_000_000, 2_000_000_000, 5_000_000_000]);
        let mut w = NumberWords { cardinal: Default::default(), ordinal: Default::default() };
        let mut buf = String::new();
        for &n in &ns {
            for case in Case::ALL {
                for g in [Gender::M, Gender::F, Gender::N] {
                    buf.clear();
                    crate::numerals::cardinal(&mut buf, n, case, g, false);
                    w.cardinal.extend(buf.split_whitespace().map(str::to_string));
                    for pl in [false, true] {
                        buf.clear();
                        crate::numerals::ordinal(&mut buf, n, case, g, pl, false);
                        if let Some(last) = buf.split_whitespace().last() {
                            w.ordinal.insert(last.replace('ё', "е"));
                            w.ordinal.insert(last.to_string());
                        }
                    }
                }
            }
        }
        for x in [
            "двое",
            "трое",
            "четверо",
            "пятеро",
            "шестеро",
            "семеро",
            "восьмеро",
            "девятеро",
            "десятеро",
            "двоих",
            "троих",
            "четверых",
            "пятерых",
            "двоим",
            "троим",
            "двоими",
            "троими",
            "оба",
            "обе",
            "обоих",
            "обеих",
            "обоим",
            "обеим",
            "обоими",
            "обеими",
            "полтора",
            "полторы",
            "полутора",
            "сколько",
            "скольких",
            "несколько",
            "нескольких",
            "нескольким",
            "несколькими",
            "тысяча",
            "тысячи",
            "тысяч",
            "тысячу",
            "тысячей",
            "тысячам",
            "тысячами",
            "тысячах",
            "миллион",
            "миллиона",
            "миллионов",
            "миллиард",
            "миллиарда",
            "миллиардов",
            "ноль",
            "нуля",
            "нулю",
            "нулём",
            "нуле",
        ] {
            w.cardinal.insert(x.to_string());
        }
        for x in ["целая", "целой", "целую", "целых", "целым", "целыми"] {
            w.ordinal.insert(x.to_string());
        }
        w
    })
}

fn is_number_word(w: &str) -> bool {
    numeral(w).is_some() || number_words().cardinal.contains(w)
}

/// An ordinal numeral or a fraction word ("первого", "десятых", "целая"): phrases with them are dates,
/// fractions and compound ordinals, which the core has already agreed.
fn is_ordinal_word(w: &str) -> bool {
    number_words().ordinal.contains(w)
}

/// Words read in place of symbols in codes and numbers ("48213 слэш 26"): not counted nouns.
const SYMBOL_WORDS: &[&str] =
    &["слэш", "слеш", "дробь", "тире", "дефис", "точка", "запятая", "минус", "плюс", "решётка", "звёздочка", "собака", "процент"];

/// Nouns that label a number ("дом пять квартира двенадцать"): a numeral after them is a name, not a count.
const LABEL_HEADS: &[&str] = &[
    "дом",
    "дома",
    "доме",
    "квартира",
    "квартиры",
    "квартире",
    "корпус",
    "корпуса",
    "строение",
    "строения",
    "номер",
    "номера",
    "номере",
    "этаж",
    "подъезд",
    "офис",
    "кабинет",
    "комната",
    "участок",
    "вариант",
    "пункт",
    "пункта",
    "статья",
    "статьи",
    "статье",
    "часть",
    "глава",
    "раздел",
    "страница",
    "приложение",
    "приложения",
    "линия",
    "маршрут",
    "автобус",
    "трамвай",
    "троллейбус",
    "палата",
    "владение",
    "литера",
    "помещение",
    "павильон",
    "секция",
    "блок",
    "окно",
    "касса",
    "уровень",
    "класс",
    "группа",
    "размер",
    "код",
    "плюс",
    "минус",
    "равно",
    "умножить",
    "разделить",
    "версия",
    "лот",
    "место",
    "ряд",
    "сектор",
    "вагон",
    "платформа",
    "путь",
    "рейс",
    "поезд",
    "канал",
    "шаг",
    "этап",
    "тур",
    "сезон",
    "серия",
    "выпуск",
    "том",
    "таблица",
    "рисунок",
    "схема",
    "пример",
    "задача",
    "упражнение",
    "параграф",
    "тариф",
    "зона",
    "ячейка",
    "абонент",
    "оператор",
    "клиент",
    "добавочный",
    "кнопку",
    "кнопка",
    "цифру",
    "цифра",
    "нажмите",
    "наберите",
    "скажите",
    "назовите",
    "кода",
    "пин",
];

/// Street-like nouns: with a Capitalized name after them they are an element of an address ("улица Пушкина").
const STREET_TYPES: &[&str] =
    &["улица", "проспект", "переулок", "площадь", "бульвар", "набережная", "проезд", "тупик", "аллея", "магистраль", "тракт", "микрорайон"];

/// Nouns of place that govern a genitive attribute: "на углу улицы Пушкина", "на пересечении проспекта Мира и улицы Ленина".
const PLACE_HEADS: &[&str] = &["угол", "перекрёсток", "пересечение"];

/// Nouns of position that take a genitive attribute too ("в конце улицы Мира"), but also stand in a fronted phrase
/// with the thing that is there as the subject ("В центре площадь Ленина, а на окраине парк"): those are left alone
/// when the prepositional phrase opens the clause.
const PLACE_POSITIONAL: &[&str] = &["конец", "начало", "середина", "центр", "край", "окраина"];

/// Beginnings of verbs and nouns of motion and delivery: after them "в" and "на" ask for the accusative
/// ("доставим на улицу Пушкина"), otherwise for the prepositional ("находится на улице Пушкина").
const MOTION: &[&str] = &[
    "достав",
    "привез",
    "привоз",
    "отвез",
    "отвоз",
    "подвез",
    "отправ",
    "приед",
    "приезж",
    "приех",
    "подъед",
    "подъезж",
    "подъех",
    "поед",
    "поех",
    "переед",
    "переех",
    "прибуд",
    "прибыть",
    "пойд",
    "пойти",
    "приду",
    "придём",
    "придем",
    "придёт",
    "придет",
    "прийти",
    "придите",
    "приход",
    "идём",
    "идем",
    "идёт",
    "идет",
    "идут",
    "иду",
    "идите",
    "зайд",
    "зайти",
    "заход",
    "сверн",
    "поверн",
    "направ",
    "вернём",
    "вернем",
    "вернуться",
    "вызов",
    "вызвать",
    "едем",
    "едет",
    "едут",
    "еду",
    "едете",
    "ехать",
    "подойд",
    "подойти",
];

fn tokenize(text: &str, frozen: &[Range<usize>]) -> Vec<Tok> {
    let mut toks: Vec<Tok> = Vec::new();
    let mut i = 0;
    let mut last_end = 0;
    while i < text.len() {
        let Some(c) = text[i..].chars().next() else { break };
        if !is_cyr(c) {
            i += c.len_utf8();
            continue;
        }
        let e = read_cyr_word(text, i);
        let between = &text[last_end..i];
        let joined = !toks.is_empty() && !between.is_empty() && between.chars().all(|c| c == ' ' || c == '\u{a0}');
        let before = text[..i].trim_end();
        let sent_start = before.is_empty() || before.ends_with(['.', '!', '?', '…', '\n', '"', '«', ':']);
        let w = &text[i..e];
        let glued = |c: Option<char>| c.is_some_and(|c| matches!(c, '/' | '\\' | '@' | '_' | '.' | '-') || c.is_ascii_alphanumeric());
        let glued_after = |c: Option<char>| c.is_some_and(|c| matches!(c, '/' | '\\' | '@' | '_') || c.is_ascii_alphanumeric());
        let fz = frozen.iter().any(|r| r.start < e && i < r.end)
            || crate::orthoepy::is_respelled(&w.to_lowercase())
            || glued(text[..i].chars().next_back())
            || glued_after(text[e..].chars().next());
        toks.push(Tok {
            s: i,
            e,
            lower: w.to_lowercase(),
            joined,
            cap: w.chars().next().is_some_and(is_cyr_upper),
            sent_start,
            frozen: fz,
        });
        last_end = e;
        i = e;
    }
    toks
}

/// A noun or adjective we can analyse: lowercase (or capitalized at a sentence start), not a function word.
fn content_ok(t: &Tok) -> bool {
    !t.frozen
        && (!t.cap || t.sent_start)
        && !STOP.contains(&t.lower.as_str())
        && !is_number_word(&t.lower)
        && prep_cases(&t.lower).is_none()
        && t.lower.chars().count() >= 3
}

/// Adjective endings that nouns do not have; a word ending so is taken as a modifier.
pub(crate) fn distinct_adj(w: &str) -> bool {
    let n = w.chars().count();
    n >= 4
        && (["ый", "ые", "ого", "ому", "ую", "ыми", "ых", "ое", "юю", "яя"].iter().any(|e| w.ends_with(e))
            || (n >= 5 && (w.ends_with("ым") || w.ends_with("ими"))))
        && !analyze_adj(w).is_empty()
}

/// Analyses we take seriously: within 10 points of the best prior and at least 60.
fn noun_group(w: &str) -> (Vec<NounAnalysis>, u8) {
    let all = analyze_noun(w);
    let best = all.iter().map(|a| a.paradigm.prior).max().unwrap_or(0);
    let plausible: Vec<NounAnalysis> = all.into_iter().filter(|a| a.paradigm.prior >= 60).collect();
    (plausible, best)
}

fn top(group: &[NounAnalysis], best: u8) -> Vec<&NounAnalysis> {
    group.iter().filter(|a| a.paradigm.prior + 10 > best).collect()
}

/// (slot, case) readings of a noun analysis; the 2nd locative after в/на counts as prepositional.
fn noun_slots(a: &NounAnalysis, locative: bool) -> Vec<(Slot, Case)> {
    let mut v = Vec::new();
    for &(pl, c) in &a.readings {
        v.push((Slot::of(a.paradigm.gender, pl), c));
        if !pl && c == Case::Dat && a.paradigm.gender == Gender::M {
            // the 2nd locative "в лесу" and the 2nd genitive "из дому", "без толку"
            if locative {
                v.push((Slot::M, Case::Prep));
            }
            v.push((Slot::M, Case::Gen));
        }
    }
    v
}

fn adj_has(rs: &[AdjReading], slot: Slot, case: Case) -> bool {
    rs.iter().any(|r| r.slot == slot && r.case == case)
}

/// Forms of an adjective (all its readings' stems/kinds) for a slot and case. Animacy unknown -> inanimate.
fn adj_forms(rs: &[AdjReading], slot: Slot, case: Case, animate: bool) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for r in rs {
        let f = adj_form(r.kind, &r.stem, slot, case, animate);
        if !v.contains(&f) {
            v.push(f);
        }
    }
    v
}

struct Ctx<'a> {
    text: &'a str,
    toks: Vec<Tok>,
    issues: Vec<Issue>,
}

impl Ctx<'_> {
    fn word(&self, i: usize) -> &str {
        &self.text[self.toks[i].s..self.toks[i].e]
    }

    /// Rebuilds the text of tokens `a..=b` with some words replaced (lowercase replacements get the case of the original).
    fn phrase(&self, a: usize, b: usize, repl: &[(usize, String)]) -> String {
        let mut s = String::new();
        for i in a..=b {
            if i > a {
                s.push_str(&self.text[self.toks[i - 1].e..self.toks[i].s]);
            }
            match repl.iter().find(|(k, _)| *k == i) {
                Some((_, w)) => s.push_str(&match_case(self.word(i), w)),
                None => s.push_str(self.word(i)),
            }
        }
        s
    }

    fn push(&mut self, a: usize, b: usize, rule_id: &'static str, message: String, mut cands: Vec<Vec<(usize, String)>>, conf: f32) {
        // keep only the candidates that change the fewest words
        cands.retain(|c| !c.is_empty());
        let changed = |c: &Vec<(usize, String)>| c.iter().filter(|(k, w)| self.toks[*k].lower != *w).count();
        cands.retain(|c| changed(c) > 0);
        if let Some(min) = cands.iter().map(changed).min() {
            cands.retain(|c| changed(c) == min);
        }
        let mut texts: Vec<String> = Vec::new();
        for c in &cands {
            let t = self.phrase(a, b, c);
            if !texts.contains(&t) {
                texts.push(t);
            }
        }
        let suggestion = if texts.len() == 1 { Some(texts[0].clone()) } else { None };
        self.issues.push(Issue { span: self.toks[a].s..self.toks[b].e, rule_id, message, suggestion, candidates: texts, confidence: conf });
    }

    /// Indices of distinct adjectives starting at `i` (at most 2), and the index of the head after them.
    fn phrase_from(&self, i: usize) -> Option<(Vec<usize>, usize)> {
        let mut mods = Vec::new();
        let mut k = i;
        while k < self.toks.len() && mods.len() < 2 {
            let t = &self.toks[k];
            if !t.joined || !content_ok(t) {
                return None;
            }
            let next_ok = k + 1 < self.toks.len() && self.toks[k + 1].joined && content_ok(&self.toks[k + 1]);
            let modifier = distinct_adj(&t.lower)
                || (next_ok
                    // "случая", "края" are genitives of nouns in -й far more often than feminine adjectives
                    && !t.lower.ends_with("ая")
                    && !t.lower.ends_with("яя")
                    && !distinct_adj(&self.toks[k + 1].lower)
                    && !analyze_adj(&t.lower).is_empty()
                    && noun_group(&t.lower).1 < 85
                    && noun_group(&self.toks[k + 1].lower).1 >= 75);
            if modifier && next_ok {
                mods.push(k);
                k += 1;
            } else {
                return Some((mods, k));
            }
        }
        let t = self.toks.get(k)?;
        if t.joined && content_ok(t) { Some((mods, k)) } else { None }
    }

    fn num_noun(&mut self) {
        for i in 0..self.toks.len() {
            if self.toks[i].frozen {
                continue;
            }
            let Some(q) = numeral(&self.toks[i].lower) else { continue };
            // compound numerals: the last word governs
            if self.toks.get(i + 1).is_some_and(|t| t.joined && is_number_word(&t.lower)) {
                continue;
            }
            if i > 0 {
                let p = &self.toks[i - 1];
                if LABEL_HEADS.contains(&p.lower.as_str())
                    || SYMBOL_WORDS.contains(&p.lower.as_str())
                    || is_number_word(&p.lower) && p.joined && numeral(&p.lower).is_none()
                {
                    continue;
                }
                if let Some(cs) = prep_cases(&p.lower) {
                    if self.toks[i].joined && !cs.contains(&Case::Acc) {
                        continue; // "к пяти": the numeral itself would be in another case (`num_case`)
                    }
                }
            }
            if self.toks.get(i + 1).is_some_and(|t| is_ordinal_word(&t.lower) || SYMBOL_WORDS.contains(&t.lower.as_str())) {
                continue;
            }
            let Some((mods, h)) = self.phrase_from(i + 1) else { continue };
            if LABEL_HEADS.contains(&self.toks[h].lower.as_str())
                || SYMBOL_WORDS.contains(&self.toks[h].lower.as_str())
                // "16 дня июня", "6 года", "80 октября" in old texts are dates (ordinals): time nouns and months are left alone
                || TIME_NOUNS.iter().any(|t| self.toks[h].lower.starts_with(t))
                || crate::text::month_index(&self.toks[h].lower).is_some()
                // "оба убежали", "четыре построен": a verb or a short participle, not the counted noun
                || past_form(&self.toks[h].lower).is_some()
                || (["ен", "ан", "ён", "ян"].iter().any(|e| self.toks[h].lower.ends_with(e))
                    && noun_group(&self.toks[h].lower).1 < 100)
                || distinct_adj(&self.toks[h].lower)
                || self.toks[i + 1..=h].iter().any(|t| is_ordinal_word(&t.lower))
            {
                continue;
            }
            let (group, best) = noun_group(&self.toks[h].lower);
            if group.is_empty() || best < 75 {
                continue;
            }
            // "сто высоты", "двенадцать золота": a genitive singular after 5+ is an ellipsis or a mass noun, not an error
            // (dictionary nouns, the template vocabulary, are still checked: "пять задолженности")
            if q == Q::Many && best < 100 && group.iter().any(|a| a.readings.contains(&(false, Case::Gen))) {
                continue;
            }
            // "семь частными лицами": the noun phrase is oblique, so the numeral is the word in the wrong case
            if !group.iter().any(|a| a.readings.iter().any(|r| matches!(r.1, Case::Nom | Case::Acc | Case::Gen))) {
                continue;
            }
            let mod_rs: Vec<Vec<AdjReading>> = mods.iter().map(|&m| analyze_adj(&self.toks[m].lower)).collect();
            // the noun itself is right and only a modifier differs ("два нового стиля"): report, do not fix
            let noun_ok = group.iter().any(|a| match q {
                Q::One(g) => a.paradigm.gender == g && a.readings.iter().any(|&(pl, c)| !pl && matches!(c, Case::Nom | Case::Acc)),
                Q::Few(_) => a.readings.contains(&(false, Case::Gen)),
                Q::Many => a.readings.contains(&(true, Case::Gen)),
            });
            // what the noun and its modifiers must be
            let ok = group.iter().any(|a| match q {
                Q::One(g) => {
                    a.paradigm.gender == g
                        && a.readings.iter().any(|&(pl, c)| !pl && (c == Case::Nom || c == Case::Acc))
                        && mod_rs.iter().all(|rs| adj_has(rs, Slot::of(g, false), Case::Nom) || adj_has(rs, Slot::of(g, false), Case::Acc))
                }
                Q::Few(g) => {
                    g.is_none_or(|g| (g == Gender::F) == (a.paradigm.gender == Gender::F))
                        && a.readings.contains(&(false, Case::Gen))
                        && mod_rs.iter().all(|rs| adj_has(rs, Slot::Pl, Case::Gen) || adj_has(rs, Slot::Pl, Case::Nom))
                }
                Q::Many => a.readings.contains(&(true, Case::Gen)) && mod_rs.iter().all(|rs| adj_has(rs, Slot::Pl, Case::Gen)),
            });
            if ok {
                continue;
            }
            let mut cands: Vec<Vec<(usize, String)>> = Vec::new();
            let mut conf = 1.0f32;
            for a in top(&group, best) {
                let p = &a.paradigm;
                let mut c: Vec<(usize, String)> = Vec::new();
                match q {
                    Q::One(g) => {
                        if p.gender != g {
                            let num = match (self.toks[i].lower.as_str(), p.gender) {
                                (_, Gender::M) => "один",
                                (_, Gender::F) => "одна",
                                (_, Gender::N) => "одно",
                            };
                            c.push((i, num.to_string()));
                        }
                        c.push((h, p.form(false, Case::Nom).to_string()));
                        for (k, rs) in mods.iter().zip(&mod_rs) {
                            if let Some(f) = adj_forms(rs, Slot::of(p.gender, false), Case::Nom, false).first() {
                                c.push((*k, f.clone()));
                            }
                        }
                        conf = conf.min(p.conf[0][0] as f32 / 100.0);
                    }
                    Q::Few(g) => {
                        if let Some(g) = g {
                            if (g == Gender::F) != (p.gender == Gender::F) {
                                let num = match (self.toks[i].lower.as_str(), p.gender) {
                                    ("оба" | "обе", Gender::F) => "обе",
                                    ("оба" | "обе", _) => "оба",
                                    (_, Gender::F) => "две",
                                    _ => "два",
                                };
                                c.push((i, num.to_string()));
                            }
                        }
                        c.push((h, p.form(false, Case::Gen).to_string()));
                        for (k, rs) in mods.iter().zip(&mod_rs) {
                            if !adj_has(rs, Slot::Pl, Case::Gen) && !adj_has(rs, Slot::Pl, Case::Nom) {
                                if let Some(f) = adj_forms(rs, Slot::Pl, Case::Gen, false).first() {
                                    c.push((*k, f.clone()));
                                }
                            }
                        }
                        conf = conf.min(p.conf[0][1] as f32 / 100.0);
                    }
                    Q::Many => {
                        c.push((h, p.form(true, Case::Gen).to_string()));
                        for (k, rs) in mods.iter().zip(&mod_rs) {
                            if let Some(f) = adj_forms(rs, Slot::Pl, Case::Gen, false).first() {
                                c.push((*k, f.clone()));
                            }
                        }
                        conf = conf.min(p.conf[1][1] as f32 / 100.0);
                    }
                }
                conf = conf.min(p.prior as f32 / 100.0);
                cands.push(c);
            }
            let msg = format!("«{}» does not agree with the numeral «{}»", self.word(h), self.word(i));
            // "оба гости": a nominative plural after 2-4 is old usage rather than a slip; report it, do not fix it
            let old_plural = matches!(q, Q::Few(_)) && group.iter().any(|a| a.readings.contains(&(true, Case::Nom)));
            let conf = if (noun_ok && !mods.is_empty()) || old_plural { 0.6f32.min(conf) } else { 0.95 * conf };
            self.push(i, h, "num_noun", msg, cands, conf);
        }
    }

    fn prep_case(&mut self) {
        for i in 0..self.toks.len() {
            if self.toks[i].frozen {
                continue;
            }
            let Some(cases) = prep_cases(&self.toks[i].lower) else { continue };
            if OFTEN_ADVERBS.contains(&self.toks[i].lower.as_str()) {
                continue;
            }
            // "того ради", "чего для": a postposition governs the word before it
            if i > 0
                && self.toks[i].joined
                && (self.toks[i].lower == "ради" || matches!(self.toks[i - 1].lower.as_str(), "чего" | "сего" | "того" | "кого" | "его"))
            {
                continue;
            }
            // a compound preposition or a numeral right after: not ours
            let Some((mods, h)) = self.phrase_from(i + 1) else { continue };
            if self.toks[i + 1..=h].iter().any(|t| is_number_word(&t.lower) || is_ordinal_word(&t.lower)) {
                continue;
            }
            // a street with its name is read as an address: `street_phrases`
            if mods.is_empty() && self.street_at(h).is_some() {
                continue;
            }
            let locative = matches!(self.toks[i].lower.as_str(), "в" | "во" | "на");
            let head = self.toks[h].lower.clone();
            let head_adj = analyze_adj(&head);
            let (group, best) = noun_group(&head);
            let head_is_adj = distinct_adj(&head);
            if !head_is_adj && (group.is_empty() || best < 75) {
                continue;
            }
            // "с ремонтом лифт ...": the first word may itself be the governed noun, and the next word starts a clause
            // "у русских превосходство", "из многих мнения": a plural adjective that already fits the preposition is its
            // object (substantivized); the next word starts another phrase
            let substantivized = mods
                .first()
                .is_some_and(|&m| analyze_adj(&self.toks[m].lower).iter().any(|r| r.slot == Slot::Pl && cases.contains(&r.case)));
            if substantivized {
                continue;
            }
            // "от прежнего отягощением", "мирного учёного времён": the modifiers already fit the preposition and the
            // next word is an oblique complement of them, not their head
            let mods_fit = !mods.is_empty()
                && cases.iter().any(|&c| mods.iter().all(|&m| analyze_adj(&self.toks[m].lower).iter().any(|r| r.case == c)));
            let head_oblique = group.iter().any(|a| a.readings.iter().any(|r| !matches!(r.1, Case::Nom | Case::Acc)));
            if mods_fit && head_oblique {
                continue;
            }
            let noun_alt = mods.iter().any(|&m| {
                !distinct_adj(&self.toks[m].lower)
                    && noun_group(&self.toks[m].lower)
                        .0
                        .iter()
                        .filter(|a| a.paradigm.prior >= 75)
                        .any(|a| noun_slots(a, locative).iter().any(|(_, c)| cases.contains(c)))
            });
            if noun_alt {
                continue;
            }
            let mod_rs: Vec<Vec<AdjReading>> = mods.iter().map(|&m| analyze_adj(&self.toks[m].lower)).collect();
            let mut head_slots: Vec<(Slot, Case)> = group.iter().flat_map(|a| noun_slots(a, locative)).collect();
            head_slots.extend(head_adj.iter().map(|r| (r.slot, r.case)));
            let ok = head_slots.iter().any(|&(s, c)| cases.contains(&c) && mod_rs.iter().all(|rs| adj_has(rs, s, c)));
            if ok {
                continue;
            }
            // "с гость": with a person the instrumental ("с гостем"), not "from a guest"
            let cases = if matches!(self.toks[i].lower.as_str(), "с" | "со")
                && !head_is_adj
                && top(&group, best).iter().all(|a| a.paradigm.animate == Some(true))
            {
                vec![Case::Ins]
            } else {
                cases
            };
            let mut cands: Vec<Vec<(usize, String)>> = Vec::new();
            let mut conf = 1.0f32;
            if head_is_adj && group.iter().all(|a| a.paradigm.prior < 75) {
                // substantivized adjective alone ("без новых"): re-inflect it, keeping slot
                for &c in &cases {
                    let slots: Vec<Slot> = {
                        let mut v: Vec<Slot> = head_adj.iter().map(|r| r.slot).collect();
                        v.dedup();
                        v
                    };
                    for s in slots {
                        for f in adj_forms(&head_adj, s, c, false) {
                            cands.push(vec![(h, f)]);
                        }
                    }
                }
                conf = 0.7;
            } else {
                for a in top(&group, best) {
                    let p = &a.paradigm;
                    let mut numbers: Vec<bool> = a.readings.iter().map(|r| r.0).collect();
                    numbers.dedup();
                    for &pl in &numbers {
                        for &c in &cases {
                            let slot = Slot::of(p.gender, pl);
                            let mut cand =
                                vec![(h, if c == Case::Acc { p.acc(pl, p.animate.unwrap_or(false)) } else { p.form(pl, c) }.to_string())];
                            for (k, rs) in mods.iter().zip(&mod_rs) {
                                if adj_has(rs, slot, c) {
                                    cand.push((*k, self.toks[*k].lower.clone()));
                                } else if let Some(f) = adj_forms(rs, slot, c, p.animate.unwrap_or(false)).first() {
                                    cand.push((*k, f.clone()));
                                }
                            }
                            conf = conf.min(p.conf[pl as usize][c.idx()] as f32 / 100.0);
                            cands.push(cand);
                        }
                    }
                    conf = conf.min(p.prior as f32 / 100.0);
                }
            }
            let msg = format!("«{}» governs {}; «{}» is in another case", self.word(i), case_names(&cases), self.word(h));
            self.push(i + 1, h, "prep_case", msg, cands, 0.9 * conf);
        }
    }

    fn adj_noun(&mut self) {
        for i in 0..self.toks.len().saturating_sub(1) {
            let t = &self.toks[i];
            if !content_ok(t) || !distinct_adj(&t.lower) || is_ordinal_word(&t.lower) {
                continue;
            }
            // governed phrases are checked by prep_case / num_noun
            if i > 0 && self.toks[i].joined {
                let p = &self.toks[i - 1].lower;
                if prep_cases(p).is_some() || is_number_word(p) || distinct_adj(p) {
                    continue;
                }
            }
            let h = i + 1;
            let ht = &self.toks[h];
            if !ht.joined || !content_ok(ht) || distinct_adj(&ht.lower) {
                continue;
            }
            let (group, best) = noun_group(&ht.lower);
            // only nouns the morphology is sure about, and never common-gender ones ("полноправным главой")
            if group.is_empty() || best < 85 || COMMON_GENDER.contains(&ht.lower.as_str()) {
                continue;
            }
            let rs = analyze_adj(&t.lower);
            let ok = group.iter().any(|a| noun_slots(a, false).iter().any(|&(s, c)| adj_has(&rs, s, c)));
            if ok {
                continue;
            }
            // a mismatch is an agreement error only when both words can stand in the same direct case
            // ("новый задолженность"); otherwise the adjective governs the noun ("убитого отцом", "противные государству")
            let same_direct_case = [Case::Nom, Case::Acc]
                .iter()
                .any(|&c| rs.iter().any(|r| r.case == c) && group.iter().any(|a| a.readings.iter().any(|r| r.1 == c)));
            if !same_direct_case {
                continue;
            }
            let adj_cases: Vec<Case> = rs.iter().map(|r| r.case).collect();
            let mut cands: Vec<Vec<(usize, String)>> = Vec::new();
            let mut conf = 0.85f32;
            for a in top(&group, best) {
                for (s, c) in noun_slots(a, false) {
                    if adj_cases.contains(&c) {
                        for f in adj_forms(&rs, s, c, a.paradigm.animate.unwrap_or(false)) {
                            cands.push(vec![(i, f)]);
                        }
                    }
                }
                conf = conf.min(a.paradigm.prior as f32 / 100.0);
            }
            let msg = format!("«{}» does not agree with «{}» in gender, number or case", self.word(i), self.word(h));
            self.push(i, h, "adj_noun", msg, cands, 0.9 * conf);
        }
    }

    fn pron_verb(&mut self) {
        for i in 0..self.toks.len().saturating_sub(1) {
            if self.toks[i].frozen {
                continue;
            }
            let p = self.toks[i].lower.as_str();
            // (person 1..3, plural, gender for the 3rd singular)
            let (person, plural, gender) = match p {
                "я" => (1, false, None),
                "ты" => (2, false, None),
                "он" => (3, false, Some(Gender::M)),
                "она" => (3, false, Some(Gender::F)),
                "оно" => (3, false, Some(Gender::N)),
                "мы" => (1, true, None),
                "вы" => (2, true, None),
                "они" => (3, true, None),
                _ => continue,
            };
            let v = &self.toks[i + 1];
            if !v.joined || v.cap || STOP.contains(&v.lower.as_str()) || is_number_word(&v.lower) || prep_cases(&v.lower).is_some() {
                continue;
            }
            let w = v.lower.clone();
            if !analyze_adj(&w).is_empty() || !crate::morph::analyze_noun(&w).iter().all(|a| a.paradigm.prior < 100) {
                continue;
            }
            if let Some((vp, vg, conf)) = past_form(&w) {
                let need_pl = plural;
                let bad = vp != need_pl || (!vp && person == 3 && vg != gender) || (!vp && person != 3 && vg == Some(Gender::N));
                if !bad {
                    continue;
                }
                let cands: Vec<Vec<(usize, String)>> = if need_pl {
                    past_to(&w, None).map(|f| vec![vec![(i + 1, f)]]).unwrap_or_default()
                } else if let Some(g) = gender {
                    past_to(&w, Some(g)).map(|f| vec![vec![(i + 1, f)]]).unwrap_or_default()
                } else {
                    [Gender::M, Gender::F].iter().filter_map(|&g| past_to(&w, Some(g))).map(|f| vec![(i + 1, f)]).collect()
                };
                let msg = format!("«{}» does not agree with «{}»", self.word(i + 1), self.word(i));
                self.push(i + 1, i + 1, "pron_verb", msg, cands, conf);
                continue;
            }
            if let Some((vperson, vplural, conj)) = present_form(&w) {
                if vperson == person && vplural == plural {
                    continue;
                }
                let cands: Vec<Vec<(usize, String)>> =
                    present_to(&w, conj, person, plural).map(|f| vec![vec![(i + 1, f)]]).unwrap_or_default();
                let msg = format!("«{}» does not agree with «{}» in person or number", self.word(i + 1), self.word(i));
                self.push(i + 1, i + 1, "pron_verb", msg, cands, 0.6);
            }
        }
    }
}

// ---------------------------------------------------------------- agreement above a word pair

#[inline]
fn bit(c: Case) -> u8 {
    1 << c.idx()
}

const DIRECT: u8 = (1 << Case::Nom as u8) | (1 << Case::Acc as u8);

fn cases_of(mask: u8) -> impl Iterator<Item = Case> {
    Case::ALL.into_iter().filter(move |&c| mask & bit(c) != 0)
}

/// The (plural, case) readings of a noun analysis with the animate accusative: for a noun that may be animate the accusative of the
/// plural (and of the masculine singular) is the genitive form, so «на трёх человек» is an accusative as much as a genitive.
fn readings_animate(a: &NounAnalysis) -> Vec<(bool, Case)> {
    let mut v = a.readings.clone();
    if a.paradigm.animate != Some(false) {
        for &(pl, c) in &a.readings {
            if c == Case::Gen && (pl || a.paradigm.gender == Gender::M) && !v.contains(&(pl, Case::Acc)) {
                v.push((pl, Case::Acc));
            }
        }
    }
    v
}

/// What a street phrase must stand in, and where that comes from.
#[derive(Clone, Copy, Debug)]
struct Need {
    /// The case to put the street in.
    case: Case,
    /// Cases (bit per `Case::idx`) that are already right: the street is left alone if it can be one of them.
    allowed: u8,
    conf: f32,
    rule: &'static str,
}

/// A cardinal numeral word: which number it spells and in which cases and genders it can stand.
struct NumWord {
    value: u64,
    /// 3 hundreds, 2 tens and teens, 1 units: a numeral phrase goes down by rank.
    rank: u8,
    cases: u8,
}

fn num_table() -> &'static std::collections::HashMap<String, NumWord> {
    static T: std::sync::OnceLock<std::collections::HashMap<String, NumWord>> = std::sync::OnceLock::new();
    T.get_or_init(|| {
        let mut t: std::collections::HashMap<String, NumWord> = Default::default();
        let values = (1..=19u64).chain((20..=90).step_by(10)).chain((100..=900).step_by(100));
        let mut buf = String::new();
        for v in values {
            let rank = if v >= 100 {
                3
            } else if v >= 10 {
                2
            } else {
                1
            };
            for case in Case::ALL {
                for g in [Gender::M, Gender::F, Gender::N] {
                    buf.clear();
                    crate::numerals::cardinal(&mut buf, v, case, g, false);
                    let e = t.entry(buf.clone()).or_insert(NumWord { value: v, rank, cases: 0 });
                    debug_assert_eq!(e.value, v, "{buf} is two numbers");
                    e.cases |= bit(case);
                }
            }
        }
        t
    })
}

/// 3, 6, 9, 12 for "тысяча…", "миллион…", "миллиард…", "триллион…" in any form.
fn scale_exp(w: &str) -> Option<u32> {
    if matches!(w, "тысяча" | "тысячи" | "тысяче" | "тысячу" | "тысячей" | "тысяч" | "тысячам" | "тысячами" | "тысячах")
    {
        return Some(3);
    }
    for (stem, exp) in [("миллион", 6), ("миллиард", 9), ("триллион", 12)] {
        if let Some(e) = w.strip_prefix(stem) {
            if ["", "а", "у", "ом", "е", "ы", "ов", "ам", "ами", "ах"].contains(&e) {
                return Some(exp);
            }
        }
    }
    None
}

/// A cardinal numeral phrase read back into a number.
struct Numeral {
    value: u64,
    /// Cases the whole phrase can stand in (accusative = the inanimate form).
    cases: u8,
    /// Same, plus the accusative of an animate noun ("двух гостей", "двадцать одного гостя").
    cases_animate: u8,
    /// "тысяча двести" without "одна" before the thousand.
    omit_one_thousand: bool,
}

fn parse_numeral(words: &[&str]) -> Option<Numeral> {
    let t = num_table();
    let (mut total, mut group) = (0u64, 0u64);
    let mut cases = 0b11_1111u8;
    let (mut rank, mut teen) = (4u8, false);
    let mut omit = false;
    let mut last: Option<(&NumWord, &str)> = None;
    for w in words {
        if let Some(exp) = scale_exp(w) {
            if group == 0 {
                omit = true;
                group = 1;
            }
            total += group * 10u64.pow(exp);
            group = 0;
            (rank, teen, last) = (4, false, None);
            continue;
        }
        let nw = t.get(*w)?;
        if nw.rank >= rank || (teen && nw.rank == 1) {
            return None;
        }
        (rank, teen) = (nw.rank, nw.rank == 2 && nw.value < 20);
        group += nw.value;
        cases &= nw.cases;
        last = Some((nw, w));
    }
    let (lw, lword) = last?; // a phrase that ends in a scale word has its noun in the genitive: not ours
    let mut animate = cases;
    // the last word of an animate accusative has the genitive form
    if matches!(lword, "одного" | "двух" | "трёх" | "четырёх") && lw.cases & bit(Case::Gen) != 0 {
        animate |= bit(Case::Acc);
    }
    Some(Numeral { value: total + group, cases, cases_animate: animate, omit_one_thousand: omit })
}

impl Ctx<'_> {
    /// The dictionary analysis of token `i` when its lemma is one of `lemmas` (guessed analyses do not count).
    fn dict_lemma(&self, i: usize, lemmas: &[&str]) -> Option<NounAnalysis> {
        let t = self.toks.get(i)?;
        if t.frozen {
            return None;
        }
        analyze_noun_dict(&t.lower).into_iter().find(|a| lemmas.contains(&a.paradigm.lemma.as_str()))
    }

    /// A street type with its name right after it ("улица Пушкина"): the analysis of the street word and the index of the name.
    fn street_at(&self, k: usize) -> Option<(NounAnalysis, usize)> {
        let t = self.toks.get(k)?;
        if t.cap && !t.sent_start {
            return None;
        }
        let a = self.dict_lemma(k, STREET_TYPES)?;
        let n = self.toks.get(k + 1)?;
        if !(n.joined && n.cap && !n.frozen) {
            return None;
        }
        // "улица Мира была пуста": the street is a subject
        if self.toks.get(k + 2).is_some_and(|v| v.joined && past_form(&v.lower).is_some()) {
            return None;
        }
        Some((a, k + 1))
    }

    /// Token `i` begins a clause: the start of the text or of a sentence, or right after a comma, a dash, a colon, a bracket.
    fn clause_start(&self, i: usize) -> bool {
        self.toks[i].sent_start || self.text[..self.toks[i].s].trim_end().ends_with([',', ';', ':', '—', '–', '(', '«', '"'])
    }

    /// The prepositional phrase that ends in the noun at `h` ("в самом конце") opens its clause.
    fn fronted(&self, h: usize) -> bool {
        let mut j = h;
        // the preposition is at most two modifiers before the noun
        for back in 1..=3 {
            if h < back || !self.toks[h - back + 1].joined {
                break;
            }
            if prep_cases(&self.toks[h - back].lower).is_some() {
                j = h - back;
                break;
            }
        }
        self.clause_start(j)
    }

    /// A word of motion or delivery earlier in the same clause, before token `k` (the preposition).
    fn motion_before(&self, k: usize) -> bool {
        let mut i = k;
        for _ in 0..5 {
            if i == 0 {
                return false;
            }
            let between = &self.text[self.toks[i - 1].e..self.toks[i].s];
            if between.contains([',', ';', ':', '.', '!', '?', '—', '–', '(']) {
                return false;
            }
            i -= 1;
            if MOTION.iter().any(|m| self.toks[i].lower.starts_with(m)) {
                return true;
            }
        }
        false
    }

    /// The case the street phrase at `k` must stand in, from what governs it: a noun of place ("на углу …" → genitive),
    /// a preposition, or the street before it in a list.
    fn street_need(&self, k: usize) -> Option<Need> {
        if k == 0 || !self.toks[k].joined {
            return None;
        }
        let p = &self.toks[k - 1];
        if p.frozen {
            return None;
        }
        if self.dict_lemma(k - 1, PLACE_HEADS).is_some() || (self.dict_lemma(k - 1, PLACE_POSITIONAL).is_some() && !self.fronted(k - 1)) {
            return Some(Need { case: Case::Gen, allowed: bit(Case::Gen), conf: 1.0, rule: "gen_attr" });
        }
        if let Some(cs) = prep_cases(&p.lower) {
            let mut allowed = cs.iter().fold(0, |m, &c| m | bit(c));
            if p.lower == "по" {
                allowed = bit(Case::Dat); // "по улице"; the accusative of "по пояс" is not an address
            }
            if let [only] = cs[..] {
                return Some(Need { case: only, allowed, conf: 1.0, rule: "prep_case" });
            }
            // several cases: an address is read as the core reads "ул." (preps.tsv), with a verb of motion "в"/"на" ask for the accusative
            let addr = default_lexicon().preps.get(p.lower.as_str())?.addr;
            if !cs.contains(&addr) {
                return None;
            }
            let motion = addr == Case::Prep && cs.contains(&Case::Acc) && self.motion_before(k - 1);
            return Some(Need { case: if motion { Case::Acc } else { addr }, allowed, conf: 0.9, rule: "prep_case" });
        }
        // "улицы Пушкина и улица Мира": the second street takes the case of the first
        if matches!(p.lower.as_str(), "и" | "или") && p.joined && k >= 3 {
            let (first, name) = (k - 3, k - 2);
            if self.street_at(first).is_some_and(|(_, n)| n == name) {
                let need = self.street_need(first)?;
                return Some(Need { case: need.case, allowed: bit(need.case), conf: need.conf, rule: "coord" });
            }
        }
        None
    }

    /// Streets that stand in the nominative where a governor asks for another case.
    fn street_phrases(&mut self) {
        for k in 0..self.toks.len() {
            let Some((a, name)) = self.street_at(k) else { continue };
            let Some(need) = self.street_need(k) else { continue };
            // only the plain nominative (or the accusative of a masculine) is wrong everywhere; other forms may be right
            let direct = a.readings.iter().all(|&(_, c)| c.is_direct());
            let fits = a.readings.iter().any(|&(_, c)| need.allowed & bit(c) != 0);
            if !direct || fits {
                continue;
            }
            let plural = a.readings.iter().all(|r| r.0);
            let p = &a.paradigm;
            let form = if need.case == Case::Acc { p.acc(plural, false) } else { p.form(plural, need.case) }.to_string();
            let mut repl = vec![(k, form)];
            // a name that is an adjective in the nominative agrees too: "улица Красная" -> "улицы Красной"
            let slot = Slot::of(p.gender, plural);
            let mut forms: Vec<String> = analyze_adj(&self.toks[name].lower)
                .iter()
                .filter(|r| r.slot == slot && r.case == Case::Nom)
                .map(|r| adj_form(r.kind, &r.stem, slot, need.case, false))
                .collect();
            let mut uniq: Vec<String> = Vec::new();
            for f in forms.drain(..) {
                if !uniq.contains(&f) {
                    uniq.push(f);
                }
            }
            let mut last = k;
            if let [f] = &uniq[..] {
                repl.push((name, f.clone()));
                last = name;
            }
            let msg = format!("«{}» must be in {} here", self.word(k), case_names(&[need.case]));
            self.push(k, last, need.rule, msg, vec![repl], need.conf);
        }
    }

    /// Numeral and noun in an oblique case after a preposition: "с двадцати одного гостем", "к пяти гостей".
    fn num_case(&mut self) {
        let table = num_table();
        let n = self.toks.len();
        let mut i = 0;
        while i < n {
            let is_num = |t: &Tok| !t.frozen && (table.contains_key(t.lower.as_str()) || scale_exp(&t.lower).is_some());
            if !is_num(&self.toks[i]) || (i > 0 && self.toks[i].joined && is_num(&self.toks[i - 1])) {
                i += 1;
                continue;
            }
            let a = i;
            let mut b = i;
            while b + 1 < n && self.toks[b + 1].joined && is_num(&self.toks[b + 1]) {
                b += 1;
            }
            i = b + 1;
            // the preposition right before ("по пять" is something else)
            if a == 0 || !self.toks[a].joined || self.toks[a - 1].lower == "по" {
                continue;
            }
            let Some(prep) = prep_cases(&self.toks[a - 1].lower) else { continue };
            let allowed = prep.iter().fold(0u8, |m, &c| m | bit(c));
            let words: Vec<&str> = self.toks[a..=b].iter().map(|t| t.lower.as_str()).collect();
            let Some(num) = parse_numeral(&words) else { continue };
            if num.cases & DIRECT != 0 && allowed & DIRECT != 0 {
                continue; // after a preposition that takes the accusative a direct numeral is `num_noun`'s
            }
            let Some((mods, h)) = self.phrase_from(b + 1) else { continue };
            // "из одной трёхсотой ставки": a fraction, not a counted noun
            if !mods.is_empty()
                || LABEL_HEADS.contains(&self.toks[h].lower.as_str())
                || SYMBOL_WORDS.contains(&self.toks[h].lower.as_str())
                || is_ordinal_word(&self.toks[h].lower)
                || distinct_adj(&self.toks[h].lower)
            {
                continue;
            }
            let (group, best) = noun_group(&self.toks[h].lower);
            if group.is_empty() || best < 90 {
                continue;
            }
            let tops = top(&group, best);
            let plural = quant(num.value) != crate::numerals::Quant::One;
            let noun_readings: Vec<(bool, Case)> = tops.iter().flat_map(|a| readings_animate(a)).collect();
            let noun_cases = noun_readings.iter().fold(0u8, |m, &(_, c)| m | bit(c));
            // case agreement of the pair that the preposition accepts
            let shared = num.cases_animate & noun_cases & allowed;
            let prior = best as f32 / 100.0;
            if shared != 0 {
                // the case agrees; the number of the noun still has to
                if noun_readings.iter().any(|&(pl, c)| pl == plural && shared & bit(c) != 0) {
                    continue;
                }
                let mut cs = cases_of(shared);
                let (Some(c), None) = (cs.next(), cs.next()) else { continue };
                let cands: Vec<Vec<(usize, String)>> = tops.iter().map(|x| vec![(h, x.paradigm.form(plural, c).to_string())]).collect();
                let msg = format!("«{}» is {} after «{}»", self.word(h), if plural { "plural" } else { "singular" }, self.word(b));
                self.push(h, h, "num_case", msg, cands, 0.9 * prior);
                continue;
            }
            let np = num.cases & allowed;
            let qp = noun_cases & allowed;
            let genders: Vec<Gender> = {
                let mut v: Vec<Gender> = Vec::new();
                for x in &tops {
                    if !v.contains(&x.paradigm.gender) {
                        v.push(x.paradigm.gender);
                    }
                }
                v
            };
            if qp == 0 && np != 0 {
                // the noun is wrong: it takes the case of the numeral
                let mut cs = cases_of(np);
                let (Some(c), None) = (cs.next(), cs.next()) else { continue };
                if c == Case::Acc {
                    continue;
                }
                let cands: Vec<Vec<(usize, String)>> = tops.iter().map(|x| vec![(h, x.paradigm.form(plural, c).to_string())]).collect();
                let msg = format!("«{}» does not agree with the numeral «{}» in case", self.word(h), self.word(b));
                self.push(h, h, "num_case", msg, cands, prior);
                continue;
            }
            if qp == 0 {
                continue;
            }
            // the noun is right: the numeral takes its case
            let mut cs = cases_of(qp);
            let (Some(c), None) = (cs.next(), cs.next()) else { continue };
            let [g] = genders[..] else { continue };
            if c == Case::Acc {
                continue;
            }
            let mut spoken = String::new();
            crate::numerals::cardinal(&mut spoken, num.value, c, g, num.omit_one_thousand);
            let spoken = match_case(self.word(a), &spoken);
            let original = self.phrase(a, b, &[]);
            if spoken == original {
                continue;
            }
            // "с" and a person: the instrumental ("с гостем") is the sure reading; between two possible cases the noun decides
            let comitative = matches!(self.toks[a - 1].lower.as_str(), "с" | "со")
                && c == Case::Ins
                && tops.iter().all(|x| x.paradigm.animate == Some(true));
            let conf = if np == 0 || comitative { prior } else { 0.9 * prior };
            let msg = format!("the numeral «{original}» does not agree with «{}» in case", self.word(h));
            self.issues.push(Issue {
                span: self.toks[a].s..self.toks[b].e,
                rule_id: "num_case",
                message: msg,
                suggestion: Some(spoken.clone()),
                candidates: vec![spoken],
                confidence: conf,
            });
        }
    }
}

fn case_names(cs: &[Case]) -> String {
    cs.iter()
        .map(|c| match c {
            Case::Nom => "the nominative",
            Case::Gen => "the genitive",
            Case::Dat => "the dative",
            Case::Acc => "the accusative",
            Case::Ins => "the instrumental",
            Case::Prep => "the prepositional",
        })
        .collect::<Vec<_>>()
        .join(" or ")
}

const PAST_STOP: &[&str] = &[
    "издали",
    "вдали",
    "стол",
    "пол",
    "угол",
    "посол",
    "мало",
    "немало",
    "тепло",
    "светло",
    "около",
    "весело",
    "смело",
    "тяжело",
    "зло",
    "дела",
    "села",
    "тела",
    "сила",
    "мила",
    "крыло",
    "дело",
    "тело",
    "село",
    "мило",
    "или",
    "роли",
    "боли",
    "соли",
    "воли",
    "доли",
    "мысли",
    "были",
    "дали",
    "нули",
    "рубли",
    "кабели",
    "отели",
    "модели",
    "цели",
    "недели",
    "земли",
    "пыли",
    "бели",
    "ели",
];

/// A past-tense verb form: (plural, gender for the singular, confidence).
fn past_form(w: &str) -> Option<(bool, Option<Gender>, f32)> {
    if PAST_STOP.contains(&w) || w.chars().count() < 3 {
        return None;
    }
    let (stem, pl, g, conf) = if let Some(s) = w.strip_suffix("ли") {
        (s, true, None, 0.9)
    } else if let Some(s) = w.strip_suffix("ла") {
        (s, false, Some(Gender::F), 0.9)
    } else if let Some(s) = w.strip_suffix("ло") {
        (s, false, Some(Gender::N), 0.6)
    } else {
        let s = w.strip_suffix("л")?;
        (s, false, Some(Gender::M), 0.9)
    };
    let last = stem.chars().next_back()?;
    if !crate::text::is_vowel(last) && !w.ends_with("шёл") && !(stem.ends_with("шл")) {
        return None;
    }
    Some((pl, g, conf))
}

/// The past form for `gender` (None = plural).
fn past_to(w: &str, gender: Option<Gender>) -> Option<String> {
    let stem = if let Some(s) = w.strip_suffix("шёл") {
        format!("{s}шл")
    } else {
        ["ли", "ла", "ло", "л"].iter().find_map(|e| w.strip_suffix(e)).map(str::to_string)?
    };
    let shl = stem.ends_with("шл");
    Some(match gender {
        None => {
            if shl {
                format!("{stem}и")
            } else {
                format!("{stem}ли")
            }
        }
        Some(Gender::M) => {
            if shl {
                format!("{}шёл", stem.strip_suffix("шл").unwrap_or(&stem))
            } else {
                format!("{stem}л")
            }
        }
        Some(Gender::F) => {
            if shl {
                format!("{stem}а")
            } else {
                format!("{stem}ла")
            }
        }
        Some(Gender::N) => {
            if shl {
                format!("{stem}о")
            } else {
                format!("{stem}ло")
            }
        }
    })
}

/// A present/future form: (person, plural, conjugation 1|2).
fn present_form(w: &str) -> Option<(u8, bool, u8)> {
    if w.chars().count() < 4 {
        return None;
    }
    const E: &[(&str, u8, bool, u8)] = &[
        ("ешь", 2, false, 1),
        ("ёшь", 2, false, 1),
        ("ишь", 2, false, 2),
        ("ете", 2, true, 1),
        ("ёте", 2, true, 1),
        ("ите", 2, true, 2),
        ("ем", 1, true, 1),
        ("ём", 1, true, 1),
        ("им", 1, true, 2),
        ("ет", 3, false, 1),
        ("ёт", 3, false, 1),
        ("ит", 3, false, 2),
        ("ют", 3, true, 1),
        ("ут", 3, true, 1),
        ("ят", 3, true, 2),
        ("ат", 3, true, 2),
    ];
    E.iter().find(|(e, ..)| w.ends_with(e)).map(|&(_, p, pl, c)| (p, pl, c))
}

fn present_to(w: &str, conj: u8, person: u8, plural: bool) -> Option<String> {
    const ENDS: &[&str] = &["ешь", "ёшь", "ишь", "ете", "ёте", "ите", "ем", "ём", "им", "ет", "ёт", "ит", "ют", "ут", "ят", "ат"];
    let e = ENDS.iter().find(|e| w.ends_with(*e))?;
    let stem = w.strip_suffix(e)?;
    let yo = e.contains('ё');
    let last = stem.chars().next_back()?;
    let vowel = crate::text::is_vowel(last) || last == 'ь';
    let sib = crate::morph::is_sib(last);
    let ending = match (conj, person, plural) {
        (_, 1, false) => {
            if vowel {
                "ю"
            } else {
                "у"
            }
        }
        (1, 2, false) => {
            if yo {
                "ёшь"
            } else {
                "ешь"
            }
        }
        (1, 3, false) => {
            if yo {
                "ёт"
            } else {
                "ет"
            }
        }
        (1, 1, true) => {
            if yo {
                "ём"
            } else {
                "ем"
            }
        }
        (1, 2, true) => {
            if yo {
                "ёте"
            } else {
                "ете"
            }
        }
        (1, 3, true) => {
            if vowel {
                "ют"
            } else {
                "ут"
            }
        }
        (_, 2, false) => "ишь",
        (_, 3, false) => "ит",
        (_, 1, true) => "им",
        (_, 2, true) => "ите",
        (_, 3, true) => {
            if sib {
                "ат"
            } else {
                "ят"
            }
        }
        _ => return None,
    };
    Some(format!("{stem}{ending}"))
}

/// Runs the checks; in `Fix` mode applies single-candidate findings at or above `threshold`.
/// Returns the (possibly fixed) text, the applied edits and the remaining issues.
/// `frozen`: byte ranges of `text` that must not be read as prose (spelled-out acronyms, Latin, URLs, phones).
pub(crate) fn run(text: &str, mode: GrammarMode, threshold: f32, frozen: &[Range<usize>]) -> (String, Vec<StageEdit>, Vec<Issue>) {
    if mode == GrammarMode::Off {
        return (text.to_string(), Vec::new(), Vec::new());
    }
    let mut cx = Ctx { text, toks: tokenize(text, frozen), issues: Vec::new() };
    cx.num_noun();
    cx.prep_case();
    cx.adj_noun();
    cx.pron_verb();
    cx.street_phrases();
    cx.num_case();
    let mut issues = cx.issues;
    issues.sort_by_key(|i| (i.span.start, i.span.end));
    // one finding per place: keep the first (num_noun / prep_case before adj_noun)
    let mut seen: Vec<Range<usize>> = Vec::new();
    issues.retain(|i| {
        if seen.iter().any(|r| r.start < i.span.end && i.span.start < r.end) {
            false
        } else {
            seen.push(i.span.clone());
            true
        }
    });
    if mode != GrammarMode::Fix {
        return (text.to_string(), Vec::new(), issues);
    }
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    let mut edits = Vec::new();
    let mut rest = Vec::new();
    for is in issues {
        match &is.suggestion {
            Some(s) if is.confidence >= threshold => {
                out.push_str(&text[copied..is.span.start]);
                out.push_str(s);
                copied = is.span.end;
                edits.push(StageEdit {
                    stage: Stage::Grammar,
                    span: is.span.clone(),
                    rule_id: is.rule_id.to_string(),
                    before: text[is.span.clone()].to_string(),
                    after: s.clone(),
                    confidence: is.confidence,
                });
            }
            _ => rest.push(is),
        }
    }
    out.push_str(&text[copied..]);
    (out, edits, rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fix(s: &str) -> String {
        run(s, GrammarMode::Fix, 0.8, &[]).0
    }

    fn issues(s: &str) -> Vec<Issue> {
        run(s, GrammarMode::Check, 0.8, &[]).2
    }

    #[test]
    fn numerals() {
        assert_eq!(fix("у вас пять задолженности"), "у вас пять задолженностей");
        assert_eq!(fix("три задолженностей"), "три задолженности");
        assert_eq!(fix("две документа"), "два документа");
        assert_eq!(fix("пять услуги"), "пять услуг");
        assert_eq!(fix("одна услуги"), "одна услуга");
        assert_eq!(fix("дом пять квартира двенадцать"), "дом пять квартира двенадцать");
        assert_eq!(fix("две тысячи рублей и пять минут"), "две тысячи рублей и пять минут");
    }

    #[test]
    fn prepositions() {
        assert_eq!(fix("обратитесь к новой услуга"), "обратитесь к новой услуге");
        assert_eq!(fix("без задолженность"), "без задолженности");
        assert_eq!(fix("в лесу и на мосту"), "в лесу и на мосту");
        assert_eq!(fix("в течение двух часов"), "в течение двух часов");
        assert!(issues("в новом доме по крайней мере с уважением").is_empty());
    }

    #[test]
    fn adjectives() {
        let i = issues("новый задолженность");
        assert_eq!(i.len(), 1);
        assert_eq!(i[0].rule_id, "adj_noun");
        assert!(issues("новая задолженность").is_empty());
    }

    #[test]
    fn pronouns() {
        assert_eq!(fix("мы пошёл домой"), "мы пошли домой");
        assert_eq!(fix("она оплатил счёт"), "она оплатила счёт");
        assert_eq!(fix("он оплатила"), "он оплатил");
        assert_eq!(fix("вы был правы"), "вы были правы");
        let i = issues("мы делает");
        assert_eq!(i[0].suggestion.as_deref(), Some("делаем"));
        assert_eq!(fix("мы делает"), "мы делает"); // present-tense findings are below the threshold
    }
}
