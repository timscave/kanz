//! How texts are compared when a person types a name: without case and without accents.

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// The text in lower case, without accents and with single spaces: `  Marché  Central` is
/// `marche central`.
pub fn fold(text: &str) -> String {
    let mut folded = String::with_capacity(text.len());
    for word in text.split_whitespace() {
        if !folded.is_empty() {
            folded.push(' ');
        }
        folded.extend(
            word.nfkd()
                .filter(|&letter| !is_combining_mark(letter))
                .flat_map(char::to_lowercase)
                .map(|letter| if letter == '’' { '\'' } else { letter }),
        );
    }
    folded
}

#[cfg(test)]
mod tests {
    use super::fold;

    #[test]
    fn case_accents_and_spaces_do_not_count() {
        assert_eq!(fold("  Marché\u{a0} CENTRAL "), "marche central");
        assert_eq!(fold("Opérateur Télécom"), "operateur telecom");
        assert_eq!(fold("Kids’ clothes"), "kids' clothes");
        assert_eq!(fold(" "), "");
    }
}
