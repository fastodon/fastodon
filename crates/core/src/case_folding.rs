use std::sync::OnceLock;

pub(crate) fn folded_char(character: char) -> Option<&'static str> {
    crate::case_folding_data::CASE_FOLDING
        .binary_search_by_key(&character, |&(key, _)| key)
        .ok()
        .map(|index| crate::case_folding_data::CASE_FOLDING[index].1)
}

pub fn fold_char(character: char) -> String {
    folded_char(character)
        .map(str::to_owned)
        .unwrap_or_else(|| character.to_string())
}

pub fn case_fold(value: &str) -> String {
    let mut out = String::with_capacity(value.len());

    for character in value.chars() {
        match folded_char(character) {
            Some(folded) => out.push_str(folded),
            None => out.push(character),
        }
    }

    out
}

pub fn mappings() -> impl Iterator<Item = (char, &'static str)> {
    crate::case_folding_data::CASE_FOLDING.iter().copied()
}

pub(crate) fn max_expansion_len() -> usize {
    static LONGEST: OnceLock<usize> = OnceLock::new();

    *LONGEST.get_or_init(|| {
        crate::case_folding_data::CASE_FOLDING
            .iter()
            .map(|(_, fold)| fold.chars().count())
            .max()
            .unwrap_or(1)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn folds_match_ruby() {
        assert_eq!(case_fold("ABC"), "abc");
        assert_eq!(case_fold("ß"), "ss");
        assert_eq!(case_fold("ﬃ"), "ffi");
        assert_eq!(case_fold("ſ"), "s");
        assert_eq!(case_fold("İ"), "i\u{307}");
    }

    #[test]
    fn the_expansion_table_has_the_measured_shape() {
        let mut table: HashMap<&str, Vec<char>> = HashMap::new();
        for (character, folded) in mappings().filter(|(_, folded)| folded.chars().count() > 1) {
            table.entry(folded).or_default().push(character);
        }

        assert_eq!(table.len(), 73, "distinct multi-character folds");
        assert_eq!(
            table.values().map(Vec::len).sum::<usize>(),
            104,
            "source characters"
        );
        assert_eq!(max_expansion_len(), 3);
        assert_eq!(table.get("ss"), Some(&vec!['ß', 'ẞ']));
    }
}
