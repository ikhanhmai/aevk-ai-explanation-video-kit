//! The `aevk` command: `doctor` and `demo`.
//!
//! Exit codes: 0 success; 1 a check ran and found problems; 2 usage or environment problem;
//! 3 internal error.

use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use aevk::encode::{MAX_SIDE, MIN_SIDE};
use aevk::env::{EnvVars, ToolChoice};
use aevk::{demo, doctor, Error, Fps};
use serde_json::{json, Map, Value};

const HELP: &str = "\
aevk: the command of the AI Explanation Video Kit

Usage:
  aevk doctor [OPTIONS]   Check that this machine can render: ffmpeg, its
                          encoders, temporary files, built-in fonts, the demo
  aevk demo [OPTIONS]     Render the bundled six-second example to an MP4 file
  aevk help               Print this help

Options for demo:
  --out <FILE>            Where to write the video (default: demo.mp4); the
                          name must end in .mp4, and a file that is there is
                          replaced when the new one is complete
  --width <PIXELS>        Frame width, an even number from 16 to 4096
                          (default: 1080)
  --height <PIXELS>       Frame height, an even number from 16 to 4096
                          (default: 1920)
  --fps <RATE>            Frames a second, from 1 to 240: a whole number, or a
                          fraction such as 30000/1001 with no part above
                          1001000 (default: 30)
  --threads <N>           Render threads, 1 to 256 (default: one per
                          processor); the frames do not depend on it

Options for doctor and demo:
  --ffmpeg <PATH>         ffmpeg to run (default: $AEVK_FFMPEG, then PATH)
  --ffprobe <PATH>        ffprobe to run (default: $AEVK_FFPROBE, then PATH)
  --timeout <SECONDS>     Limit for each run of ffmpeg or ffprobe, the encode
                          included, 1 to 86400 (default: 600)
  --json                  Print one JSON document on standard output

Options for every command:
  -h, --help              Print this help and do nothing else
  -V, --version           Print the version and do nothing else

Both commands work offline and download nothing. The demo has a silent audio
track: narration is not part of this version.

Exit codes:
  0  success
  1  a check ran and found problems: the layout check of the scene, or the
     lint of the encoded file
  2  usage or environment problem: bad option, ffmpeg missing or failing,
     output that cannot be written, time limit passed
  3  internal error
";

const COMMANDS: &str = "doctor, demo or help";
const DEFAULT_TIMEOUT_SECONDS: u64 = 600;

/// What the command line asked for.
#[derive(Debug, Default)]
struct Cli {
    positionals: Vec<OsString>,
    /// `-h` was given inside a group of short options, such as `-hV`.
    help: bool,
    /// `-V` was given inside a group of short options.
    version: bool,
    json: bool,
    out: Option<PathBuf>,
    width: Option<u32>,
    height: Option<u32>,
    fps: Option<Fps>,
    threads: Option<usize>,
    ffmpeg: Option<PathBuf>,
    ffprobe: Option<PathBuf>,
    timeout: Option<u64>,
    /// Option names that were given, to check them against the command.
    given: Vec<&'static str>,
    problems: Vec<String>,
}

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let code = std::panic::catch_unwind(|| run(args)).unwrap_or_else(|_| {
        complain("aevk: internal error: unexpected failure; this is a bug, please report it with the message above");
        3
    });
    ExitCode::from(code)
}

/// Writes a line to standard error. A closed standard error is ignored: there is nowhere left to
/// report it, and the exit code still tells.
fn complain(text: &str) {
    let _ = writeln!(std::io::stderr().lock(), "{text}");
}

/// Writes to standard output. A closed pipe is not an error.
fn emit(text: &str) -> Result<(), Error> {
    let mut out = std::io::stdout().lock();
    match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
        Err(e) => Err(Error::Output(format!(
            "cannot write to standard output: {e}"
        ))),
    }
}

/// Prints the JSON document of a command: its own keys plus `command`, `ok` and `exit_code`.
fn emit_document(
    command: Option<&str>,
    code: u8,
    mut body: Map<String, Value>,
) -> Result<(), Error> {
    body.insert("command".to_string(), json!(command));
    body.insert("ok".to_string(), json!(code == 0));
    body.insert("exit_code".to_string(), json!(code));
    emit(&format!("{:#}\n", Value::Object(body)))
}

