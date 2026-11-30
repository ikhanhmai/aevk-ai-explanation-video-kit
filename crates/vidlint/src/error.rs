//! Errors that stop a run before a report can be produced.

use std::fmt;

/// Reasons a run cannot produce a report.
///
/// A file that exists but is damaged, empty or not a video is *not* an
/// [`Error`]: it produces a report with findings. An `Error` means vidlint
/// could not do its job at all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The command line, or an argument passed to the library, is wrong.
    Usage(String),
    /// The input path does not exist, is not a regular file, or cannot be
    /// opened.
    Input {
        /// The path as given.
        path: String,
        /// Why it cannot be used.
        reason: String,
    },
    /// A profile file or override is invalid. Every problem found is listed.
    Profile(Vec<String>),
    /// `ffmpeg` or `ffprobe` could not be found or started.
    ToolMissing {
        /// Names of the missing tools, for example `["ffmpeg", "ffprobe"]`.
        tools: Vec<String>,
        /// What was tried, for example the explicit path that does not exist.
        detail: String,
    },
    /// A subprocess ran past the time limit and was killed.
    Timeout {
        /// The tool that was running.
        tool: String,
        /// The limit that was exceeded, in seconds.
        seconds: u64,
    },
    /// Something unexpected happened inside vidlint, or a tool printed
    /// output it could not understand.
    Internal(String),
}

impl Error {
    /// The process exit code this error maps to: 2 for usage and environment
    /// problems, 3 for internal errors.
    pub fn exit_code(&self) -> i32 {
        match self {
            Error::Internal(_) => 3,
            _ => 2,
        }
    }

    /// A short stable identifier for the kind of error, used in JSON output.
    pub fn kind(&self) -> &'static str {
        match self {
            Error::Usage(_) => "usage",
            Error::Input { .. } => "input",
            Error::Profile(_) => "profile",
            Error::ToolMissing { .. } => "tool-missing",
            Error::Timeout { .. } => "timeout",
            Error::Internal(_) => "internal",
        }
    }
}

/// The install command suggested for the platform vidlint was built for.
pub fn install_hint() -> &'static str {
    if cfg!(target_os = "macos") {
        "brew install ffmpeg"
    } else if cfg!(target_os = "windows") {
        "winget install Gyan.FFmpeg"
    } else {
        "sudo apt install ffmpeg   (Debian, Ubuntu; other systems: the ffmpeg package of your distribution)"
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Usage(message) => write!(f, "{message}"),
            Error::Input { path, reason } => write!(f, "cannot read {path}: {reason}"),
            Error::Profile(problems) => {
                write!(f, "invalid profile")?;
                for problem in problems {
                    write!(f, "\n  {problem}")?;
                }
                Ok(())
            }
            Error::ToolMissing { tools, detail } => {
                write!(f, "{} not found", tools.join(" and "))?;
                if !detail.is_empty() {
                    write!(f, " ({detail})")?;
                }
                write!(
                    f,
                    "\n  vidlint decodes with ffmpeg and reads stream facts with ffprobe.\n  Install: {}\n  Or point to them with --ffmpeg and --ffprobe, or VIDLINT_FFMPEG and VIDLINT_FFPROBE.",
                    install_hint()
                )
            }
            Error::Timeout { tool, seconds } => write!(
                f,
                "{tool} did not finish within {seconds} s and was stopped; raise --timeout for long files, or the file may be damaged"
            ),
            Error::Internal(message) => write!(f, "internal error: {message}"),
        }
    }
}

impl std::error::Error for Error {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_codes_follow_the_contract() {
        assert_eq!(Error::Usage("x".into()).exit_code(), 2);
        assert_eq!(
            Error::Input {
                path: "a".into(),
                reason: "b".into()
            }
            .exit_code(),
            2
        );
        assert_eq!(Error::Profile(vec![]).exit_code(), 2);
        assert_eq!(
            Error::ToolMissing {
                tools: vec!["ffmpeg".into()],
                detail: String::new()
            }
            .exit_code(),
            2
        );
        assert_eq!(
            Error::Timeout {
                tool: "ffmpeg".into(),
                seconds: 1
            }
            .exit_code(),
            2
        );
        assert_eq!(Error::Internal("x".into()).exit_code(), 3);
    }

    #[test]
    fn missing_tool_message_carries_the_install_line() {
        let text = Error::ToolMissing {
            tools: vec!["ffmpeg".into(), "ffprobe".into()],
            detail: String::new(),
        }
        .to_string();
        assert!(text.starts_with("ffmpeg and ffprobe not found"));
        assert!(text.contains(install_hint()));
        assert!(text.contains("VIDLINT_FFMPEG"));
    }
}
