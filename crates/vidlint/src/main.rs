//! The `vidlint` command.

// The library has the same module; see the note at its top.
#[path = "escape.rs"]
mod escape;

use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use escape::on_one_line;
use serde::Serialize;
use vidlint::rules::{self, Rule, RULES};
use vidlint::{Error, Options, Profile, BUILTIN_PROFILES};

const HELP: &str = "\
vidlint: lint for rendered video files. Needs ffmpeg and ffprobe.

Usage:
  vidlint check [OPTIONS] <FILE>      Check a file against a profile
  vidlint <FILE>                      Same as check
  vidlint facts [OPTIONS] <FILE>      Print what was measured, without judging it
  vidlint explain [CODE]...           Describe rules; with no code, list them all
  vidlint profile [OPTIONS] [NAME]    Print a profile's thresholds as TOML
  vidlint help                        Print this help

Options for check and profile:
  --profile <NAME|FILE>   shorts (default), wide, or a .toml or .json profile file
  --set <KEY=VALUE>       Override one threshold; may be repeated
  --no-audio              Allow a file with no audio stream
  --mask-band <TOP:BOTTOM>
                          Ignore rows between these fractions of the frame height
                          in the picture checks, for example 0.64:0.76 for a
                          caption band (also accepted by facts)

Options for check and facts:
  --ffmpeg <PATH>         ffmpeg to run (default: $VIDLINT_FFMPEG, then PATH)
  --ffprobe <PATH>        ffprobe to run (default: $VIDLINT_FFPROBE, then PATH)
  --timeout <SECONDS>     Limit for each ffmpeg or ffprobe run, 1 to 86400
                          (default 600)
  --no-decode             facts only: read container facts and skip decoding

Options for every command:
  --json                  Print one JSON object on standard output
  -h, --help              Print this help and do nothing else
  -V, --version           Print the version and do nothing else

An option that takes a value may be given only once, except --set. A file
whose name starts with '-' goes after '--'. A file named like a command
(check, facts, explain, profile, help) needs the explicit form, for example:
vidlint check -- facts

Exit codes:
  0  the check ran and found nothing at error level
  1  the check ran and found at least one error
  2  usage or environment problem: bad flag, missing file, ffmpeg absent,
     invalid profile, time limit passed, output that cannot be written
  3  internal error
";

const COMMANDS: &[&str] = &["check", "facts", "explain", "profile", "help"];

/// The options that take one value. Giving one of them twice is a mistake:
/// the second value would silently replace the first.
const SINGLE_VALUED: &[&str] = &[
    "--profile",
    "--mask-band",
    "--ffmpeg",
    "--ffprobe",
    "--timeout",
];

/// The longest time limit `--timeout` accepts, in seconds: one day.
const MAX_TIMEOUT_SECONDS: u64 = 86_400;

/// What the command line asked for.
#[derive(Debug, Default)]
struct Cli {
    positionals: Vec<OsString>,
    json: bool,
    profile: Option<String>,
    overrides: Vec<String>,
    ffmpeg: Option<PathBuf>,
    ffprobe: Option<PathBuf>,
    timeout: Option<String>,
    no_decode: bool,
    /// Option names that were given, to check them against the command.
    given: Vec<&'static str>,
    problems: Vec<String>,
}

impl Cli {
    /// Records that an option was given. A second use of an option that
    /// takes one value is a problem, reported once.
    fn note(&mut self, name: &'static str) {
        if SINGLE_VALUED.contains(&name) && self.given.contains(&name) {
            let problem = format!("{name} given more than once");
            if !self.problems.contains(&problem) {
                self.problems.push(problem);
            }
        }
        self.given.push(name);
    }
}

/// The keys every JSON document starts with.
#[derive(Serialize)]
struct Head<'a> {
    tool: &'static str,
    version: &'static str,
    /// The command that ran, or `null` when none was recognised.
    command: Option<&'a str>,
}

impl<'a> Head<'a> {
    fn new(command: Option<&'a str>) -> Self {
        Self {
            tool: "vidlint",
            version: env!("CARGO_PKG_VERSION"),
            command,
        }
    }
}

/// The keys every JSON document ends with.
#[derive(Serialize)]
struct Tail {
    ok: bool,
    exit_code: i32,
}

impl Tail {
    fn new(exit_code: i32) -> Self {
        Self {
            ok: exit_code == 0,
            exit_code,
        }
    }
}

