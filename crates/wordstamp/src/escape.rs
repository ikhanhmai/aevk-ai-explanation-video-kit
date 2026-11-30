//! How a value from a file or from the command line is written into a line of text.
//!
//! A word, a key or a file name may hold anything. In a message it must not be able to start a new
//! line, steer the terminal or hide: control characters, line breaks and invisible characters are
//! written as `\u{...}` with at least four hexadecimal digits.
//!
//! The library and the command both print such values, so the command includes this file as a
//! module of its own.

/// Characters that take no space and draw nothing: joiners, direction marks, variation selectors,
/// fillers. A word made only of these is an empty word.
pub(crate) fn is_invisible(c: char) -> bool {
    matches!(
        c as u32,
        0x00AD
            | 0x034F
            | 0x061C
            | 0x115F
            | 0x1160
            | 0x17B4
            | 0x17B5
            | 0x180B..=0x180F
            | 0x200B..=0x200F
            | 0x202A..=0x202E
            | 0x2060..=0x206F
            | 0x3164
            | 0xFE00..=0xFE0F
            | 0xFEFF
            | 0xFFA0
            | 0x1D173..=0x1D17A
            | 0xE0000..=0xE0FFF
    )
}

/// Appends a character as a line of text may hold it: itself, or `\u{...}` for a control
/// character, a line break, white space other than a space, or an invisible character.
fn push(out: &mut String, c: char) {
    if c.is_control() || (c.is_whitespace() && c != ' ') || is_invisible(c) {
        out.push_str(&format!("\\u{{{:04x}}}", c as u32));
    } else {
        out.push(c);
    }
}

/// The text with every character that could break a line, steer a terminal or hide written as
/// `\u{...}`. Nothing else is changed and nothing is cut.
pub(crate) fn on_one_line(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        push(&mut out, c);
    }
    out
}

/// The text in double quotes, on one line: as [`on_one_line`], and a double quote or a backslash
/// of the text has a backslash in front of it, so that the end of the value cannot be mistaken.
pub(crate) fn quoted(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c => push(&mut out, c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn on_one_line_escapes_only_what_breaks_a_line_or_hides() {
        assert_eq!(on_one_line("/a b/\u{e9}~1"), "/a b/\u{e9}~1");
        assert_eq!(
            on_one_line("a\nb\tc\u{1b}\r"),
            "a\\u{000a}b\\u{0009}c\\u{001b}\\u{000d}"
        );
        assert_eq!(
            on_one_line("\u{a0}\u{200b}\u{2029}\u{85}"),
            "\\u{00a0}\\u{200b}\\u{2029}\\u{0085}"
        );
        // beyond four digits nothing is padded or cut
        assert_eq!(on_one_line("\u{e0001}"), "\\u{e0001}");
        // quotes and backslashes are left alone outside a quoted value
        assert_eq!(on_one_line("a\"b\\c"), "a\"b\\c");
    }

    #[test]
    fn quoted_values_end_where_they_end() {
        assert_eq!(quoted("push"), "\"push\"");
        assert_eq!(quoted(""), "\"\"");
        assert_eq!(quoted("a\"b\\c"), "\"a\\\"b\\\\c\"");
        // a line break, a tab and an escape character are all written the same way
        assert_eq!(
            quoted("a\nb\tc\u{1b}[2J"),
            "\"a\\u{000a}b\\u{0009}c\\u{001b}[2J\""
        );
        // a value that spells an escape is told apart from an escaped character by its backslash
        assert_eq!(quoted("\\u{000a}"), "\"\\\\u{000a}\"");
        assert_eq!(quoted("\u{e9}\u{65e5} x"), "\"\u{e9}\u{65e5} x\"");
        for text in ["a\nb", "\u{2028}", "\u{200b}", "\u{0}"] {
            let shown = quoted(text);
            assert!(
                !shown
                    .chars()
                    .any(|c| c.is_control() || c == '\u{2028}' || is_invisible(c)),
                "{shown:?}"
            );
        }
    }
}
