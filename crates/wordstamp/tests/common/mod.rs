//! Helpers shared by the integration tests.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use wordstamp::{Sentence, Timeline, Word};

/// The directory of this crate.
pub fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

pub fn read(relative: &str) -> String {
    let path = crate_dir().join(relative);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The sample timeline shipped with the crate.
pub fn lift() -> Timeline {
    load("timelines/lift.json")
}

pub fn load(relative: &str) -> Timeline {
    Timeline::from_json(&read(relative)).unwrap_or_else(|d| panic!("{relative}: {d:#?}"))
}

/// Every `.json` file of a fixture directory, sorted by name.
pub fn fixtures(kind: &str) -> Vec<(String, PathBuf)> {
    let dir = crate_dir().join("tests/fixtures").join(kind);
    let mut found: Vec<(String, PathBuf)> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == "json"))
        .map(|path| {
            (
                path.file_stem().unwrap().to_string_lossy().into_owned(),
                path,
            )
        })
        .collect();
    found.sort();
    found
}

/// Compares `actual` with a stored file. With `WORDSTAMP_BLESS=1` the file is rewritten instead,
/// which is how the stored files are made after a deliberate change; read the diff before
/// committing it.
pub fn assert_golden(relative: &str, actual: &str) {
    let path = crate_dir().join(relative);
    if std::env::var_os("WORDSTAMP_BLESS").is_some_and(|v| v == "1") {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, actual).unwrap();
        return;
    }
    let expected = std::fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!(
            "{}: {e}\nrun the tests once with WORDSTAMP_BLESS=1 to create it",
            path.display()
        )
    });
    assert!(
        expected == actual,
        "{relative} differs from the output.\n--- stored\n{expected}\n--- now\n{actual}"
    );
}

/// A timeline with sentences `s0`, `s1`, ... and no sentence texts.
pub fn timeline(sentences: &[&[(&str, f64, f64)]]) -> Timeline {
    Timeline::new(
        sentences
            .iter()
            .enumerate()
            .map(|(si, words)| Sentence {
                id: format!("s{si}"),
                text: None,
                words: words
                    .iter()
                    .map(|&(text, start, end)| Word {
                        text: text.to_string(),
                        start,
                        end,
                    })
                    .collect(),
            })
            .collect(),
    )
    .unwrap_or_else(|d| panic!("{d:#?}"))
}

/// One sentence of `n` words, all `word`, each `step` seconds after the one before it and half a
/// step long. With a `word` that ends a clause every word is a chunk of its own.
pub fn ticking(n: u32, word: &str, step: f64) -> Timeline {
    let words: Vec<(&str, f64, f64)> = (0..n)
        .map(|i| (word, f64::from(i) * step, (f64::from(i) + 0.5) * step))
        .collect();
    timeline(&[&words])
}

/// The `wordstamp` binary built for this test run.
#[cfg(feature = "cli")]
pub fn wordstamp() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_wordstamp"));
    command.current_dir(crate_dir()).stdin(Stdio::null());
    command
}

/// What a run printed and how it ended.
pub struct Ran {
    pub stdout: String,
    pub stderr: String,
    pub code: i32,
}

pub fn ran(output: Output) -> Ran {
    Ran {
        stdout: String::from_utf8(output.stdout).expect("standard output is UTF-8"),
        stderr: String::from_utf8(output.stderr).expect("standard error is UTF-8"),
        code: output.status.code().expect("the process was not killed"),
    }
}

/// Runs the binary with these arguments in the crate directory.
#[cfg(feature = "cli")]
pub fn run(args: &[&str]) -> Ran {
    ran(wordstamp().args(args).output().expect("the binary starts"))
}

/// Runs the binary with these arguments and this standard input.
#[cfg(feature = "cli")]
pub fn run_with_stdin(args: &[&str], input: &[u8]) -> Ran {
    use std::io::Write;
    let mut child = wordstamp()
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the binary starts");
    let mut stdin = child.stdin.take().unwrap();
    // the binary may stop reading early (help, usage errors); a closed pipe is fine then
    let _ = stdin.write_all(input);
    drop(stdin);
    ran(child.wait_with_output().unwrap())
}

/// A new, empty directory for one test, under the build's temporary directory.
pub fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("wordstamp-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A small deterministic generator (SplitMix64), so that the randomised tests see the same cases
/// on every run and on every machine.
pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A number from 0 to `n - 1`.
    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    pub fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }

    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len() as u64) as usize]
    }
}

