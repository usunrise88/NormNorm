//! The closed word lists of the agreement stage: what governs which case, and which words need special care.

use crate::grammar::Case;
use Case::{Acc, Dat, Gen, Ins, Prep};

/// A preposition: the cases it is usually followed by, and those that are possible only with particular words
/// (checked as correct, never produced by a fix).
pub(super) struct Preposition {
    pub word: &'static str,
    pub cases: &'static [Case],
}

pub(super) const PREPOSITIONS: &[Preposition] = &[
    Preposition { word: "без", cases: &[Gen] },
    Preposition { word: "безо", cases: &[Gen] },
    Preposition { word: "для", cases: &[Gen] },
    Preposition { word: "до", cases: &[Gen] },
    Preposition { word: "из", cases: &[Gen] },
    Preposition { word: "изо", cases: &[Gen] },
    Preposition { word: "из-за", cases: &[Gen] },
    Preposition { word: "из-под", cases: &[Gen] },
    Preposition { word: "от", cases: &[Gen] },
    Preposition { word: "ото", cases: &[Gen] },
    Preposition { word: "у", cases: &[Gen] },
    Preposition { word: "кроме", cases: &[Gen] },
    Preposition { word: "вместо", cases: &[Gen] },
    Preposition { word: "после", cases: &[Gen] },
    Preposition { word: "около", cases: &[Gen] },
    Preposition { word: "возле", cases: &[Gen] },
    Preposition { word: "вокруг", cases: &[Gen] },
    Preposition { word: "против", cases: &[Gen] },
    Preposition { word: "ради", cases: &[Gen] },
    Preposition { word: "вдоль", cases: &[Gen] },
    Preposition { word: "насчёт", cases: &[Gen] },
    Preposition { word: "насчет", cases: &[Gen] },
    Preposition { word: "к", cases: &[Dat] },
    Preposition { word: "ко", cases: &[Dat] },
    Preposition { word: "благодаря", cases: &[Dat] },
    Preposition { word: "вопреки", cases: &[Dat] },
    Preposition { word: "по", cases: &[Dat, Acc, Prep] },
    Preposition { word: "про", cases: &[Acc] },
    Preposition { word: "через", cases: &[Acc] },
    Preposition { word: "сквозь", cases: &[Acc] },
    Preposition { word: "в", cases: &[Acc, Prep] },
    Preposition { word: "во", cases: &[Acc, Prep] },
    Preposition { word: "на", cases: &[Acc, Prep] },
    Preposition { word: "о", cases: &[Prep, Acc] },
    Preposition { word: "об", cases: &[Prep, Acc] },
    Preposition { word: "обо", cases: &[Prep, Acc] },
    Preposition { word: "при", cases: &[Prep] },
    Preposition { word: "за", cases: &[Acc, Ins] },
    Preposition { word: "под", cases: &[Acc, Ins] },
    Preposition { word: "с", cases: &[Gen, Ins, Acc] },
    Preposition { word: "со", cases: &[Gen, Ins, Acc] },
    Preposition { word: "перед", cases: &[Ins] },
    Preposition { word: "передо", cases: &[Ins] },
    Preposition { word: "над", cases: &[Ins] },
    Preposition { word: "между", cases: &[Ins, Gen] },
];

/// Words that after "с", "о", "по" allow the rare case of that preposition: "с неделю", "удариться о стол", "по пятницу".
pub(super) const MEASURE_NOUNS: &[&str] = &["неделя", "месяц", "час", "минута", "год", "метр", "километр", "килограмм", "день", "пол"];
pub(super) const HIT_VERBS: &[&str] = &["удариться", "удариться", "опереться", "опираться", "биться", "споткнуться", "тереться", "бить"];
pub(super) const PO_ACC: &[&str] = &[
    "начало",
    "конец",
    "середина",
    "понедельник",
    "вторник",
    "среда",
    "четверг",
    "пятница",
    "суббота",
    "воскресенье",
    "число",
    "январь",
    "февраль",
    "март",
    "апрель",
    "май",
    "июнь",
    "июль",
    "август",
    "сентябрь",
    "октябрь",
    "ноябрь",
    "декабрь",
    "пояс",
    "колено",
    "горло",
    "сторона",
    "день",
    "время",
    "пора",
];
pub(super) const PO_PREP: &[&str] = &[
    "приезд",
    "прибытие",
    "окончание",
    "истечение",
    "получение",
    "завершение",
    "возвращение",
    "достижение",
    "прилёт",
    "уход",
    "отъезд",
    "смерть",
    "прочтение",
    "рассмотрение",
];

