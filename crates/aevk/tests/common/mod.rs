//! Helpers shared by the integration tests.
//!
//! Tests that need a real ffmpeg call [`tools_or_skip`] first: when ffmpeg, ffprobe or a needed
//! encoder is missing they print a note and return early, unless `AEVK_REQUIRE_FFMPEG=1` is set,
//! in which case they fail. Tests of the failure paths use stand-in programs instead
//! ([`stand_ins`], Unix only), so they run on a machine without ffmpeg too.

#![allow(dead_code)]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;
use std::time::Duration;

use aevk::env::{self, EnvVars, ToolChoice, Tools};

/// The directory of this crate.
pub fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// A file of this crate, as text.
pub fn read(relative: &str) -> String {
    let path = crate_dir().join(relative);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// A fresh, empty directory for one test, inside the build's temporary directory.
pub fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("aevk-tests")
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    dir
}

/// The names of everything in a directory, hidden files included, sorted.
pub fn listing(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// The `aevk` command, with no standard input.
pub fn aevk() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_aevk"));
    command.stdin(Stdio::null());
    command
}

/// The `aevk` command in an environment where no ffmpeg can be found: `PATH` is an empty
/// directory and none of the four variables that can name a program is set.
pub fn aevk_without_tools(empty_dir: &Path) -> Command {
    let mut command = aevk();
    command.env("PATH", empty_dir);
    for variable in [
        env::FFMPEG_VAR,
        env::FFPROBE_VAR,
        env::VIDLINT_FFMPEG_VAR,
        env::VIDLINT_FFPROBE_VAR,
    ] {
        command.env_remove(variable);
    }
    command
}

/// Standard output that takes nothing: every write to it fails with "no space left". `None`
/// where there is no such device.
pub fn full_device() -> Option<Stdio> {
    let device = std::fs::OpenOptions::new()
        .write(true)
        .open("/dev/full")
        .ok()?;
    Some(Stdio::from(device))
}

pub fn run(command: &mut Command) -> Output {
    command.output().expect("run aevk")
}

pub fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

pub fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

pub fn code(output: &Output) -> i32 {
    output.status.code().expect("aevk exits with a code")
}

pub fn json(output: &Output) -> serde_json::Value {
    serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|e| panic!("stdout is not JSON ({e}): {}", stdout(output)))
}

pub fn path_str(path: &Path) -> &str {
    path.to_str().expect("test paths are UTF-8")
}

/// The real ffmpeg and ffprobe, when both are present and ffmpeg has the encoders the demo uses.
/// Otherwise prints a note that the named test was skipped and returns `None`.
///
/// The note is written straight to standard error so that it shows even though the test passes.
pub fn tools_or_skip(test: &str) -> Option<&'static Tools> {
    static FOUND: OnceLock<Result<Tools, String>> = OnceLock::new();
    let found = FOUND.get_or_init(|| {
        env::require(
            &ToolChoice::default(),
            &EnvVars::from_process(),
            Duration::from_secs(30),
            &[aevk::encode::VIDEO_ENCODER, aevk::encode::AUDIO_ENCODER],
        )
        .map_err(|e| e.to_string())
    });
    match found {
        Ok(tools) => Some(tools),
        Err(why) => {
            // A CI job that must not skip sets AEVK_REQUIRE_FFMPEG=1.
            let required = std::env::var_os("AEVK_REQUIRE_FFMPEG").is_some_and(|v| v == "1");
            assert!(
                !required,
                "{test} needs ffmpeg and AEVK_REQUIRE_FFMPEG=1 is set: {why}"
            );
            let first = why.lines().next().unwrap_or_default();
            let line = format!("note: skipped {test}: {first}\n");
            let _ = std::io::stderr().lock().write_all(line.as_bytes());
            None
        }
    }
}

/// Stand-ins for ffmpeg and ffprobe: shell scripts that answer `-version` and `-encoders` the way
/// the real programs do and then misbehave in one chosen way.
#[cfg(unix)]
pub struct StandIns {
    /// Writes a few bytes to its output file, reads part of its input and exits with status 1.
    pub ffmpeg_that_fails: PathBuf,
    /// Never reads its input and never exits on its own.
    pub ffmpeg_that_stalls: PathBuf,
    /// A wrapper script: it starts another process that never reads the input, and waits for it.
    /// Killing the script leaves that process running, with the pipe still open, for half a
    /// minute.
    pub ffmpeg_wrapper_that_stalls: PathBuf,
    /// Reads all input, writes a file that is not a video and exits with status 0.
    pub ffmpeg_that_writes_rubbish: PathBuf,
    /// Reads all input, writes nothing and exits with status 0.
    pub ffmpeg_that_writes_nothing: PathBuf,
    /// Lists encoders, but not libx264.
    pub ffmpeg_without_h264: PathBuf,
    /// Answers `-version` and nothing else.
    pub ffprobe: PathBuf,
    /// Answers `-version` as ffprobe does, and every other question with text that is not what
    /// ffprobe prints, with status 0.
    pub ffprobe_that_prints_rubbish: PathBuf,
}

