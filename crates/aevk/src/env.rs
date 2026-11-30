//! Environment probing: which `ffmpeg` and `ffprobe` would run, what version they are and what
//! they can encode.
//!
//! Nothing here reads the process environment on its own. A command takes one [`EnvVars`]
//! snapshot at start and passes it down, so every function can be tested with made-up values.

use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::error::Error;
use crate::process::{self, RunError};

/// Environment variable that names the `ffmpeg` to run.
pub const FFMPEG_VAR: &str = "AEVK_FFMPEG";
/// Environment variable that names the `ffprobe` to run.
pub const FFPROBE_VAR: &str = "AEVK_FFPROBE";

/// The values a command reads from the process environment, taken once.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EnvVars {
    /// The value of `PATH`.
    pub path: Option<OsString>,
    /// The value of `AEVK_FFMPEG`.
    pub ffmpeg: Option<OsString>,
    /// The value of `AEVK_FFPROBE`.
    pub ffprobe: Option<OsString>,
    /// The directory for temporary files, as the platform reports it.
    pub temp_dir: PathBuf,
}

impl EnvVars {
    /// Reads the values from the environment of this process.
    pub fn from_process() -> EnvVars {
        EnvVars {
            path: std::env::var_os("PATH"),
            ffmpeg: std::env::var_os(FFMPEG_VAR),
            ffprobe: std::env::var_os(FFPROBE_VAR),
            temp_dir: std::env::temp_dir(),
        }
    }
}

/// One of the two programs aevk runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolKind {
    /// `ffmpeg`, which encodes and decodes.
    Ffmpeg,
    /// `ffprobe`, which reads container and stream facts.
    Ffprobe,
}

impl ToolKind {
    /// The program name: `ffmpeg` or `ffprobe`.
    pub fn name(self) -> &'static str {
        match self {
            ToolKind::Ffmpeg => "ffmpeg",
            ToolKind::Ffprobe => "ffprobe",
        }
    }

    /// The command-line option that names the program: `--ffmpeg` or `--ffprobe`.
    pub fn option(self) -> &'static str {
        match self {
            ToolKind::Ffmpeg => "--ffmpeg",
            ToolKind::Ffprobe => "--ffprobe",
        }
    }

    /// The environment variable that names the program.
    pub fn variable(self) -> &'static str {
        match self {
            ToolKind::Ffmpeg => FFMPEG_VAR,
            ToolKind::Ffprobe => FFPROBE_VAR,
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

/// Where a program was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Named with `--ffmpeg` or `--ffprobe`.
    Option,
    /// Named with `AEVK_FFMPEG` or `AEVK_FFPROBE`.
    Variable,
    /// Found in a directory of `PATH`.
    Path,
}

impl Source {
    /// The option, the variable or `PATH`, as written in reports.
    pub fn describe(self, kind: ToolKind) -> &'static str {
        match self {
            Source::Option => kind.option(),
            Source::Variable => kind.variable(),
            Source::Path => "PATH",
        }
    }
}

/// A program that exists and can be executed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Located {
    /// The file that will be run. It always has a directory part.
    pub path: PathBuf,
    /// Where it was found.
    pub source: Source,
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

fn is_executable(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Looks a program up in the directories of a `PATH` value, in order.
///
/// Empty entries are skipped. On Windows a name without `.exe` is tried with it first.
pub fn search_path(name: &OsStr, path_var: Option<&OsStr>) -> Option<PathBuf> {
    let path_var = path_var?;
    let mut names = Vec::new();
    if cfg!(windows) && Path::new(name).extension().is_none() {
        let mut with_exe = name.to_os_string();
        with_exe.push(".exe");
        names.push(with_exe);
    }
    names.push(name.to_os_string());
    for dir in std::env::split_paths(path_var) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        for candidate in &names {
            let full = dir.join(candidate);
            if is_executable(&full) {
                return Some(full);
            }
        }
    }
    None
}