/// "в связи с", "по поводу": phrases that work as one preposition. The words before the noun phrase, and its case.
pub(super) const COMPOUND_PREPOSITIONS: &[(&[&str], Case)] = &[
    (&["в", "течение"], Gen),
    (&["в", "продолжение"], Gen),
    (&["по", "поводу"], Gen),
    (&["по", "причине"], Gen),
    (&["в", "результате"], Gen),
    (&["в", "отношении"], Gen),
    (&["во", "время"], Gen),
    (&["в", "случае"], Gen),
    (&["с", "помощью"], Gen),
    (&["при", "помощи"], Gen),
    (&["в", "целях"], Gen),
    (&["на", "протяжении"], Gen),
    (&["в", "связи", "с"], Ins),
    (&["в", "связи", "со"], Ins),
    (&["в", "соответствии", "с"], Ins),
    (&["в", "соответствии", "со"], Ins),
];

/// Lemmas that make "в" / "на" govern the accusative (movement, direction).
pub(super) const MOTION: &[&str] = &[
    "идти",
    "пойти",
    "ходить",
    "ехать",
    "поехать",
    "ездить",
    "прийти",
    "приходить",
    "приехать",
    "приезжать",
    "подъехать",
    "подойти",
    "зайти",
    "заходить",
    "войти",
    "выйти",
    "отправить",
    "отправлять",
    "отправиться",
    "направить",
    "направлять",
    "перевести",
    "переводить",
    "перевод",
    "переключить",
    "записать",
    "записывать",
    "записаться",
    "запись",
    "обратиться",
    "обращаться",
    "обращение",
    "позвонить",
    "звонить",
    "поступить",
    "поступать",
    "вернуться",
    "вернуть",
    "возврат",
    "занести",
    "внести",
    "вносить",
    "зачислить",
    "приглашать",
    "пригласить",
    "доставить",
    "доставка",
    "прислать",
    "присылать",
    "положить",
    "поставить",
    "загрузить",
    "перейти",
    "переходить",
    "подать",
    "подавать",
    "пополнить",
    "оплатить",
];

/// Lemmas that make "за" / "под" govern the instrumental (being somewhere).
pub(super) const LOCATION: &[&str] = &["находиться", "стоять", "лежать", "сидеть", "располагаться", "жить", "висеть", "следить"];

/// Words after which "с" means "together with" (instrumental) and not "from" (genitive).
pub(super) const WITH: &[&str] = &[
    "договор",
    "соглашение",
    "контракт",
    "связаться",
    "связываться",
    "связь",
    "встреча",
    "встретиться",
    "разговор",
    "разговаривать",
    "поговорить",
    "говорить",
    "обсудить",
    "обсуждать",
    "общаться",
    "пообщаться",
    "общение",
    "заключить",
    "заключать",
    "вместе",
    "соединить",
    "соединять",
    "работать",
    "согласовать",
    "ознакомиться",
    "познакомиться",
    "справиться",
];
/// Words after which "с" means "from".
pub(super) const FROM: &[&str] =
    &["списать", "списывать", "списание", "снять", "снимать", "вычесть", "удержать", "получить", "взять", "удалить", "начиная"];

/// Verbs whose object must stand in a particular case: (infinitive, case, whether a noun object is checked too).
pub(super) const GOVERNMENT: &[(&str, &[Case], bool)] = &[
    ("благодарить", &[Acc], false),
    ("поблагодарить", &[Acc], false),
    ("информировать", &[Acc], false),
    ("проинформировать", &[Acc], false),
    ("уведомить", &[Acc], false),
    ("уведомлять", &[Acc], false),
    ("поздравить", &[Acc], false),
    ("поздравлять", &[Acc], false),
    ("беспокоить", &[Acc], false),
    ("проконсультировать", &[Acc], false),
    ("интересовать", &[Acc], false),
    ("ждать", &[Acc, Gen], false),
    ("подождать", &[Acc, Gen], false),
    ("ожидать", &[Acc, Gen], false),
    ("помочь", &[Dat], true),
    ("помогать", &[Dat], true),
    ("звонить", &[Dat], true),
    ("позвонить", &[Dat], true),
    ("перезвонить", &[Dat], true),
    ("перезванивать", &[Dat], true),
    ("ответить", &[Dat], false),
    ("отвечать", &[Dat], false),
    ("напомнить", &[Dat], false),
    ("напоминать", &[Dat], false),
    ("сообщить", &[Dat], false),
    ("сообщать", &[Dat], false),
    ("объяснить", &[Dat], false),
    ("объяснять", &[Dat], false),
    ("посоветовать", &[Dat], false),
    ("советовать", &[Dat], false),
    ("порекомендовать", &[Dat], false),
    ("рекомендовать", &[Dat], false),
    ("пользоваться", &[Ins], false),
    ("воспользоваться", &[Ins], false),
    ("интересоваться", &[Ins], false),
];