/// Reports an error: the message on standard error, and with `--json` a document that carries it
/// together with what the command had found before it stopped.
fn fail(command: Option<&str>, error: &Error, as_json: bool, mut body: Map<String, Value>) -> u8 {
    let code = error.exit_code();
    complain(&format!("aevk: {error}"));
    if matches!(error, Error::Usage(_)) {
        complain("Try 'aevk --help'.");
    }
    if as_json {
        body.insert(
            "error".to_string(),
            json!({ "kind": error.kind(), "message": error.to_string() }),
        );
        let _ = emit_document(command, code, body);
    }
    code
}

/// The exit code after output was written: a failure to write turns a success into an error.
fn after_output(written: Result<(), Error>, code: u8) -> u8 {
    match written {
        Ok(()) => code,
        Err(error) => {
            complain(&format!("aevk: {error}"));
            if code == 0 {
                error.exit_code()
            } else {
                code
            }
        }
    }
}

fn run(args: Vec<OsString>) -> u8 {
    // --help and --version win over everything else, wherever they stand, up to a `--`.
    let mut wants_version = false;
    for arg in args.iter().take_while(|a| a.as_os_str() != "--") {
        match arg.to_str() {
            Some("-h" | "--help") => return after_output(emit(HELP), 0),
            Some("-V" | "--version") => wants_version = true,
            _ => {}
        }
    }
    if wants_version {
        return print_version();
    }
    dispatch(parse(args))
}

fn print_version() -> u8 {
    let text = format!("aevk {}\n", env!("CARGO_PKG_VERSION"));
    after_output(emit(&text), 0)
}

/// A whole number written in plain digits, inside a range.
fn number(text: &str, lowest: u64, highest: u64) -> Option<u64> {
    if text.is_empty() || text.len() > 12 || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok().filter(|n| (lowest..=highest).contains(n))
}

fn parse(args: Vec<OsString>) -> Cli {
    use lexopt::prelude::*;
    let mut cli = Cli::default();
    // A mistake in one argument must not hide the arguments after it, so the parser is asked to
    // carry on. It makes progress after every error; the limit only guards against one that
    // would not.
    let mut errors_left = args.len() + 1;
    let mut parser = lexopt::Parser::from_args(args);
    loop {
        let arg = match parser.next() {
            Ok(Some(arg)) => arg,
            Ok(None) => break,
            Err(e) => {
                cli.problems.push(e.to_string());
                errors_left -= 1;
                if errors_left == 0 {
                    break;
                }
                continue;
            }
        };
        let name: &'static str = match arg {
            Long("json") => {
                cli.json = true;
                continue;
            }
            Long("out") => "--out",
            Long("width") => "--width",
            Long("height") => "--height",
            Long("fps") => "--fps",
            Long("threads") => "--threads",
            Long("ffmpeg") => "--ffmpeg",
            Long("ffprobe") => "--ffprobe",
            Long("timeout") => "--timeout",
            Value(value) => {
                cli.positionals.push(value);
                continue;
            }
            // `-h` and `-V` on their own were answered before parsing; these are the ones in a
            // group of short options, or written with a value.
            Short('h') | Long("help") => {
                cli.help = true;
                continue;
            }
            Short('V') | Long("version") => {
                cli.version = true;
                continue;
            }
            Long(other) => {
                cli.problems.push(format!("unknown option --{other}"));
                continue;
            }
            Short(other) => {
                cli.problems.push(format!("unknown option -{other}"));
                continue;
            }
        };
        if cli.given.contains(&name) {
            cli.problems.push(format!("{name} given more than once"));
        }
        cli.given.push(name);
        let value = match parser.value() {
            Ok(value) => value,
            Err(e) => {
                cli.problems.push(e.to_string());
                continue;
            }
        };
        if matches!(name, "--out" | "--ffmpeg" | "--ffprobe") {
            if value.is_empty() {
                cli.problems
                    .push(format!("{name}: expected a path, found an empty value"));
                continue;
            }
            let path = Some(PathBuf::from(value));
            match name {
                "--out" => cli.out = path,
                "--ffmpeg" => cli.ffmpeg = path,
                _ => cli.ffprobe = path,
            }
            continue;
        }
        let Some(text) = value.to_str() else {
            cli.problems
                .push(format!("{name}: the value is not valid UTF-8"));
            continue;
        };
        let side = |text: &str| {
            number(text, u64::from(MIN_SIDE), u64::from(MAX_SIDE))
                .filter(|n| n % 2 == 0)
                .map(|n| n as u32)
        };
        let accepted = match name {
            "--width" => {
                cli.width = side(text);
                cli.width.is_some()
            }
            "--height" => {
                cli.height = side(text);
                cli.height.is_some()
            }
            "--fps" => {
                cli.fps = Fps::parse(text);
                cli.fps.is_some()
            }
            "--threads" => {
                cli.threads = number(text, 1, 256).map(|n| n as usize);
                cli.threads.is_some()
            }
            _ => {
                cli.timeout = number(text, 1, 86_400);
                cli.timeout.is_some()
            }
        };
        if !accepted {
            let expected = match name {
                "--width" | "--height" => {
                    format!("an even number of pixels from {MIN_SIDE} to {MAX_SIDE}")
                }
                "--fps" => format!(
                    "a whole number or a fraction such as 30000/1001 (no part above {}), from 1 to {} frames a second",
                    Fps::MAX_TERM,
                    Fps::MAX
                ),
                "--threads" => "a number from 1 to 256".to_string(),
                _ => "a number of seconds from 1 to 86400".to_string(),
            };
            cli.problems
                .push(format!("{name} {text:?}: expected {expected}"));
        }
    }
    cli
}

