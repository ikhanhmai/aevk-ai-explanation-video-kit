//! Environment probing: which `ffmpeg` and `ffprobe` would run, what version they are and what
//! they can encode.
//!
//! The programs are found, asked and run by [`vidlint::tools`], so that aevk and the lint it
//! calls agree on what a program is. What is added here is the order aevk looks in, the encoder
//! list, and the one-line fixes.
//!
//! Nothing here reads the process environment on its own. A command takes one [`EnvVars`]
//! snapshot at start and passes it down, so every function can be tested with made-up values.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub use vidlint::tools::{Located, Source, Tool as ToolKind};

use crate::error::Error;
use crate::escape::{on_one_line, shown};
use crate::process;

/// Environment variable that names the `ffmpeg` to run.
pub const FFMPEG_VAR: &str = "AEVK_FFMPEG";
/// Environment variable that names the `ffprobe` to run.
pub const FFPROBE_VAR: &str = "AEVK_FFPROBE";
/// The variable the `vidlint` command reads for `ffmpeg`. aevk reads it too, after
/// [`FFMPEG_VAR`], so that a machine set up for one command works for the other.
pub const VIDLINT_FFMPEG_VAR: &str = "VIDLINT_FFMPEG";
/// The variable the `vidlint` command reads for `ffprobe`; read after [`FFPROBE_VAR`].
pub const VIDLINT_FFPROBE_VAR: &str = "VIDLINT_FFPROBE";

/// The environment variables that can name a program, in the order they are tried.
pub fn variables(kind: ToolKind) -> [&'static str; 2] {
    match kind {
        ToolKind::Ffmpeg => [FFMPEG_VAR, VIDLINT_FFMPEG_VAR],
        ToolKind::Ffprobe => [FFPROBE_VAR, VIDLINT_FFPROBE_VAR],
    }
}

/// The values a command reads from the process environment, taken once.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EnvVars {
    /// The value of `PATH`.
    pub path: Option<OsString>,
    /// The value of `AEVK_FFMPEG`.
    pub ffmpeg: Option<OsString>,
    /// The value of `AEVK_FFPROBE`.
    pub ffprobe: Option<OsString>,
    /// The value of `VIDLINT_FFMPEG`.
    pub vidlint_ffmpeg: Option<OsString>,
    /// The value of `VIDLINT_FFPROBE`.
    pub vidlint_ffprobe: Option<OsString>,
    /// The directory `aevk demo` writes `demo.mp4` into when no `--out` is given. An empty path,
    /// which is what [`EnvVars::from_process`] gives, is the directory the command was started
    /// in, like `.`.
    pub work_dir: PathBuf,
}

impl EnvVars {
    /// Reads the values from the environment of this process.
    pub fn from_process() -> EnvVars {
        EnvVars {
            path: std::env::var_os("PATH"),
            ffmpeg: std::env::var_os(FFMPEG_VAR),
            ffprobe: std::env::var_os(FFPROBE_VAR),
            vidlint_ffmpeg: std::env::var_os(VIDLINT_FFMPEG_VAR),
            vidlint_ffprobe: std::env::var_os(VIDLINT_FFPROBE_VAR),
            work_dir: PathBuf::new(),
        }
    }

    /// The value of one of the variables this snapshot holds: `PATH` or one of the four that
    /// name a program. `None` for a variable that was not set, and for any other name.
    pub fn get(&self, name: &str) -> Option<OsString> {
        match name {
            "PATH" => self.path.clone(),
            FFMPEG_VAR => self.ffmpeg.clone(),
            FFPROBE_VAR => self.ffprobe.clone(),
            VIDLINT_FFMPEG_VAR => self.vidlint_ffmpeg.clone(),
            VIDLINT_FFPROBE_VAR => self.vidlint_ffprobe.clone(),
            _ => None,
        }
    }
}

/// The programs named on the command line, if any.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolChoice {
    /// The value of `--ffmpeg`.
    pub ffmpeg: Option<PathBuf>,
    /// The value of `--ffprobe`.
    pub ffprobe: Option<PathBuf>,
}