/// Nouns followed by a noun in the genitive: "конец месяца", "срок действия".
pub(super) const GENITIVE_HEADS: &[&str] = &[
    "конец",
    "начало",
    "середина",
    "сумма",
    "размер",
    "номер",
    "срок",
    "дата",
    "оплата",
    "стоимость",
    "наличие",
    "отсутствие",
    "получение",
    "подключение",
    "отключение",
    "изменение",
    "проведение",
    "оформление",
    "замена",
    "ремонт",
    "восстановление",
    "проверка",
    "погашение",
    "список",
    "график",
    "расписание",
    "порядок",
];

/// Subjects whose predicate may be either singular or plural, or that need no check.
pub(super) const QUANTIFIERS: &[&str] = &[
    "большинство",
    "меньшинство",
    "часть",
    "ряд",
    "множество",
    "половина",
    "треть",
    "четверть",
    "несколько",
    "сколько",
    "столько",
    "много",
    "немного",
    "мало",
    "число",
    "количество",
    "пара",
    "тысяча",
    "миллион",
    "миллиард",
    "сотня",
    "десяток",
    "масса",
    "раз",
    "минимум",
    "максимум",
];

/// Adverbs and particles that stand between a subject, a verb and its object. Some are also forms of rare nouns.
pub(super) const FILLERS: &[&str] = &[
    "уже",
    "ещё",
    "еще",
    "не",
    "тоже",
    "также",
    "так",
    "очень",
    "обязательно",
    "скоро",
    "сегодня",
    "завтра",
    "вчера",
    "сейчас",
    "теперь",
    "только",
    "вполне",
    "пока",
    "снова",
    "ранее",
    "позже",
    "всегда",
    "обычно",
    "вовремя",
];

/// Words of spelled decimals and fractions: "две целых пять десятых литра", "одна вторая финала".
pub(super) const FRACTIONS: &[&str] =
    &["целый", "десятый", "сотый", "тысячный", "десятитысячный", "миллионный", "половина", "четверть", "треть"];

pub(super) const MONTHS: &[&str] =
    &["января", "февраля", "марта", "апреля", "мая", "июня", "июля", "августа", "сентября", "октября", "ноября", "декабря"];

/// Letters and symbols read aloud: "при икс больше пяти".
pub(super) const LETTER_NAMES: &[&str] =
    &["икс", "игрек", "зет", "эн", "эм", "пэ", "эс", "тэ", "эф", "ха", "цэ", "эр", "эль", "бэ", "вэ", "гэ", "дэ", "жэ", "зэ"];

/// Words of time: a noun in the accusative after them is an adverbial, not a subject ("год собрано мало").
pub(super) const TIME_WORDS: &[&str] =
    &["год", "день", "ночь", "неделя", "месяц", "утро", "вечер", "час", "минута", "секунда", "раз", "лето", "зима", "весна", "осень"];

/// Words of a spelled-out number that are not numerals proper.
pub(super) const NUMBER_PARTS: &[&str] = &["ноль", "нуль", "точка", "слэш", "дробь"];

/// Unit abbreviations that are also forms of other words ("мин" of "мина").
pub(super) const ABBREVIATIONS: &[&str] =
    &["мин", "сек", "кг", "км", "см", "мм", "руб", "коп", "шт", "тыс", "млн", "млрд", "гб", "мб", "кб", "тб", "кв", "куб", "букв", "экз"];

/// Before a number these ask for the genitive: "не меньше 4 букв", "более 5 минут".
pub(super) const COMPARATIVES: &[&str] = &[
    "меньше",
    "больше",
    "менее",
    "более",
    "свыше",
    "выше",
    "ниже",
    "порядка",
    "минимум",
    "максимум",
    "почти",
    "короче",
    "длиннее",
    "дольше",
    "быстрее",
    "медленнее",
    "дешевле",
    "дороже",
    "старше",
    "младше",
    "раньше",
    "позже",
    "позднее",
    "ранее",
];

/// Pronouns that may stand alone before a clause of their own: "до этого агент", "у каждого свой словарь".
pub(super) const DEMONSTRATIVES: &[&str] = &["этот", "тот", "весь", "каждый", "любой", "всякий", "другой", "иной", "сам", "такой"];

/// Determiners are never the noun of a phrase: "той", "нашей", "одного".
pub(super) const DETERMINERS: &[&str] = &[
    "этот",
    "тот",
    "такой",
    "весь",
    "сам",
    "самый",
    "любой",
    "каждый",
    "другой",
    "иной",
    "чей",
    "какой",
    "который",
    "мой",
    "твой",
    "наш",
    "ваш",
    "свой",
    "один",
];

/// "в остальном настройки идентичны": an adverbial phrase, then a clause.
pub(super) const IDIOMS: &[&str] = &["остальном", "целом", "общем", "основном", "частности", "принципе", "прочем"];