/// Whether a path is a single file name with no directory part.
fn is_bare_name(path: &Path) -> bool {
    let mut components = path.components();
    matches!(
        (components.next(), components.next()),
        (Some(std::path::Component::Normal(_)), None)
    )
}

/// Finds one program: the command-line option wins over the environment variable, which wins
/// over `PATH`. On failure the text says what was tried.
///
/// A bare name given by option or variable, such as `ffmpeg6`, is looked up on `PATH` first and
/// then in the working directory.
pub fn locate(kind: ToolKind, choice: &ToolChoice, vars: &EnvVars) -> Result<Located, String> {
    let from_variable = match kind {
        ToolKind::Ffmpeg => vars.ffmpeg.as_ref(),
        ToolKind::Ffprobe => vars.ffprobe.as_ref(),
    };
    let chosen = match choice.get(kind) {
        Some(path) => Some((path.to_path_buf(), Source::Option)),
        None => from_variable
            .filter(|v| !v.is_empty())
            .map(|v| (PathBuf::from(v), Source::Variable)),
    };
    let path_var = vars.path.as_deref();
    match chosen {
        Some((path, source)) => {
            if is_bare_name(&path) {
                if let Some(found) = search_path(path.as_os_str(), path_var) {
                    return Ok(Located {
                        path: found,
                        source,
                    });
                }
                if is_executable(&path) {
                    // With a directory part, the file that was checked is the one that runs.
                    return Ok(Located {
                        path: Path::new(".").join(&path),
                        source,
                    });
                }
            } else if is_executable(&path) {
                return Ok(Located { path, source });
            }
            Err(format!(
                "{} is {}, which is not an executable file",
                source.describe(kind),
                path.display()
            ))
        }
        None => search_path(OsStr::new(kind.name()), path_var)
            .map(|path| Located {
                path,
                source: Source::Path,
            })
            .ok_or_else(|| format!("{} is not on PATH", kind.name())),
    }
}

/// The version in the first line of what `ffmpeg -version` or `ffprobe -version` prints, or
/// `None` when the text is not from that program.
pub fn parse_version(kind: ToolKind, output: &str) -> Option<String> {
    let first = output.lines().next()?;
    let rest = first.strip_prefix(kind.name())?.strip_prefix(" version ")?;
    let version = rest.split_whitespace().next()?;
    Some(version.chars().take(80).collect())
}

