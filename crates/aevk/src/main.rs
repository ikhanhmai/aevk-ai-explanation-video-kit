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

// The library writes values into messages with the same rules; see the file.
#[allow(dead_code)]
#[path = "escape.rs"]
mod escape;
use escape::{on_one_line, quoted, shown};

const HELP: &str = "\
aevk: the command of the AI Explanation Video Kit

Usage:
  aevk doctor [OPTIONS]   Check that this machine can render: ffmpeg, its
                          encoders, the output directory, built-in fonts,
                          the demo
  aevk demo [OPTIONS]     Render the bundled six-second example to an MP4 file
  aevk help               Print this help

Options for demo:
  -o, --out <FILE>        Where to write the video (default: demo.mp4); the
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
  --ffmpeg <PATH>         ffmpeg to run (default: $AEVK_FFMPEG, then
                          $VIDLINT_FFMPEG, then PATH)
  --ffprobe <PATH>        ffprobe to run (default: $AEVK_FFPROBE, then
                          $VIDLINT_FFPROBE, then PATH)
  --timeout <SECONDS>     Limit for each run of ffmpeg or ffprobe, the encode
                          included, 1 to 86400 (default: 600); a question for
                          the version or the encoders gets 20 at most
  --json                  Print one JSON object on standard output

Options for every command:
  -h, --help              Print this help and do nothing else
  -V, --version           Print the version and do nothing else
  --licences              Print the licence of the built-in fonts and do
                          nothing else

An option that takes a value may be given only once.

Both commands work offline and download nothing. The demo has a silent audio
track: narration is not part of this version. It renders the bundled scene
and no other; the flatshade command renders a scene of your own.

Exit codes:
  0  success
  1  a check ran and found problems: the layout check of the scene, or the
     lint of the encoded file
  2  usage or environment problem: bad option, ffmpeg missing or failing,
     output that cannot be written, time limit passed
  3  internal error
";

/// What `aevk --licences` prints in front of the licence text.
const LICENCES: &str = "\
The aevk program contains the fonts Poppins SemiBold and Poppins ExtraBold,
which are distributed under the SIL Open Font License 1.1:

";

const INTERNAL: &str =
    "internal error: unexpected failure; this is a bug, please report it with the message above";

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
    /// `--licences` was given in a form the first look did not see, such as `--licences=x`.
    licences: bool,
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
    let code = std::panic::catch_unwind(|| run(args.clone())).unwrap_or_else(|_| {
        report_internal(
            &args,
            &mut std::io::stdout().lock(),
            &mut std::io::stderr().lock(),
        )
    });
    ExitCode::from(code)
}

/// Reports a failure inside aevk and gives its exit code, 3: one line on standard error and,
/// when the command line asked for JSON, the document on standard output. A stream that cannot
/// be written to is left alone: there is nothing more to do, and the exit code still tells.
fn report_internal(args: &[OsString], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let _ = writeln!(err, "aevk: {INTERNAL}");
    // The arguments are read here in the plainest way, without the parser: it may be the part
    // that failed.
    let options: Vec<&OsString> = args.iter().take_while(|a| *a != "--").collect();
    if options.iter().any(|a| *a == "--json") {
        let command = options
            .iter()
            .find_map(|a| a.to_str().and_then(known_command));
        let text = document(command, 3, failure_body("internal", INTERNAL));
        let _ = out.write_all(text.as_bytes()).and_then(|()| out.flush());
    }
    3
}

/// Writes a line to standard error. A closed standard error is ignored: there is nowhere left to
/// report it, and the exit code still tells.
fn complain(text: &str) {
    let _ = writeln!(std::io::stderr().lock(), "{text}");
}

/// Writes to standard output. A pipe whose reader went away is not an error: the work goes on
/// and the command ends as it would have otherwise.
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

/// One of the commands, as the JSON documents name it.
fn known_command(word: &str) -> Option<&'static str> {
    ["doctor", "demo", "help"].into_iter().find(|c| *c == word)
}

/// The JSON document of a command: its own keys plus `command`, `ok` and `exit_code`.
fn document(command: Option<&str>, code: u8, mut body: Map<String, Value>) -> String {
    body.insert("command".to_string(), json!(command));
    body.insert("ok".to_string(), json!(code == 0));
    body.insert("exit_code".to_string(), json!(code));
    format!("{:#}\n", Value::Object(body))
}