impl ToolChoice {
    /// Whether neither program was named.
    pub fn is_empty(&self) -> bool {
        self.ffmpeg.is_none() && self.ffprobe.is_none()
    }

    fn get(&self, kind: ToolKind) -> Option<&Path> {
        match kind {
            ToolKind::Ffmpeg => self.ffmpeg.as_deref(),
            ToolKind::Ffprobe => self.ffprobe.as_deref(),
        }
    }
}

/// A program that was found and answered `-version`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tool {
    /// Which program it is.
    pub kind: ToolKind,
    /// The file that is run.
    pub path: PathBuf,
    /// Where it was found.
    pub source: Source,
    /// The version it reports, for example `6.1.1-3ubuntu5`.
    pub version: String,
}

/// Both programs, found and answering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tools {
    /// The `ffmpeg` to run.
    pub ffmpeg: Tool,
    /// The `ffprobe` to run.
    pub ffprobe: Tool,
}

/// Why a program cannot be used, in one line, from the error `vidlint::tools` gave.
fn reason(error: vidlint::Error) -> String {
    match error {
        // the detail alone: the caller says which program it is and how to fix it
        vidlint::Error::ToolMissing { detail, .. } => on_one_line(&detail),
        other => other.to_string().replace('\n', "; "),
    }
}

/// Finds one program: the command-line option wins over `AEVK_FFMPEG` (or `AEVK_FFPROBE`), which
/// wins over `VIDLINT_FFMPEG` (or `VIDLINT_FFPROBE`), which wins over `PATH`. On failure the text
/// says what was tried.
///
/// A choice that was made is final: an option or a variable that names something that is not an
/// executable file is the failure, and the later places are not tried. A bare name given by
/// option or variable, such as `ffmpeg6`, is looked up on `PATH` first and then in the working
/// directory.
pub fn locate(kind: ToolKind, choice: &ToolChoice, vars: &EnvVars) -> Result<Located, String> {
    vidlint::tools::locate(kind, choice.get(kind), &variables(kind), &|name| {
        vars.get(name)
    })
    .map_err(reason)
}

/// Asks a program for its version. A program that is not the expected one, cannot start or does
/// not answer in time is an error, with the reason as text.
///
/// The program gets `limit` to answer, but never more than
/// [`vidlint::tools::VERSION_LIMIT`].
pub fn version_of(kind: ToolKind, path: &Path, limit: Duration) -> Result<String, String> {
    match vidlint::tools::version(kind, path, limit) {
        Ok(version) => Ok(on_one_line(&version)),
        Err(vidlint::Error::Timeout { seconds, .. }) => Err(format!(
            "{} did not answer `-version` within {seconds} s",
            shown(path)
        )),
        Err(other) => Err(reason(other)),
    }
}

/// Finds one program and asks it for its version.
pub fn probe(
    kind: ToolKind,
    choice: &ToolChoice,
    vars: &EnvVars,
    limit: Duration,
) -> Result<Tool, String> {
    let located = locate(kind, choice, vars)?;
    let version = version_of(kind, &located.path, limit)?;
    Ok(Tool {
        kind,
        path: located.path,
        source: located.source,
        version,
    })
}

/// The encoder names in what `ffmpeg -encoders` prints.
///
/// The listing has a legend, a line of dashes, and then one line for each encoder: a group of
/// capability letters, the name and a description. The names are the second word of each line
/// after the dashes, however many letters the first has. A text without the line of dashes is
/// not a listing and gives no names.
pub fn parse_encoders(listing: &str) -> BTreeSet<String> {
    let is_rule = |line: &str| {
        let line = line.trim();
        line.len() >= 3 && line.bytes().all(|b| b == b'-')
    };
    listing
        .lines()
        .skip_while(|line| !is_rule(line))
        .skip(1)
        .filter_map(|line| line.split_whitespace().nth(1))
        .map(str::to_string)
        .collect()
}

