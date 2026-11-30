//! The `wordstamp` command: validate, chunk, export, resolve.
//!
//! Exit codes: 0 success; 1 the timeline is invalid or the anchor does not resolve; 2 usage or
//! environment problem; 3 internal error (a failure inside wordstamp that was not foreseen).

use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{IsTerminal, Read, Write};
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;
use wordstamp::{
    ass, chunk, srt, webvtt, Anchor, AssOptions, ChunkOptions, Chunks, Diagnostic, MaxWords,
    Timeline,
};

const HELP: &str = "\
wordstamp: word timelines for narrated video, and captions made from them

Usage: wordstamp <command> [FILE] [options]

Commands:
  validate   Check a timeline strictly and report every problem found
  chunk      Cut a timeline into caption chunks of one or two words (JSON)
  export     Write captions as SRT, WebVTT or ASS
  resolve    Turn an anchor (sentence, token, text) into a time
  help       Print this help, or the help of one command

FILE is a word timeline in JSON. Without FILE, or with -, the timeline is read
from standard input. A FILE whose name starts with - goes after --.

Options for every command:
  --json          Print one JSON document on standard output instead of text
  -h, --help      Print help and do nothing else
  -V, --version   Print the version and do nothing else

Run `wordstamp <command> --help` for the options of one command.

Exit codes:
  0  success
  1  the timeline is invalid, or the anchor does not resolve
  2  usage or environment problem: bad option, file that cannot be read or
     written
  3  internal error

wordstamp does not listen to audio: it does not make a timeline from a
recording.
";

const HELP_VALIDATE: &str = "\
wordstamp validate [FILE] [--json]

Reads a word timeline strictly and prints the problems found together, not
only the first: unknown or repeated keys, wrong types, ids used twice, times
that are negative, out of order or overlapping, empty words, and words that
are not the sentence text split at white space. The check stops after 1000
problems and says so.

Each problem is one line: a code, a JSON pointer into the file, what was found
and what was expected. Exit code 0 when the timeline is valid, 1 when it is
not.
";

const CHUNK_OPTIONS: &str = "\
\x20 --max-chars <N>          Width guard: join two words only when their texts
                           and the space between them are at most N characters
                           (default 18)
  --max-hold <SECONDS>     How long a chunk may stay after its last word ends
                           when nothing follows at once; words with a longer
                           pause between them are not joined (default 0.3)
  --min-display <SECONDS>  Keep a chunk on screen at least this long when the
                           next chunk allows it; warn when it does not
                           (default 0.1)
  --lowercase              Show every word in lower case
  --strip-punctuation      Drop . , ; : ! ? and ... from the end of each word;
                           symbols and digits are kept (45%. becomes 45%)
";

const HELP_CHUNK: &str = "\
wordstamp chunk [FILE] [--out <FILE>] [options] [--json]

Cuts the timeline into caption chunks and writes them as JSON:

  {\"chunks\": [
    {\"words\": [{\"text\": \"small\", \"start\": 0.2}, {\"text\": \"push\", \"start\": 0.45}], \"end\": 0.85}
  ]}

A chunk appears with its first word; a second word appears at its own start.
The chunk leaves when the next chunk appears, or --max-hold after its last word
ends, whichever is first. Words are never joined across a sentence end, after
a word that ends with . , ; : ! ? ... or a dash, or across a pause longer than
--max-hold.

  -o, --out <FILE>         Write here instead of standard output. The file is
                           written under a temporary name and then renamed.
  --max-words <1|2>        Most words in a chunk (default 2)
";

const HELP_EXPORT: &str = "\
wordstamp export [FILE] --format <srt|vtt|ass> [--out <FILE>] [options] [--json]

Chunks the timeline as `wordstamp chunk` does and writes one caption per
chunk.

  --format <srt|vtt|ass>   SubRip, WebVTT or Advanced SubStation Alpha
                           (required)
  -o, --out <FILE>         Write here instead of standard output. The file is
                           written under a temporary name and then renamed.
  --per-word               One caption per word instead of one per chunk
";

const HELP_EXPORT_ASS: &str = "
Only with --format ass, where each word of a chunk is hidden until its start:
  --play-res <WxH>         Frame that sizes are measured in (default 1080x1920)
  --font <NAME>            Font family named in the style (default Arial); the
                           renderer must have it, nothing is embedded
  --font-size <N>          Font size in frame units (default 96)
  --margin-v <N>           Distance from the bottom of the frame to the text
                           (default a quarter of the height)
  --pop-ms <N>             Fade each word in over N milliseconds (default 0:
                           the word appears at once)

Text is escaped for the format: WebVTT writes & < > as entities; ASS writes
braces as \\{ and \\}, which libass understands. SRT has no escape syntax and
the text is written unchanged.
";