/// Asks a program for its version. A program that is not the expected one, cannot start or does
/// not answer in time is an error, with the reason as text.
pub fn version_of(kind: ToolKind, path: &Path, limit: Duration) -> Result<String, String> {
    match process::capture(path, &["-version"], limit) {
        Ok(done) => parse_version(kind, &done.stdout)
            .filter(|_| done.success)
            .ok_or_else(|| {
                format!(
                    "{} does not answer `-version` the way {} does",
                    path.display(),
                    kind.name()
                )
            }),
        Err(RunError::Start(reason)) => {
            Err(format!("{} cannot be started: {reason}", path.display()))
        }
        Err(RunError::Timeout) => Err(format!(
            "{} did not answer `-version` within {} s",
            path.display(),
            limit.as_secs()
        )),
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
/// Each line of the listing is a group of six capability letters, the name and a description.
/// The legend above the listing has the same letters followed by `=`, and is skipped.
pub fn parse_encoders(listing: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for line in listing.lines() {
        let mut words = line.split_whitespace();
        let (Some(flags), Some(name)) = (words.next(), words.next()) else {
            continue;
        };
        let is_flags = flags.len() == 6
            && flags.starts_with(['V', 'A', 'S'])
            && flags.chars().all(|c| c == '.' || c.is_ascii_uppercase());
        if is_flags && name != "=" {
            names.insert(name.to_string());
        }
    }
    names
}

/// Asks an `ffmpeg` which encoders it has.
pub fn encoders(ffmpeg: &Path, limit: Duration) -> Result<BTreeSet<String>, String> {
    match process::capture(ffmpeg, &["-hide_banner", "-encoders"], limit) {
        Ok(done) if done.success => {
            let names = parse_encoders(&done.stdout);
            if names.is_empty() {
                Err(format!(
                    "{} printed no encoder list for `-encoders`",
                    ffmpeg.display()
                ))
            } else {
                Ok(names)
            }
        }
        Ok(done) => Err(format!(
            "{} failed to list its encoders: {}",
            ffmpeg.display(),
            process::last_lines(&done.stderr, 2)
        )),
        Err(RunError::Start(reason)) => {
            Err(format!("{} cannot be started: {reason}", ffmpeg.display()))
        }
        Err(RunError::Timeout) => Err(format!(
            "{} did not list its encoders within {} s",
            ffmpeg.display(),
            limit.as_secs()
        )),
    }
}

/// What to do when a program is missing, in one line.
pub fn fix_for_tool(kind: ToolKind) -> String {
    let install: Vec<&str> = vidlint::install_hint().split_whitespace().collect();
    let what = match kind {
        ToolKind::Ffmpeg => "install ffmpeg",
        ToolKind::Ffprobe => "install ffmpeg, which brings ffprobe with it",
    };
    format!(
        "{what}: {}; or name one with {} <PATH> or the {} variable",
        install.join(" "),
        kind.option(),
        kind.variable()
    )
}

/// What to do when the `ffmpeg` that was found lacks an encoder, in one line.
pub fn fix_for_encoder(encoder: &str) -> String {
    format!(
        "use an ffmpeg that was built with the {encoder} encoder: install another build, or name one with {} <PATH> or the {} variable",
        ToolKind::Ffmpeg.option(),
        ToolKind::Ffmpeg.variable()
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
                            tool.path.display(),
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

    const VERSION_TEXT: &str = "ffmpeg version 6.1.1-3ubuntu5 Copyright (c) 2000-2023 the FFmpeg developers\nbuilt with gcc 13\n";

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
    fn the_version_is_the_word_after_version() {
        assert_eq!(
            parse_version(ToolKind::Ffmpeg, VERSION_TEXT).as_deref(),
            Some("6.1.1-3ubuntu5")
        );
        assert_eq!(
            parse_version(
                ToolKind::Ffprobe,
                "ffprobe version N-112233-gabcdef0 Copyright"
            )
            .as_deref(),
            Some("N-112233-gabcdef0")
        );
        // another program, or ffmpeg's text where ffprobe's is expected
        assert_eq!(parse_version(ToolKind::Ffprobe, VERSION_TEXT), None);
        assert_eq!(
            parse_version(ToolKind::Ffmpeg, "GNU bash, version 5.2"),
            None
        );
        assert_eq!(parse_version(ToolKind::Ffmpeg, "ffmpeg version "), None);
        assert_eq!(parse_version(ToolKind::Ffmpeg, ""), None);
    }

    #[test]
    fn encoder_names_are_read_and_the_legend_is_not() {
        let names = parse_encoders(ENCODERS_TEXT);
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        assert_eq!(names, ["a64multi", "aac", "ass", "libx264", "opus"]);
        assert!(parse_encoders("").is_empty());
        assert!(parse_encoders("ffmpeg: unrecognized option\n").is_empty());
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
            ..EnvVars::default()
        };
        assert_eq!(
            locate(ToolKind::Ffmpeg, &ToolChoice::default(), &empty).unwrap_err(),
            "ffmpeg is not on PATH"
        );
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
        let first_word = vidlint::install_hint().split_whitespace().next().unwrap();
        assert!(fix.contains(first_word));
        let fix = fix_for_encoder("libx264");
        assert!(fix.contains("libx264") && fix.contains("--ffmpeg <PATH>"));
        assert!(!fix.contains('\n'));
    }
}