/// The JSON printed on standard output when a run ends in an error.
#[derive(Serialize)]
struct ErrorOutput<'a> {
    #[serde(flatten)]
    head: Head<'a>,
    error: ErrorBody<'a>,
    #[serde(flatten)]
    tail: Tail,
}

#[derive(Serialize)]
struct ErrorBody<'a> {
    kind: &'a str,
    message: String,
}

/// The JSON printed by `vidlint facts --json`.
#[derive(Serialize)]
struct FactsOutput<'a> {
    #[serde(flatten)]
    head: Head<'a>,
    file: String,
    facts: &'a vidlint::Facts,
    #[serde(flatten)]
    tail: Tail,
}

/// The JSON printed by `vidlint explain --json`.
#[derive(Serialize)]
struct RulesOutput<'a> {
    #[serde(flatten)]
    head: Head<'a>,
    rules: Vec<&'a Rule>,
    #[serde(flatten)]
    tail: Tail,
}

/// The JSON printed by `vidlint profile --json`.
#[derive(Serialize)]
struct ProfileOutput<'a> {
    #[serde(flatten)]
    head: Head<'a>,
    profile: &'a Profile,
    #[serde(flatten)]
    tail: Tail,
}

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let json = wants_json(&args);
    let code = std::panic::catch_unwind(|| run(args)).unwrap_or_else(|_| {
        let error = Error::Internal(
            "unexpected failure; please report it with the message above".to_string(),
        );
        fail(&error, None, json)
    });
    ExitCode::from(u8::try_from(code).unwrap_or(3))
}

/// Whether `--json` is among the options, read without the parser so that
/// it is known even when the parser is what failed.
fn wants_json(args: &[OsString]) -> bool {
    args.iter()
        .take_while(|a| a.as_os_str() != "--")
        .any(|a| a.as_os_str() == "--json")
}

/// Writes a line to standard error. A closed standard error is ignored:
/// there is nowhere left to report it, and the exit code still tells.
fn complain(text: &str) {
    let _ = writeln!(std::io::stderr().lock(), "{text}");
}

/// Writes to standard output. A reader that closed the pipe early, as
/// `head` does, is not an error; any other failure is, and the result was
/// not delivered.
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

fn to_json<T: Serialize>(value: &T) -> Result<String, Error> {
    serde_json::to_string_pretty(value)
        .map(|mut text| {
            text.push('\n');
            text
        })
        .map_err(|e| Error::Internal(format!("cannot serialise the output: {e}")))
}

/// The line that points to the help after a usage error.
fn hint(command: Option<&str>) -> String {
    match command {
        Some(command) => format!("Try 'vidlint {command} --help'."),
        None => "Try 'vidlint --help'.".to_string(),
    }
}

/// The document `--json` prints for an error.
fn error_document(error: &Error, command: Option<&str>) -> Result<String, Error> {
    to_json(&ErrorOutput {
        head: Head::new(command),
        error: ErrorBody {
            kind: error.kind(),
            message: error.to_string(),
        },
        tail: Tail::new(error.exit_code()),
    })
}

/// Reports an error and gives the exit code. The message goes to standard
/// error in both modes; with `--json` the document goes to standard output
/// as well. Only a usage error is followed by the pointer to the help: a
/// missing file or a full disk is not a mistake in the command line.
fn fail(error: &Error, command: Option<&str>, json: bool) -> i32 {
    complain(&format!("vidlint: {error}"));
    if matches!(error, Error::Usage(_)) {
        complain(&hint(command));
    }
    if json {
        // If this fails too there is nothing more to do; the exit code
        // still tells.
        if let Ok(text) = error_document(error, command) {
            let _ = emit(&text);
        }
    }
    error.exit_code()
}

fn run(args: Vec<OsString>) -> i32 {
    // --help and --version win over everything else, wherever they stand,
    // up to a `--` that ends the options.
    let options = args.iter().take_while(|a| a.as_os_str() != "--");
    let mut wants_version = false;
    for arg in options {
        match arg.to_str() {
            Some("-h" | "--help") => return finish(emit(HELP).map(|()| 0), None, false),
            Some("-V" | "--version") => wants_version = true,
            _ => {}
        }
    }
    if wants_version {
        let text = format!("vidlint {}\n", env!("CARGO_PKG_VERSION"));
        return finish(emit(&text).map(|()| 0), None, false);
    }
    let mut cli = parse(args);
    let json = cli.json;
    let command = take_command(&mut cli);
    finish(dispatch(command, cli), command, json)
}

