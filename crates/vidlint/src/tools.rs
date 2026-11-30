//! Finding and running `ffmpeg` and `ffprobe`.
//!
//! [`locate`] finds one of the two programs, [`version`] asks a program
//! which version it is, and [`run`] runs a program to its end under a time
//! limit. [`lint`](crate::lint) uses all three; they are public so that a
//! command built on vidlint finds and runs the same programs in the same
//! way.
//!
//! Programs are started directly with an argument vector, never through a
//! shell, and with no standard input. Every run has a deadline; a program
//! that passes it is killed, and so is a program that is still running when
//! a call returns early for any other reason. What is killed is the process
//! that was started: on Windows, when the program is a launcher that starts
//! the real one, the real one can run on.
//!
//! ```no_run
//! use std::time::Duration;
//! use vidlint::tools::{locate, run, version, Tool};
//!
//! // --ffmpeg was not given: VIDLINT_FFMPEG is tried, then PATH.
//! let found = locate(Tool::Ffmpeg, None, &["VIDLINT_FFMPEG"], &|name| {
//!     std::env::var_os(name)
//! })?;
//! println!(
//!     "ffmpeg {} at {} (from {})",
//!     version(Tool::Ffmpeg, &found.path, Duration::from_secs(5))?,
//!     found.path.display(),
//!     found.source.describe(Tool::Ffmpeg)
//! );
//! let listing = run(
//!     &found.path,
//!     &["-hide_banner", "-encoders"],
//!     Duration::from_secs(20),
//! )?;
//! assert!(listing.status.success());
//! # Ok::<(), vidlint::Error>(())
//! ```

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use crate::error::Error;

/// Bytes of a program's error output that are kept.
const STDERR_LIMIT: usize = 64 * 1024;
/// Bytes of a program's standard output that [`run`] accepts.
const CAPTURE_LIMIT: usize = 64 * 1024 * 1024;

/// Limits longer than this (about a year) are treated as this.
const LONGEST_TIMEOUT: Duration = Duration::from_secs(366 * 24 * 3600);

/// The longest [`version`] waits for an answer, whatever limit it is given.
/// A program that prints its version takes a fraction of a second.
pub const VERSION_LIMIT: Duration = Duration::from_secs(20);

/// One of the two programs vidlint runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tool {
    /// `ffmpeg`, which decodes and encodes.
    Ffmpeg,
    /// `ffprobe`, which reads container and stream facts.
    Ffprobe,
}

impl Tool {
    /// The program name: `ffmpeg` or `ffprobe`.
    pub fn name(self) -> &'static str {
        match self {
            Tool::Ffmpeg => "ffmpeg",
            Tool::Ffprobe => "ffprobe",
        }
    }

    /// The command-line option that names the program in the commands of
    /// this kit: `--ffmpeg` or `--ffprobe`. Messages about an explicit path
    /// call it by this name.
    pub fn option(self) -> &'static str {
        match self {
            Tool::Ffmpeg => "--ffmpeg",
            Tool::Ffprobe => "--ffprobe",
        }
    }
}

impl fmt::Display for Tool {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Where a program was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// The caller named it: the explicit path given to [`locate`].
    Explicit,
    /// An environment variable named it. The value is the variable's name.
    Variable(String),
    /// It was found in a directory of `PATH`.
    Path,
}

impl Source {
    /// The source as messages name it: the tool's option (`--ffmpeg`), the
    /// name of the variable, or `PATH`.
    pub fn describe(&self, tool: Tool) -> &str {
        match self {
            Source::Explicit => tool.option(),
            Source::Variable(name) => name,
            Source::Path => "PATH",
        }
    }
}

/// A program that exists and can be executed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Located {
    /// The file that will be run. It always has a directory part, so that
    /// starting it does not search `PATH` a second time.
    pub path: PathBuf,
    /// Where it was found.
    pub source: Source,
}

/// The two programs vidlint runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Tools {
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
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

/// The file names tried for a program name in each directory of `PATH`:
/// the name itself, and on Windows, first, the name with `.exe` added
/// unless it ends in `.exe` already.
fn candidates(name: &OsStr, windows: bool) -> Vec<OsString> {
    let mut names = Vec::new();
    let has_exe = name
        .to_string_lossy()
        .to_ascii_lowercase()
        .ends_with(".exe");
    if windows && !has_exe {
        let mut with_exe = name.to_os_string();
        with_exe.push(".exe");
        names.push(with_exe);
    }
    names.push(name.to_os_string());
    names
}

