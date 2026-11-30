//! Diagnostics: what loading, anchor resolution, chunking and export report.

use std::fmt;

/// Whether a diagnostic stops the work or only comments on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    /// The input is not acceptable; nothing is produced from it.
    Error,
    /// The output was produced, but something in it deserves a look.
    Warning,
}

impl Severity {
    /// `"error"` or `"warning"`, as written in JSON output.
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
        }
    }
}

/// One problem, with where it is, what was found and what would have been accepted.
///
/// Nothing in this crate stops at the first problem: loading a timeline returns the diagnostics it
/// can find in one pass, up to a thousand; a list that was cut there ends with [`TOO_MANY`].
///
/// As text ([`Display`](std::fmt::Display)) a diagnostic is one line. Control and invisible
/// characters of a key named in the pointer are written as `\u{...}` there; the `pointer` field
/// and [`Diagnostic::to_json`] hold the pointer exactly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    /// Stable identifier, for example `WS0109`. See [`CODES`].
    pub code: &'static str,
    /// Error or warning.
    pub severity: Severity,
    /// JSON pointer (RFC 6901) into the timeline, for example `/sentences/0/words/2/start`; empty
    /// for the whole document.
    pub pointer: String,
    /// What is there.
    pub found: String,
    /// What would have been accepted.
    pub expected: String,
    /// A one-line suggestion, when there is an obvious one.
    pub hint: Option<String>,
}

impl Diagnostic {
    pub(crate) fn error(
        code: &'static str,
        pointer: impl Into<String>,
        found: impl Into<String>,
        expected: impl Into<String>,
    ) -> Diagnostic {
        Diagnostic {
            code,
            severity: Severity::Error,
            pointer: pointer.into(),
            found: found.into(),
            expected: expected.into(),
            hint: None,
        }
    }

    pub(crate) fn warning(
        code: &'static str,
        pointer: impl Into<String>,
        found: impl Into<String>,
        expected: impl Into<String>,
    ) -> Diagnostic {
        Diagnostic {
            severity: Severity::Warning,
            ..Diagnostic::error(code, pointer, found, expected)
        }
    }

    pub(crate) fn with_hint(mut self, hint: impl Into<String>) -> Diagnostic {
        self.hint = Some(hint.into());
        self
    }

    /// The diagnostic as a JSON object with the keys `code`, `severity`, `pointer`, `found`,
    /// `expected` and `hint` (`null` when there is none).
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "code": self.code,
            "severity": self.severity.as_str(),
            "pointer": self.pointer,
            "found": self.found,
            "expected": self.expected,
            "hint": self.hint,
        })
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // a pointer holds keys exactly as the file has them; on a line of text a key must not be
        // able to start a new line or steer the terminal
        let at = if self.pointer.is_empty() {
            "(document)".to_string()
        } else {
            crate::json::on_one_line(&self.pointer)
        };
        let level = match self.severity {
            Severity::Error => "",
            Severity::Warning => " warning",
        };
        write!(
            f,
            "{}{level} {at}: found {}; expected {}",
            self.code, self.found, self.expected
        )?;
        if let Some(hint) = &self.hint {
            write!(f, " (hint: {hint})")?;
        }
        Ok(())
    }
}

impl std::error::Error for Diagnostic {}

/// The most problems one check lists. A file that is not a timeline at all can break a rule in
/// every one of its values; listing them all would take a thousand times the memory of the file
/// and help nobody.
pub(crate) const MAX_PROBLEMS: usize = 1000;

/// Collects the diagnostics of one check, up to [`MAX_PROBLEMS`].
#[derive(Default)]
pub(crate) struct Sink {
    list: Vec<Diagnostic>,
    overflowed: bool,
}

impl Sink {
    /// Adds a diagnostic, or notes that there was no room for it.
    pub fn push(&mut self, diagnostic: Diagnostic) {
        if self.list.len() < MAX_PROBLEMS {
            self.list.push(diagnostic);
        } else {
            self.overflowed = true;
        }
    }

    /// Whether nothing was reported.
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// Whether a diagnostic had to be left out. The check stops looking for more then.
    pub fn is_full(&self) -> bool {
        self.overflowed
    }

    /// The diagnostics in the order they were found, closed by [`TOO_MANY`] when some were left
    /// out.
    pub fn finish(mut self) -> Vec<Diagnostic> {
        if self.overflowed {
            self.list.push(
                Diagnostic::error(
                    TOO_MANY,
                    "",
                    format!("more than {MAX_PROBLEMS} problems"),
                    format!("at most {MAX_PROBLEMS}, the most that are listed"),
                )
                .with_hint("the check stopped there; fix these and check again"),
            );
        }
        self.list
    }
}

