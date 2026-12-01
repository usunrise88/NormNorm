//! Where a sentence ends in a text that arrives piece by piece (the stream of a language model).
//!
//! A full stop is not the end of a sentence after an abbreviation ("ул.", "руб.", "т. д."), an initial ("А. С. Пушкин"),
//! the number of a list ("1.") or when a lowercase word or a digit follows. Cutting there would hand the normalizer
//! "по адресу г." and "Барнаул, ул." as two texts, and neither can be read.

use crate::lexicon::default_lexicon;

/// Abbreviations that end a sentence as often as they continue it: a capital letter after them starts a sentence.
const MAY_END: &[&str] = &["т.д", "т.п", "др", "пр", "etc"];

/// The byte offset after the first complete sentence of `text` (its closing mark and quotes included), or `None` while
/// the text does not hold one and the stream has to go on. A sentence ends at "!", "?", "…" or "." followed by a space; for
/// "." the first character of the next sentence matters too, since only it tells "ул. Ленина" from "Ленина. Мы".
///
/// ```
/// let text = "Добрый день. По адресу г. Бар";
/// assert_eq!(&text[..normnorm::sentence_end(text).unwrap()], "Добрый день.");
/// assert_eq!(normnorm::sentence_end("По адресу г. Барнаул, ул. Малахова, д. 87 "), None);
/// ```
pub fn sentence_end(text: &str) -> Option<usize> {
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        if !matches!(c, '.' | '!' | '?' | '…') {
            continue;
        }
        // "...", "?!", "!!!" are one mark; closing quotes and brackets belong to the sentence
        let mut end = at + c.len_utf8();
        while let Some(&(k, d)) = chars.peek() {
            if matches!(d, '.' | '!' | '?' | '…' | '"' | '\'' | '»' | '”' | '“' | ')' | ']') {
                end = k + d.len_utf8();
                chars.next();
            } else {
                break;
            }
        }
        // "5.2", "г.Бийск", "а.б": no space, no end
        let rest = &text[end..];
        if !rest.chars().next()?.is_whitespace() {
            continue;
        }
        if text[at..end].contains(['!', '?', '…']) {
            return Some(end);
        }
        // only dots: the first character of the next sentence decides
        let next = rest.trim_start().chars().next()?;
        let ellipsis = text[at..end].chars().filter(|&c| c == '.').count() > 1;
        let list_item = next.is_ascii_digit() && starts_list_item(rest.trim_start());
        if (next.is_lowercase() || next.is_ascii_digit()) && !list_item {
            continue;
        }
        if ellipsis || ends_sentence(&text[..at]) {
            return Some(end);
        }
    }
    None
}

/// "2. Второй", "3) Третий": a number and a dot or a bracket, then a space.
fn starts_list_item(text: &str) -> bool {
    let digits = text.chars().take_while(char::is_ascii_digit).count();
    (1..=3).contains(&digits) && text[digits..].starts_with(['.', ')']) && text[digits + 1..].starts_with(char::is_whitespace)
}

/// Does the full stop after `before` end a sentence, when a capital letter follows it?
fn ends_sentence(before: &str) -> bool {
    let word: String = before.chars().rev().take(40).take_while(|c| c.is_alphanumeric()).collect::<Vec<_>>().into_iter().rev().collect();
    if word.is_empty() {
        return true;
    }
    let ahead = &before[..before.len() - word.len()];
    // "1. Пункт": the number of a list item at the start of a line
    if word.len() <= 3 && word.chars().all(|c| c.is_ascii_digit()) {
        let line_start = ahead.trim_end_matches([' ', '\t']);
        return !(line_start.is_empty() || line_start.ends_with('\n'));
    }
    // "А. С. Пушкин": a capital letter that stands alone
    let mut letters = word.chars();
    if let (Some(only), None) = (letters.next(), letters.next()) {
        if only.is_uppercase() && ahead.chars().next_back().is_none_or(|c| !c.is_alphanumeric()) {
            return false;
        }
    }
    // "и т. д.", "т.п.": a chain of letters and dots
    let chain: String = before
        .chars()
        .rev()
        .take(24)
        .take_while(|c| c.is_alphabetic() || matches!(c, '.' | ' '))
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let chain = chain.trim().to_lowercase().replace(". ", ".");
    if MAY_END.iter().any(|a| chain.ends_with(a)) {
        return true;
    }
    let lower = word.to_lowercase();
    let lex = default_lexicon();
    let known = lex.abbr.contains_key(lower.as_str())
        || lex.addr.contains_key(lower.as_str())
        || lex.unit_abbr.contains_key(lower.as_str())
        || crate::text::month_abbr_index(&lower).is_some();
    !known
}

#[cfg(test)]
mod tests {
    use super::sentence_end;

    fn first(text: &str) -> Option<&str> {
        sentence_end(text).map(|e| &text[..e])
    }

    #[test]
    fn plain_sentences() {
        assert_eq!(first("Добрый день. Чем помочь?"), Some("Добрый день."));
        assert_eq!(first("Вы уверены? Да."), Some("Вы уверены?"));
        assert_eq!(first("Ура! Спасибо"), Some("Ура!"));
        assert_eq!(first("Он сказал «стоп». Мы встали."), Some("Он сказал «стоп»."));
        assert_eq!(first("Ну... Хорошо."), Some("Ну..."));
        assert_eq!(first("Что?! Как же так"), Some("Что?!"));
        assert_eq!(first("Ну... хорошо. Ладно."), Some("Ну... хорошо."));
    }

    #[test]
    fn waits_for_more_text() {
        assert_eq!(first("Добрый день."), None);
        assert_eq!(first("Добрый день. "), None);
        assert_eq!(first("Добрый день"), None);
        assert_eq!(first("Вы уверены?"), None, "a mark with nothing after it yet");
        assert_eq!(first("Вы уверены? "), Some("Вы уверены?"));
    }

    #[test]
    fn abbreviations_do_not_end_a_sentence() {
        assert_eq!(
            first("По адресу г. Барнаул, ул. Малахова, д. 87 отключат воду. Спасибо."),
            Some("По адресу г. Барнаул, ул. Малахова, д. 87 отключат воду.")
        );
        assert_eq!(first("Долг 1753 р. 35 к. будет списан. Ждём."), Some("Долг 1753 р. 35 к. будет списан."));
        assert_eq!(first("Приём ведёт врач А. С. Петров. До свидания."), Some("Приём ведёт врач А. С. Петров."));
        assert_eq!(first("Мы работаем, т. е. всегда. Да."), Some("Мы работаем, т. е. всегда."));
        assert_eq!(first("Сумма 5 тыс. руб. Спасибо."), None, "\"руб.\" may end the sentence, but nothing says it does");
    }

    #[test]
    fn numbers_and_lists() {
        assert_eq!(first("Версия 2.14.3 вышла. Обновитесь."), Some("Версия 2.14.3 вышла."));
        assert_eq!(first("Курс 5.2 рубля. Спасибо."), Some("Курс 5.2 рубля."));
        assert_eq!(first("1. Первый пункт. 2. Второй"), Some("1. Первый пункт."));
        assert_eq!(first("Это стоило 5. Потом 6."), Some("Это стоило 5."));
    }

    #[test]
    fn abbreviations_that_may_end_a_sentence() {
        assert_eq!(first("Продаём стулья, столы и т. д. Звоните нам."), Some("Продаём стулья, столы и т. д."));
        assert_eq!(first("Продаём столы и т.д. и стулья. Звоните."), Some("Продаём столы и т.д. и стулья."));
    }
}