/// Looks a program up in the directories of a `PATH` value, in order, and
/// returns the first file that can be executed.
///
/// Empty entries of the value are skipped. On Windows a name that does not
/// end in `.exe` is tried with `.exe` added first, then as given, so that
/// `ffmpeg` finds `ffmpeg.exe` and `ffmpeg-6.1` finds `ffmpeg-6.1.exe`.
/// `None` for `path_var` finds nothing.
pub fn search_path(name: &OsStr, path_var: Option<&OsStr>) -> Option<PathBuf> {
    let path_var = path_var?;
    let names = candidates(name, cfg!(windows));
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

/// Finds one of the two programs.
///
/// The order is: `explicit`, a path the caller was given (by `--ffmpeg`,
/// say); else the first of the environment variables named in `variables`
/// that is set to something other than the empty string; else the
/// directories of `PATH`, searched as [`search_path`] does.
///
/// `env` returns the value of an environment variable. It is asked for the
/// names in `variables` and for `PATH`, and nothing else is read from the
/// process environment, so a caller can pass a snapshot or made-up values:
/// `&|name| std::env::var_os(name)` reads the real ones.
///
/// A choice that was made is final: when the explicit path or the variable
/// names something that is not an executable file, that is the error, and
/// the later places are not tried. A bare name such as `ffmpeg6`, given
/// explicitly or by a variable, is looked up on `PATH` first, as a shell
/// would, and then in the working directory.
///
/// # Errors
///
/// [`Error::ToolMissing`] with the one tool, and in `detail` what was
/// tried: `--ffmpeg is /opt/ffmpeg, which is not an executable file`,
/// the same with the name of a variable, or `ffmpeg is not on PATH`.
pub fn locate(
    tool: Tool,
    explicit: Option<&Path>,
    variables: &[&str],
    env: &dyn Fn(&str) -> Option<OsString>,
) -> Result<Located, Error> {
    let missing = |detail: String| Error::ToolMissing {
        tools: vec![tool.name().to_string()],
        detail,
    };
    let chosen: Option<(PathBuf, Source)> = match explicit {
        Some(path) => Some((path.to_path_buf(), Source::Explicit)),
        None => variables.iter().find_map(|name| {
            env(name)
                .filter(|value| !value.is_empty())
                .map(|value| (PathBuf::from(value), Source::Variable((*name).to_string())))
        }),
    };
    let path_var = env("PATH");
    let path_var = path_var.as_deref();
    match chosen {
        Some((path, source)) => {
            // The result always has a directory part, because a program
            // started by a bare name is searched for on PATH again and the
            // file that was checked here might not be the one that runs.
            if is_bare_name(&path) {
                if let Some(found) = search_path(path.as_os_str(), path_var) {
                    return Ok(Located {
                        path: found,
                        source,
                    });
                }
                if is_executable(&path) {
                    return Ok(Located {
                        path: Path::new(".").join(&path),
                        source,
                    });
                }
            } else if is_executable(&path) {
                return Ok(Located { path, source });
            }
            Err(missing(format!(
                "{} is {}, which is not an executable file",
                source.describe(tool),
                path.display()
            )))
        }
        None => search_path(OsStr::new(tool.name()), path_var)
            .map(|path| Located {
                path,
                source: Source::Path,
            })
            .ok_or_else(|| missing(format!("{} is not on PATH", tool.name()))),
    }
}

/// The value of an environment variable of this process.
fn process_env(name: &str) -> Option<OsString> {
    std::env::var_os(name)
}

/// Runs `find` for both tools and names every one that is missing in a
/// single error.
fn both(mut find: impl FnMut(Tool) -> Result<PathBuf, Error>) -> Result<Tools, Error> {
    let mut missing = Vec::new();
    let mut details = Vec::new();
    let mut one = |tool: Tool| match find(tool) {
        Ok(path) => Ok(Some(path)),
        Err(Error::ToolMissing { tools, detail }) => {
            missing.extend(tools);
            details.push(detail);
            Ok(None)
        }
        Err(other) => Err(other),
    };
    let ffmpeg = one(Tool::Ffmpeg)?;
    let ffprobe = one(Tool::Ffprobe)?;
    match (ffmpeg, ffprobe) {
        (Some(ffmpeg), Some(ffprobe)) => Ok(Tools { ffmpeg, ffprobe }),
        _ => Err(Error::ToolMissing {
            tools: missing,
            detail: details.join("; "),
        }),
    }
}

/// Finds both tools the way [`lint`](crate::lint) documents: the explicit
/// path, then `VIDLINT_FFMPEG` or `VIDLINT_FFPROBE`, then `PATH`.
pub(crate) fn locate_both(ffmpeg: Option<&Path>, ffprobe: Option<&Path>) -> Result<Tools, Error> {
    locate_both_with(ffmpeg, ffprobe, &process_env)
}

pub(crate) fn locate_both_with(
    ffmpeg: Option<&Path>,
    ffprobe: Option<&Path>,
    env: &dyn Fn(&str) -> Option<OsString>,
) -> Result<Tools, Error> {
    both(|tool| {
        let (explicit, variable) = match tool {
            Tool::Ffmpeg => (ffmpeg, "VIDLINT_FFMPEG"),
            Tool::Ffprobe => (ffprobe, "VIDLINT_FFPROBE"),
        };
        locate(tool, explicit, &[variable], env).map(|located| located.path)
    })
}

/// The version in the first line of what `ffmpeg -version` or
/// `ffprobe -version` prints: the word after `ffmpeg version `. `None` when
/// the text is not from that program.
fn parse_version(tool: Tool, output: &str) -> Option<String> {
    let first = output.lines().next()?;
    let rest = first.strip_prefix(tool.name())?.strip_prefix(" version ")?;
    let version: String = rest
        .split_whitespace()
        .next()?
        .chars()
        .filter(|c| !c.is_control())
        .take(80)
        .collect();
    (!version.is_empty()).then_some(version)
}

/// Asks a program for its version by running it with `-version`, and
/// returns the version it reports, for example `6.1.1-3ubuntu5`.
///
/// This is also the test that a program is the tool it is taken for: the
/// answer must start with `ffmpeg version ` or `ffprobe version `, followed
/// by the version, and the exit status must be 0.
///
/// The program gets `limit` to answer, but never more than
/// [`VERSION_LIMIT`].
///
/// # Errors
///
/// [`Error::ToolMissing`] with the one tool when the program cannot be
/// started or does not answer the way the tool does; `detail` says which.
/// A program that is not ffmpeg, or an ffmpeg that cannot start for want of
/// a shared library, is in this way a missing tool and not a fault in a
/// file being checked. [`Error::Timeout`] when it does not answer in time.
/// [`Error::Usage`] when the path holds a NUL character, as for [`run`].
pub fn version(tool: Tool, program: &Path, limit: Duration) -> Result<String, Error> {
    version_within(tool, program, limit, VERSION_LIMIT)
}

/// [`version`] with the longest wait as an argument: the program gets
/// `limit` to answer, but never more than `longest`.
fn version_within(
    tool: Tool,
    program: &Path,
    limit: Duration,
    longest: Duration,
) -> Result<String, Error> {
    let missing = |detail: String| Error::ToolMissing {
        tools: vec![tool.name().to_string()],
        detail,
    };
    let not_the_tool = || {
        missing(format!(
            "{} does not answer `-version` the way {tool} does",
            program.display()
        ))
    };
    match run(program, &["-version"], limit.min(longest)) {
        Ok(answer) => parse_version(tool, &String::from_utf8_lossy(&answer.stdout))
            .filter(|_| answer.status.success())
            .ok_or_else(not_the_tool),
        Err(Error::ToolMissing { detail, .. }) => Err(missing(detail)),
        // More output than any version text has.
        Err(Error::ToolOutput { .. }) => Err(not_the_tool()),
        Err(other) => Err(other),
    }
}

/// Asks each tool for its version, so that a program that is not ffmpeg is
/// reported as a missing tool before anything is decoded.
pub(crate) fn verify(tools: &Tools, timeout: Duration) -> Result<(), Error> {
    both(|tool| {
        let program = match tool {
            Tool::Ffmpeg => &tools.ffmpeg,
            Tool::Ffprobe => &tools.ffprobe,
        };
        version(tool, program, timeout).map(|_| program.clone())
    })
    .map(|_| ())
}

/// The input path as an ffmpeg URL that is always read as a local file.
///
/// The `file:` prefix stops ffmpeg from reading a leading `-` as an option
/// or a `name:` prefix as a protocol.
pub(crate) fn file_url(path: &Path) -> OsString {
    let mut url = OsString::from("file:");
    url.push(path.as_os_str());
    url
}

/// Kills and reaps the child when dropped, so that no path out of a run
/// leaves a process behind.
struct Guard(Child);

impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// How a tool run ended.
#[derive(Debug)]
pub(crate) struct Finished {
    pub status: ExitStatus,
    /// The tool's error output, at most 64 KiB of it.
    pub stderr: String,
}

/// What a program that ran to its end printed, and how it ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Captured {
    /// The exit status. A program that exits with a failure status has
    /// still run: that is not an [`Error`].
    pub status: ExitStatus,
    /// Everything it wrote to standard output.
    pub stdout: Vec<u8>,
    /// What it wrote to standard error, as text. Only the first 64 KiB are
    /// kept.
    pub stderr: String,
}