/// Not valid JSON, or not UTF-8.
pub const SYNTAX: &str = "WS0001";
/// The same key appears twice in one object.
pub const DUPLICATE_KEY: &str = "WS0002";
/// A key the format does not define.
pub const UNKNOWN_KEY: &str = "WS0003";
/// A required key is missing.
pub const MISSING_KEY: &str = "WS0004";
/// A value has the wrong JSON type.
pub const WRONG_TYPE: &str = "WS0005";
/// More problems than are listed: the check stopped after 1000.
pub const TOO_MANY: &str = "WS0006";
/// `format` is not `"wordstamp/timeline/0.0"`.
pub const FORMAT: &str = "WS0101";
/// A sentence id is empty, longer than 64 characters or uses characters outside `A-Z a-z 0-9 _ . -`.
pub const BAD_ID: &str = "WS0102";
/// Two sentences share an id.
pub const DUPLICATE_ID: &str = "WS0103";
/// A sentence has no words.
pub const NO_WORDS: &str = "WS0104";
/// A word has no visible text.
pub const EMPTY_WORD: &str = "WS0105";
/// A word contains white space or a control character.
pub const WORD_SPACE: &str = "WS0106";
/// A time is not finite, is negative or is beyond 86400 seconds.
pub const TIME_RANGE: &str = "WS0107";
/// A word does not start before it ends.
pub const WORD_SPAN: &str = "WS0108";
/// A word starts before the word in front of it has ended.
pub const WORD_ORDER: &str = "WS0109";
/// The words of a sentence are not its text split at white space.
pub const TEXT_MISMATCH: &str = "WS0110";
/// An anchor names a sentence id the timeline does not have.
pub const ANCHOR_SENTENCE: &str = "WS0201";
/// An anchor's token index is beyond the last word of its sentence.
pub const ANCHOR_TOKEN: &str = "WS0202";
/// The word at an anchor's position is not the anchor's text.
pub const ANCHOR_TEXT: &str = "WS0203";
/// A caption chunk is on screen for less than the minimum display time.
pub const SHORT_CHUNK: &str = "WS0301";
/// A single word is wider than the width guard.
pub const WIDE_WORD: &str = "WS0302";
/// A caption is shorter than the time resolution of the export format, so its times were moved.
pub const CUE_MOVED: &str = "WS0401";
/// An ASS option cannot be written into the file.
pub const ASS_OPTION: &str = "WS0402";