#[cfg(unix)]
const ANSWERS: &str = r#"#!/bin/sh
case "$1" in
  -version) echo "ffmpeg version 0.0-standin Copyright (c) nobody"; exit 0 ;;
esac
if [ "$2" = "-encoders" ]; then
  echo "Encoders:"
  echo " V..... = Video"
  echo " ------"
  echo " V....D libx264              libx264 H.264 / AVC / MPEG-4 AVC / MPEG-4 part 10 (codec h264)"
  echo " A....D aac                  AAC (Advanced Audio Coding)"
  exit 0
fi
for last; do :; done
out="${last#file:}"
if [ -n "$AEVK_TEST_LOG" ] && [ -e "$out" ]; then
  echo "$out" >> "$AEVK_TEST_LOG"
fi
if [ -n "$AEVK_TEST_PID" ]; then
  echo "$$" > "$AEVK_TEST_PID"
fi
"#;

/// Writes an executable script into `dir` and returns its path once it can be started.
///
/// The script must answer `-version` and exit: it is run that way here, to wait until it is
/// ready.
#[cfg(unix)]
pub fn script(dir: &Path, name: &str, text: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(name);
    std::fs::write(&path, text).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    // A script that was written a moment ago can be refused as "busy" while another
    // thread of the test binary is starting a process. Wait until it runs.
    for _ in 0..500 {
        match Command::new(&path)
            .arg("-version")
            .stdin(Stdio::null())
            .output()
        {
            Ok(_) => return path,
            Err(_) => std::thread::sleep(Duration::from_millis(10)),
        }
    }
    panic!("{} cannot be started", path.display());
}

/// The stand-in programs, written once for the whole test binary.
#[cfg(unix)]
pub fn stand_ins() -> &'static StandIns {
    static MADE: OnceLock<StandIns> = OnceLock::new();
    MADE.get_or_init(|| {
        let dir = scratch(&format!("stand-ins-{}", std::process::id()));
        let script = |name: &str, text: String| -> PathBuf { script(&dir, name, &text) };
        StandIns {
            ffmpeg_that_fails: script(
                "ffmpeg-fails",
                format!(
                    "{ANSWERS}printf 'partial' > \"$out\"\nhead -c 4096 > /dev/null\n\
                     echo '[libx264 @ 0x55d0c0ffee] the stand-in encoder gave up' >&2\nexit 1\n"
                ),
            ),
            ffmpeg_that_stalls: script("ffmpeg-stalls", format!("{ANSWERS}exec sleep 600\n")),
            ffmpeg_wrapper_that_stalls: script(
                "ffmpeg-wrapper-stalls",
                format!("{ANSWERS}sleep 30\n"),
            ),
            ffmpeg_that_writes_rubbish: script(
                "ffmpeg-rubbish",
                format!("{ANSWERS}cat > /dev/null\nprintf 'not a video' > \"$out\"\nexit 0\n"),
            ),
            ffmpeg_that_writes_nothing: script(
                "ffmpeg-nothing",
                format!("{ANSWERS}cat > /dev/null\nexit 0\n"),
            ),
            ffmpeg_without_h264: script(
                "ffmpeg-no-h264",
                ANSWERS.replace("V....D libx264 ", "V....D mpeg4   ") + "exit 1\n",
            ),
            ffprobe: script(
                "ffprobe",
                "#!/bin/sh\necho \"ffprobe version 0.0-standin Copyright (c) nobody\"\n"
                    .to_string(),
            ),
            ffprobe_that_prints_rubbish: script(
                "ffprobe-rubbish",
                "#!/bin/sh\ncase \"$1\" in\n  -version) echo \"ffprobe version 0.0-standin Copyright (c) nobody\"; exit 0 ;;\nesac\necho \"this is not what ffprobe prints\"\nexit 0\n"
                    .to_string(),
            ),
        }
    })
}