const HELP_RESOLVE: &str = "\
wordstamp resolve [FILE] --sentence <ID> --token <N> --text <WORD> [--json]

Prints the start, in seconds, of the word at position N (counted from 0) of
the sentence ID, if that word is WORD. Trailing . , ; : ! ? and ... are ignored
on both sides; capitals and symbols are not.

When the word there is a different one the command fails with exit code 1
and says where WORD is now, so that a cue cannot silently move to another word
after the script is edited.

  --sentence <ID>          The id of the sentence
  --token <N>              The position of the word in the sentence, from 0
  --text <WORD>            The word expected there
";

/// The largest input read: far beyond any timeline, small enough to refuse a video file quickly.
const MAX_INPUT_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Command {
    Validate,
    Chunk,
    Export,
    Resolve,
}

impl Command {
    const ALL: [Command; 4] = [
        Command::Validate,
        Command::Chunk,
        Command::Export,
        Command::Resolve,
    ];

    fn name(self) -> &'static str {
        match self {
            Command::Validate => "validate",
            Command::Chunk => "chunk",
            Command::Export => "export",
            Command::Resolve => "resolve",
        }
    }

    fn parse(name: &str) -> Option<Command> {
        Command::ALL.into_iter().find(|c| c.name() == name)
    }

    fn help(self) -> String {
        match self {
            Command::Validate => HELP_VALIDATE.to_string(),
            Command::Chunk => format!("{HELP_CHUNK}{CHUNK_OPTIONS}"),
            Command::Export => format!("{HELP_EXPORT}{CHUNK_OPTIONS}{HELP_EXPORT_ASS}"),
            Command::Resolve => HELP_RESOLVE.to_string(),
        }
    }
}

/// An option: its name, whether it takes a value, and the commands that accept it.
struct Spec {
    name: &'static str,
    takes_value: bool,
    commands: &'static [Command],
}

const CHUNKING: &[Command] = &[Command::Chunk, Command::Export];
const EXPORT: &[Command] = &[Command::Export];
const RESOLVE: &[Command] = &[Command::Resolve];

const SPECS: &[Spec] = &[
    spec("out", true, CHUNKING),
    spec("max-words", true, &[Command::Chunk]),
    spec("max-chars", true, CHUNKING),
    spec("max-hold", true, CHUNKING),
    spec("min-display", true, CHUNKING),
    spec("lowercase", false, CHUNKING),
    spec("strip-punctuation", false, CHUNKING),
    spec("format", true, EXPORT),
    spec("per-word", false, EXPORT),
    spec("play-res", true, EXPORT),
    spec("font", true, EXPORT),
    spec("font-size", true, EXPORT),
    spec("margin-v", true, EXPORT),
    spec("pop-ms", true, EXPORT),
    spec("sentence", true, RESOLVE),
    spec("token", true, RESOLVE),
    spec("text", true, RESOLVE),
];

/// Options that only mean something in an ASS file.
const ASS_ONLY: [&str; 5] = ["play-res", "font", "font-size", "margin-v", "pop-ms"];

const fn spec(name: &'static str, takes_value: bool, commands: &'static [Command]) -> Spec {
    Spec {
        name,
        takes_value,
        commands,
    }
}

/// What the command line asked for.
#[derive(Default)]
struct Cli {
    command: Option<Command>,
    file: Option<OsString>,
    json: bool,
    help: bool,
    version: bool,
    /// Options that were given, with their values (empty for flags).
    given: BTreeMap<&'static str, OsString>,
    /// Options given without the value they need. They count as given, and have no value.
    incomplete: Vec<&'static str>,
    problems: Vec<String>,
}

impl Cli {
    fn has(&self, name: &str) -> bool {
        self.given.contains_key(name)
    }

    /// The value of an option as text, when it was given.
    fn text(&mut self, name: &'static str) -> Option<String> {
        if self.incomplete.contains(&name) {
            return None;
        }
        let value = self.given.get(name)?;
        match value.to_str() {
            Some(text) => Some(text.to_string()),
            None => {
                self.problems
                    .push(format!("the value of --{name} is not valid UTF-8"));
                None
            }
        }
    }

    /// The value of an option parsed by `parse`, which explains what it accepts on failure.
    fn parsed<T>(
        &mut self,
        name: &'static str,
        expected: &str,
        parse: impl Fn(&str) -> Option<T>,
    ) -> Option<T> {
        let text = self.text(name)?;
        let value = parse(&text);
        if value.is_none() {
            self.problems
                .push(format!("--{name} {text:?}: expected {expected}"));
        }
        value
    }
}

