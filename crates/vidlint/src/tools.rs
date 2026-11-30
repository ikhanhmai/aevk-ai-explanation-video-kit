//! Finding and running `ffmpeg` and `ffprobe`.
//!
//! Tools are started directly with an argument vector, never through a
//! shell. Every run has a deadline; a tool that passes it is killed.

use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use crate::error::Error;

/// Bytes of a tool's error output that are kept.
const STDERR_LIMIT: usize = 64 * 1024;
/// Bytes of ffprobe's JSON that are accepted.
const CAPTURE_LIMIT: usize = 64 * 1024 * 1024;

/// Limits longer than this (about a year) are treated as this.
const LONGEST_TIMEOUT: Duration = Duration::from_secs(366 * 24 * 3600);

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

/// Looks a program up in the directories of a `PATH` value.
pub(crate) fn search_path(name: &str, path_var: Option<&OsStr>) -> Option<PathBuf> {
    let path_var = path_var?;
    let names: Vec<String> = if cfg!(windows) && !name.to_ascii_lowercase().ends_with(".exe") {
        vec![format!("{name}.exe"), name.to_string()]
    } else {
        vec![name.to_string()]
    };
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

/// Resolves one tool: an explicit choice wins over the environment variable,
/// which wins over `PATH`. Returns what was tried when nothing was found.
fn resolve_one(
    name: &str,
    explicit: Option<&Path>,
    env_value: Option<OsString>,
    path_var: Option<&OsStr>,
) -> Result<PathBuf, String> {
    let chosen: Option<(PathBuf, String)> = match explicit {
        Some(path) => Some((path.to_path_buf(), format!("--{name}"))),
        None => env_value
            .filter(|v| !v.is_empty())
            .map(|v| (PathBuf::from(v), format!("VIDLINT_{}", name.to_uppercase()))),
    };
    match chosen {
        Some((path, source)) => {
            // A bare name such as `ffmpeg6` is looked up on PATH first, as a
            // shell would, and then in the working directory. The result
            // always has a directory part, because a program started by a
            // bare name is searched for on PATH again and the file that was
            // checked here might not be the one that runs.
            if is_bare_name(&path) {
                if let Some(found) = path.to_str().and_then(|n| search_path(n, path_var)) {
                    return Ok(found);
                }
                if is_executable(&path) {
                    return Ok(Path::new(".").join(&path));
                }
            } else if is_executable(&path) {
                return Ok(path);
            }
            Err(format!(
                "{source} is {}, which is not an executable file",
                path.display()
            ))
        }
        None => search_path(name, path_var).ok_or_else(|| format!("{name} is not on PATH")),
    }
}

/// Finds both tools, and names every one that is missing in a single error.
pub(crate) fn locate(ffmpeg: Option<&Path>, ffprobe: Option<&Path>) -> Result<Tools, Error> {
    let path_var = std::env::var_os("PATH");
    locate_with(
        ffmpeg,
        ffprobe,
        std::env::var_os("VIDLINT_FFMPEG"),
        std::env::var_os("VIDLINT_FFPROBE"),
        path_var.as_deref(),
    )
}

pub(crate) fn locate_with(
    ffmpeg: Option<&Path>,
    ffprobe: Option<&Path>,
    ffmpeg_env: Option<OsString>,
    ffprobe_env: Option<OsString>,
    path_var: Option<&OsStr>,
) -> Result<Tools, Error> {
    let found_ffmpeg = resolve_one("ffmpeg", ffmpeg, ffmpeg_env, path_var);
    let found_ffprobe = resolve_one("ffprobe", ffprobe, ffprobe_env, path_var);
    match (found_ffmpeg, found_ffprobe) {
        (Ok(ffmpeg), Ok(ffprobe)) => Ok(Tools { ffmpeg, ffprobe }),
        (a, b) => {
            let mut tools = Vec::new();
            let mut details = Vec::new();
            for (name, result) in [("ffmpeg", a), ("ffprobe", b)] {
                if let Err(detail) = result {
                    tools.push(name.to_string());
                    details.push(detail);
                }
            }
            Err(Error::ToolMissing {
                tools,
                detail: details.join("; "),
            })
        }
    }
}

/// Asks each tool for its version.
///
/// A program that is not ffmpeg, or an ffmpeg that cannot start (for
/// example for want of a shared library), is then reported as a missing
/// tool instead of as a fault in the file being checked.
pub(crate) fn verify(tools: &Tools, timeout: Duration) -> Result<(), Error> {
    let mut missing = Vec::new();
    let mut details = Vec::new();
    for (name, program) in [("ffmpeg", &tools.ffmpeg), ("ffprobe", &tools.ffprobe)] {
        let limit = timeout.min(Duration::from_secs(20));
        match run_capture(program, &[OsString::from("-version")], limit) {
            Ok((finished, output)) => {
                let text = String::from_utf8_lossy(&output);
                if !finished.status.success() || !text.starts_with(&format!("{name} version ")) {
                    missing.push(name.to_string());
                    details.push(format!(
                        "{} does not answer `-version` the way {name} does",
                        program.display()
                    ));
                }
            }
            Err(Error::ToolMissing { detail, .. }) => {
                missing.push(name.to_string());
                details.push(detail);
            }
            Err(other) => return Err(other),
        }
    }
    if missing.is_empty() {
        Ok(())
    } else {
        Err(Error::ToolMissing {
            tools: missing,
            detail: details.join("; "),
        })
    }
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
pub(crate) fn run_streaming<F>(
    program: &Path,
    args: &[OsString],
    timeout: Duration,
    mut sink: F,
) -> Result<Finished, Error>
where
    F: FnMut(&[u8]) -> Result<(), Error>,
{
    let name = tool_name(program);
    // An absurdly long limit must not overflow the clock arithmetic below.
    let timeout = timeout.min(LONGEST_TIMEOUT);
    let timed_out = || Error::Timeout {
        tool: name.clone(),
        seconds: timeout.as_secs(),
    };
    let child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied => {
                Error::ToolMissing {
                    tools: vec![name.clone()],
                    detail: format!("cannot start {}: {e}", program.display()),
                }
            }
            _ => Error::Internal(format!("cannot start {}: {e}", program.display())),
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

/// Runs a tool and returns all of its standard output.
pub(crate) fn run_capture(
    program: &Path,
    args: &[OsString],
    timeout: Duration,
) -> Result<(Finished, Vec<u8>), Error> {
    let mut output = Vec::new();
    let name = tool_name(program);
    let finished = run_streaming(program, args, timeout, |chunk| {
        if output.len() + chunk.len() > CAPTURE_LIMIT {
            return Err(Error::Internal(format!(
                "{name} wrote more than {CAPTURE_LIMIT} bytes"
            )));
        }
        output.extend_from_slice(chunk);
        Ok(())
    })?;
    Ok((finished, output))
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

    #[test]
    fn missing_tools_are_reported_together() {
        let empty = OsString::from("/nonexistent-dir-for-vidlint-tests");
        let err = locate_with(None, None, None, None, Some(&empty)).unwrap_err();
        match err {
            Error::ToolMissing { tools, detail } => {
                assert_eq!(tools, ["ffmpeg", "ffprobe"]);
                assert!(detail.contains("ffmpeg is not on PATH"));
                assert!(detail.contains("ffprobe is not on PATH"));
            }
            other => panic!("unexpected {other:?}"),
        }
        let err = locate_with(None, None, None, None, None).unwrap_err();
        assert_eq!(err.exit_code(), 2);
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
    fn explicit_path_that_does_not_exist_is_named() {
        let err = locate_with(
            Some(Path::new("/no/such/ffmpeg")),
            None,
            None,
            Some(OsString::from("/no/such/ffprobe")),
            None,
        )
        .unwrap_err();
        match err {
            Error::ToolMissing { tools, detail } => {
                assert_eq!(tools, ["ffmpeg", "ffprobe"]);
                assert!(detail.contains("--ffmpeg is /no/such/ffmpeg"));
                assert!(detail.contains("VIDLINT_FFPROBE is /no/such/ffprobe"));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[cfg(unix)]
    mod with_processes {
        use super::*;

        fn sh() -> Option<PathBuf> {
            let path = PathBuf::from("/bin/sh");
            path.is_file().then_some(path)
        }

        fn args(script: &str) -> Vec<OsString> {
            vec![OsString::from("-c"), OsString::from(script)]
        }

        #[test]
        fn explicit_choice_beats_environment_beats_path() {
            let Some(sh) = sh() else { return };
            let bin = OsString::from("/bin");
            // A bare explicit name is looked up on PATH.
            let tools = locate_with(
                Some(Path::new("sh")),
                Some(&sh),
                Some(OsString::from("/no/such/tool")),
                None,
                Some(&bin),
            )
            .unwrap();
            assert_eq!(tools.ffmpeg, sh);
            assert_eq!(tools.ffprobe, sh);
            // The environment value is used when there is no explicit one.
            let tools = locate_with(
                None,
                None,
                Some(sh.clone().into_os_string()),
                Some(sh.clone().into_os_string()),
                None,
            )
            .unwrap();
            assert_eq!(tools.ffmpeg, sh);
            // An empty environment value is ignored.
            assert!(locate_with(None, None, Some(OsString::new()), None, None).is_err());
        }

        #[test]
        fn output_is_streamed_and_status_and_stderr_returned() {
            let Some(sh) = sh() else { return };
            let (finished, out) = run_capture(
                &sh,
                &args("printf 'hello'; printf 'oops\\n' >&2; exit 3"),
                Duration::from_secs(20),
            )
            .unwrap();
            assert_eq!(out, b"hello");
            assert_eq!(finished.stderr, "oops\n");
            assert_eq!(finished.status.code(), Some(3));
        }

        #[test]
        fn the_longest_possible_limit_is_accepted() {
            let Some(sh) = sh() else { return };
            let (finished, out) = run_capture(&sh, &args("printf ok"), Duration::MAX).unwrap();
            assert!(finished.status.success());
            assert_eq!(out, b"ok");
        }

        #[test]
        fn a_hanging_tool_is_killed_at_the_deadline() {
            let Some(sh) = sh() else { return };
            let started = Instant::now();
            let err =
                run_capture(&sh, &args("exec sleep 30"), Duration::from_millis(300)).unwrap_err();
            assert!(matches!(err, Error::Timeout { .. }), "{err:?}");
            assert!(started.elapsed() < Duration::from_secs(10));
        }

        #[test]
        fn a_tool_that_closes_its_output_but_keeps_running_is_killed() {
            let Some(sh) = sh() else { return };
            let started = Instant::now();
            let err = run_capture(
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
            let result = run_capture(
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
            let err = run_capture(
                Path::new("/no/such/dir/ffmpeg"),
                &[],
                Duration::from_secs(1),
            )
            .unwrap_err();
            assert!(matches!(err, Error::ToolMissing { .. }), "{err:?}");
        }
    }
}