/// The body of the document of a command that could not do its work: no result, only what went
/// wrong.
fn failure_body(kind: &str, message: &str) -> Map<String, Value> {
    let mut body = Map::new();
    body.insert(
        "error".to_string(),
        json!({ "kind": kind, "message": message }),
    );
    body
}

/// The last line after a usage error: where the help is.
fn hint(command: Option<&str>) -> String {
    match command {
        Some(command @ ("doctor" | "demo")) => format!("Try 'aevk {command} --help'."),
        _ => "Try 'aevk --help'.".to_string(),
    }
}

/// What an error puts on standard error: its message and, after a mistake on the command line
/// and only then, the line that says where the help is.
fn complaint(command: Option<&str>, error: &Error) -> String {
    let mut lines = format!("aevk: {error}");
    if matches!(error, Error::Usage(_)) {
        lines.push('\n');
        lines += &hint(command);
    }
    lines
}

/// The body of the document for the way a command ended.
///
/// A command that could not do its work (exit code 2 or 3) has `error` and nothing it found on
/// the way. A check that ran and found problems (exit code 1) is not an error: the document
/// keeps what was found.
fn body_after(result: &Result<(), Error>, found: Map<String, Value>) -> Map<String, Value> {
    match result {
        Err(error) => match error.kind() {
            Some(kind) => failure_body(kind, &error.to_string()),
            None => found,
        },
        Ok(()) => found,
    }
}

/// The exit code of a command whose report could not be printed: 2, whatever the command found,
/// unless it ended with an internal error.
fn unprinted(code: u8) -> u8 {
    if code == 3 {
        3
    } else {
        2
    }
}

/// The exit code once the report was printed, or could not be. A report that cannot be printed
/// is said so on standard error, with `also` added to the message.
fn after_output(printed: Result<(), Error>, code: u8, also: &str) -> u8 {
    match printed {
        Ok(()) => code,
        Err(error) => {
            complain(&format!("aevk: {error}{also}"));
            unprinted(code)
        }
    }
}

fn run(args: Vec<OsString>) -> u8 {
    // --help, --version and --licences win over everything else, wherever they stand, up to a
    // `--`; and in that order among themselves.
    let mut wants_version = false;
    let mut wants_licences = false;
    for arg in args.iter().take_while(|a| a.as_os_str() != "--") {
        match arg.to_str() {
            Some("-h" | "--help") => return after_output(emit(HELP), 0, ""),
            Some("-V" | "--version") => wants_version = true,
            Some("--licences") => wants_licences = true,
            _ => {}
        }
    }
    if wants_version {
        return print_version();
    }
    if wants_licences {
        return print_licences();
    }
    dispatch(parse(args))
}

fn print_version() -> u8 {
    let text = format!("aevk {}\n", env!("CARGO_PKG_VERSION"));
    after_output(emit(&text), 0, "")
}

fn print_licences() -> u8 {
    let text = format!("{LICENCES}{}", flatshade::BUNDLED_FONT_LICENCE);
    after_output(emit(&text), 0, "")
}

/// A whole number written in plain digits, inside a range.
fn number(text: &str, lowest: u64, highest: u64) -> Option<u64> {
    if text.is_empty() || text.len() > 12 || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok().filter(|n| (lowest..=highest).contains(n))
}