/// `ffmpeg`, when it is installed and can start.
pub fn ffmpeg() -> Option<Command> {
    let probe = Command::new("ffmpeg")
        .arg("-version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    match probe {
        Ok(status) if status.success() => {
            let mut command = Command::new("ffmpeg");
            command
                .args(["-hide_banner", "-loglevel", "error", "-nostdin"])
                .stdin(Stdio::null());
            Some(command)
        }
        _ => None,
    }
}

/// One caption read back from an SRT or WebVTT file.
#[derive(Debug, PartialEq)]
pub struct Cue {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

/// `HH:MM:SS<sep>mmm` as milliseconds; anything else is a test failure.
fn stamp_ms(stamp: &str, separator: char) -> u64 {
    let (clock, ms) = stamp
        .split_once(separator)
        .unwrap_or_else(|| panic!("no {separator:?} in the time {stamp:?}"));
    let parts: Vec<&str> = clock.split(':').collect();
    assert_eq!(parts.len(), 3, "{stamp:?}");
    assert!(
        parts[0].len() >= 2 && parts[1].len() == 2 && parts[2].len() == 2,
        "{stamp:?}"
    );
    assert_eq!(ms.len(), 3, "{stamp:?}");
    let n = |s: &str| -> u64 {
        assert!(s.bytes().all(|b| b.is_ascii_digit()), "{stamp:?}");
        s.parse().unwrap()
    };
    let (h, m, s) = (n(parts[0]), n(parts[1]), n(parts[2]));
    assert!(m < 60 && s < 60, "{stamp:?}");
    ((h * 60 + m) * 60 + s) * 1000 + n(ms)
}

fn timing(line: &str, separator: char) -> (u64, u64) {
    let (start, end) = line
        .split_once(" --> ")
        .unwrap_or_else(|| panic!("not a timing line: {line:?}"));
    (stamp_ms(start, separator), stamp_ms(end, separator))
}

/// Reads an SRT file the strict way: blocks separated by one empty line, each a running number, a
/// timing line and one line of text.
pub fn parse_srt(text: &str) -> Vec<Cue> {
    if text.is_empty() {
        return Vec::new();
    }
    assert!(
        text.ends_with('\n') && !text.ends_with("\n\n"),
        "one final line feed"
    );
    assert!(!text.contains('\r'));
    text[..text.len() - 1]
        .split("\n\n")
        .enumerate()
        .map(|(n, block)| {
            let lines: Vec<&str> = block.split('\n').collect();
            assert_eq!(lines.len(), 3, "block {n}: {block:?}");
            assert_eq!(lines[0], (n + 1).to_string(), "block {n} is numbered");
            let (start_ms, end_ms) = timing(lines[1], ',');
            assert!(!lines[2].is_empty());
            Cue {
                start_ms,
                end_ms,
                text: lines[2].to_string(),
            }
        })
        .collect()
}

/// Reads a WebVTT file the strict way and resolves the three character references it may hold.
pub fn parse_vtt(text: &str) -> Vec<Cue> {
    let rest = text.strip_prefix("WEBVTT\n").expect("the WEBVTT header");
    assert!(!text.contains('\r'));
    if rest.is_empty() {
        return Vec::new();
    }
    let rest = rest
        .strip_prefix('\n')
        .expect("an empty line after the header");
    assert!(rest.ends_with('\n') && !rest.ends_with("\n\n"));
    rest[..rest.len() - 1]
        .split("\n\n")
        .map(|block| {
            let lines: Vec<&str> = block.split('\n').collect();
            assert_eq!(lines.len(), 2, "{block:?}");
            let (start_ms, end_ms) = timing(lines[0], '.');
            let payload = lines[1];
            assert!(
                !payload.contains("-->"),
                "an arrow in cue text: {payload:?}"
            );
            assert!(
                !payload.contains('<') && !payload.contains('>'),
                "{payload:?}"
            );
            // every ampersand must start one of the references that were written
            let mut out = String::new();
            let mut tail = payload;
            while let Some(at) = tail.find('&') {
                out.push_str(&tail[..at]);
                let after = &tail[at..];
                let (reference, c) = [("&amp;", '&'), ("&lt;", '<'), ("&gt;", '>')]
                    .into_iter()
                    .find(|(r, _)| after.starts_with(r))
                    .unwrap_or_else(|| panic!("a bare ampersand in {payload:?}"));
                out.push(c);
                tail = &after[reference.len()..];
            }
            out.push_str(tail);
            Cue {
                start_ms,
                end_ms,
                text: out,
            }
        })
        .collect()
}

/// One piece of text in an ASS event, with the override tags in force for it.
#[derive(Debug, PartialEq)]
pub struct AssRun {
    /// The contents of the override block in front of the text; empty when there is none.
    pub tags: String,
    pub text: String,
}

/// One `Dialogue` line of an ASS file.
#[derive(Debug, PartialEq)]
pub struct AssEvent {
    pub start_cs: u64,
    pub end_cs: u64,
    pub runs: Vec<AssRun>,
}

impl AssEvent {
    /// The text a viewer sees once every word has appeared.
    pub fn text(&self) -> String {
        self.runs.iter().map(|r| r.text.as_str()).collect()
    }
}

fn ass_stamp_cs(stamp: &str) -> u64 {
    let (clock, cs) = stamp.split_once('.').unwrap_or_else(|| panic!("{stamp:?}"));
    let parts: Vec<&str> = clock.split(':').collect();
    assert_eq!(parts.len(), 3, "{stamp:?}");
    assert!(
        parts[1].len() == 2 && parts[2].len() == 2 && cs.len() == 2,
        "{stamp:?}"
    );
    let n = |s: &str| -> u64 {
        assert!(
            !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()),
            "{stamp:?}"
        );
        s.parse().unwrap()
    };
    let (h, m, s) = (n(parts[0]), n(parts[1]), n(parts[2]));
    assert!(m < 60 && s < 60, "{stamp:?}");
    ((h * 60 + m) * 60 + s) * 100 + n(cs)
}

