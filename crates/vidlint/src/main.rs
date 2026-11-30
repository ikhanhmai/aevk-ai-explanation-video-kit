//! The `vidlint` command.

use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use serde::Serialize;
use vidlint::rules::{self, RULES};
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
  --timeout <SECONDS>     Limit for each ffmpeg or ffprobe run (default 600)
  --no-decode             facts only: read container facts and skip decoding

Options for every command:
  --json                  Print JSON on standard output
  -h, --help              Print this help and do nothing else
  -V, --version           Print the version and do nothing else

A file whose name starts with '-' goes after '--'. A file named like a
command (check, facts, explain, profile, help) needs the explicit form,
for example: vidlint check -- facts

Exit codes:
  0  the check ran and found nothing at error level
  1  the check ran and found at least one error
  2  usage or environment problem: bad flag, missing file, ffmpeg absent,
     invalid profile, time limit passed
  3  internal error
";

const COMMANDS: &[&str] = &["check", "facts", "explain", "profile", "help"];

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

/// The JSON printed on standard output when a run ends in an error.
#[derive(Serialize)]
struct ErrorOutput<'a> {
    tool: &'static str,
    version: &'static str,
    error: ErrorBody<'a>,
    exit_code: i32,
}

#[derive(Serialize)]
struct ErrorBody<'a> {
    kind: &'a str,
    message: String,
}

/// The JSON printed by `vidlint facts --json`.
#[derive(Serialize)]
struct FactsOutput<'a> {
    tool: &'static str,
    version: &'static str,
    file: String,
    facts: &'a vidlint::Facts,
    exit_code: i32,
}

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let code = std::panic::catch_unwind(|| run(args)).unwrap_or_else(|_| {
        complain(
            "vidlint: internal error: unexpected failure; please report it with the message above",
        );
        3
    });
    ExitCode::from(u8::try_from(code).unwrap_or(3))
}

/// Writes a line to standard error. A closed standard error is ignored:
/// there is nowhere left to report it, and the exit code still tells.
fn complain(text: &str) {
    let _ = writeln!(std::io::stderr().lock(), "{text}");
}

/// Writes to standard output. A closed pipe is not an error; any other
/// failure is reported as an internal error.
fn emit(text: &str) -> Result<(), Error> {
    let mut out = std::io::stdout().lock();
    match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
        Err(e) => Err(Error::Internal(format!("cannot write the output: {e}"))),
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

fn fail(error: &Error, json: bool) -> i32 {
    let code = error.exit_code();
    complain(&format!("vidlint: {error}"));
    if matches!(error, Error::Usage(_)) {
        complain("Try 'vidlint --help'.");
    }
    if json {
        let body = ErrorOutput {
            tool: "vidlint",
            version: env!("CARGO_PKG_VERSION"),
            error: ErrorBody {
                kind: error.kind(),
                message: error.to_string(),
            },
            exit_code: code,
        };
        if let Ok(text) = to_json(&body) {
            let _ = emit(&text);
        }
    }
    code
}

fn run(args: Vec<OsString>) -> i32 {
    // --help and --version win over everything else, wherever they stand,
    // up to a `--` that ends the options.
    let options = args.iter().take_while(|a| a.as_os_str() != "--");
    let mut wants_version = false;
    for arg in options {
        match arg.to_str() {
            Some("-h" | "--help") => return finish(emit(HELP).map(|()| 0), false),
            Some("-V" | "--version") => wants_version = true,
            _ => {}
        }
    }
    if wants_version {
        let text = format!("vidlint {}\n", env!("CARGO_PKG_VERSION"));
        return finish(emit(&text).map(|()| 0), false);
    }
    let cli = parse(args);
    let json = cli.json;
    finish(dispatch(cli), json)
}

fn finish(result: Result<i32, Error>, json: bool) -> i32 {
    match result {
        Ok(code) => code,
        Err(error) => fail(&error, json),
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
                    if cli.profile.replace(value).is_some() {
                        cli.problems
                            .push("--profile given more than once".to_string());
                    }
                }
                cli.given.push("--profile");
            }
            Long("set") => {
                if let Some(value) = text_value(&mut parser, "--set") {
                    cli.overrides.push(value);
                }
                cli.given.push("--set");
            }
            Long("no-audio") => {
                cli.overrides.push("require_audio=false".to_string());
                cli.given.push("--no-audio");
            }
            Long("mask-band") => {
                if let Some(value) = text_value(&mut parser, "--mask-band") {
                    cli.overrides.push(format!("mask_band={value}"));
                }
                cli.given.push("--mask-band");
            }
            Long("ffmpeg") => {
                match parser.value() {
                    Ok(value) => cli.ffmpeg = Some(PathBuf::from(value)),
                    Err(e) => cli.problems.push(e.to_string()),
                }
                cli.given.push("--ffmpeg");
            }
            Long("ffprobe") => {
                match parser.value() {
                    Ok(value) => cli.ffprobe = Some(PathBuf::from(value)),
                    Err(e) => cli.problems.push(e.to_string()),
                }
                cli.given.push("--ffprobe");
            }
            Long("timeout") => {
                cli.timeout = text_value(&mut parser, "--timeout");
                cli.given.push("--timeout");
            }
            Long("no-decode") => {
                cli.no_decode = true;
                cli.given.push("--no-decode");
            }
            Value(value) => cli.positionals.push(value),
            Long(name) => cli.problems.push(format!("unknown option --{name}")),
            Short(c) => cli.problems.push(format!("unknown option -{c}")),
        }
    }
    cli
}