/// What the option parser found wrong, on one line. A value it quotes is written the way every
/// other value is.
fn parser_problem(error: lexopt::Error) -> String {
    match error {
        lexopt::Error::UnexpectedValue { option, value } => format!(
            "unexpected argument for option '{}': {}",
            on_one_line(&option),
            quoted(&value.to_string_lossy())
        ),
        other => on_one_line(&other.to_string()),
    }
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
                cli.problems.push(parser_problem(e));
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
            Short('o') | Long("out") => "--out",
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
            // `-h`, `-V` and `--licences` on their own were answered before parsing; these are
            // the ones in a group of short options, or written with a value.
            Short('h') | Long("help") => {
                cli.help = true;
                continue;
            }
            Short('V') | Long("version") => {
                cli.version = true;
                continue;
            }
            Long("licences") => {
                cli.licences = true;
                continue;
            }
            Long(other) => {
                cli.problems
                    .push(format!("unknown option --{}", on_one_line(other)));
                continue;
            }
            Short(other) => {
                cli.problems
                    .push(on_one_line(&format!("unknown option -{other}")));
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
                cli.problems.push(parser_problem(e));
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
                .push(format!("{name} {}: expected {expected}", quoted(text)));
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

/// Every mistake in what the command line holds besides its options: the command word, and
/// arguments that no command takes. Returns the command, when it is one.
fn command_of(positionals: Vec<OsString>, problems: &mut Vec<String>) -> Option<&'static str> {
    let mut positionals = positionals.into_iter();
    let command = positionals.next().map(|c| c.to_string_lossy().into_owned());
    let known = match command.as_deref() {
        Some(word) => {
            let known = known_command(word);
            if known.is_none() {
                problems.insert(
                    0,
                    format!("unknown command {}: expected {COMMANDS}", quoted(word)),
                );
            }
            known
        }
        None => {
            problems.insert(0, format!("no command given: expected {COMMANDS}"));
            None
        }
    };
    for extra in positionals {
        let extra = quoted(&extra.to_string_lossy());
        problems.push(if known == Some("demo") {
            // someone who gives the demo a file wants to render a scene of their own
            format!(
                "unexpected argument {extra}: aevk demo renders only the bundled scene; to render a scene of your own, use the flatshade command"
            )
        } else {
            format!("unexpected argument {extra}")
        });
    }
    known
}

fn dispatch(mut cli: Cli) -> u8 {
    // As everywhere else, help wins over the version, and both over any mistake on the line.
    if cli.help {
        return after_output(emit(HELP), 0, "");
    }
    if cli.version {
        return print_version();
    }
    if cli.licences {
        return print_licences();
    }
    let known = command_of(std::mem::take(&mut cli.positionals), &mut cli.problems);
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
        let result = Err(usage(&cli.problems));
        return finish(known, cli.json, &result, Map::new(), Ok(()), "");
    }
    match known {
        Some("doctor") => run_doctor(&cli),
        Some("demo") => run_demo(cli),
        _ => after_output(emit(HELP), 0, ""),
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
    let text = if cli.json {
        // A doctor whose checks fail has done its work: the document has the checks, and no
        // `error`.
        let body = match report.to_json() {
            Value::Object(body) => body,
            _ => Map::new(),
        };
        document(Some("doctor"), code, body)
    } else {
        report.to_text()
    };
    after_output(emit(&text), code, "")
}

/// Ends a command that returned a result: the message of an error goes to standard error, with
/// `--json` the document goes to standard output, and the exit code is returned.
///
/// `found` holds the result keys of the document, `printed` says whether the text report could
/// be written so far, and `also` is added to the message when the report could not be printed.
fn finish(
    command: Option<&str>,
    as_json: bool,
    result: &Result<(), Error>,
    found: Map<String, Value>,
    mut printed: Result<(), Error>,
    also: &str,
) -> u8 {
    let code = match result {
        Ok(()) => 0,
        Err(error) => {
            complain(&complaint(command, error));
            error.exit_code()
        }
    };
    if as_json {
        printed = emit(&document(command, code, body_after(result, found)));
    }
    after_output(printed, code, also)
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
    let mut found = Map::new();
    let mut printed = Ok(());
    let mut written = None;
    let result = demo::run(&options, &EnvVars::from_process(), &mut |event| {
        if let demo::Event::Written { path, .. } = event {
            written = Some(path.clone());
        }
        if as_json {
            if let Some((key, value)) = event.json() {
                found.insert(key.to_string(), value);
            }
        } else if printed.is_ok() {
            // Each step is printed when it is done. When a line cannot be written the work
            // still goes on: the video is the result, and the end of the run says what happened
            // to the report.
            printed = emit(&event.text());
        }
    });
    let also = match &written {
        Some(path) => format!("; the video was written to {}", shown(path)),
        None => String::new(),
    };
    finish(Some("demo"), as_json, &result, found, printed, &also)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    #[test]
    fn an_internal_error_is_one_line_and_with_json_a_document_as_well() {
        let report = |args: &[&str]| -> (u8, String, String) {
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let code = report_internal(&os(args), &mut out, &mut err);
            (
                code,
                String::from_utf8(out).unwrap(),
                String::from_utf8(err).unwrap(),
            )
        };
        let line = format!("aevk: {INTERNAL}\n");
        // text mode: the line on standard error, nothing on standard output
        assert_eq!(report(&["demo"]), (3, String::new(), line.clone()));
        // with --json: the same line, and the document on standard output
        let (code, out, err) = report(&["demo", "--width", "64", "--json"]);
        assert_eq!((code, err), (3, line.clone()));
        assert!(out.starts_with("{\n") && out.ends_with("}\n"), "{out}");
        let document: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(
            document,
            json!({
                "command": "demo",
                "ok": false,
                "exit_code": 3,
                "error": { "kind": "internal", "message": INTERNAL },
            })
        );
        // no command, or a word that is none: null
        for args in [&["--json"][..], &["--json", "render"][..]] {
            let (_, out, _) = report(args);
            let document: Value = serde_json::from_str(&out).unwrap();
            assert!(document["command"].is_null(), "{args:?}");
            assert_eq!(document["error"]["kind"], "internal");
        }
        // after `--` the word is not an option
        assert_eq!(report(&["doctor", "--", "--json"]).1, "");

        // streams that take nothing do not turn the report into a second failure
        struct Closed;
        impl Write for Closed {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("closed"))
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Err(std::io::Error::other("closed"))
            }
        }
        assert_eq!(
            report_internal(&os(&["demo", "--json"]), &mut Closed, &mut Closed),
            3
        );
    }

    #[test]
    fn the_hint_names_the_command_when_there_is_one() {
        assert_eq!(hint(Some("demo")), "Try 'aevk demo --help'.");
        assert_eq!(hint(Some("doctor")), "Try 'aevk doctor --help'.");
        assert_eq!(hint(Some("help")), "Try 'aevk --help'.");
        assert_eq!(hint(None), "Try 'aevk --help'.");
    }

    #[test]
    fn the_hint_follows_a_usage_error_and_nothing_else() {
        assert_eq!(
            complaint(
                Some("demo"),
                &Error::Usage("--width given more than once".into())
            ),
            "aevk: --width given more than once\nTry 'aevk demo --help'."
        );
        for other in [
            Error::ToolsMissing("ffmpeg is not on PATH".into()),
            Error::Output("cannot write out/demo.mp4: the directory out does not exist".into()),
            Error::Encoder("ffmpeg stopped".into()),
            Error::Timeout("too slow".into()),
            Error::Layout("7 errors".into()),
            Error::Lint("1 error".into()),
            Error::Internal("oops".into()),
        ] {
            let lines = complaint(Some("demo"), &other);
            assert_eq!(lines, format!("aevk: {other}"));
            assert!(!lines.contains("Try"), "{lines}");
        }
    }

    #[test]
    fn a_document_has_an_error_or_results_and_never_both() {
        let mut found = Map::new();
        found.insert("scene".to_string(), json!({ "frames": 180 }));
        found.insert("layout".to_string(), json!({ "errors": 7, "ok": false }));

        // success: the results
        let text = document(Some("demo"), 0, body_after(&Ok(()), found.clone()));
        let done: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            done,
            json!({
                "command": "demo", "ok": true, "exit_code": 0,
                "scene": { "frames": 180 }, "layout": { "errors": 7, "ok": false },
            })
        );

        // a check that found problems is not an error: exit code 1, the findings, no `error`
        for check in [
            Error::Layout("7 errors".into()),
            Error::Lint("1 error".into()),
        ] {
            let code = check.exit_code();
            let text = document(Some("demo"), code, body_after(&Err(check), found.clone()));
            let failed: Value = serde_json::from_str(&text).unwrap();
            assert_eq!(
                (failed["ok"].clone(), failed["exit_code"].clone()),
                (json!(false), json!(1))
            );
            assert_eq!(failed["layout"]["errors"], 7);
            assert!(failed.get("error").is_none(), "{text}");
        }

        // a command that could not do its work: `error`, and nothing it found on the way
        for (error, kind) in [
            (Error::Usage("bad option".into()), "usage"),
            (Error::ToolsMissing("no ffmpeg".into()), "environment"),
            (Error::Encoder("ffmpeg stopped".into()), "environment"),
            (Error::Timeout("too slow".into()), "environment"),
            (Error::Output("cannot write".into()), "output"),
            (Error::Internal("oops".into()), "internal"),
        ] {
            let (code, message) = (error.exit_code(), error.to_string());
            let text = document(Some("demo"), code, body_after(&Err(error), found.clone()));
            let failed: Value = serde_json::from_str(&text).unwrap();
            assert_eq!(
                failed,
                json!({
                    "command": "demo", "ok": false, "exit_code": code,
                    "error": { "kind": kind, "message": message },
                }),
                "{kind}"
            );
        }
        // no command was recognised: null
        let text = document(None, 2, failure_body("usage", "no command given"));
        assert!(serde_json::from_str::<Value>(&text).unwrap()["command"].is_null());
    }

    #[test]
    fn a_file_argument_to_the_demo_points_to_flatshade() {
        let mut problems = Vec::new();
        let known = command_of(os(&["demo", "my scene.json"]), &mut problems);
        assert_eq!(known, Some("demo"));
        assert_eq!(
            problems,
            ["unexpected argument \"my scene.json\": aevk demo renders only the bundled scene; to render a scene of your own, use the flatshade command"]
        );
        // the doctor takes no argument either, and has nothing to render
        let mut problems = Vec::new();
        assert_eq!(
            command_of(os(&["doctor", "now"]), &mut problems),
            Some("doctor")
        );
        assert_eq!(problems, ["unexpected argument \"now\""]);
        // values are shown on one line, in quotes
        let mut problems = Vec::new();
        assert_eq!(command_of(os(&["ren\nder", "a\"b"]), &mut problems), None);
        assert_eq!(
            problems,
            [
                "unknown command \"ren\\u{000a}der\": expected doctor, demo or help",
                "unexpected argument \"a\\\"b\""
            ]
        );
    }

    #[test]
    fn short_and_long_forms_of_out_are_one_option() {
        for args in [
            &["demo", "-o", "a.mp4"][..],
            &["demo", "-oa.mp4"][..],
            &["demo", "-o=a.mp4"][..],
            &["demo", "--out", "a.mp4"][..],
            &["demo", "--out=a.mp4"][..],
        ] {
            let cli = parse(os(args));
            assert!(cli.problems.is_empty(), "{args:?}: {:?}", cli.problems);
            assert_eq!(cli.out, Some(PathBuf::from("a.mp4")), "{args:?}");
            assert_eq!(cli.given, ["--out"]);
        }
        let twice = parse(os(&["demo", "-o", "a.mp4", "--out", "b.mp4"]));
        assert_eq!(twice.problems, ["--out given more than once"]);
        // a flag may be repeated, an option with a value may not
        let cli = parse(os(&[
            "doctor",
            "--json",
            "--json",
            "--timeout",
            "5",
            "--timeout=6",
        ]));
        assert!(cli.json);
        assert_eq!(cli.problems, ["--timeout given more than once"]);
    }

    #[test]
    fn a_value_with_a_line_break_stays_on_the_line_of_its_message() {
        let cli = parse(os(&[
            "demo",
            "--width",
            "27\n1",
            "--bo\tgus",
            "-\u{7}",
            "--json=a\nb",
            "--timeout",
        ]));
        assert_eq!(
            cli.problems,
            [
                "--width \"27\\u{000a}1\": expected an even number of pixels from 16 to 4096",
                "unknown option --bo\\u{0009}gus",
                "unknown option -\\u{0007}",
                "unexpected argument for option '--json': \"a\\u{000a}b\"",
                "missing argument for option '--timeout'",
            ]
        );
        assert!(cli.json);
    }

    #[test]
    fn the_report_that_cannot_be_printed_is_exit_code_2() {
        // whatever the command found: success, a failed check, a failed run
        assert_eq!((unprinted(0), unprinted(1), unprinted(2)), (2, 2, 2));
        // an internal error stays what it is
        assert_eq!(unprinted(3), 3);
        // and a report that was printed changes nothing
        for code in 0..=3 {
            assert_eq!(after_output(Ok(()), code, ""), code);
        }
    }
}