/// Adjectives that stand as nouns and may take a genitive: "переменной стенда", "заведующий отделом".
pub(super) const SUBSTANTIVES: &[&str] = &[
    "переменный",
    "столовый",
    "гостиный",
    "набережный",
    "приёмный",
    "запятый",
    "кривой",
    "прямой",
    "учёный",
    "больной",
    "служащий",
    "дежурный",
    "заведующий",
    "управляющий",
    "командующий",
    "военный",
    "ванный",
    "спальный",
    "операционный",
    "диспетчерский",
    "ведущий",
    "пострадавший",
    "взрослый",
    "знакомый",
];

/// Never the modifier of a following noun, whatever the dictionary says: particles, possessives that do not inflect,
/// relative pronouns.
pub(super) const NOT_MODIFIERS: &[&str] = &["это", "то", "его", "ее", "её", "их", "всего", "чем", "чём", "тем", "том"];

/// Short adjectives that the dictionary also knows as nouns, adverbs or particles, but that a subject governs.
pub(super) const PREDICATIVES: &[&str] =
    &["готов", "готова", "должен", "должна", "рад", "рада", "согласен", "согласна", "уверен", "уверена"];

/// First-person forms a speaker uses without "я" at the start of a reply: "Понял вас", "Рад помочь".
pub(super) const SPEAKER_WORDS: &[&str] = &[
    "понял",
    "поняла",
    "принял",
    "приняла",
    "записал",
    "записала",
    "услышал",
    "услышала",
    "рад",
    "рада",
    "готов",
    "готова",
    "согласен",
    "согласна",
    "уверен",
    "уверена",
    "должен",
    "должна",
    "смог",
    "смогла",
    "отправил",
    "отправила",
    "передал",
    "передала",
    "зафиксировал",
    "зафиксировала",
    "проверил",
    "проверила",
    "уточнил",
    "уточнила",
    "оформил",
    "оформила",
    "зарегистрировал",
    "зарегистрировала",
];

/// Short opening words that may precede such a form: "Да, понял", "Хорошо, записала".
pub(super) const INTERJECTIONS: &[&str] =
    &["да", "хорошо", "отлично", "конечно", "ясно", "так", "ага", "ладно", "спасибо", "здравствуйте", "ок"];

/// Numerals by the form of the noun they take.
pub(super) const NUMERALS_ONE: &[&str] = &["один"];
pub(super) const NUMERALS_FEW: &[&str] = &["два", "три", "четыре", "оба"];
pub(super) const NUMERALS_MANY: &[&str] = &[
    "пять",
    "шесть",
    "семь",
    "восемь",
    "девять",
    "десять",
    "одиннадцать",
    "двенадцать",
    "тринадцать",
    "четырнадцать",
    "пятнадцать",
    "шестнадцать",
    "семнадцать",
    "восемнадцать",
    "девятнадцать",
    "двадцать",
    "тридцать",
    "сорок",
    "пятьдесят",
    "шестьдесят",
    "семьдесят",
    "восемьдесят",
    "девяносто",
    "сто",
    "двести",
    "триста",
    "четыреста",
    "пятьсот",
    "шестьсот",
    "семьсот",
    "восемьсот",
    "девятьсот",
    "тысяча",
    "миллион",
    "миллиард",
    "несколько",
];

/// A number after these words (any form of them) is a label, not a count.
pub(super) const LABELS: &[&str] = &[
    "том",
    "глава",
    "часть",
    "страница",
    "слот",
    "маршрут",
    "строка",
    "этап",
    "шаг",
    "уровень",
    "кнопка",
    "номер",
    "номера",
    "номеру",
    "дом",
    "дома",
    "доме",
    "квартира",
    "квартиры",
    "квартире",
    "квартиру",
    "кв",
    "офис",
    "офисе",
    "кабинет",
    "кабинете",
    "этаж",
    "этаже",
    "подъезд",
    "корпус",
    "строение",
    "пункт",
    "пункте",
    "статья",
    "статьи",
    "раздел",
    "версия",
    "тариф",
    "код",
    "линия",
    "окно",
    "кнопку",
    "кнопка",
    "цифру",
    "цифра",
];

/// Nouns before which a number is usually an ordinal or a name: not counted.
pub(super) const ORDINAL_NOUNS: &[&str] =
    &["год", "век", "этаж", "квартира", "дом", "корпус", "офис", "кабинет", "пункт", "статья", "глава", "класс"];

/// Case governed by a lone dative / genitive preposition list is above; helper for readability.
pub(super) fn preposition(word: &str) -> Option<&'static Preposition> {
    PREPOSITIONS.iter().find(|p| p.word == word)
}

pub(super) const ALL_CASES: [Case; 6] = [Case::Nom, Gen, Dat, Acc, Ins, Prep];
