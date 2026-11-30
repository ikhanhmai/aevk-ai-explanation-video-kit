//! What counts as the end of a clause, and what "trailing punctuation" means.
//!
//! The rules look only at the end of a word. Symbols and digits inside or in front of a word are
//! never touched: `45%`, `$5`, `-40` and `3.5` stay as they are.

/// Punctuation that ends a clause or a sentence when it is the last thing in a word.
const CLAUSE_PUNCTUATION: [char; 7] = ['.', ',', ';', ':', '!', '?', '\u{2026}'];

/// Closing quotes and brackets, which may follow the punctuation: `lift."`, `(twice),`.
const CLOSERS: [char; 8] = ['"', '\'', '\u{201D}', '\u{2019}', ')', ']', '}', '\u{00BB}'];

/// Dashes that end a clause when a word ends with one.
const DASHES: [char; 2] = ['\u{2014}', '\u{2013}'];

/// Splits a word into its body, the clause punctuation after it and the closing quotes or brackets
/// after that. Any of the three may be empty.
fn split_tail(word: &str) -> (&str, &str, &str) {
    let before_closers = word.trim_end_matches(CLOSERS);
    let body = before_closers.trim_end_matches(CLAUSE_PUNCTUATION);
    (
        body,
        &before_closers[body.len()..],
        &word[before_closers.len()..],
    )
}

/// Whether a caption chunk has to end after this word: it ends with `. , ; : ! ?` or an ellipsis,
/// optionally followed by closing quotes or brackets, or it ends with a dash.
pub(crate) fn ends_clause(word: &str) -> bool {
    let (body, punctuation, _) = split_tail(word);
    !punctuation.is_empty() || body.ends_with(DASHES) || body.ends_with("--")
}

/// The word without its trailing clause punctuation. Closing quotes and brackets are kept. A word
/// in which nothing but the punctuation can be seen is returned unchanged, so the result always
/// shows something.
pub(crate) fn strip_trailing_punctuation(word: &str) -> String {
    let (body, punctuation, closers) = split_tail(word);
    if punctuation.is_empty() || body.chars().all(crate::json::is_invisible) {
        word.to_string()
    } else {
        format!("{body}{closers}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clause_ends() {
        for word in [
            "lift.",
            "squeezed,",
            "so;",
            "Note:",
            "really?",
            "No!",
            "wait\u{2026}",
            "lift.\"",
            "(twice),",
            "end.\u{201D}",
            "push\u{2014}",
            "push\u{2013}",
            "push--",
            "U.S.",
            "...",
            "?!",
        ] {
            assert!(ends_clause(word), "{word}");
        }
        for word in [
            "lift", "45%", "$5", "-40", "3.5", "3:45", "2,000", "dogs'", "(twice)", "well-",
            "\u{2212}", "-", "a.m", "5\"", "'n'",
        ] {
            assert!(!ends_clause(word), "{word}");
        }
    }

    #[test]
    fn stripping_touches_only_the_tail() {
        for (word, stripped) in [
            ("lift.", "lift"),
            ("squeezed,", "squeezed"),
            ("really?!", "really"),
            ("wait\u{2026}", "wait"),
            ("lift.\"", "lift\""),
            ("(twice),", "(twice)"),
            ("45%.", "45%"),
            ("$5,", "$5"),
            ("-40.", "-40"),
            ("3.5", "3.5"),
            ("3.5.", "3.5"),
            ("2,000", "2,000"),
            ("U.S.", "U.S"),
            ("...", "..."),
            ("?", "?"),
            (".\"", ".\""),
            ("push\u{2014}", "push\u{2014}"),
            ("lift", "lift"),
            ("\"Stop.\"", "\"Stop\""),
        ] {
            assert_eq!(strip_trailing_punctuation(word), stripped, "{word}");
        }
    }

    #[test]
    fn stripping_never_leaves_only_invisible_characters() {
        // a zero-width space, a word joiner or a variation selector in front of the punctuation:
        // without the punctuation the caption would show nothing
        for word in [
            "\u{200b}.",
            "\u{2060}!",
            "\u{feff}\u{200d}?!",
            "\u{fe0f}\u{2026}\"",
        ] {
            assert_eq!(strip_trailing_punctuation(word), word, "{word:?}");
        }
        // with something to see in front, the invisible character is no reason to keep it
        assert_eq!(strip_trailing_punctuation("a\u{200b}."), "a\u{200b}");
        assert_eq!(strip_trailing_punctuation("\u{200b}a."), "\u{200b}a");
    }
}
