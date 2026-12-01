//! The list of written abbreviations, for a sentence splitter that must not cut after them.

#[test]
fn abbreviations_are_lowercase_sorted_and_end_with_a_dot() {
    let list = normnorm::abbreviations();
    assert!(list.windows(2).all(|w| w[0] < w[1]), "sorted, no duplicates");
    for a in &list {
        assert!(a.ends_with('.'), "{a:?}");
        assert!(a.chars().any(char::is_alphabetic), "{a:?}");
        assert!(!a.chars().any(char::is_whitespace), "{a:?}");
        assert_eq!(a.to_lowercase(), *a, "{a:?}");
    }
}

#[test]
fn abbreviations_cover_every_table() {
    let list = normnorm::abbreviations();
    for want in [
        "р.", "руб.", "коп.", "к.", "мин.", "сек.", "ч.", // units (money, time)
        "г.", "ул.", "д.", "кв.", "корп.", "стр.", "оф.", // addresses
        "тел.", "им.", "напр.", "см.", "кол-во.", "г-н.", // stand-alone abbreviations
        "кв.км.", "л.с.", // inner dots
    ] {
        assert!(list.iter().any(|a| a == want), "{want} is missing");
    }
    // symbols are not words; a key that already ends with a dot is not given a second one
    assert!(!list.iter().any(|a| a.contains('$') || a.contains('€') || a.contains('%')));
    assert!(!list.iter().any(|a| a.ends_with("..")));
    // abbreviations with a space inside are not one token for a splitter
    assert!(!list.iter().any(|a| a.contains(' ')));
}