/// The time a program gets to answer a question, when `limit` is the limit of a whole run: the
/// same, but never more than [`vidlint::tools::VERSION_LIMIT`]. The limit of a run can be hours,
/// because an encode can take that long; an answer takes a fraction of a second.
fn question_limit(limit: Duration) -> Duration {
    limit.min(vidlint::tools::VERSION_LIMIT)
}

/// Asks an `ffmpeg` which encoders it has.
///
/// Like the question for the version, this gets `limit` but never more than
/// [`vidlint::tools::VERSION_LIMIT`].
pub fn encoders(ffmpeg: &Path, limit: Duration) -> Result<BTreeSet<String>, String> {
    let limit = question_limit(limit);
    match vidlint::tools::run(ffmpeg, &["-hide_banner", "-encoders"], limit) {
        Ok(done) if done.status.success() => {
            let names = parse_encoders(&String::from_utf8_lossy(&done.stdout));
            if names.is_empty() {
                Err(format!(
                    "{} printed no encoder list for `-encoders`",
                    shown(ffmpeg)
                ))
            } else {
                Ok(names)
            }
        }
        Ok(done) => Err(format!(
            "{} failed to list its encoders: {}",
            shown(ffmpeg),
            process::last_lines(&done.stderr, 2)
        )),
        Err(vidlint::Error::Timeout { seconds, .. }) => Err(format!(
            "{} did not list its encoders within {seconds} s",
            shown(ffmpeg)
        )),
        Err(other) => Err(reason(other)),
    }
}

/// What to do when a program is missing, in one line.
pub fn fix_for_tool(kind: ToolKind) -> String {
    let what = match kind {
        ToolKind::Ffmpeg => "install ffmpeg",
        ToolKind::Ffprobe => "install ffmpeg, which brings ffprobe with it",
    };
    format!(
        "{what}: {}; or name one with {} <PATH> or the {} variable",
        vidlint::install_hint(),
        kind.option(),
        variables(kind)[0]
    )
}

/// What to do when the `ffmpeg` that was found lacks an encoder, in one line.
pub fn fix_for_encoder(encoder: &str) -> String {
    format!(
        "use an ffmpeg that was built with the {encoder} encoder: install another build, or name one with {} <PATH> or the {} variable",
        ToolKind::Ffmpeg.option(),
        FFMPEG_VAR
    )
}