fn finish(result: Result<i32, Error>, command: Option<&str>, json: bool) -> i32 {
    match result {
        Ok(code) => code,
        Err(error) => fail(&error, command, json),
    }
}

fn parse(args: Vec<OsString>) -> Cli {
    use lexopt::prelude::*;
    let mut cli = Cli::default();
    // A mistake in one argument must not hide the arguments after it, so the
    // parser is asked to carry on. It makes progress after every error; the
    // limit only guards against a parser that would not.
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
        let mut text_value = |parser: &mut lexopt::Parser, name: &'static str| -> Option<String> {
            match parser.value() {
                Ok(value) => match value.into_string() {
                    Ok(text) => Some(text),
                    Err(_) => {
                        cli.problems
                            .push(format!("{name}: the value is not valid UTF-8"));
                        None
                    }
                },
                Err(e) => {
                    cli.problems.push(e.to_string());
                    None
                }
            }
        };
        match arg {
            Long("json") => cli.json = true,
            Long("profile") => {
                if let Some(value) = text_value(&mut parser, "--profile") {
                    cli.profile = Some(value);
                }
                cli.note("--profile");
            }
            Long("set") => {
                if let Some(value) = text_value(&mut parser, "--set") {
                    cli.overrides.push(value);
                }
                cli.note("--set");
            }
            Long("no-audio") => {
                cli.overrides.push("require_audio=false".to_string());
                cli.note("--no-audio");
            }
            Long("mask-band") => {
                if let Some(value) = text_value(&mut parser, "--mask-band") {
                    cli.overrides.push(format!("mask_band={value}"));
                }
                cli.note("--mask-band");
            }
            Long("ffmpeg") => {
                match parser.value() {
                    Ok(value) => cli.ffmpeg = Some(PathBuf::from(value)),
                    Err(e) => cli.problems.push(e.to_string()),
                }
                cli.note("--ffmpeg");
            }
            Long("ffprobe") => {
                match parser.value() {
                    Ok(value) => cli.ffprobe = Some(PathBuf::from(value)),
                    Err(e) => cli.problems.push(e.to_string()),
                }
                cli.note("--ffprobe");
            }
            Long("timeout") => {
                if let Some(value) = text_value(&mut parser, "--timeout") {
                    cli.timeout = Some(value);
                }
                cli.note("--timeout");
            }
            Long("no-decode") => {
                cli.no_decode = true;
                cli.note("--no-decode");
            }
            Value(value) => cli.positionals.push(value),
            Long(name) => cli.problems.push(format!("unknown option --{name}")),
            Short(c) => cli.problems.push(format!("unknown option -{c}")),
        }
    }
    cli
}

/// One usage error for all the problems found. Each problem is one line:
/// a line break inside a value that a problem quotes is written out, so
/// that the list keeps its shape.
fn usage(problems: Vec<String>) -> Error {
    let problems: Vec<String> = problems.iter().map(|p| on_one_line(p)).collect();
    Error::Usage(match problems.as_slice() {
        [one] => one.clone(),
        many => format!("{} problems\n  {}", many.len(), many.join("\n  ")),
    })
}

/// Checks that only options the command understands were given.
fn allow(cli: &mut Cli, command: &str, allowed: &[&str]) {
    let mut seen: Vec<&str> = Vec::new();
    for name in &cli.given {
        if !allowed.contains(name) && !seen.contains(name) {
            seen.push(name);
            cli.problems
                .push(format!("{name} does not apply to `vidlint {command}`"));
        }
    }
}

/// Takes the command word off the positional arguments. A first argument
/// that is not a command is a file to check. `None` when there is no
/// argument at all.
fn take_command(cli: &mut Cli) -> Option<&'static str> {
    let first = cli.positionals.first()?;
    let named = first
        .to_str()
        .and_then(|word| COMMANDS.iter().copied().find(|known| *known == word));
    if named.is_some() {
        cli.positionals.remove(0);
    }
    Some(named.unwrap_or("check"))
}

fn dispatch(command: Option<&str>, mut cli: Cli) -> Result<i32, Error> {
    match command {
        None => {
            cli.problems
                .push("no command and no file given".to_string());
            Err(usage(cli.problems))
        }
        Some("help") => emit(HELP).map(|()| 0),
        Some("explain") => explain(cli),
        Some("profile") => print_profile(cli),
        Some("facts") => facts(cli),
        Some(_) => check(cli),
    }
}

