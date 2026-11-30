//! How a value from a scene file or from the command line is written into a line of text.
//!
//! A caption word, a key, a font family or a file name may hold anything. In a message it must not
//! start a new line, steer the terminal or hide, so control characters, line breaks and invisible
//! characters are written as `\u{...}` with at least four hexadecimal digits.
//!
//! The library and the command both print such values; the command includes this file as a module
//! of its own.

/// Characters that take no space and draw nothing: joiners, direction marks, variation selectors
/// and fillers.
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

/// Whether a character is written as `\u{...}` in a message: a control character, a line break,
/// white space other than a space, or an invisible character.
pub(crate) fn is_escaped(c: char) -> bool {
    c.is_control() || (c.is_whitespace() && c != ' ') || is_invisible(c)
}

fn push(out: &mut String, c: char) {
    if is_escaped(c) {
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

/// The text in double quotes, on one line: as [`on_one_line`], with a backslash in front of a
/// double quote or a backslash of the text, so that the end of the value cannot be mistaken.
/// With `limit`, a text of more characters is cut there and ends in `...`.
pub(crate) fn quoted(s: &str, limit: Option<usize>) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for (n, c) in s.chars().enumerate() {
        if limit == Some(n) {
            out.push_str("...");
            break;
        }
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
        assert_eq!(quoted("push", None), "\"push\"");
        assert_eq!(quoted("", None), "\"\"");
        assert_eq!(quoted("a\"b\\c", None), "\"a\\\"b\\\\c\"");
        assert_eq!(
            quoted("a\nb\tc\u{1b}[2J", None),
            "\"a\\u{000a}b\\u{0009}c\\u{001b}[2J\""
        );
        // a value that spells an escape is told apart from an escaped character by its backslash
        assert_eq!(quoted("\\u{000a}", None), "\"\\\\u{000a}\"");
        assert_eq!(quoted("\u{e9}\u{65e5} x", None), "\"\u{e9}\u{65e5} x\"");
        assert_eq!(quoted("abcdef", Some(3)), "\"abc...\"");
        assert_eq!(quoted("abc", Some(3)), "\"abc\"");
        for text in ["a\nb", "\u{2028}", "\u{200b}", "\u{0}", "\u{feff}"] {
            let shown = quoted(text, None);
            assert!(!shown.chars().any(is_escaped), "{shown:?}");
        }
    }
}
