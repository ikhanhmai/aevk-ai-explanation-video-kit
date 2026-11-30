//! Why a command stopped, the stable name of the reason, and the exit code that goes with it.

use std::fmt;

/// Why a command stopped before it finished its work.
///
/// The text of an error is the one message the command prints for it. A value from outside (a
/// file name, what a program printed) is in it on one line: control characters, line breaks and
/// invisible characters are written as `\u{...}`.
///
/// There are two families. [`Error::Layout`] and [`Error::Lint`] mean that a check ran and found
/// problems: the exit code is 1. Every other variant means that the command could not do its
/// work: the exit code is 2, or 3 for [`Error::Internal`], and [`Error::kind`] gives the stable
/// name that the JSON output carries for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The command line is wrong: an unknown option, a value that is not accepted.
    Usage(String),
    /// `ffmpeg` or `ffprobe` was not found, is not what its name says or cannot be used, or
    /// `ffmpeg` lacks an encoder.
    ToolsMissing(String),
    /// A file cannot be written, moved into place or read back, or the report cannot be printed.
    Output(String),
    /// `ffmpeg` could not be started, stopped before the file was complete, or reported success
    /// without writing one.
    Encoder(String),
    /// A run of `ffmpeg` or `ffprobe` passed its time limit and was stopped.
    Timeout(String),
    /// The layout check of the scene found errors, so nothing was rendered.
    Layout(String),
    /// The lint of the encoded file found errors, so the file was not given its name.
    Lint(String),
    /// A fault in aevk itself, such as bundled data that does not load.
    Internal(String),
}

impl Error {
    /// Every kind [`Error::kind`] can return, with its exit code and a one-line meaning.
    ///
    /// The names are the ones the sibling commands use. Their fifth kind, `input`, is for a file
    /// the user named that cannot be read; neither command of aevk reads one.
    pub const KINDS: &'static [(&'static str, u8, &'static str)] = &[
        ("usage", 2, "the command line is wrong"),
        (
            "output",
            2,
            "the video cannot be written, moved into place or read back, or the report cannot be printed",
        ),
        (
            "environment",
            2,
            "a program is missing or failed: ffmpeg or ffprobe was not found or is not usable, ffmpeg lacks an encoder or stopped early, or a run passed its time limit",
        ),
        ("internal", 3, "a fault in aevk itself"),
    ];

    /// The stable name of the kind of error, as the `error` of a JSON document carries it:
    /// `usage`, `output`, `environment` or `internal`.
    ///
    /// `None` for [`Error::Layout`] and [`Error::Lint`]. A check that ran and found problems is
    /// not an error in a JSON document: the document has the findings and no `error`.
    pub fn kind(&self) -> Option<&'static str> {
        match self {
            Error::Usage(_) => Some("usage"),
            Error::Output(_) => Some("output"),
            Error::ToolsMissing(_) | Error::Encoder(_) | Error::Timeout(_) => Some("environment"),
            Error::Internal(_) => Some("internal"),
            Error::Layout(_) | Error::Lint(_) => None,
        }
    }

    /// The process exit code: 1 when a check ran and found problems, 2 for a usage or
    /// environment problem, 3 for an internal error.
    pub fn exit_code(&self) -> u8 {
        match self {
            Error::Layout(_) | Error::Lint(_) => 1,
            Error::Usage(_)
            | Error::ToolsMissing(_)
            | Error::Output(_)
            | Error::Encoder(_)
            | Error::Timeout(_) => 2,
            Error::Internal(_) => 3,
        }
    }

    /// The message without the kind.
    pub fn message(&self) -> &str {
        match self {
            Error::Usage(m)
            | Error::ToolsMissing(m)
            | Error::Output(m)
            | Error::Encoder(m)
            | Error::Timeout(m)
            | Error::Layout(m)
            | Error::Lint(m)
            | Error::Internal(m) => m,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Internal(message) => write!(f, "internal error: {message}"),
            other => f.write_str(other.message()),
        }
    }
}

impl std::error::Error for Error {}

#[cfg(test)]
mod tests {
    use super::*;

    fn one_of_each() -> Vec<Error> {
        let m = || "x".to_string();
        vec![
            Error::Usage(m()),
            Error::ToolsMissing(m()),
            Error::Output(m()),
            Error::Encoder(m()),
            Error::Timeout(m()),
            Error::Layout(m()),
            Error::Lint(m()),
            Error::Internal(m()),
        ]
    }

    #[test]
    fn exit_codes_follow_the_contract() {
        let codes: Vec<u8> = one_of_each().iter().map(Error::exit_code).collect();
        assert_eq!(codes, [2, 2, 2, 2, 2, 1, 1, 3]);
    }

    #[test]
    fn the_kinds_are_the_shared_ones_and_a_failed_check_has_none() {
        let kinds: Vec<Option<&str>> = one_of_each().iter().map(Error::kind).collect();
        assert_eq!(
            kinds,
            [
                Some("usage"),
                Some("environment"),
                Some("output"),
                Some("environment"),
                Some("environment"),
                None,
                None,
                Some("internal"),
            ]
        );
        for error in one_of_each() {
            // a kind goes with "could not do its work", and only with that
            assert_eq!(error.kind().is_some(), error.exit_code() >= 2, "{error:?}");
            if let Some(kind) = error.kind() {
                let row = Error::KINDS.iter().find(|row| row.0 == kind);
                let (_, code, meaning) = row.expect("every kind is in the table");
                assert_eq!(error.exit_code(), *code, "{kind}");
                assert!(!meaning.is_empty() && !meaning.ends_with('.'), "{kind}");
            }
        }
        let names: Vec<&str> = Error::KINDS.iter().map(|k| k.0).collect();
        assert_eq!(names, ["usage", "output", "environment", "internal"]);
    }

    #[test]
    fn only_internal_errors_are_prefixed() {
        assert_eq!(Error::Usage("bad flag".into()).to_string(), "bad flag");
        assert_eq!(Error::Timeout("too slow".into()).message(), "too slow");
        assert_eq!(
            Error::Internal("no scene".into()).to_string(),
            "internal error: no scene"
        );
    }
}