/// A profile built from `--profile` and the overrides, with what was wrong
/// on the way.
struct Built {
    profile: Profile,
    /// Mistakes in the command line: a name that is not a profile, an
    /// override that is not valid.
    usage: Vec<String>,
    /// Problems of a profile file: it cannot be read, or its content is
    /// not a valid profile.
    file: Vec<String>,
}

/// Builds the profile from `--profile` and the overrides. Every problem
/// with either is collected; the profile is then the stock one, and of no
/// use.
fn build_profile(spec: Option<&str>, overrides: &[String]) -> Result<Built, Error> {
    let mut built = Built {
        profile: Profile::shorts(),
        usage: Vec::new(),
        file: Vec::new(),
    };
    match Profile::load(spec.unwrap_or("shorts")) {
        Ok(profile) => built.profile = profile,
        Err(Error::Usage(problem)) => built.usage.push(problem),
        Err(Error::Profile(found)) => built.file.extend(found),
        Err(other) => return Err(other),
    }
    if let Err(Error::Profile(found)) = built.profile.apply_overrides(overrides) {
        built
            .usage
            .extend(found.into_iter().map(|p| format!("--set {p}")));
    }
    Ok(built)
}

/// Ends the reading of the command line: a usage error when anything in it
/// was wrong, an input error when only a profile file was, otherwise the
/// profile.
///
/// The problems of a profile file are listed with the usage problems when
/// there are both, so that one run shows everything there is to fix.
fn settle(mut cli: Cli, built: Built) -> Result<(Cli, Profile), Error> {
    cli.problems.extend(built.usage);
    if !cli.problems.is_empty() {
        cli.problems.extend(built.file);
        return Err(usage(cli.problems));
    }
    if !built.file.is_empty() {
        return Err(Error::Profile(built.file));
    }
    Ok((cli, built.profile))
}

fn run_options(cli: &mut Cli) -> Options {
    let mut options = Options {
        ffmpeg: cli.ffmpeg.take(),
        ffprobe: cli.ffprobe.take(),
        ..Options::default()
    };
    if let Some(text) = cli.timeout.take() {
        match text.trim().parse::<u64>() {
            Ok(seconds) if (1..=MAX_TIMEOUT_SECONDS).contains(&seconds) => {
                options.timeout = Duration::from_secs(seconds);
            }
            _ => cli.problems.push(format!(
                "--timeout: expected a whole number of seconds from 1 to {MAX_TIMEOUT_SECONDS}; found `{text}`"
            )),
        }
    }
    options
}

fn one_file(cli: &mut Cli, command: &str) -> Option<PathBuf> {
    match cli.positionals.len() {
        1 => Some(PathBuf::from(cli.positionals.remove(0))),
        0 => {
            cli.problems
                .push(format!("`vidlint {command}` needs a file"));
            None
        }
        n => {
            cli.problems.push(format!(
                "`vidlint {command}` takes one file, found {n}; check one file per run"
            ));
            None
        }
    }
}

fn check(mut cli: Cli) -> Result<i32, Error> {
    allow(
        &mut cli,
        "check",
        &[
            "--profile",
            "--set",
            "--no-audio",
            "--mask-band",
            "--ffmpeg",
            "--ffprobe",
            "--timeout",
        ],
    );
    let file = one_file(&mut cli, "check");
    let options = run_options(&mut cli);
    let built = build_profile(cli.profile.as_deref(), &cli.overrides)?;
    let (cli, profile) = settle(cli, built)?;
    let Some(file) = file else {
        return Err(usage(vec!["`vidlint check` needs a file".to_string()]));
    };
    let report = vidlint::lint(&file, &profile, &options)?;
    emit(&if cli.json {
        report.to_json()
    } else {
        report.to_text()
    })?;
    Ok(report.exit_code)
}