/// Every diagnostic code with its severity and a one-line meaning.
pub const CODES: &[(&str, Severity, &str)] = &[
    (SYNTAX, Severity::Error, "not valid JSON, or not UTF-8"),
    (
        DUPLICATE_KEY,
        Severity::Error,
        "the same key appears twice in one object",
    ),
    (
        UNKNOWN_KEY,
        Severity::Error,
        "a key the format does not define",
    ),
    (MISSING_KEY, Severity::Error, "a required key is missing"),
    (
        WRONG_TYPE,
        Severity::Error,
        "a value has the wrong JSON type",
    ),
    (
        TOO_MANY,
        Severity::Error,
        "more problems than are listed: the check stopped after 1000",
    ),
    (
        FORMAT,
        Severity::Error,
        "`format` is not \"wordstamp/timeline/0.0\"",
    ),
    (
        BAD_ID,
        Severity::Error,
        "a sentence id is empty, longer than 64 characters or uses characters outside A-Z a-z 0-9 _ . -",
    ),
    (DUPLICATE_ID, Severity::Error, "two sentences share an id"),
    (NO_WORDS, Severity::Error, "a sentence has no words"),
    (EMPTY_WORD, Severity::Error, "a word has no visible text"),
    (
        WORD_SPACE,
        Severity::Error,
        "a word contains white space or a control character",
    ),
    (
        TIME_RANGE,
        Severity::Error,
        "a time is not finite, is negative or is beyond 86400 seconds",
    ),
    (
        WORD_SPAN,
        Severity::Error,
        "a word does not start before it ends",
    ),
    (
        WORD_ORDER,
        Severity::Error,
        "a word starts before the word in front of it has ended",
    ),
    (
        TEXT_MISMATCH,
        Severity::Error,
        "the words of a sentence are not its text split at white space",
    ),
    (
        ANCHOR_SENTENCE,
        Severity::Error,
        "an anchor names a sentence id the timeline does not have",
    ),
    (
        ANCHOR_TOKEN,
        Severity::Error,
        "an anchor's token index is beyond the last word of its sentence",
    ),
    (
        ANCHOR_TEXT,
        Severity::Error,
        "the word at an anchor's position is not the anchor's text",
    ),
    (
        SHORT_CHUNK,
        Severity::Warning,
        "a caption chunk is on screen for less than the minimum display time",
    ),
    (
        WIDE_WORD,
        Severity::Warning,
        "a single word is wider than the width guard",
    ),
    (
        CUE_MOVED,
        Severity::Warning,
        "a caption is shorter than the time resolution of the export format, so its times were moved",
    ),
    (
        ASS_OPTION,
        Severity::Error,
        "an ASS option cannot be written into the file",
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_unique_and_well_formed() {
        for (i, (code, _, meaning)) in CODES.iter().enumerate() {
            assert!(code.len() == 6 && code.starts_with("WS"), "{code}");
            assert!(code[2..].chars().all(|c| c.is_ascii_digit()), "{code}");
            assert!(!meaning.is_empty());
            assert!(
                CODES[..i].iter().all(|(other, _, _)| other != code),
                "{code} is listed twice"
            );
        }
    }

    #[test]
    fn a_pointer_is_shown_on_one_line() {
        // a key may hold anything; the pointer keeps it, the line of text does not let it loose
        let key = "a\nWS9999 /fake: found x; expected y\u{1b}[31m\u{202e}\u{2028}";
        let d = Diagnostic::error(UNKNOWN_KEY, crate::json::child("", key), "a", "b");
        assert_eq!(d.pointer, format!("/{}", key.replace('/', "~1")));
        let line = d.to_string();
        assert_eq!(
            line,
            "WS0003 /a\\u{000a}WS9999 ~1fake: found x; expected y\\u{001b}[31m\\u{202e}\\u{2028}: \
             found a; expected b"
        );
        assert!(!line.chars().any(|c| c.is_control()));
        // in JSON the pointer is the exact one
        assert_eq!(d.to_json()["pointer"], d.pointer);
        // ordinary pointers, spaces and other scripts included, are shown as they are
        let d = Diagnostic::error(UNKNOWN_KEY, "/a b/\u{e9}\u{65e5}", "a", "b");
        assert!(d.to_string().starts_with("WS0003 /a b/\u{e9}\u{65e5}: "));
    }

    #[test]
    fn the_sink_keeps_the_first_thousand_and_says_that_it_stopped() {
        let fill = |n: usize| {
            let mut sink = Sink::default();
            assert!(sink.is_empty());
            for i in 0..n {
                sink.push(Diagnostic::error(WRONG_TYPE, format!("/{i}"), "a", "b"));
            }
            (sink.is_full(), sink.finish())
        };
        let (full, list) = fill(MAX_PROBLEMS);
        assert!(!full);
        assert_eq!(list.len(), MAX_PROBLEMS);
        assert!(list.iter().all(|d| d.code == WRONG_TYPE));

        let (full, list) = fill(MAX_PROBLEMS + 500);
        assert!(full);
        assert_eq!(list.len(), MAX_PROBLEMS + 1);
        assert_eq!(list[MAX_PROBLEMS - 1].pointer, "/999");
        let last = &list[MAX_PROBLEMS];
        assert_eq!(
            last.to_string(),
            "WS0006 (document): found more than 1000 problems; expected at most 1000, the most \
             that are listed (hint: the check stopped there; fix these and check again)"
        );
        // the number in the meaning of the code is the limit
        let (_, _, meaning) = CODES.iter().find(|(code, _, _)| *code == TOO_MANY).unwrap();
        assert!(meaning.ends_with(&format!("after {MAX_PROBLEMS}")));
    }

    #[test]
    fn display_marks_warnings_and_carries_the_hint() {
        let e = Diagnostic::error(WORD_SPAN, "/sentences/0/words/1", "a", "b");
        assert_eq!(
            e.to_string(),
            "WS0108 /sentences/0/words/1: found a; expected b"
        );
        let w = Diagnostic::warning(SHORT_CHUNK, "", "a", "b").with_hint("c");
        assert_eq!(
            w.to_string(),
            "WS0301 warning (document): found a; expected b (hint: c)"
        );
        assert_eq!(w.to_json()["severity"], "warning");
        assert_eq!(e.to_json()["hint"], serde_json::Value::Null);
    }
}