fn parse_args(args: Vec<OsString>) -> Cli {
    use lexopt::prelude::*;
    let mut cli = Cli::default();
    let mut parser = lexopt::Parser::from_args(args);
    let mut command_seen = false;
    // after an unknown option, which may or may not have taken the next word as its value, loose
    // words are no longer counted as mistakes of their own
    let mut lost = false;
    loop {
        let arg = match parser.next() {
            Ok(Some(arg)) => arg,
            Ok(None) => break,
            Err(e) => {
                cli.problems.push(e.to_string());
                break;
            }
        };
        let name = match arg {
            Long("json") => {
                cli.json = true;
                continue;
            }
            Long("help") | Short('h') => {
                cli.help = true;
                continue;
            }
            Long("version") | Short('V') => {
                cli.version = true;
                continue;
            }
            Short('o') => "out".to_string(),
            Short(c) => {
                // the rest of the word is not read as more options: in `-dash.json` the `h` is
                // not a request for help
                let rest = parser.optional_value().unwrap_or_default();
                let mut word = OsString::from(format!("-{c}"));
                word.push(&rest);
                let hint = if !rest.is_empty() && Path::new(&word).is_file() {
                    format!(
                        " (to read the file {:?}, put it after --)",
                        word.to_string_lossy()
                    )
                } else {
                    String::new()
                };
                cli.problems.push(format!("unknown option -{c}{hint}"));
                lost = true;
                continue;
            }
            Long(name) => name.to_string(),
            Value(value) => {
                if !lost {
                    positional(&mut cli, &mut command_seen, value);
                }
                continue;
            }
        };
        let Some(spec) = SPECS.iter().find(|s| s.name == name) else {
            let known = SPECS
                .iter()
                .map(|s| s.name)
                .chain(["json", "help", "version"]);
            let hint = nearest(&name, known)
                .map_or_else(String::new, |n| format!(" (did you mean --{n}?)"));
            cli.problems.push(format!("unknown option --{name}{hint}"));
            // drop a value given as --name=value; one given as the next word is skipped as "lost"
            let _ = parser.optional_value();
            lost = true;
            continue;
        };
        let value = if spec.takes_value {
            match parser.value() {
                Ok(value) => value,
                Err(_) => {
                    cli.problems.push(format!("--{name} needs a value"));
                    cli.incomplete.push(spec.name);
                    cli.given.insert(spec.name, OsString::new());
                    break;
                }
            }
        } else {
            OsString::new()
        };
        if cli.given.insert(spec.name, value).is_some() {
            cli.problems
                .push(format!("--{name} is given more than once"));
        }
    }
    cli
}

fn positional(cli: &mut Cli, command_seen: &mut bool, value: OsString) {
    if !*command_seen {
        *command_seen = true;
        match value.to_str() {
            Some("help") => {
                cli.help = true;
                // `help <command>`: the next word names the command
                *command_seen = false;
            }
            Some(name) if Command::parse(name).is_some() => cli.command = Command::parse(name),
            _ => {
                let shown = value.to_string_lossy();
                let hint = if Path::new(&value).is_file() {
                    format!(" (to check a file: wordstamp validate {shown})")
                } else {
                    String::new()
                };
                cli.problems.push(format!(
                    "unknown command {shown:?}; the commands are validate, chunk, export, resolve{hint}"
                ));
            }
        }
    } else if cli.file.is_none() {
        cli.file = Some(value);
    } else {
        cli.problems.push(format!(
            "unexpected argument {:?}: one timeline file at most",
            value.to_string_lossy()
        ));
    }
}

/// A known option that the given name is the beginning of, or that begins the given name:
/// `--strip` for `--strip-punctuation`, `--output` for `--out`.
fn nearest<'a>(wanted: &str, mut known: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    known.find(|k| !wanted.is_empty() && (k.starts_with(wanted) || wanted.starts_with(k)))
}

/// Why a command could not do its work.
enum Failure {
    /// The command line is wrong: exit code 2.
    Usage(Vec<String>),
    /// A file or a stream cannot be read or written: exit code 2.
    Environment(String),
}