/// Splits event text the way libass does: `{...}` is an override block when a closing brace
/// follows; `\\{` and `\\}` are braces; `\\N`, `\\n` and `\\h` are a line break, a soft break and a hard
/// space. The word joiner (U+2060) draws nothing and is dropped.
pub fn ass_runs(text: &str) -> Vec<AssRun> {
    let chars: Vec<char> = text.chars().collect();
    let mut runs: Vec<AssRun> = Vec::new();
    let mut current = AssRun {
        tags: String::new(),
        text: String::new(),
    };
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '{' {
            if let Some(close) = chars[i..].iter().position(|&c| c == '}') {
                if !current.text.is_empty() || !current.tags.is_empty() {
                    runs.push(current);
                }
                current = AssRun {
                    tags: chars[i + 1..i + close].iter().collect(),
                    text: String::new(),
                };
                i += close + 1;
                continue;
            }
        }
        if c == '\\' {
            match chars.get(i + 1) {
                Some('N') => {
                    current.text.push('\n');
                    i += 2;
                    continue;
                }
                Some('n') => {
                    current.text.push(' ');
                    i += 2;
                    continue;
                }
                Some('h') => {
                    current.text.push('\u{a0}');
                    i += 2;
                    continue;
                }
                Some(&brace @ ('{' | '}')) => {
                    current.text.push(brace);
                    i += 2;
                    continue;
                }
                _ => {}
            }
        }
        if c != '\u{2060}' {
            current.text.push(c);
        }
        i += 1;
    }
    if !current.text.is_empty() || !current.tags.is_empty() {
        runs.push(current);
    }
    runs
}

/// Reads the events of an ASS file and checks the fixed parts of every line.
pub fn parse_ass(text: &str) -> Vec<AssEvent> {
    assert!(text.starts_with("[Script Info]\n") && text.ends_with('\n'));
    assert!(!text.contains('\r'));
    let (_, events) = text
        .split_once("\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n")
        .expect("the events section");
    events
        .lines()
        .map(|line| {
            let rest = line
                .strip_prefix("Dialogue: ")
                .unwrap_or_else(|| panic!("not an event: {line:?}"));
            let fields: Vec<&str> = rest.splitn(10, ',').collect();
            assert_eq!(fields.len(), 10, "{line:?}");
            assert_eq!(fields[0], "0");
            assert_eq!(&fields[3..9], ["Caption", "", "0", "0", "0", ""]);
            AssEvent {
                start_cs: ass_stamp_cs(fields[1]),
                end_cs: ass_stamp_cs(fields[2]),
                runs: ass_runs(fields[9]),
            }
        })
        .collect()
}

/// The appearance of a word from its override tags: `(start, end)` of the fade in milliseconds
/// after the event starts, or `None` for a word that is visible from the start.
pub fn ass_fade(tags: &str) -> Option<(u64, u64)> {
    if tags.is_empty() {
        return None;
    }
    let inner = tags
        .strip_prefix("\\alpha&HFF&\\t(")
        .and_then(|t| t.strip_suffix(",\\alpha&H00&)"))
        .unwrap_or_else(|| panic!("unexpected override tags: {tags:?}"));
    let (from, to) = inner.split_once(',').unwrap();
    Some((from.parse().unwrap(), to.parse().unwrap()))
}
