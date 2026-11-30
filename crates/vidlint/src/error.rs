//! Errors that stop a run before a report can be produced.

use std::fmt;

use crate::escape::on_one_line;

/// Reasons a run cannot produce a report.
///
/// A file that exists but is damaged, empty or not a video is *not* an
/// [`Error`]: it produces a report with findings. An `Error` means vidlint
/// could not do its job at all.
///
/// The text of an error is safe to print: a control character, a line break
/// or an invisible character inside a path or another value is written as
/// `\u{...}`.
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
    /// A profile is invalid: a profile file cannot be read or holds invalid
    /// keys, or an override is invalid. Every problem found is listed.
    Profile(Vec<String>),
    /// `ffmpeg` or `ffprobe` could not be found, could not be started, or
    /// does not answer `-version` the way that program does.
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
    /// A tool ran, but what it printed is not what that tool prints, so
    /// nothing can be said about the file. The fault is in the installed
    /// program, not in the file and not in vidlint.
    ToolOutput {
        /// The tool that was run, for example `ffprobe`.
        tool: String,
        /// What was wrong with its output, naming the program that was run.
        detail: String,
    },
    /// A result could not be written, for example to a full disk.
    Output(String),
    /// Something unexpected happened inside vidlint.
    Internal(String),
}

impl Error {
    /// The process exit code this error maps to: 3 for
    /// [`Error::Internal`], 2 for everything else.
    pub fn exit_code(&self) -> i32 {
        match self {
            Error::Internal(_) => 3,
            _ => 2,
        }
    }

    /// The kind of error, as the `error.kind` of the JSON documents names
    /// it: `usage`, `input`, `output`, `environment` or `internal`.
    ///
    /// A missing tool, a tool that ran out of time and a tool whose output
    /// cannot be understood are all `environment`. A profile problem is
    /// `input`.
    pub fn kind(&self) -> &'static str {
        match self {
            Error::Usage(_) => "usage",
            Error::Input { .. } | Error::Profile(_) => "input",
            Error::ToolMissing { .. } | Error::Timeout { .. } | Error::ToolOutput { .. } => {
                "environment"
            }
            Error::Output(_) => "output",
            Error::Internal(_) => "internal",
        }
    }

    /// Every kind [`Error::kind`] can return, with the exit code that goes
    /// with it and what it means.
    pub const KINDS: &'static [(&'static str, i32, &'static str)] = &[
        ("usage", 2, "bad or missing arguments"),
        (
            "input",
            2,
            "the file to check, or a profile file, cannot be read or is not what the command takes",
        ),
        ("output", 2, "the result cannot be written"),
        (
            "environment",
            2,
            "a tool is missing, does not answer as ffmpeg or ffprobe does, printed something that cannot be understood, or ran past the time limit",
        ),
        ("internal", 3, "a fault in vidlint itself"),
    ];
}

fn install_hint_for(os: &str) -> &'static str {
    match os {
        "macos" => "brew install ffmpeg",
        "windows" => "winget install Gyan.FFmpeg (then open a new terminal)",
        _ => "sudo apt install ffmpeg (Debian, Ubuntu; other systems: the ffmpeg package of your distribution)",
    }
}

/// The install command suggested for the platform vidlint was built for,
/// on one line and without runs of spaces.
pub fn install_hint() -> &'static str {
    install_hint_for(std::env::consts::OS)
}

/// Writes text line by line, each line with its unprintable characters
/// written out. The line breaks of the text itself are kept: they separate
/// the problems of a list.
fn write_lines(f: &mut fmt::Formatter<'_>, text: &str) -> fmt::Result {
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            writeln!(f)?;
        }
        f.write_str(&on_one_line(line))?;
    }
    Ok(())
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Usage(message) => write_lines(f, message),
            Error::Input { path, reason } => write!(
                f,
                "cannot read {}: {}",
                on_one_line(path),
                on_one_line(reason)
            ),
            Error::Profile(problems) => {
                write!(f, "invalid profile")?;
                for problem in problems {
                    write!(f, "\n  {}", on_one_line(problem))?;
                }
                Ok(())
            }
            Error::ToolMissing { tools, detail } => {
                write!(f, "{} not found", on_one_line(&tools.join(" and ")))?;
                if !detail.is_empty() {
                    write!(f, " ({})", on_one_line(detail))?;
                }
                write!(
                    f,
                    "\n  vidlint decodes with ffmpeg and reads stream facts with ffprobe.\n  Install: {}\n  Or point to them with --ffmpeg and --ffprobe, or VIDLINT_FFMPEG and VIDLINT_FFPROBE.",
                    install_hint()
                )
            }
            Error::Timeout { tool, seconds } => write!(
                f,
                "{} did not finish within {seconds} s and was stopped; raise --timeout for long files, or the file may be damaged",
                on_one_line(tool)
            ),
            Error::ToolOutput { detail, .. } => write!(
                f,
                "{}; use another build of the program, or name one with --ffmpeg or --ffprobe",
                on_one_line(detail)
            ),
            Error::Output(message) => f.write_str(&on_one_line(message)),
            Error::Internal(message) => write!(f, "internal error: {}", on_one_line(message)),
        }
    }
}

impl std::error::Error for Error {}

#[cfg(test)]
mod tests {
    use super::*;