/// Finds both programs and checks that `ffmpeg` has every encoder in `needed`.
///
/// Every problem found is in the one error: both programs when both are missing, every encoder
/// that is absent.
pub fn require(
    choice: &ToolChoice,
    vars: &EnvVars,
    limit: Duration,
    needed: &[&str],
) -> Result<Tools, Error> {
    let ffmpeg = probe(ToolKind::Ffmpeg, choice, vars, limit);
    let ffprobe = probe(ToolKind::Ffprobe, choice, vars, limit);
    let mut problems: Vec<String> = Vec::new();
    for (kind, result) in [
        (ToolKind::Ffmpeg, ffmpeg.as_ref()),
        (ToolKind::Ffprobe, ffprobe.as_ref()),
    ] {
        if let Err(reason) = result {
            problems.push(format!(
                "{} is needed and was not found: {reason}\n  fix: {}",
                kind.name(),
                fix_for_tool(kind)
            ));
        }
    }
    if let Ok(tool) = &ffmpeg {
        match encoders(&tool.path, limit) {
            Ok(present) => {
                for encoder in needed {
                    if !present.contains(*encoder) {
                        problems.push(format!(
                            "{} has no {encoder} encoder\n  fix: {}",
                            shown(&tool.path),
                            fix_for_encoder(encoder)
                        ));
                    }
                }
            }
            Err(reason) => problems.push(reason),
        }
    }
    match (ffmpeg, ffprobe) {
        (Ok(ffmpeg), Ok(ffprobe)) if problems.is_empty() => Ok(Tools { ffmpeg, ffprobe }),
        _ => {
            problems.push("Run `aevk doctor` for the full table of checks.".to_string());
            Err(Error::ToolsMissing(problems.join("\n")))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENCODERS_TEXT: &str = "\
Encoders:
 V..... = Video
 A..... = Audio
 S..... = Subtitle
 .F.... = Frame-level multithreading
 ..S... = Slice-level multithreading
 ...X.. = Codec is experimental
 ....B. = Supports draw_horiz_band
 .....D = Supports direct rendering method 1
 ------
 V....D a64multi             Multicolor charset for Commodore 64 (codec a64_multi)
 V....D libx264              libx264 H.264 / AVC / MPEG-4 AVC / MPEG-4 part 10 (codec h264)
 A....D aac                  AAC (Advanced Audio Coding)
 A..X.D opus                 Opus
 S..... ass                  ASS (Advanced SubStation Alpha) subtitle
";

    #[test]
    fn encoder_names_are_read_and_the_legend_is_not() {
        let names = parse_encoders(ENCODERS_TEXT);
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        assert_eq!(names, ["a64multi", "aac", "ass", "libx264", "opus"]);
        assert!(parse_encoders("").is_empty());
        assert!(parse_encoders("ffmpeg: unrecognized option\n").is_empty());
        // the legend alone, without a listing under it
        assert!(parse_encoders("Encoders:\n V..... = Video\n ------\n").is_empty());
    }

    #[test]
    fn the_name_is_the_second_word_however_wide_the_first_column_is() {
        // an ffmpeg with a seventh capability letter, one with five, and one that names them
        let wider = ENCODERS_TEXT
            .replace(" ------", " -------")
            .replace("V....D ", "V....DX ")
            .replace("A....D ", "A....D. ")
            .replace(" .....D = ", " .....D. = ");
        let narrower =
            "Encoders:\n V.... = Video\n -----\n V...D libx264   H.264\n A.... aac  AAC\n";
        let other = "Encoders:\n ---\n video,slices libx264 H.264\n audio aac AAC\n";
        for listing in [wider.as_str(), narrower, other] {
            let names = parse_encoders(listing);
            assert!(
                names.contains("libx264") && names.contains("aac"),
                "{listing}\ngave {names:?}"
            );
            assert!(!names.contains("="), "{names:?}");
        }
        assert_eq!(parse_encoders(&wider).len(), 5);
    }

    fn vars(path: Option<&Path>) -> EnvVars {
        EnvVars {
            path: path.map(|p| p.as_os_str().to_os_string()),
            ..EnvVars::default()
        }
    }

    #[test]
    fn nothing_is_found_without_a_path() {
        let none = ToolChoice::default();
        assert_eq!(
            locate(ToolKind::Ffmpeg, &none, &vars(None)).unwrap_err(),
            "ffmpeg is not on PATH"
        );
        assert_eq!(
            locate(
                ToolKind::Ffprobe,
                &none,
                &vars(Some(Path::new("/no/such/dir")))
            )
            .unwrap_err(),
            "ffprobe is not on PATH"
        );
    }

    #[test]
    fn a_named_program_that_is_not_there_says_who_named_it() {
        let choice = ToolChoice {
            ffmpeg: Some(PathBuf::from("/no/such/dir/ffmpeg")),
            ffprobe: None,
        };
        assert_eq!(
            locate(ToolKind::Ffmpeg, &choice, &vars(None)).unwrap_err(),
            "--ffmpeg is /no/such/dir/ffmpeg, which is not an executable file"
        );
        let from_variable = EnvVars {
            ffprobe: Some(OsString::from("/no/such/dir/ffprobe")),
            ..EnvVars::default()
        };
        assert_eq!(
            locate(ToolKind::Ffprobe, &ToolChoice::default(), &from_variable).unwrap_err(),
            "AEVK_FFPROBE is /no/such/dir/ffprobe, which is not an executable file"
        );
        // an empty variable counts as not set
        let empty = EnvVars {
            ffmpeg: Some(OsString::new()),
            vidlint_ffmpeg: Some(OsString::new()),
            ..EnvVars::default()
        };
        assert_eq!(
            locate(ToolKind::Ffmpeg, &ToolChoice::default(), &empty).unwrap_err(),
            "ffmpeg is not on PATH"
        );
        // a name with a line break stays on the one line of the message
        let odd = ToolChoice {
            ffmpeg: Some(PathBuf::from("/no/such\ndir/ffmpeg")),
            ffprobe: None,
        };
        assert_eq!(
            locate(ToolKind::Ffmpeg, &odd, &vars(None)).unwrap_err(),
            "--ffmpeg is /no/such\\u{000a}dir/ffmpeg, which is not an executable file"
        );
    }

    #[test]
    fn the_variables_of_vidlint_are_read_after_those_of_aevk() {
        assert_eq!(
            variables(ToolKind::Ffmpeg),
            ["AEVK_FFMPEG", "VIDLINT_FFMPEG"]
        );
        assert_eq!(
            variables(ToolKind::Ffprobe),
            ["AEVK_FFPROBE", "VIDLINT_FFPROBE"]
        );
        let none = ToolChoice::default();
        let shared = EnvVars {
            vidlint_ffmpeg: Some(OsString::from("/no/such/dir/shared")),
            vidlint_ffprobe: Some(OsString::from("/no/such/dir/shared-probe")),
            ..EnvVars::default()
        };
        assert_eq!(
            locate(ToolKind::Ffmpeg, &none, &shared).unwrap_err(),
            "VIDLINT_FFMPEG is /no/such/dir/shared, which is not an executable file"
        );
        assert_eq!(
            locate(ToolKind::Ffprobe, &none, &shared).unwrap_err(),
            "VIDLINT_FFPROBE is /no/such/dir/shared-probe, which is not an executable file"
        );
        let both = EnvVars {
            ffmpeg: Some(OsString::from("/no/such/dir/own")),
            ..shared.clone()
        };
        assert_eq!(
            locate(ToolKind::Ffmpeg, &none, &both).unwrap_err(),
            "AEVK_FFMPEG is /no/such/dir/own, which is not an executable file"
        );
        // an empty AEVK_FFMPEG does not hide VIDLINT_FFMPEG
        let empty_own = EnvVars {
            ffmpeg: Some(OsString::new()),
            ..shared
        };
        assert!(locate(ToolKind::Ffmpeg, &none, &empty_own)
            .unwrap_err()
            .starts_with("VIDLINT_FFMPEG is "));
        // the snapshot answers for its own five names and for nothing else
        assert_eq!(
            both.get("AEVK_FFMPEG"),
            Some(OsString::from("/no/such/dir/own"))
        );
        assert_eq!(both.get("PATH"), None);
        assert_eq!(both.get("HOME"), None);
    }

    #[test]
    fn a_question_gets_the_limit_of_the_run_but_twenty_seconds_at_most() {
        let seconds = Duration::from_secs;
        assert_eq!(question_limit(seconds(2)), seconds(2));
        assert_eq!(question_limit(seconds(20)), seconds(20));
        // the default limit of the commands, and the longest one they take
        assert_eq!(question_limit(seconds(600)), seconds(20));
        assert_eq!(question_limit(seconds(86_400)), seconds(20));
        assert_eq!(question_limit(Duration::MAX), seconds(20));
    }

    #[test]
    fn fix_lines_name_the_option_and_the_variable() {
        let fix = fix_for_tool(ToolKind::Ffprobe);
        assert!(fix.starts_with("install ffmpeg, which brings ffprobe with it: "));
        assert!(fix.contains("--ffprobe <PATH>") && fix.contains("AEVK_FFPROBE"));
        assert!(!fix.contains("  ") && !fix.contains('\n'));
        let fix = fix_for_tool(ToolKind::Ffmpeg);
        assert!(fix.starts_with("install ffmpeg: "));
        assert!(fix.contains("--ffmpeg <PATH>") && fix.contains("AEVK_FFMPEG"));
        // the install command is the one vidlint suggests for this platform
        assert!(fix.contains(vidlint::install_hint()));
        let fix = fix_for_encoder("libx264");
        assert!(fix.contains("libx264") && fix.contains("--ffmpeg <PATH>"));
        assert!(!fix.contains('\n'));
    }
}