fn usage(problems: &[String]) -> Error {
    Error::Usage(match problems {
        [one] => one.clone(),
        many => format!("{} problems\n  {}", many.len(), many.join("\n  ")),
    })
}

fn dispatch(mut cli: Cli) -> u8 {
    // As everywhere else, help wins over the version, and both over any mistake on the line.
    if cli.help {
        return after_output(emit(HELP), 0);
    }
    if cli.version {
        return print_version();
    }
    let mut positionals = std::mem::take(&mut cli.positionals).into_iter();
    let command = positionals.next().map(|c| c.to_string_lossy().into_owned());
    let known = match command.as_deref() {
        Some(word @ ("doctor" | "demo" | "help")) => Some(word),
        Some(other) => {
            cli.problems
                .insert(0, format!("unknown command {other:?}: expected {COMMANDS}"));
            None
        }
        None => {
            cli.problems
                .insert(0, format!("no command given: expected {COMMANDS}"));
            None
        }
    };
    for extra in positionals {
        cli.problems
            .push(format!("unexpected argument {:?}", extra.to_string_lossy()));
    }
    if known == Some("doctor") {
        for name in ["--out", "--width", "--height", "--fps", "--threads"] {
            if cli.given.contains(&name) {
                cli.problems
                    .push(format!("{name} does not apply to `aevk doctor`"));
            }
        }
    }
    if known == Some("demo") {
        if let Some(out) = &cli.out {
            cli.problems.extend(demo::target_problems(out));
        }
    }
    if !cli.problems.is_empty() {
        return fail(known, &usage(&cli.problems), cli.json, Map::new());
    }
    match known {
        Some("doctor") => run_doctor(&cli),
        Some("demo") => run_demo(cli),
        _ => after_output(emit(HELP), 0),
    }
}

fn tool_choice(cli: &Cli) -> ToolChoice {
    ToolChoice {
        ffmpeg: cli.ffmpeg.clone(),
        ffprobe: cli.ffprobe.clone(),
    }
}

fn time_limit(cli: &Cli) -> Duration {
    Duration::from_secs(cli.timeout.unwrap_or(DEFAULT_TIMEOUT_SECONDS))
}

fn run_doctor(cli: &Cli) -> u8 {
    let report = doctor::run(&tool_choice(cli), &EnvVars::from_process(), time_limit(cli));
    let code = report.exit_code();
    let written = if cli.json {
        let body = match report.to_json() {
            Value::Object(body) => body,
            _ => Map::new(),
        };
        emit_document(Some("doctor"), code, body)
    } else {
        emit(&report.to_text())
    };
    after_output(written, code)
}

fn run_demo(cli: Cli) -> u8 {
    let options = demo::Options {
        out: cli
            .out
            .clone()
            .unwrap_or_else(|| PathBuf::from(demo::DEFAULT_OUT)),
        width: cli.width,
        height: cli.height,
        fps: cli.fps,
        threads: cli.threads,
        tools: tool_choice(&cli),
        limit: time_limit(&cli),
    };
    let as_json = cli.json;
    let mut body = Map::new();
    let result = demo::run(&options, &EnvVars::from_process(), &mut |event| {
        if as_json {
            if let Some((key, value)) = event.json() {
                body.insert(key.to_string(), value);
            }
        } else {
            // Each step is printed when it is done. A reader that went away is not a reason to
            // stop the work.
            let _ = emit(&event.text());
        }
    });
    match result {
        Ok(()) if as_json => after_output(emit_document(Some("demo"), 0, body), 0),
        Ok(()) => 0,
        Err(error) => fail(Some("demo"), &error, as_json, body),
    }
}