fn facts(mut cli: Cli) -> Result<i32, Error> {
    allow(
        &mut cli,
        "facts",
        &[
            "--mask-band",
            "--ffmpeg",
            "--ffprobe",
            "--timeout",
            "--no-decode",
        ],
    );
    let file = one_file(&mut cli, "facts");
    let options = run_options(&mut cli);
    let built = build_profile(None, &cli.overrides)?;
    let (cli, profile) = settle(cli, built)?;
    let Some(file) = file else {
        return Err(usage(vec!["`vidlint facts` needs a file".to_string()]));
    };
    let facts = if cli.no_decode {
        vidlint::probe(&file, &options)?
    } else {
        vidlint::facts(&file, profile.mask_band, &options)?
    };
    let exit_code = i32::from(facts.unreadable.is_some());
    let shown = file.to_string_lossy().into_owned();
    if cli.json {
        emit(&to_json(&FactsOutput {
            head: Head::new(Some("facts")),
            file: shown,
            facts: &facts,
            tail: Tail::new(exit_code),
        })?)?;
    } else {
        emit(&format!(
            "vidlint {}: {}\n\nFacts\n{}",
            env!("CARGO_PKG_VERSION"),
            on_one_line(&shown),
            vidlint::facts_text(&facts)
        ))?;
    }
    Ok(exit_code)
}

fn print_profile(mut cli: Cli) -> Result<i32, Error> {
    allow(
        &mut cli,
        "profile",
        &["--profile", "--set", "--no-audio", "--mask-band"],
    );
    let named = match cli.positionals.len() {
        0 => None,
        1 => match cli.positionals.remove(0).into_string() {
            Ok(name) => Some(name),
            Err(_) => {
                cli.problems
                    .push("the profile name is not valid UTF-8".to_string());
                None
            }
        },
        n => {
            cli.problems.push(format!(
                "`vidlint profile` takes one name or file, found {n}"
            ));
            None
        }
    };
    if named.is_some() && cli.profile.is_some() {
        cli.problems
            .push("give the profile either as an argument or with --profile, not both".to_string());
    }
    let spec = named.or(cli.profile.take());
    let built = build_profile(spec.as_deref(), &cli.overrides)?;
    let (cli, profile) = settle(cli, built)?;
    emit(&if cli.json {
        to_json(&ProfileOutput {
            head: Head::new(Some("profile")),
            profile: &profile,
            tail: Tail::new(0),
        })?
    } else {
        profile.to_toml()
    })?;
    Ok(0)
}

/// Breaks text into lines of at most `width` characters, each indented by
/// two spaces.
fn wrap(text: &str, width: usize) -> String {
    let mut out = String::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > width {
            out.push_str(&format!("  {line}\n"));
            line.clear();
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        out.push_str(&format!("  {line}\n"));
    }
    out
}

