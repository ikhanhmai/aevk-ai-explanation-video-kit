//! Why a command stopped, the stable name of the reason, and the exit code that goes with it.

use std::fmt;

/// Why a command stopped before it finished its work.
///
/// The text of an error is the one message the command prints for it. Each variant has a stable
/// name ([`Error::kind`]) that the JSON output carries, so that a caller can tell the cases apart
/// without reading the message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The command line is wrong: an unknown option, a value that is not accepted.
    Usage(String),
    /// `ffmpeg` or `ffprobe` was not found, is not what its name says, or `ffmpeg` lacks an
    /// encoder.
    ToolsMissing(String),
    /// A file cannot be written, moved into place or read back.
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
    /// Every kind with its exit code and a one-line meaning, in the order of the variants.
    pub const KINDS: &'static [(&'static str, u8, &'static str)] = &[
        ("usage", 2, "the command line is wrong"),
        (
            "tools-missing",
            2,
            "a program is missing: ffmpeg or ffprobe was not found or is not usable, or ffmpeg lacks an encoder",
        ),
        (
            "output",
            2,
            "a file cannot be written, moved into place or read back",
        ),
        (
            "encoder",
            2,
            "the encode failed: ffmpeg could not be started, stopped early, or wrote nothing",
        ),
        (
            "timeout",
            2,
            "a run of ffmpeg or ffprobe passed its time limit and was stopped",
        ),
        (
            "layout",
            1,
            "the layout check of the scene found errors; nothing was rendered",
        ),
        (
            "lint",
            1,
            "the lint of the encoded file found errors; the file was not written",
        ),
        ("internal", 3, "a fault in aevk itself"),
    ];

    /// A short stable name for the kind of error, used in JSON output.
    pub fn kind(&self) -> &'static str {
        match self {
            Error::Usage(_) => "usage",
            Error::ToolsMissing(_) => "tools-missing",
            Error::Output(_) => "output",
            Error::Encoder(_) => "encoder",
            Error::Timeout(_) => "timeout",
            Error::Layout(_) => "layout",
            Error::Lint(_) => "lint",
            Error::Internal(_) => "internal",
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
    fn the_table_of_kinds_is_the_variants() {
        let errors = one_of_each();
        assert_eq!(errors.len(), Error::KINDS.len());
        for (error, (kind, code, meaning)) in errors.iter().zip(Error::KINDS) {
            assert_eq!(error.kind(), *kind);
            assert_eq!(error.exit_code(), *code, "{kind}");
            assert!(!meaning.is_empty() && !meaning.ends_with('.'), "{kind}");
        }
        let mut names: Vec<&str> = Error::KINDS.iter().map(|k| k.0).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), Error::KINDS.len(), "kinds are unique");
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