/// What a command produced.
struct Outcome {
    /// Text mode: standard output.
    stdout: String,
    /// Text mode: standard error.
    stderr: String,
    /// JSON mode: the document for standard output.
    document: Map<String, Value>,
    code: u8,
}

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let code = std::panic::catch_unwind(|| run(args)).unwrap_or_else(|_| {
        complain("wordstamp: internal error: unexpected failure; please report it with the message above");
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
fn emit(text: &str) -> Result<(), Failure> {
    let mut out = std::io::stdout().lock();
    match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
        Err(e) => Err(Failure::Environment(format!(
            "cannot write to standard output: {e}"
        ))),
    }
}

fn pretty(document: &Map<String, Value>) -> String {
    let mut text = serde_json::to_string_pretty(document).unwrap_or_else(|_| String::from("{}"));
    text.push('\n');
    text
}

fn run(args: Vec<OsString>) -> u8 {
    let mut cli = parse_args(args);
    if cli.help {
        let text = cli.command.map_or_else(|| HELP.to_string(), Command::help);
        return finish(emit(&text).map(|()| 0), None, false);
    }
    if cli.version {
        let text = format!("wordstamp {}\n", env!("CARGO_PKG_VERSION"));
        return finish(emit(&text).map(|()| 0), None, false);
    }
    let (command, json) = (cli.command, cli.json);
    let result = execute(&mut cli).and_then(|outcome| {
        if json {
            emit(&pretty(&outcome.document))?;
        } else {
            emit(&outcome.stdout)?;
            if !outcome.stderr.is_empty() {
                complain(outcome.stderr.trim_end_matches('\n'));
            }
        }
        Ok(outcome.code)
    });
    finish(result, command, json)
}

/// Reports a failure, if there is one, and gives the exit code.
fn finish(result: Result<u8, Failure>, command: Option<Command>, json: bool) -> u8 {
    let (kind, message, code) = match result {
        Ok(code) => return code,
        Err(Failure::Usage(problems)) => ("usage", problems.join("\n"), 2),
        Err(Failure::Environment(message)) => ("environment", message, 2),
    };
    for line in message.lines() {
        complain(&format!("wordstamp: {line}"));
    }
    if kind == "usage" {
        let help = command.map_or_else(
            || "wordstamp --help".to_string(),
            |c| format!("wordstamp {} --help", c.name()),
        );
        complain(&format!("Try '{help}'."));
    }
    if json {
        let mut document = Map::new();
        document.insert("command".into(), json!(command.map(Command::name)));
        document.insert("ok".into(), json!(false));
        document.insert("exit_code".into(), json!(code));
        document.insert("diagnostics".into(), json!([]));
        document.insert("error".into(), json!({"kind": kind, "message": message}));
        // if this fails too there is nothing more to do; the exit code still tells
        let _ = emit(&pretty(&document));
    }
    code
}

fn execute(cli: &mut Cli) -> Result<Outcome, Failure> {
    let Some(command) = cli.command else {
        let mut problems = std::mem::take(&mut cli.problems);
        if problems.is_empty() {
            problems.push("no command given".to_string());
        }
        return Err(Failure::Usage(problems));
    };
    for spec in SPECS {
        if cli.has(spec.name) && !spec.commands.contains(&command) {
            cli.problems.push(format!(
                "--{} is not an option of {}",
                spec.name,
                command.name()
            ));
        }
    }
    // read every option before touching a file, so that all usage problems are reported together
    let work = match command {
        Command::Validate => Work::Validate,
        Command::Chunk => Work::Chunk(chunk_options(cli)),
        Command::Export => {
            let format = cli.parsed("format", "srt, vtt or ass", Format::parse);
            if !cli.has("format") {
                cli.problems
                    .push("export needs --format srt, vtt or ass".to_string());
            }
            if format.is_some_and(|f| f != Format::Ass) {
                for name in ASS_ONLY {
                    if cli.has(name) {
                        cli.problems
                            .push(format!("--{name} applies only to --format ass"));
                    }
                }
            }
            let options = chunk_options(cli);
            let ass_options = ass_options(cli);
            Work::Export(format.unwrap_or(Format::Srt), options, ass_options)
        }
        Command::Resolve => {
            for name in ["sentence", "token", "text"] {
                if !cli.has(name) {
                    cli.problems.push(format!("resolve needs --{name}"));
                }
            }
            let token = cli.parsed("token", "a position counted from 0", |t| {
                t.parse::<usize>().ok()
            });
            Work::Resolve(Anchor {
                sentence: cli.text("sentence").unwrap_or_default(),
                token: token.unwrap_or(0),
                text: cli.text("text").unwrap_or_default(),
            })
        }
    };
    if !cli.problems.is_empty() {
        return Err(Failure::Usage(std::mem::take(&mut cli.problems)));
    }

    let (label, bytes) = read_input(cli.file.as_deref())?;
    let shown = if label == "-" {
        "standard input"
    } else {
        label.as_str()
    };
    let out = cli
        .given
        .get("out")
        .filter(|path| path.as_os_str() != "-")
        .cloned();
    let mut document = Map::new();
    document.insert("command".into(), json!(command.name()));
    document.insert("file".into(), json!(label));

    let timeline = match Timeline::from_slice(&bytes) {
        Ok(timeline) => timeline,
        Err(diagnostics) => {
            let mut report = lines(&diagnostics);
            // a list that was cut short ends with a line that says so, which is not a problem
            // of the file
            let cut = diagnostics
                .last()
                .is_some_and(|d| d.code == wordstamp::diag::TOO_MANY);
            let problems = if cut {
                format!("more than {}", count(diagnostics.len() - 1, "problem"))
            } else {
                count(diagnostics.len(), "problem")
            };
            report.push_str(&format!(
                "invalid timeline: {problems}{}\n",
                match command {
                    Command::Validate => "",
                    Command::Chunk | Command::Export => "; nothing written",
                    Command::Resolve => "; the anchor was not resolved",
                }
            ));
            // for validate the report is the product; for the others it is a complaint
            let (stdout, stderr) = if command == Command::Validate {
                (report, String::new())
            } else {
                (String::new(), report)
            };
            return Ok(close(document, stdout, stderr, &diagnostics, 1));
        }
    };

    match work {
        Work::Validate => {
            let (sentences, words) = (timeline.sentences().len(), timeline.word_count());
            let stdout = format!(
                "valid: {shown}: {}, {}, {} s\n",
                count(sentences, "sentence"),
                count(words, "word"),
                timeline.duration()
            );
            document.insert("sentences".into(), json!(sentences));
            document.insert("words".into(), json!(words));
            document.insert("duration".into(), json!(timeline.duration()));
            Ok(close(document, stdout, String::new(), &[], 0))
        }
        Work::Chunk(options) => {
            let chunks = chunk(&timeline, &options);
            let n = chunks.chunks().len();
            document.insert("words".into(), json!(timeline.word_count()));
            document.insert("count".into(), json!(n));
            let summary = format!(
                "{} from {}",
                count(n, "chunk"),
                count(timeline.word_count(), "word")
            );
            let stdout = deliver(
                out.as_deref(),
                &chunks.to_json(),
                &summary,
                chunks.warnings(),
                &mut document,
                cli.json,
                || ("chunks", chunks_value(&chunks)),
            )?;
            let stderr = lines(chunks.warnings());
            Ok(close(document, stdout, stderr, chunks.warnings(), 0))
        }
        Work::Export(format, options, ass_options) => {
            let chunks = chunk(&timeline, &options);
            let export = match format {
                Format::Srt => srt(&chunks),
                Format::Vtt => webvtt(&chunks),
                Format::Ass => ass(&chunks, &ass_options).map_err(|d| {
                    Failure::Usage(vec![format!(
                        "cannot write the ASS file: found {}; expected {}",
                        d.found, d.expected
                    )])
                })?,
            };
            let mut warnings = chunks.warnings().to_vec();
            warnings.extend(export.warnings.iter().cloned());
            document.insert("format".into(), json!(format.name()));
            document.insert("count".into(), json!(export.cues));
            let summary = format!(
                "{} from {} as {}",
                count(export.cues, "caption"),
                count(timeline.word_count(), "word"),
                format.name()
            );
            let stdout = deliver(
                out.as_deref(),
                &export.text,
                &summary,
                &warnings,
                &mut document,
                cli.json,
                || ("text", json!(export.text)),
            )?;
            let stderr = lines(&warnings);
            Ok(close(document, stdout, stderr, &warnings, 0))
        }
        Work::Resolve(anchor) => {
            document.insert(
                "anchor".into(),
                json!({"sentence": anchor.sentence, "token": anchor.token, "text": anchor.text}),
            );
            match timeline.resolve(&anchor) {
                Ok(resolved) => {
                    document.insert("start".into(), json!(resolved.start));
                    document.insert("end".into(), json!(resolved.end));
                    document.insert("pointer".into(), json!(resolved.pointer()));
                    document.insert("word".into(), json!(resolved.text));
                    let stdout = format!("{}\n", resolved.start);
                    Ok(close(document, stdout, String::new(), &[], 0))
                }
                Err(diagnostic) => {
                    let diagnostics = [diagnostic];
                    let stderr = lines(&diagnostics);
                    Ok(close(document, String::new(), stderr, &diagnostics, 1))
                }
            }
        }
    }
}

/// What a command will do once the timeline is read.
enum Work {
    Validate,
    Chunk(ChunkOptions),
    Export(Format, ChunkOptions, AssOptions),
    Resolve(Anchor),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Srt,
    Vtt,
    Ass,
}

impl Format {
    fn parse(name: &str) -> Option<Format> {
        match name {
            "srt" => Some(Format::Srt),
            "vtt" => Some(Format::Vtt),
            "ass" => Some(Format::Ass),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Format::Srt => "srt",
            Format::Vtt => "vtt",
            Format::Ass => "ass",
        }
    }
}

/// Completes the JSON document and bundles the outcome.
fn close(
    mut document: Map<String, Value>,
    stdout: String,
    stderr: String,
    diagnostics: &[Diagnostic],
    code: u8,
) -> Outcome {
    document.insert("ok".into(), json!(code == 0));
    document.insert("exit_code".into(), json!(code));
    document.insert(
        "diagnostics".into(),
        Value::Array(diagnostics.iter().map(Diagnostic::to_json).collect()),
    );
    Outcome {
        stdout,
        stderr,
        document,
        code,
    }
}

/// Puts the product where it was asked for and returns what text mode prints on standard output:
/// the product itself, or a one-line summary when it went to a file. In JSON mode the product is
/// put in the document unless it went to a file.
fn deliver(
    out: Option<&std::ffi::OsStr>,
    product: &str,
    summary: &str,
    warnings: &[Diagnostic],
    document: &mut Map<String, Value>,
    json: bool,
    embedded: impl FnOnce() -> (&'static str, Value),
) -> Result<String, Failure> {
    let Some(path) = out else {
        document.insert("out".into(), Value::Null);
        if json {
            let (key, value) = embedded();
            document.insert(key.into(), value);
        }
        return Ok(product.to_string());
    };
    let path = Path::new(path);
    write_atomic(path, product.as_bytes())?;
    document.insert("out".into(), json!(path.to_string_lossy()));
    let noted = match warnings.len() {
        0 => String::new(),
        n => format!(" ({})", count(n, "warning")),
    };
    Ok(format!("{summary} written to {}{noted}\n", path.display()))
}

fn chunks_value(chunks: &Chunks) -> Value {
    Value::Array(
        chunks
            .chunks()
            .iter()
            .map(|c| {
                let words: Vec<Value> = c
                    .words
                    .iter()
                    .map(|w| json!({"text": w.text, "start": w.start}))
                    .collect();
                json!({"words": words, "end": c.end})
            })
            .collect(),
    )
}

fn count(n: usize, noun: &str) -> String {
    if n == 1 {
        format!("1 {noun}")
    } else {
        format!("{n} {noun}s")
    }
}

/// One line per diagnostic.
fn lines(diagnostics: &[Diagnostic]) -> String {
    diagnostics.iter().map(|d| format!("{d}\n")).collect()
}

fn chunk_options(cli: &mut Cli) -> ChunkOptions {
    let defaults = ChunkOptions::default();
    let max_words = cli.parsed("max-words", "1 or 2", |t| match t {
        "1" => Some(MaxWords::One),
        "2" => Some(MaxWords::Two),
        _ => None,
    });
    ChunkOptions {
        max_words: if cli.has("per-word") {
            MaxWords::One
        } else {
            max_words.unwrap_or(defaults.max_words)
        },
        max_chars: cli
            .parsed("max-chars", "a whole number from 1 to 1000", |t| {
                t.parse::<usize>().ok().filter(|n| (1..=1000).contains(n))
            })
            .unwrap_or(defaults.max_chars),
        max_hold: cli
            .parsed("max-hold", "a number of seconds from 0 to 3600", seconds)
            .unwrap_or(defaults.max_hold),
        min_display: cli
            .parsed("min-display", "a number of seconds from 0 to 3600", seconds)
            .unwrap_or(defaults.min_display),
        lowercase: cli.has("lowercase"),
        strip_punctuation: cli.has("strip-punctuation"),
    }
}

fn ass_options(cli: &mut Cli) -> AssOptions {
    let defaults = AssOptions::default();
    AssOptions {
        play_res: cli
            .parsed(
                "play-res",
                "a frame as WIDTHxHEIGHT, each from 1 to 16384, for example 1080x1920",
                |t| {
                    let (w, h) = t.split_once(['x', 'X'])?;
                    Some((pixels(w, 1)?, pixels(h, 1)?))
                },
            )
            .unwrap_or(defaults.play_res),
        font: cli.text("font").unwrap_or(defaults.font),
        font_size: cli
            .parsed("font-size", "a whole number from 1 to 16384", |t| {
                pixels(t, 1)
            })
            .unwrap_or(defaults.font_size),
        margin_v: cli.parsed("margin-v", "a whole number from 0 to 16384", |t| {
            pixels(t, 0)
        }),
        pop: cli
            .parsed(
                "pop-ms",
                "a whole number of milliseconds from 0 to 10000",
                |t| t.parse::<u64>().ok().filter(|n| *n <= 10_000),
            )
            .map_or(defaults.pop, Duration::from_millis),
    }
}

/// A number of seconds from 0 to 3600, as given on the command line.
fn seconds(text: &str) -> Option<Duration> {
    let value = text.parse::<f64>().ok()?;
    (value.is_finite() && (0.0..=3600.0).contains(&value))
        .then(|| Duration::from_micros((value * 1e6).round() as u64))
}

/// A whole number of pixels from `low` to 16384.
fn pixels(text: &str, low: u32) -> Option<u32> {
    text.parse::<u32>()
        .ok()
        .filter(|n| (low..=16_384).contains(n))
}

/// Reads the timeline: a file, or standard input for no name or `-`. Returns a label for messages
/// and the bytes.
fn read_input(file: Option<&std::ffi::OsStr>) -> Result<(String, Vec<u8>), Failure> {
    let mut bytes = Vec::new();
    let label = match file.filter(|f| *f != "-") {
        None => {
            let stdin = std::io::stdin();
            if file.is_none() && stdin.is_terminal() {
                return Err(Failure::Usage(vec![
                    "no timeline: name a file, or pipe one on standard input".to_string(),
                ]));
            }
            stdin
                .lock()
                .take(MAX_INPUT_BYTES + 1)
                .read_to_end(&mut bytes)
                .map_err(|e| Failure::Environment(format!("cannot read standard input: {e}")))?;
            "-".to_string()
        }
        Some(name) => {
            let path = Path::new(name);
            let shown = path.display();
            if path.is_dir() {
                return Err(Failure::Environment(format!(
                    "cannot read {shown}: it is a directory"
                )));
            }
            std::fs::File::open(path)
                .and_then(|f| f.take(MAX_INPUT_BYTES + 1).read_to_end(&mut bytes))
                .map_err(|e| Failure::Environment(format!("cannot read {shown}: {e}")))?;
            path.to_string_lossy().into_owned()
        }
    };
    if bytes.len() as u64 > MAX_INPUT_BYTES {
        return Err(Failure::Environment(format!(
            "{} is larger than 64 MiB; that is not a word timeline",
            if label == "-" {
                "standard input"
            } else {
                &label
            }
        )));
    }
    Ok((label, bytes))
}

/// Writes a file so that a reader never sees half of it and a failed run leaves the old file as
/// it was: the bytes go to a new file with a temporary name beside `path`, which is then renamed
/// into place.
///
/// Something that is there already and is not a regular file (a device such as `/dev/null`, a
/// named pipe) is written into instead: renaming a file over it would destroy it and deliver
/// nothing to whoever reads it. A symbolic link is followed, as it is by a shell redirection: the
/// file it names is the one replaced, and the link stays.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), Failure> {
    let shown = path.display();
    let fail = |why: String| Failure::Environment(format!("cannot write {shown}: {why}"));
    // what the name leads to now, through any symbolic links
    let existing = std::fs::metadata(path).ok();
    if let Some(meta) = &existing {
        if meta.is_dir() {
            return Err(fail("it is a directory".to_string()));
        }
        if !meta.is_file() {
            return std::fs::OpenOptions::new()
                .write(true)
                .open(path)
                .and_then(|mut file| file.write_all(bytes).and_then(|()| file.flush()))
                .map_err(|e| fail(e.to_string()));
        }
    }
    let target = through_links(path).map_err(|e| fail(e.to_string()))?;
    let name = target
        .file_name()
        .ok_or_else(|| fail("not a file name".to_string()))?;
    let (temporary, mut file) = create_beside(&target, name).map_err(|e| fail(e.to_string()))?;
    let written =
        file.write_all(bytes)
            .and_then(|()| file.flush())
            .and_then(|()| match &existing {
                // the new file takes the place of the old one, and keeps its permissions
                Some(meta) => file.set_permissions(meta.permissions()),
                None => Ok(()),
            });
    drop(file);
    written
        .and_then(|()| std::fs::rename(&temporary, &target))
        .map_err(|e| {
            let _ = std::fs::remove_file(&temporary);
            fail(e.to_string())
        })
}

/// Where a name leads through symbolic links: the path of the file to replace. A link to a file
/// that does not exist yet leads to that missing file. A name that is not a link is returned as
/// it is.
fn through_links(path: &Path) -> std::io::Result<std::path::PathBuf> {
    let mut current = path.to_path_buf();
    for _ in 0..32 {
        let is_link = std::fs::symlink_metadata(&current)
            .map(|meta| meta.file_type().is_symlink())
            .unwrap_or(false);
        if !is_link {
            return Ok(current);
        }
        let named = std::fs::read_link(&current)?;
        // a relative link is relative to the directory the link is in
        current = match current.parent() {
            Some(directory) => directory.join(named),
            None => named,
        };
    }
    Err(std::io::Error::other("too many levels of symbolic links"))
}

/// Creates the temporary file for `path`: `.NAME.PID.tmp` in the same directory. The file is
/// always a new one. A name that is taken, by a file or by a symbolic link, is never written
/// through; the next name is tried instead.
fn create_beside(
    path: &Path,
    name: &std::ffi::OsStr,
) -> std::io::Result<(std::path::PathBuf, std::fs::File)> {
    let pid = std::process::id();
    let mut attempt = 0;
    loop {
        let mut temporary = OsString::from(".");
        temporary.push(name);
        temporary.push(match attempt {
            0 => format!(".{pid}.tmp"),
            n => format!(".{pid}-{n}.tmp"),
        });
        let temporary = path.with_file_name(temporary);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
        {
            Ok(file) => return Ok((temporary, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && attempt < 16 => {
                attempt += 1;
            }
            Err(e) => return Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A new, empty directory for one test, beside the test program in the build directory.
    fn scratch(name: &str) -> std::path::PathBuf {
        let program = std::env::current_exe().unwrap();
        let dir = program
            .parent()
            .unwrap()
            .join(format!("wordstamp-main-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn listing(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_new_file_and_a_replaced_file_leave_nothing_else_behind() {
        let dir = scratch("plain");
        let target = dir.join("out.json");
        assert!(write_atomic(&target, b"first\n").is_ok());
        assert_eq!(std::fs::read(&target).unwrap(), b"first\n");
        assert!(write_atomic(&target, b"second\n").is_ok());
        assert_eq!(std::fs::read(&target).unwrap(), b"second\n");
        assert_eq!(listing(&dir), ["out.json"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_temporary_name_that_is_taken_is_not_written_through() {
        // somebody who can write to the directory puts a link where the temporary file will be,
        // pointing at a file they want overwritten
        let dir = scratch("planted");
        let victim = dir.join("victim.txt");
        std::fs::write(&victim, "precious\n").unwrap();
        let planted = dir.join(format!(".out.json.{}.tmp", std::process::id()));
        std::os::unix::fs::symlink(&victim, &planted).unwrap();

        let target = dir.join("out.json");
        assert!(write_atomic(&target, b"chunks\n").is_ok());
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "precious\n");
        assert_eq!(std::fs::read(&target).unwrap(), b"chunks\n");
        let kind = std::fs::symlink_metadata(&target).unwrap().file_type();
        assert!(
            kind.is_file(),
            "the target is a file of its own, not the link"
        );
        // the link is not ours to remove; the second name that was used is gone
        assert_eq!(
            listing(&dir),
            [
                planted.file_name().unwrap().to_str().unwrap(),
                "out.json",
                "victim.txt"
            ]
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_symbolic_link_is_followed_and_kept() {
        use std::os::unix::fs::symlink;
        let dir = scratch("links");
        std::fs::create_dir_all(dir.join("a")).unwrap();
        std::fs::create_dir_all(dir.join("b")).unwrap();
        let is_link = |path: &Path| {
            std::fs::symlink_metadata(path)
                .unwrap()
                .file_type()
                .is_symlink()
        };

        // a relative link into another directory, to a file that exists
        let real = dir.join("b").join("real.srt");
        std::fs::write(&real, "old\n").unwrap();
        let link = dir.join("a").join("link.srt");
        symlink("../b/real.srt", &link).unwrap();
        assert!(write_atomic(&link, b"new\n").is_ok());
        assert!(is_link(&link));
        assert_eq!(std::fs::read(&real).unwrap(), b"new\n");
        assert_eq!(listing(&dir.join("a")), ["link.srt"]);
        assert_eq!(listing(&dir.join("b")), ["real.srt"]);

        // a link to a link to a file that does not exist yet: the file is made where they lead
        let second = dir.join("a").join("second.srt");
        symlink(
            dir.join("b").join("made.srt"),
            dir.join("a").join("first.srt"),
        )
        .unwrap();
        symlink("first.srt", &second).unwrap();
        assert!(write_atomic(&second, b"made\n").is_ok());
        assert!(is_link(&second) && is_link(&dir.join("a").join("first.srt")));
        assert_eq!(
            std::fs::read(dir.join("b").join("made.srt")).unwrap(),
            b"made\n"
        );
        assert_eq!(listing(&dir.join("b")), ["made.srt", "real.srt"]);

        // a link that leads back to itself is refused
        let round = dir.join("a").join("round.srt");
        symlink("round.srt", &round).unwrap();
        let Err(Failure::Environment(message)) = write_atomic(&round, b"x") else {
            panic!("a link to itself was written");
        };
        assert!(
            message.ends_with("too many levels of symbolic links"),
            "{message}"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_replaced_file_keeps_its_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("mode");
        let target = dir.join("out.srt");
        std::fs::write(&target, "old\n").unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(write_atomic(&target, b"new\n").is_ok());
        assert_eq!(std::fs::read(&target).unwrap(), b"new\n");
        let mode = std::fs::metadata(&target).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_directory_and_a_missing_directory_are_refused_and_nothing_is_left() {
        let dir = scratch("refused");
        let sub = dir.join("sub");
        std::fs::create_dir(&sub).unwrap();
        for target in [sub.clone(), dir.join("missing").join("out.json")] {
            let Err(Failure::Environment(message)) = write_atomic(&target, b"x") else {
                panic!("{} was written", target.display());
            };
            assert!(message.starts_with("cannot write "), "{message}");
        }
        assert_eq!(listing(&dir), ["sub"]);
        assert_eq!(listing(&sub), Vec::<String>::new());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