fn explain(mut cli: Cli) -> Result<i32, Error> {
    allow(&mut cli, "explain", &[]);
    let mut wanted = Vec::new();
    for code in std::mem::take(&mut cli.positionals) {
        let text = code.to_string_lossy().into_owned();
        match rules::rule(&text) {
            Some(rule) => wanted.push(rule),
            None => cli.problems.push(format!(
                "`{text}` is not a rule code; run `vidlint explain` for the list"
            )),
        }
    }
    if !cli.problems.is_empty() {
        return Err(usage(cli.problems));
    }
    if cli.json {
        let rules = if wanted.is_empty() {
            RULES.iter().collect()
        } else {
            wanted
        };
        emit(&to_json(&RulesOutput {
            head: Head::new(Some("explain")),
            rules,
            tail: Tail::new(0),
        })?)?;
        return Ok(0);
    }
    let mut out = String::new();
    if wanted.is_empty() {
        let width = RULES.iter().map(|r| r.name.len()).max().unwrap_or(0);
        out.push_str(&format!(
            "{:<6}  {:<width$}  {:<7}  SUMMARY\n",
            "CODE", "NAME", "DEFAULT"
        ));
        for rule in RULES {
            out.push_str(&format!(
                "{:<6}  {:<width$}  {:<7}  {}\n",
                rule.code, rule.name, rule.default_severity, rule.summary
            ));
        }
        out.push_str(&format!(
            "\nBuilt-in profiles: {}. `vidlint profile <NAME>` prints the thresholds.\n",
            BUILTIN_PROFILES.join(", ")
        ));
    }
    for (i, rule) in wanted.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.push_str(&format!(
            "{} {} (default level: {})\n",
            rule.code, rule.name, rule.default_severity
        ));
        out.push_str(&wrap(rule.summary, 76));
        out.push_str("\nHow it is measured\n");
        out.push_str(&wrap(rule.measures, 76));
        out.push_str("\nProfile keys\n");
        let mut keys: Vec<String> = rule.keys.iter().map(|k| k.to_string()).collect();
        keys.push(format!("severity.{}", rule.code));
        out.push_str(&wrap(&keys.join(", "), 76));
        out.push_str("\nFix\n");
        out.push_str(&wrap(rule.fix, 76));
    }
    emit(&out)?;
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    /// The keys of the outermost object of a pretty-printed document, in
    /// the order they are printed.
    fn top_level_keys(json: &str) -> Vec<&str> {
        json.lines()
            .filter_map(|line| line.strip_prefix("  \""))
            .filter_map(|rest| rest.split_once("\":").map(|(key, _)| key))
            .collect()
    }

    #[test]
    fn the_hint_names_the_command_when_one_was_recognised() {
        assert_eq!(hint(None), "Try 'vidlint --help'.");
        assert_eq!(hint(Some("facts")), "Try 'vidlint facts --help'.");
    }

    #[test]
    fn the_first_argument_is_the_command_or_a_file_to_check() {
        for (args, command, left) in [
            (&["check", "a.mp4"][..], Some("check"), 1),
            (&["facts", "a.mp4"][..], Some("facts"), 1),
            (&["a.mp4"][..], Some("check"), 1),
            (&["a.mp4", "facts"][..], Some("check"), 2),
            (&["explain"][..], Some("explain"), 0),
            (&["--json"][..], None, 0),
            (&[][..], None, 0),
        ] {
            let mut cli = parse(os(args));
            assert_eq!(take_command(&mut cli), command, "{args:?}");
            assert_eq!(cli.positionals.len(), left, "{args:?}");
        }
    }

    #[test]
    fn json_is_seen_before_the_parser_runs() {
        assert!(wants_json(&os(&["check", "a.mp4", "--json"])));
        assert!(!wants_json(&os(&["check", "a.mp4"])));
        // After `--` it is a file name.
        assert!(!wants_json(&os(&["check", "--", "--json"])));
    }

    #[test]
    fn an_error_document_has_the_envelope_and_no_result_keys() {
        let error = Error::Input {
            path: "a.mp4".into(),
            reason: "no such file".into(),
        };
        let text = error_document(&error, Some("check")).unwrap();
        assert_eq!(
            top_level_keys(&text),
            ["tool", "version", "command", "error", "ok", "exit_code"]
        );
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["tool"], "vidlint");
        assert_eq!(value["version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(value["command"], "check");
        assert_eq!(value["error"]["kind"], "input");
        assert_eq!(value["error"]["message"], "cannot read a.mp4: no such file");
        assert_eq!(value["ok"], false);
        assert_eq!(value["exit_code"], 2);

        // What a failure inside vidlint prints: no command is known by then.
        let internal = Error::Internal("unexpected failure".into());
        let value: serde_json::Value =
            serde_json::from_str(&error_document(&internal, None).unwrap()).unwrap();
        assert!(value["command"].is_null());
        assert_eq!(value["error"]["kind"], "internal");
        assert_eq!(value["exit_code"], 3);
        assert_eq!(value["ok"], false);
    }

    #[test]
    fn a_usage_error_keeps_one_line_per_problem() {
        let error = usage(vec![
            "unknown option --a\nb".to_string(),
            "second".to_string(),
        ]);
        assert_eq!(
            error.to_string(),
            "2 problems\n  unknown option --a\\u{000a}b\n  second"
        );
        assert_eq!(
            usage(vec!["only\tone".to_string()]).to_string(),
            "only\\u{0009}one"
        );
    }

    #[test]
    fn profile_problems_are_split_into_usage_and_file() {
        let built = build_profile(Some("tall"), &["widht=3".to_string()]).unwrap();
        assert_eq!(built.usage.len(), 2, "{:?}", built.usage);
        assert!(built.usage[0].contains("`tall` is not a built-in profile"));
        assert!(built.usage[1].starts_with("--set unknown key `widht`"));
        assert!(built.file.is_empty());

        let built = build_profile(Some("/no/such/dir/p.toml"), &[]).unwrap();
        assert!(built.usage.is_empty());
        assert_eq!(built.file.len(), 1);
        let error = settle(Cli::default(), built).unwrap_err();
        assert_eq!(error.kind(), "input");

        // With a usage problem beside it, everything is listed in one usage error.
        let built = build_profile(Some("/no/such/dir/p.toml"), &["widht=3".to_string()]).unwrap();
        let error = settle(Cli::default(), built).unwrap_err();
        assert_eq!(error.kind(), "usage");
        let text = error.to_string();
        assert!(
            text.starts_with("2 problems\n  --set unknown key"),
            "{text}"
        );
        assert!(text.contains("cannot read profile file"), "{text}");
    }
}
