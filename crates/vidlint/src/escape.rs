//! How a value from the command line, a profile or a tool is written into
//! a line of text.
//!
//! A file name or a profile key may hold anything. In a message it must
//! not be able to start a new line, steer the terminal or hide: control
//! characters, line breaks and invisible characters are written as
//! `\u{...}` with at least four hexadecimal digits.
//!
//! The library and the command both print such values, so the command
//! includes this file as a module of its own.

/// Characters that take no space and draw nothing: joiners, direction
/// marks, variation selectors, fillers.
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

/// The text with every character that could break a line, steer a terminal
/// or hide written as `\u{...}`: control characters, line breaks, white
/// space other than a space, and invisible characters. Nothing else is
/// changed and nothing is cut.
pub(crate) fn on_one_line(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_control() || (c.is_whitespace() && c != ' ') || is_invisible(c) {
            out.push_str(&format!("\\u{{{:04x}}}", c as u32));
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text_is_left_alone() {
        for text in ["", "clip.mp4", "my clip (2).mp4", "/a b/\u{e9}\u{65e5}~1"] {
            assert_eq!(on_one_line(text), text);
        }
    }

    #[test]
    fn line_breaks_and_control_characters_are_written_out() {
        assert_eq!(
            on_one_line("a\nb\tc\u{1b}[2J\r"),
            "a\\u{000a}b\\u{0009}c\\u{001b}[2J\\u{000d}"
        );
        assert_eq!(on_one_line("\u{0}"), "\\u{0000}");
    }

    #[test]
    fn invisible_characters_and_odd_spaces_are_written_out() {
        assert_eq!(
            on_one_line("\u{a0}\u{200b}\u{2028}\u{202e}\u{feff}"),
            "\\u{00a0}\\u{200b}\\u{2028}\\u{202e}\\u{feff}"
        );
        assert_eq!(on_one_line("\u{e0001}"), "\\u{e0001}");
    }

    #[test]
    fn the_result_never_holds_a_character_that_was_to_be_written_out() {
        for text in ["a\nb", "\u{2029}", "\u{200d}", "\u{7f}", "\u{85}"] {
            let shown = on_one_line(text);
            assert!(
                !shown
                    .chars()
                    .any(|c| c.is_control() || (c.is_whitespace() && c != ' ') || is_invisible(c)),
                "{shown:?}"
            );
            // Escaping what is already escaped changes nothing.
            assert_eq!(on_one_line(&shown), shown);
        }
    }
}