fn usage(problems: Vec<String>) -> Error {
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

fn dispatch(mut cli: Cli) -> Result<i32, Error> {
    let command = match cli.positionals.first().and_then(|p| p.to_str()) {
        Some(word) if COMMANDS.contains(&word) => {
            let word = word.to_string();
            cli.positionals.remove(0);
            word
        }
        Some(_) => "check".to_string(),
        None if cli.positionals.is_empty() => {
            cli.problems
                .push("no command and no file given".to_string());
            return Err(usage(cli.problems));
        }
        None => "check".to_string(),
    };
    match command.as_str() {
        "help" => emit(HELP).map(|()| 0),
        "explain" => explain(cli),
        "profile" => print_profile(cli),
        "facts" => facts(cli),
        _ => check(cli),
    }
}

/// Builds the profile from `--profile` and the overrides, reporting every
/// problem with either in one error.
fn build_profile(spec: Option<&str>, overrides: &[String]) -> Result<Profile, Error> {
    let mut problems = Vec::new();
    let mut profile = match Profile::load(spec.unwrap_or("shorts")) {
        Ok(profile) => profile,
        Err(Error::Profile(found)) => {
            problems.extend(found);
            Profile::shorts()
        }
        Err(other) => return Err(other),
    };
    if let Err(Error::Profile(found)) = profile.apply_overrides(overrides) {
        problems.extend(found.into_iter().map(|p| format!("--set {p}")));
    }
    if problems.is_empty() {
        Ok(profile)
    } else {
        Err(Error::Profile(problems))
    }
}

fn run_options(cli: &mut Cli) -> Options {
    let mut options = Options {
        ffmpeg: cli.ffmpeg.take(),
        ffprobe: cli.ffprobe.take(),
        ..Options::default()
    };
    if let Some(text) = cli.timeout.take() {
        match text.trim().parse::<u64>() {
            Ok(seconds) if seconds >= 1 => options.timeout = Duration::from_secs(seconds),
            _ => cli.problems.push(format!(
                "--timeout: expected a whole number of seconds, 1 or more; found `{text}`"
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
    let profile = build_profile(cli.profile.as_deref(), &cli.overrides);
    let (Some(file), true) = (file, cli.problems.is_empty()) else {
        if let Err(Error::Profile(found)) = profile {
            cli.problems.extend(found);
        }
        return Err(usage(cli.problems));
    };
    let report = vidlint::lint(&file, &profile?, &options)?;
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
    let profile = build_profile(None, &cli.overrides);
    let (Some(file), true) = (file, cli.problems.is_empty()) else {
        if let Err(Error::Profile(found)) = profile {
            cli.problems.extend(found);
        }
        return Err(usage(cli.problems));
    };
    let mask_band = profile?.mask_band;
    let facts = if cli.no_decode {
        vidlint::probe(&file, &options)?
    } else {
        vidlint::facts(&file, mask_band, &options)?
    };
    let exit_code = i32::from(facts.unreadable.is_some());
    let shown = file.to_string_lossy().into_owned();
    if cli.json {
        emit(&to_json(&FactsOutput {
            tool: "vidlint",
            version: env!("CARGO_PKG_VERSION"),
            file: shown,
            facts: &facts,
            exit_code,
        })?)?;
    } else {
        emit(&format!(
            "vidlint {}: {shown}\n\nFacts\n{}",
            env!("CARGO_PKG_VERSION"),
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
    let profile = build_profile(spec.as_deref(), &cli.overrides);
    if !cli.problems.is_empty() {
        if let Err(Error::Profile(found)) = profile {
            cli.problems.extend(found);
        }
        return Err(usage(cli.problems));
    }
    let profile = profile?;
    emit(&if cli.json {
        to_json(&profile)?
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
        let text = if wanted.is_empty() {
            to_json(&RULES)?
        } else {
            to_json(&wanted)?
        };
        emit(&text)?;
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
