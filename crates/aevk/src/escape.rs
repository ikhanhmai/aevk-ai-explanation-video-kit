//! How a value from the command line or from a program is written into a line of text.
//!
//! A file name, an option value or the version a program reports may hold anything. In a message
//! it must not be able to start a new line, steer the terminal or hide: control characters, line
//! breaks and invisible characters are written as `\u{...}` with at least four hexadecimal
//! digits. The sibling crates write their messages the same way.
//!
//! The library and the command both print such values, so the command includes this file as a
//! module of its own.

use std::path::Path;

/// Characters that take no space and draw nothing: joiners, direction marks, variation selectors
/// and fillers.
fn is_invisible(c: char) -> bool {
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
fn is_escaped(c: char) -> bool {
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
pub(crate) fn on_one_line(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        push(&mut out, c);
    }
    out
}

/// A path as a message shows it: on one line. A name that is not valid Unicode is shown with
/// replacement characters.
pub(crate) fn shown(path: &Path) -> String {
    on_one_line(&path.to_string_lossy())
}

/// The text in double quotes, on one line: as [`on_one_line`], with a backslash in front of a
/// double quote or a backslash of the text, so that the end of the value cannot be mistaken.
///
/// The command quotes option values this way; the library has none to quote.
#[allow(dead_code)]
pub(crate) fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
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
    fn plain_text_is_left_alone() {
        for text in ["", "demo.mp4", "my clip (2).mp4", "/a b/\u{e9}\u{65e5}~1"] {
            assert_eq!(on_one_line(text), text);
        }
        // quotes and backslashes are left alone outside a quoted value
        assert_eq!(on_one_line("a\"b\\c"), "a\"b\\c");
    }

    #[test]
    fn line_breaks_control_and_invisible_characters_are_written_out() {
        assert_eq!(
            on_one_line("a\nb\tc\u{1b}[2J\r"),
            "a\\u{000a}b\\u{0009}c\\u{001b}[2J\\u{000d}"
        );
        assert_eq!(
            on_one_line("\u{a0}\u{200b}\u{2028}\u{202e}\u{feff}\u{85}"),
            "\\u{00a0}\\u{200b}\\u{2028}\\u{202e}\\u{feff}\\u{0085}"
        );
        // beyond four digits nothing is padded or cut
        assert_eq!(on_one_line("\u{e0001}"), "\\u{e0001}");
        for text in ["a\nb", "\u{2029}", "\u{200d}", "\u{7f}", "\u{0}"] {
            let written = on_one_line(text);
            assert!(!written.chars().any(is_escaped), "{written:?}");
            // escaping what is already escaped changes nothing
            assert_eq!(on_one_line(&written), written);
        }
    }

    #[test]
    fn a_path_is_shown_on_one_line() {
        assert_eq!(shown(Path::new("out/demo.mp4")), "out/demo.mp4");
        assert_eq!(shown(Path::new("a\nb.mp4")), "a\\u{000a}b.mp4");
    }

    #[test]
    fn quoted_values_end_where_they_end() {
        assert_eq!(quoted("271"), "\"271\"");
        assert_eq!(quoted(""), "\"\"");
        assert_eq!(quoted("a\"b\\c"), "\"a\\\"b\\\\c\"");
        assert_eq!(quoted("a\nb\u{1b}[2J"), "\"a\\u{000a}b\\u{001b}[2J\"");
        // a value that spells an escape is told apart from an escaped character by its backslash
        assert_eq!(quoted("\\u{000a}"), "\"\\\\u{000a}\"");
    }
}