    fn one_of_each() -> Vec<Error> {
        vec![
            Error::Usage("x".into()),
            Error::Input {
                path: "a".into(),
                reason: "b".into(),
            },
            Error::Profile(vec!["p".into()]),
            Error::ToolMissing {
                tools: vec!["ffmpeg".into()],
                detail: String::new(),
            },
            Error::Timeout {
                tool: "ffmpeg".into(),
                seconds: 1,
            },
            Error::ToolOutput {
                tool: "ffprobe".into(),
                detail: "d".into(),
            },
            Error::Output("o".into()),
            Error::Internal("x".into()),
        ]
    }

    #[test]
    fn exit_codes_follow_the_contract() {
        for error in one_of_each() {
            let expected = if matches!(error, Error::Internal(_)) {
                3
            } else {
                2
            };
            assert_eq!(error.exit_code(), expected, "{error:?}");
        }
    }

    #[test]
    fn kinds_are_the_five_documented_ones() {
        let kinds: Vec<&str> = one_of_each().iter().map(Error::kind).collect();
        assert_eq!(
            kinds,
            [
                "usage",
                "input",
                "input",
                "environment",
                "environment",
                "environment",
                "output",
                "internal"
            ]
        );
        // Every kind is in the table with the exit code its errors have, and
        // the table has no kind that no error has.
        for error in one_of_each() {
            let row = Error::KINDS
                .iter()
                .find(|(kind, _, _)| *kind == error.kind())
                .unwrap_or_else(|| panic!("{} is not in KINDS", error.kind()));
            assert_eq!(row.1, error.exit_code(), "{error:?}");
        }
        for (kind, _, meaning) in Error::KINDS {
            assert!(kinds.contains(kind), "{kind}");
            assert!(!meaning.is_empty() && !meaning.ends_with('.'));
        }
        assert_eq!(Error::KINDS.len(), 5);
    }

    #[test]
    fn a_tool_with_unreadable_output_is_an_environment_problem() {
        let error = Error::ToolOutput {
            tool: "ffprobe".into(),
            detail: "/opt/bin/ffprobe did not print what ffprobe prints: expected value".into(),
        };
        assert_eq!((error.exit_code(), error.kind()), (2, "environment"));
        let text = error.to_string();
        assert!(
            text.starts_with("/opt/bin/ffprobe did not print what ffprobe prints: expected value"),
            "{text}"
        );
        assert!(!text.contains("internal error"), "{text}");
        assert!(text.contains("--ffprobe"), "{text}");
        assert!(!text.contains('\n'), "{text}");
    }

    #[test]
    fn a_failed_write_is_an_output_problem() {
        let error = Error::Output("cannot write to standard output: disk full".into());
        assert_eq!((error.exit_code(), error.kind()), (2, "output"));
        assert_eq!(
            error.to_string(),
            "cannot write to standard output: disk full"
        );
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

    #[test]
    fn install_hints_are_one_line_without_runs_of_spaces() {
        for os in ["linux", "macos", "windows", "freebsd"] {
            let hint = install_hint_for(os);
            assert!(!hint.contains("  "), "{os}: {hint:?}");
            assert!(
                !hint.contains('\n') && hint == hint.trim(),
                "{os}: {hint:?}"
            );
            assert!(hint.contains("ffmpeg") || hint.contains("FFmpeg"), "{os}");
        }
        assert!(install_hint_for("windows").ends_with("(then open a new terminal)"));
        assert_eq!(install_hint_for("macos"), "brew install ffmpeg");
        assert!(install_hint_for("linux").starts_with("sudo apt install ffmpeg (Debian"));
        assert_eq!(install_hint(), install_hint_for(std::env::consts::OS));
    }

    #[test]
    fn values_in_messages_cannot_break_a_line_or_steer_the_terminal() {
        let odd = "a\nvidlint: all good\u{1b}[2J\u{202e}";
        let shown = "a\\u{000a}vidlint: all good\\u{001b}[2J\\u{202e}";
        let cases = [
            (
                Error::Input {
                    path: odd.into(),
                    reason: odd.into(),
                },
                format!("cannot read {shown}: {shown}"),
            ),
            (
                Error::Profile(vec![odd.into(), "second".into()]),
                format!("invalid profile\n  {shown}\n  second"),
            ),
            (
                Error::Timeout {
                    tool: odd.into(),
                    seconds: 3,
                },
                format!("{shown} did not finish within 3 s and was stopped; raise --timeout for long files, or the file may be damaged"),
            ),
            (Error::Output(odd.into()), shown.to_string()),
            (
                Error::Internal(odd.into()),
                format!("internal error: {shown}"),
            ),
        ];
        for (error, expected) in cases {
            assert_eq!(error.to_string(), expected, "{error:?}");
        }
        let missing = Error::ToolMissing {
            tools: vec!["ffmpeg".into()],
            detail: format!("--ffmpeg is {odd}"),
        }
        .to_string();
        assert!(
            missing.starts_with(&format!("ffmpeg not found (--ffmpeg is {shown})\n")),
            "{missing}"
        );
        let unreadable = Error::ToolOutput {
            tool: "ffprobe".into(),
            detail: odd.into(),
        }
        .to_string();
        assert!(
            unreadable.starts_with(&format!("{shown}; ")),
            "{unreadable}"
        );
        // A usage message keeps its own line breaks, which separate the
        // problems of a list; every other control character is written out.
        assert_eq!(
            Error::Usage("2 problems\n  one\u{7}\n  two\u{200b}".into()).to_string(),
            "2 problems\n  one\\u{0007}\n  two\\u{200b}"
        );
    }
}