fn tool_name(program: &Path) -> String {
    program
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| program.display().to_string())
}

/// Runs a tool and hands its standard output to `sink` in chunks as it
/// arrives.
///
/// The tool is killed when the deadline passes, when `sink` returns an
/// error, and on any other early return. The deadline also covers the wait
/// for the tool's output streams to close after it has exited, so a process
/// the tool left behind cannot hold the run open.
pub(crate) fn run_streaming<S, F>(
    program: &Path,
    args: &[S],
    timeout: Duration,
    mut sink: F,
) -> Result<Finished, Error>
where
    S: AsRef<OsStr>,
    F: FnMut(&[u8]) -> Result<(), Error>,
{
    let name = tool_name(program);
    // An absurdly long limit must not overflow the clock arithmetic below.
    let timeout = timeout.min(LONGEST_TIMEOUT);
    let timed_out = || Error::Timeout {
        tool: name.clone(),
        seconds: timeout.as_secs(),
    };
    // Whatever stops a program from starting, a missing file, a file that
    // is not a program, a limit of the system, is a fault of the
    // environment and never of the file being checked. The one exception
    // is a path or an argument that no program can be given, which is the
    // caller's mistake.
    let child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            let detail = format!("cannot start {}: {e}", program.display());
            if e.kind() == std::io::ErrorKind::InvalidInput {
                Error::Usage(detail)
            } else {
                Error::ToolMissing {
                    tools: vec![name.clone()],
                    detail,
                }
            }
        })?;
    let mut guard = Guard(child);
    let (Some(mut stdout), Some(mut stderr)) = (guard.0.stdout.take(), guard.0.stderr.take())
    else {
        return Err(Error::Internal(format!("{name}: pipes were not created")));
    };

    let (sender, receiver) = mpsc::sync_channel::<Vec<u8>>(16);
    let reader = thread::spawn(move || {
        let mut buffer = vec![0u8; 256 * 1024];
        loop {
            match stdout.read(&mut buffer) {
                Ok(0) => break,
                Ok(n) => {
                    if sender.send(buffer[..n].to_vec()).is_err() {
                        break;
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
    });
    let (error_sender, error_receiver) = mpsc::channel::<String>();
    thread::spawn(move || {
        let mut kept = Vec::new();
        let mut buffer = [0u8; 4096];
        loop {
            match stderr.read(&mut buffer) {
                Ok(0) => break,
                Ok(n) => {
                    // Keep reading past the limit so the tool never blocks on a full pipe.
                    let room = STDERR_LIMIT.saturating_sub(kept.len());
                    kept.extend_from_slice(&buffer[..n.min(room)]);
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        let _ = error_sender.send(String::from_utf8_lossy(&kept).into_owned());
    });

    let deadline = Instant::now() + timeout;
    loop {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            return Err(timed_out());
        };
        match receiver.recv_timeout(remaining) {
            Ok(chunk) => sink(&chunk)?,
            Err(RecvTimeoutError::Timeout) => return Err(timed_out()),
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    // Standard output is closed; the tool should now exit.
    let status = loop {
        match guard.0.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    return Err(timed_out());
                }
                thread::sleep(Duration::from_millis(2));
            }
            Err(e) => return Err(Error::Internal(format!("{name}: wait failed: {e}"))),
        }
    };
    let _ = reader.join();
    // The error stream closes when the tool exits, unless a process the tool
    // started still holds it. Waiting for it is under the same deadline.
    let remaining = deadline.saturating_duration_since(Instant::now());
    let stderr = match error_receiver.recv_timeout(remaining) {
        Ok(text) => text,
        Err(RecvTimeoutError::Timeout) => return Err(timed_out()),
        Err(RecvTimeoutError::Disconnected) => String::new(),
    };
    Ok(Finished { status, stderr })
}

/// Runs a program to its end under a time limit and returns what it
/// printed.
///
/// The program is started directly with `args` as its argument vector, with
/// no shell in between and no standard input. When `limit` passes it is
/// killed. The limit covers the whole call, including the wait for the
/// program's output streams to close after it has exited, so a wrapper
/// script that leaves a process behind cannot hold the call open. No path
/// out of this function leaves the program running.
///
/// A failure exit status is not an error here: it is in
/// [`Captured::status`], with the error output beside it.
///
/// # Errors
///
/// [`Error::ToolMissing`] when the program cannot be started, whatever the
/// reason, with one exception: [`Error::Usage`] when the path or an
/// argument holds a NUL character, which no program can be given.
/// [`Error::Timeout`] when it was stopped at the limit; `seconds` is the
/// limit in whole seconds. [`Error::ToolOutput`] when it wrote more than
/// 64 MiB to standard output.
pub fn run<S: AsRef<OsStr>>(
    program: &Path,
    args: &[S],
    limit: Duration,
) -> Result<Captured, Error> {
    let mut stdout = Vec::new();
    let name = tool_name(program);
    let finished = run_streaming(program, args, limit, |chunk| {
        if stdout.len() + chunk.len() > CAPTURE_LIMIT {
            return Err(Error::ToolOutput {
                tool: name.clone(),
                detail: format!(
                    "{} wrote more than {CAPTURE_LIMIT} bytes to standard output",
                    program.display()
                ),
            });
        }
        stdout.extend_from_slice(chunk);
        Ok(())
    })?;
    Ok(Captured {
        status: finished.status,
        stdout,
        stderr: finished.stderr,
    })
}

/// Turns a tool's error output into message lines that are the same on
/// every run: the `[name @ 0x55d0c0ffee]` prefixes carry a memory address
/// and are removed, as is the input URL. On Windows the address is printed
/// without `0x`, as `[name @ 000001abebc2d140]`.
pub(crate) fn clean_lines(stderr: &str, url: &OsStr) -> Vec<String> {
    let url = url.to_string_lossy();
    stderr
        .lines()
        .filter_map(|line| {
            let mut line = line.trim();
            if line.starts_with('[') {
                if let Some(end) = line.find("] ") {
                    if line[..end]
                        .rsplit_once(" @ ")
                        .is_some_and(|(_, address)| is_address(address))
                    {
                        line = line[end + 2..].trim();
                    }
                }
            }
            let line = line
                .strip_prefix(url.as_ref())
                .map(|rest| rest.trim_start_matches(':').trim())
                .unwrap_or(line);
            let line: String = line.chars().filter(|c| !c.is_control()).take(300).collect();
            (!line.is_empty()).then_some(line)
        })
        .collect()
}

/// Whether `text` is a memory address as a C library prints one: hexadecimal
/// digits, with or without `0x` in front.
fn is_address(text: &str) -> bool {
    let digits = text.strip_prefix("0x").unwrap_or(text);
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_url_keeps_odd_names_as_data() {
        assert_eq!(file_url(Path::new("-i.mp4")), OsString::from("file:-i.mp4"));
        assert_eq!(
            file_url(Path::new("concat:a|b")),
            OsString::from("file:concat:a|b")
        );
        assert_eq!(
            file_url(Path::new("my clip.mp4")),
            OsString::from("file:my clip.mp4")
        );
    }

    #[test]
    fn clean_lines_removes_addresses_and_the_input_name() {
        let url = OsString::from("file:a b.mp4");
        let stderr = "[mov,mp4,m4a,3gp,3g2,mj2 @ 0x55d0c0ffee] moov atom not found\n\
                      file:a b.mp4: Invalid data found when processing input\n\n\
                      [h264 @ 0x7f00] error while decoding MB 3 4\n\
                      [h264 @ 000001abebc2d140] Reference 3 >= 2\n\
                      [mail @ home] not an address\n\
                      [not a prefix] kept as is\n";
        assert_eq!(
            clean_lines(stderr, &url),
            [
                "moov atom not found",
                "Invalid data found when processing input",
                "error while decoding MB 3 4",
                "Reference 3 >= 2",
                "[mail @ home] not an address",
                "[not a prefix] kept as is"
            ]
        );
        assert!(clean_lines("", &url).is_empty());
        assert_eq!(clean_lines(&"x".repeat(1000), &url)[0].len(), 300);
    }

    /// An environment made of the given variables and nothing else.
    fn env_of<'a>(vars: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<OsString> + 'a {
        move |name| {
            vars.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| OsString::from(value))
        }
    }

    fn missing(result: Result<Located, Error>) -> (Vec<String>, String) {
        match result {
            Err(Error::ToolMissing { tools, detail }) => (tools, detail),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn tools_have_names_and_options() {
        assert_eq!(
            (Tool::Ffmpeg.name(), Tool::Ffmpeg.option()),
            ("ffmpeg", "--ffmpeg")
        );
        assert_eq!(
            (Tool::Ffprobe.name(), Tool::Ffprobe.option()),
            ("ffprobe", "--ffprobe")
        );
        assert_eq!(Tool::Ffprobe.to_string(), "ffprobe");
        assert_eq!(Source::Explicit.describe(Tool::Ffprobe), "--ffprobe");
        assert_eq!(
            Source::Variable("MY_FFMPEG".into()).describe(Tool::Ffmpeg),
            "MY_FFMPEG"
        );
        assert_eq!(Source::Path.describe(Tool::Ffmpeg), "PATH");
    }

    #[test]
    fn missing_tools_are_reported_together() {
        let env = env_of(&[("PATH", "/nonexistent-dir-for-vidlint-tests")]);
        let err = locate_both_with(None, None, &env).unwrap_err();
        match err {
            Error::ToolMissing { tools, detail } => {
                assert_eq!(tools, ["ffmpeg", "ffprobe"]);
                assert_eq!(detail, "ffmpeg is not on PATH; ffprobe is not on PATH");
            }
            other => panic!("unexpected {other:?}"),
        }
        let err = locate_both_with(None, None, &env_of(&[])).unwrap_err();
        assert_eq!(err.exit_code(), 2);
    }

    #[test]
    fn nothing_is_found_without_a_path() {
        for vars in [
            &[][..],
            &[("PATH", "")][..],
            &[("PATH", "/no/such/dir")][..],
        ] {
            let (tools, detail) = missing(locate(Tool::Ffprobe, None, &[], &env_of(vars)));
            assert_eq!(tools, ["ffprobe"]);
            assert_eq!(detail, "ffprobe is not on PATH");
        }
        assert_eq!(search_path(OsStr::new("ffmpeg"), None), None);
    }

    #[test]
    fn only_a_single_file_name_counts_as_a_bare_name() {
        for bare in ["ffmpeg", "ffmpeg6", "ffmpeg.exe"] {
            assert!(is_bare_name(Path::new(bare)), "{bare}");
        }
        for not_bare in [
            "./ffmpeg",
            "bin/ffmpeg",
            "/usr/bin/ffmpeg",
            "..",
            ".",
            "/",
            "",
        ] {
            assert!(!is_bare_name(Path::new(not_bare)), "{not_bare}");
        }
    }

    #[test]
    fn on_windows_exe_is_tried_first_unless_the_name_has_it() {
        let names = |name: &str, windows: bool| -> Vec<String> {
            candidates(OsStr::new(name), windows)
                .iter()
                .map(|n| n.to_string_lossy().into_owned())
                .collect()
        };
        assert_eq!(names("ffmpeg", true), ["ffmpeg.exe", "ffmpeg"]);
        // A dot in the name is not an extension: `ffmpeg-6.1` is `ffmpeg-6.1.exe`.
        assert_eq!(names("ffmpeg-6.1", true), ["ffmpeg-6.1.exe", "ffmpeg-6.1"]);
        assert_eq!(names("ffmpeg.exe", true), ["ffmpeg.exe"]);
        assert_eq!(names("FFMPEG.EXE", true), ["FFMPEG.EXE"]);
        assert_eq!(names("ffmpeg", false), ["ffmpeg"]);
        assert_eq!(names("ffmpeg.exe", false), ["ffmpeg.exe"]);
    }

    #[test]
    fn a_named_program_that_is_not_there_says_who_named_it() {
        let env = env_of(&[
            ("MINE_FFPROBE", "/no/such/ffprobe"),
            ("OTHER_FFPROBE", "/elsewhere/ffprobe"),
        ]);
        let (tools, detail) = missing(locate(
            Tool::Ffmpeg,
            Some(Path::new("/no/such/ffmpeg")),
            &[],
            &env,
        ));
        assert_eq!(tools, ["ffmpeg"]);
        assert_eq!(
            detail,
            "--ffmpeg is /no/such/ffmpeg, which is not an executable file"
        );
        // The first variable that is set is the choice, right or wrong.
        let (tools, detail) = missing(locate(
            Tool::Ffprobe,
            None,
            &["UNSET_FFPROBE", "MINE_FFPROBE", "OTHER_FFPROBE"],
            &env,
        ));
        assert_eq!(tools, ["ffprobe"]);
        assert_eq!(
            detail,
            "MINE_FFPROBE is /no/such/ffprobe, which is not an executable file"
        );
        // Both at once, as `lint` reports them.
        let env = env_of(&[("VIDLINT_FFPROBE", "/no/such/ffprobe")]);
        let err = locate_both_with(Some(Path::new("/no/such/ffmpeg")), None, &env).unwrap_err();
        match err {
            Error::ToolMissing { tools, detail } => {
                assert_eq!(tools, ["ffmpeg", "ffprobe"]);
                assert!(detail.contains("--ffmpeg is /no/such/ffmpeg"));
                assert!(detail.contains("VIDLINT_FFPROBE is /no/such/ffprobe"));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn the_version_is_the_word_after_version() {
        assert_eq!(
            parse_version(
                Tool::Ffmpeg,
                "ffmpeg version 6.1.1-3ubuntu5 Copyright (c) 2000-2023 the FFmpeg developers\nbuilt with gcc 13\n"
            )
            .as_deref(),
            Some("6.1.1-3ubuntu5")
        );
        assert_eq!(
            parse_version(Tool::Ffprobe, "ffprobe version N-112233-gabcdef0 Copyright").as_deref(),
            Some("N-112233-gabcdef0")
        );
        // Another program, or ffmpeg's text where ffprobe's is expected.
        for (tool, text) in [
            (Tool::Ffprobe, "ffmpeg version 6.1.1 Copyright"),
            (Tool::Ffmpeg, "GNU bash, version 5.2"),
            (Tool::Ffmpeg, "ffmpeg version "),
            (Tool::Ffmpeg, "ffmpeg version"),
            (Tool::Ffmpeg, "\nffmpeg version 6.1.1"),
            (Tool::Ffmpeg, ""),
        ] {
            assert_eq!(parse_version(tool, text), None, "{text:?}");
        }
        // A version is one short word without control characters.
        let long = format!("ffmpeg version {}\u{1b}[2J", "9".repeat(200));
        let version = parse_version(Tool::Ffmpeg, &long).unwrap();
        assert_eq!(version, "9".repeat(80));
    }

    #[cfg(unix)]
    mod with_processes {
        use super::*;
        use std::os::unix::fs::PermissionsExt;

        fn sh() -> Option<PathBuf> {
            let path = PathBuf::from("/bin/sh");
            path.is_file().then_some(path)
        }

        fn args(script: &str) -> [&str; 2] {
            ["-c", script]
        }

        /// A fresh directory for one test.
        fn scratch(name: &str) -> PathBuf {
            let dir =
                std::env::temp_dir().join(format!("vidlint-tools-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            dir
        }

        /// Writes an executable file. It is not run here, so nothing waits
        /// for it to become startable.
        fn executable(dir: &Path, name: &str, content: &[u8]) -> PathBuf {
            let path = dir.join(name);
            std::fs::write(&path, content).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            path
        }

        #[test]
        fn explicit_choice_beats_variables_in_order_beats_path() {
            let dir = scratch("order");
            let (a, b, c) = (dir.join("a"), dir.join("b"), dir.join("c"));
            for sub in [&a, &b, &c] {
                std::fs::create_dir_all(sub).unwrap();
                executable(sub, "ffmpeg", b"#!/bin/sh\n");
            }
            let on_path = c.to_str().unwrap();
            let in_first = a.join("ffmpeg");
            let in_second = b.join("ffmpeg");
            let vars = [
                ("PATH", on_path),
                ("FIRST", in_first.to_str().unwrap()),
                ("SECOND", in_second.to_str().unwrap()),
            ];
            let env = env_of(&vars);
            let names = ["FIRST", "SECOND"];

            let explicit = executable(&dir, "chosen", b"#!/bin/sh\n");
            let found = locate(Tool::Ffmpeg, Some(&explicit), &names, &env).unwrap();
            assert_eq!((found.path, found.source), (explicit, Source::Explicit));

            let found = locate(Tool::Ffmpeg, None, &names, &env).unwrap();
            assert_eq!(found.path, in_first);
            assert_eq!(found.source, Source::Variable("FIRST".into()));

            // The order of the names decides, not the order of the environment.
            let found = locate(Tool::Ffmpeg, None, &["SECOND", "FIRST"], &env).unwrap();
            assert_eq!(found.path, in_second);
            assert_eq!(found.source, Source::Variable("SECOND".into()));

            // A variable that is not set, or is empty, is passed over.
            let vars = [
                ("PATH", on_path),
                ("FIRST", ""),
                ("SECOND", in_second.to_str().unwrap()),
            ];
            let found = locate(Tool::Ffmpeg, None, &names, &env_of(&vars)).unwrap();
            assert_eq!(found.source, Source::Variable("SECOND".into()));

            // No variable named, or none set: PATH. Only the named ones are read.
            let found = locate(Tool::Ffmpeg, None, &[], &env).unwrap();
            assert_eq!((found.path, found.source), (c.join("ffmpeg"), Source::Path));
            let found = locate(Tool::Ffmpeg, None, &["THIRD"], &env).unwrap();
            assert_eq!(found.source, Source::Path);

            // The other tool is not in any of these places.
            let (tools, detail) = missing(locate(Tool::Ffprobe, None, &[], &env));
            assert_eq!(
                (tools, detail.as_str()),
                (vec!["ffprobe".to_string()], "ffprobe is not on PATH")
            );
            let _ = std::fs::remove_dir_all(&dir);
        }

        #[test]
        fn path_is_searched_in_order_and_only_for_files_that_can_run() {
            let dir = scratch("search");
            let (first, second) = (dir.join("first"), dir.join("second"));
            std::fs::create_dir_all(&first).unwrap();
            std::fs::create_dir_all(&second).unwrap();
            // In the first directory: a file without the executable bit and
            // a directory of the wanted name. Neither is a program.
            std::fs::write(first.join("ffprobe"), b"").unwrap();
            std::fs::create_dir_all(first.join("ffmpeg")).unwrap();
            executable(&second, "ffprobe", b"#!/bin/sh\n");
            executable(&second, "ffmpeg", b"#!/bin/sh\n");
            // An empty entry is not the working directory.
            let path_var =
                std::env::join_paths([Path::new(""), first.as_path(), second.as_path()]).unwrap();
            for name in ["ffmpeg", "ffprobe"] {
                assert_eq!(
                    search_path(OsStr::new(name), Some(&path_var)),
                    Some(second.join(name)),
                    "{name}"
                );
            }
            assert_eq!(search_path(OsStr::new("ffplay"), Some(&path_var)), None);
            let _ = std::fs::remove_dir_all(&dir);
        }

        #[test]
        fn a_bare_name_is_looked_up_on_path_and_gets_a_directory_part() {
            let Some(sh) = sh() else { return };
            let env = env_of(&[("PATH", "/bin"), ("NAMED", "sh")]);
            let found = locate(Tool::Ffmpeg, Some(Path::new("sh")), &[], &env).unwrap();
            assert_eq!((found.path, found.source), (sh.clone(), Source::Explicit));
            let found = locate(Tool::Ffmpeg, None, &["NAMED"], &env).unwrap();
            assert_eq!(found.path, sh);
            // Both tools at once, as `lint` finds them.
            let env = env_of(&[("PATH", "/bin"), ("VIDLINT_FFPROBE", "/bin/sh")]);
            let tools = locate_both_with(Some(Path::new("sh")), None, &env).unwrap();
            assert_eq!((tools.ffmpeg, tools.ffprobe), (sh.clone(), sh));
            let empty = env_of(&[("VIDLINT_FFMPEG", "")]);
            assert!(locate_both_with(None, None, &empty).is_err());
        }

        #[test]
        fn output_is_captured_and_status_and_stderr_returned() {
            let Some(sh) = sh() else { return };
            let done = run(
                &sh,
                &args("printf 'hello'; printf 'oops\\n' >&2; exit 3"),
                Duration::from_secs(20),
            )
            .unwrap();
            assert_eq!(done.stdout, b"hello");
            assert_eq!(done.stderr, "oops\n");
            assert_eq!(done.status.code(), Some(3));
            assert!(!done.status.success());
        }

        #[test]
        fn a_program_gets_no_standard_input() {
            let Some(sh) = sh() else { return };
            // `cat` would wait for ever on an open terminal or pipe.
            let done = run(&sh, &args("cat; printf done"), Duration::from_secs(20)).unwrap();
            assert_eq!(done.stdout, b"done");
        }

        #[test]
        fn the_longest_possible_limit_is_accepted() {
            let Some(sh) = sh() else { return };
            let done = run(&sh, &args("printf ok"), Duration::MAX).unwrap();
            assert!(done.status.success());
            assert_eq!(done.stdout, b"ok");
        }

        #[test]
        fn a_hanging_tool_is_killed_at_the_deadline() {
            let Some(sh) = sh() else { return };
            let started = Instant::now();
            let err = run(&sh, &args("exec sleep 30"), Duration::from_millis(300)).unwrap_err();
            assert!(matches!(err, Error::Timeout { .. }), "{err:?}");
            assert!(started.elapsed() < Duration::from_secs(10));
        }

        #[test]
        fn a_timeout_names_the_program_and_the_limit() {
            let Some(sh) = sh() else { return };
            let err = run(&sh, &args("exec sleep 30"), Duration::from_millis(1200)).unwrap_err();
            assert_eq!(
                err,
                Error::Timeout {
                    tool: "sh".into(),
                    seconds: 1
                }
            );
        }

        #[test]
        fn a_tool_that_closes_its_output_but_keeps_running_is_killed() {
            let Some(sh) = sh() else { return };
            let started = Instant::now();
            let err = run(
                &sh,
                &args("exec >&- 2>&-; exec sleep 30"),
                Duration::from_millis(300),
            )
            .unwrap_err();
            assert!(matches!(err, Error::Timeout { .. }), "{err:?}");
            assert!(started.elapsed() < Duration::from_secs(10));
        }

        #[test]
        fn a_tool_whose_child_keeps_the_error_stream_open_cannot_outlast_the_limit() {
            let Some(sh) = sh() else { return };
            // The tool exits at once, but a process it started lives on and
            // holds the error stream open. Waiting for that stream to close
            // must stop at the limit as well.
            let started = Instant::now();
            let result = run(
                &sh,
                &args("(sleep 15 >/dev/null) & exit 0"),
                Duration::from_millis(300),
            );
            // Generous for a slow, busy machine, and still far below the 15 s the
            // left-behind process holds the stream open.
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "waited {:?} with a limit of 300 ms",
                started.elapsed()
            );
            assert!(matches!(result, Err(Error::Timeout { .. })), "{result:?}");
        }

        #[test]
        fn a_sink_error_stops_the_tool() {
            let Some(sh) = sh() else { return };
            let started = Instant::now();
            let err = run_streaming(
                &sh,
                &args("while :; do printf 'xxxxxxxxxxxxxxxx'; done"),
                Duration::from_secs(20),
                |_| Err(Error::Internal("stop".into())),
            )
            .unwrap_err();
            assert_eq!(err, Error::Internal("stop".into()));
            assert!(started.elapsed() < Duration::from_secs(10));
        }

        #[test]
        fn a_program_that_is_not_ffmpeg_fails_verification() {
            let Some(sh) = sh() else { return };
            let tools = Tools {
                ffmpeg: sh.clone(),
                ffprobe: PathBuf::from("/no/such/dir/ffprobe"),
            };
            match verify(&tools, Duration::from_secs(20)).unwrap_err() {
                Error::ToolMissing { tools, detail } => {
                    assert_eq!(tools, ["ffmpeg", "ffprobe"]);
                    assert!(detail.contains("does not answer `-version` the way ffmpeg does"));
                    assert!(detail.contains("cannot start /no/such/dir/ffprobe"));
                }
                other => panic!("unexpected {other:?}"),
            }
        }

        #[test]
        fn a_program_that_cannot_be_started_is_a_missing_tool() {
            let none: [&str; 0] = [];
            let err = run(
                Path::new("/no/such/dir/ffmpeg"),
                &none,
                Duration::from_secs(1),
            )
            .unwrap_err();
            assert!(matches!(err, Error::ToolMissing { .. }), "{err:?}");
        }

        #[test]
        fn a_file_that_is_not_a_program_is_a_missing_tool_not_an_internal_error() {
            // Executable by its permissions, but neither a binary nor a
            // script. Linux refuses to start it. macOS hands such a file to
            // the shell, which starts and then fails: there the run reports
            // the failure by its status.
            let dir = scratch("not-a-program");
            let path = executable(&dir, "ffmpeg", b"\x00\x01 not a program");
            let none: [&str; 0] = [];
            match run(&path, &none, Duration::from_secs(5)) {
                Err(err) => {
                    match &err {
                        Error::ToolMissing { tools, detail } => {
                            assert_eq!(tools, &["ffmpeg"]);
                            assert!(
                                detail.starts_with(&format!("cannot start {}: ", path.display())),
                                "{detail}"
                            );
                        }
                        other => panic!("unexpected {other:?}"),
                    }
                    assert_eq!((err.exit_code(), err.kind()), (2, "environment"));
                }
                Ok(captured) => assert!(!captured.status.success(), "{captured:?}"),
            }
            // Asking it for its version is a missing tool on every system.
            let err = version(Tool::Ffmpeg, &path, Duration::from_secs(5)).unwrap_err();
            assert!(matches!(err, Error::ToolMissing { .. }), "{err:?}");
            assert_eq!((err.exit_code(), err.kind()), (2, "environment"));
            let _ = std::fs::remove_dir_all(&dir);
        }

        #[test]
        fn an_argument_no_program_can_be_given_is_the_callers_mistake() {
            let Some(sh) = sh() else { return };
            // A NUL character ends a string for the system, so it cannot be
            // part of an argument. The program is there and is not at fault.
            let err = run(&sh, &args("printf a\0b"), Duration::from_secs(5)).unwrap_err();
            match &err {
                Error::Usage(message) => assert!(
                    message.starts_with(&format!("cannot start {}: ", sh.display())),
                    "{message}"
                ),
                other => panic!("unexpected {other:?}"),
            }
            assert_eq!((err.exit_code(), err.kind()), (2, "usage"));
            assert!(!err.to_string().contains("not found"), "{err}");
        }

        /// Writes a shell script with this body and returns its path once
        /// it can be started.
        fn answering(dir: &Path, name: &str, body: &str) -> PathBuf {
            let path = executable(dir, name, format!("#!/bin/sh\n{body}\n").as_bytes());
            // A script written a moment ago can be refused as busy while
            // another thread of the test binary is starting a process.
            for _ in 0..500 {
                match Command::new(&path)
                    .arg("-probe")
                    .stdin(Stdio::null())
                    .output()
                {
                    Ok(_) => return path,
                    Err(_) => thread::sleep(Duration::from_millis(10)),
                }
            }
            panic!("{} cannot be started", path.display());
        }

        #[test]
        fn the_version_of_a_tool_is_read_from_its_answer() {
            if sh().is_none() {
                return;
            }
            let dir = scratch("version");
            let limit = Duration::from_secs(20);
            let good = answering(
                &dir,
                "good",
                "[ \"$1\" = -version ] && echo 'ffprobe version 7.0.2-static https://example.org Copyright'",
            );
            assert_eq!(
                version(Tool::Ffprobe, &good, limit).as_deref(),
                Ok("7.0.2-static")
            );
            // The same program is not ffmpeg.
            let (tools, detail) = match version(Tool::Ffmpeg, &good, limit) {
                Err(Error::ToolMissing { tools, detail }) => (tools, detail),
                other => panic!("unexpected {other:?}"),
            };
            assert_eq!(tools, ["ffmpeg"]);
            assert_eq!(
                detail,
                format!(
                    "{} does not answer `-version` the way ffmpeg does",
                    good.display()
                )
            );
            // The right words with a failure status are not an answer.
            let failing = answering(&dir, "failing", "echo 'ffmpeg version 1.0'; exit 1");
            assert!(matches!(
                version(Tool::Ffmpeg, &failing, limit),
                Err(Error::ToolMissing { .. })
            ));
            // No version after the words is not an answer either.
            let bare = answering(&dir, "bare", "echo 'ffmpeg version '");
            assert!(matches!(
                version(Tool::Ffmpeg, &bare, limit),
                Err(Error::ToolMissing { .. })
            ));
            let _ = std::fs::remove_dir_all(&dir);
        }

        #[test]
        fn a_tool_that_does_not_answer_is_stopped_at_the_limit() {
            if sh().is_none() {
                return;
            }
            let dir = scratch("version-hangs");
            let hanging = answering(&dir, "hanging", "[ \"$1\" = -version ] && exec sleep 30");
            let started = Instant::now();
            let err = version(Tool::Ffmpeg, &hanging, Duration::from_millis(300)).unwrap_err();
            assert!(
                matches!(&err, Error::Timeout { tool, .. } if tool == "hanging"),
                "{err:?}"
            );
            assert!(started.elapsed() < Duration::from_secs(10));
            let _ = std::fs::remove_dir_all(&dir);
        }

        #[test]
        fn the_wait_for_a_version_is_short_whatever_the_caller_allows() {
            if sh().is_none() {
                return;
            }
            // The 20 s are not waited out here: the same rule is tried with
            // a shorter longest wait.
            assert_eq!(VERSION_LIMIT, Duration::from_secs(20));
            let dir = scratch("version-longest-wait");
            let hanging = answering(&dir, "hanging", "[ \"$1\" = -version ] && exec sleep 30");
            let started = Instant::now();
            let err = version_within(
                Tool::Ffmpeg,
                &hanging,
                Duration::from_secs(30),
                Duration::from_millis(300),
            )
            .unwrap_err();
            assert!(matches!(err, Error::Timeout { .. }), "{err:?}");
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "waited {:?} with a longest wait of 300 ms",
                started.elapsed()
            );
            // A limit below the longest wait is the limit.
            let started = Instant::now();
            let err = version_within(
                Tool::Ffmpeg,
                &hanging,
                Duration::from_millis(300),
                Duration::from_secs(30),
            )
            .unwrap_err();
            assert!(matches!(err, Error::Timeout { .. }), "{err:?}");
            assert!(started.elapsed() < Duration::from_secs(10));
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
