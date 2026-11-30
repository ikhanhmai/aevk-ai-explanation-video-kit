//! The `wordstamp` command: exit codes, standard input and output, files, `--json`.
#![cfg(feature = "cli")]

mod common;
use common::*;
use serde_json::Value;

const LIFT: &str = "timelines/lift.json";

fn json(ran: &Ran) -> Value {
    serde_json::from_str(&ran.stdout)
        .unwrap_or_else(|e| panic!("standard output is not JSON ({e}):\n{}", ran.stdout))
}

fn fixture(name: &str) -> String {
    format!("tests/fixtures/invalid/{name}.json")
}

/// The names in a directory, sorted.
fn listing(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn help_prints_help_and_does_nothing_else() {
    let top = run(&["--help"]);
    assert_eq!((top.code, top.stderr.as_str()), (0, ""));
    assert!(top.stdout.starts_with("wordstamp: word timelines"));
    for command in ["validate", "chunk", "export", "resolve"] {
        assert!(top.stdout.contains(&format!("\n  {command} ")), "{command}");
    }
    assert!(top.stdout.contains("Exit codes:"));
    assert_eq!(run(&["-h"]).stdout, top.stdout);
    assert_eq!(run(&["help"]).stdout, top.stdout);

    for command in ["validate", "chunk", "export", "resolve"] {
        let help = run(&[command, "--help"]);
        assert_eq!((help.code, help.stderr.as_str()), (0, ""), "{command}");
        assert!(
            help.stdout.starts_with(&format!("wordstamp {command} ")),
            "{command}"
        );
        assert_eq!(run(&["help", command]).stdout, help.stdout);
        assert_eq!(run(&[command, "-h"]).stdout, help.stdout);
    }

    // with other arguments around it, valid or not, help still only prints help
    let dir = scratch("help");
    let out = dir.join("never.srt");
    let help = run(&[
        "export",
        LIFT,
        "--format",
        "srt",
        "--out",
        out.to_str().unwrap(),
        "--help",
    ]);
    assert_eq!(help.code, 0);
    assert!(help.stdout.starts_with("wordstamp export "));
    assert!(!out.exists());
    let help = run(&["chunk", "--no-such-option", "--help"]);
    assert_eq!(help.code, 0);
    assert!(help.stdout.starts_with("wordstamp chunk "));
    let help = run(&["--help", "--json"]);
    assert!(help.stdout.starts_with("wordstamp: word timelines"));
}

#[test]
fn help_lines_fit_a_terminal() {
    for args in [
        &["--help"][..],
        &["validate", "--help"],
        &["chunk", "--help"],
        &["export", "--help"],
        &["resolve", "--help"],
    ] {
        for line in run(args).stdout.lines() {
            // the one long line is the JSON example of a chunk
            assert!(
                line.chars().count() <= 80 || line.contains("{\"words\""),
                "{args:?}: {line}"
            );
        }
    }
}

#[test]
fn version_prints_the_version() {
    for flag in ["--version", "-V"] {
        let ran = run(&[flag]);
        assert_eq!(ran.code, 0);
        assert_eq!(
            ran.stdout,
            format!("wordstamp {}\n", env!("CARGO_PKG_VERSION"))
        );
    }
}

#[test]
fn validate_accepts_the_sample_and_every_valid_fixture() {
    let ran = run(&["validate", LIFT]);
    assert_eq!(
        (ran.code, ran.stdout.as_str(), ran.stderr.as_str()),
        (
            0,
            "valid: timelines/lift.json: 3 sentences, 31 words, 11 s\n",
            ""
        )
    );
    for (name, path) in fixtures("valid") {
        let ran = run(&["validate", path.to_str().unwrap()]);
        assert_eq!(ran.code, 0, "{name}: {}", ran.stdout);
        assert!(ran.stdout.starts_with("valid: "), "{name}");
    }
    let ran = run(&["validate", "tests/fixtures/valid/minimal.json"]);
    assert!(
        ran.stdout.ends_with(": 1 sentence, 1 word, 1 s\n"),
        "{}",
        ran.stdout
    );
}

#[test]
fn validate_rejects_every_invalid_fixture_with_exit_code_1() {
    for (name, path) in fixtures("invalid") {
        let ran = run(&["validate", path.to_str().unwrap()]);
        assert_eq!(ran.code, 1, "{name}");
        assert_eq!(ran.stderr, "", "{name}");
        // the report is what the library returns, then a count
        let expected = read(&format!("tests/fixtures/invalid/{name}.expected"));
        let n = expected.lines().count();
        let noun = if n == 1 { "problem" } else { "problems" };
        assert_eq!(
            ran.stdout,
            format!("{expected}invalid timeline: {n} {noun}\n"),
            "{name}"
        );

        let ran = run(&["validate", path.to_str().unwrap(), "--json"]);
        assert_eq!(ran.code, 1, "{name}");
        let document = json(&ran);
        assert_eq!(document["ok"], false);
        assert_eq!(document["exit_code"], 1);
        assert_eq!(document["command"], "validate");
        let diagnostics = document["diagnostics"].as_array().unwrap();
        assert_eq!(diagnostics.len(), n, "{name}");
        for (d, line) in diagnostics.iter().zip(expected.lines()) {
            let code = d["code"].as_str().unwrap();
            assert!(line.starts_with(code), "{name}");
            assert_eq!(d["severity"], "error");
            assert!(d["pointer"].is_string() && d["found"].is_string());
            assert!(d["expected"].is_string());
            assert!(d["hint"].is_string() || d["hint"].is_null());
            assert_eq!(d.as_object().unwrap().len(), 6);
        }
    }
}

#[test]
fn validate_json_for_a_valid_file() {
    let ran = run(&["validate", LIFT, "--json"]);
    assert_eq!((ran.code, ran.stderr.as_str()), (0, ""));
    assert_eq!(
        json(&ran),
        serde_json::json!({
            "command": "validate",
            "file": "timelines/lift.json",
            "ok": true,
            "exit_code": 0,
            "diagnostics": [],
            "sentences": 3,
            "words": 31,
            "duration": 11.0,
        })
    );
}

#[test]
fn bytes_that_are_not_utf8_are_an_invalid_timeline_not_a_crash() {
    let dir = scratch("not-utf8");
    let path = dir.join("latin1.json");
    std::fs::write(
        &path,
        b"{\"format\": \"wordstamp/timeline/0.0\", \"sentences\": [{\"id\": \"caf\xe9\"}]}",
    )
    .unwrap();
    let ran = run(&["validate", path.to_str().unwrap()]);
    assert_eq!(ran.code, 1);
    assert!(ran
        .stdout
        .starts_with("WS0001 (document): found bytes that are not UTF-8 at offset"));
    // a file that is not text at all
    std::fs::write(&path, [0u8, 159, 146, 150, 0, 0, 255, 254]).unwrap();
    assert_eq!(run(&["validate", path.to_str().unwrap()]).code, 1);
    assert_eq!(run(&["chunk", path.to_str().unwrap()]).code, 1);
}

#[test]
fn chunk_writes_the_stored_json_to_standard_output() {
    let ran = run(&["chunk", LIFT]);
    assert_eq!((ran.code, ran.stderr.as_str()), (0, ""));
    assert_eq!(ran.stdout, read("tests/golden/lift.chunks.json"));

    let ran = run(&["chunk", LIFT, "--max-words", "1"]);
    assert_eq!(ran.code, 0);
    assert_eq!(ran.stdout, read("tests/golden/lift.per-word.chunks.json"));
    // the one-word chunk "A" at 6 s is shorter than the minimum: a warning, on standard error
    assert!(ran
        .stderr
        .starts_with("WS0301 warning /sentences/2/words/0: "));
    assert_eq!(ran.stderr.lines().count(), 1);

    let ran = run(&[
        "chunk",
        LIFT,
        "--lowercase",
        "--strip-punctuation",
        "--max-chars",
        "12",
    ]);
    assert_eq!(ran.stdout, read("tests/golden/lift.styled.chunks.json"));
}

#[test]
fn chunk_options_change_the_result_as_documented() {
    let chunks = |args: &[&str]| -> Vec<Value> {
        let ran = run(args);
        assert_eq!(ran.code, 0, "{}", ran.stderr);
        let v: Value = serde_json::from_str(&ran.stdout).unwrap();
        v["chunks"].as_array().unwrap().clone()
    };
    // when the chunk that ends the first sentence leaves the screen
    let lift_end = |args: &[&str]| -> f64 {
        let found = chunks(args)
            .into_iter()
            .find(|c| c["words"].as_array().unwrap().last().unwrap()["text"] == "lift.")
            .unwrap();
        found["end"].as_f64().unwrap()
    };
    // "lift." is spoken from 1.5 s to 1.95 s and the next sentence starts at 2.4 s
    assert_eq!(lift_end(&["chunk", LIFT]), 2.25);
    assert_eq!(lift_end(&["chunk", LIFT, "--max-hold", "0"]), 1.95);
    assert_eq!(lift_end(&["chunk", LIFT, "--max-hold=0.1"]), 2.05);
    assert_eq!(lift_end(&["chunk", LIFT, "--max-hold", "5"]), 2.4);
    // without a hold the chunk is "big lift.", on screen from 1.2 s
    assert_eq!(
        lift_end(&["chunk", LIFT, "--max-hold", "0", "--min-display", "0.6"]),
        1.95
    );
    assert_eq!(
        lift_end(&["chunk", LIFT, "--max-hold", "0", "--min-display", "1"]),
        2.2
    );
    assert_eq!(
        lift_end(&["chunk", LIFT, "--max-hold", "0", "--min-display", "3"]),
        2.4
    );
    // a hold of zero also stops pairs across any pause, however short
    let texts = |args: &[&str]| -> Vec<String> {
        chunks(args)
            .iter()
            .map(|c| {
                let words: Vec<&str> = c["words"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|w| w["text"].as_str().unwrap())
                    .collect();
                words.join(" ")
            })
            .collect()
    };
    assert_eq!(
        texts(&["chunk", LIFT])[..4],
        ["A small", "push makes", "a big", "lift."]
    );
    assert_eq!(
        texts(&["chunk", LIFT, "--max-hold", "0"])[..4],
        ["A", "small push", "makes a", "big lift."]
    );
    // the width guard: "push makes" is 10 characters
    assert_eq!(
        texts(&["chunk", LIFT, "--max-chars", "9"])[..4],
        ["A small", "push", "makes a", "big lift."]
    );
    assert_eq!(texts(&["chunk", LIFT, "--max-chars", "9"]).len(), 20);
    assert_eq!(texts(&["chunk", LIFT, "--max-chars", "1"]).len(), 31);
}

#[test]
fn export_writes_the_stored_files_to_standard_output() {
    for (args, stored) in [
        (&["--format", "srt"][..], "lift.srt"),
        (&["--format", "vtt"], "lift.vtt"),
        (&["--format", "ass"], "lift.ass"),
        (&["--format=srt", "--per-word"], "lift.per-word.srt"),
        (&["--format", "vtt", "--per-word"], "lift.per-word.vtt"),
        (
            &[
                "--format",
                "ass",
                "--play-res",
                "1920x1080",
                "--font",
                "Poppins SemiBold",
                "--font-size",
                "72",
                "--margin-v",
                "120",
                "--pop-ms",
                "50",
            ],
            "lift.styled.ass",
        ),
    ] {
        let mut all = vec!["export", LIFT];
        all.extend_from_slice(args);
        let ran = run(&all);
        assert_eq!(ran.code, 0, "{stored}: {}", ran.stderr);
        assert_eq!(
            ran.stdout,
            read(&format!("tests/golden/{stored}")),
            "{stored}"
        );
        assert_eq!(
            ran.stderr.is_empty(),
            !stored.contains("per-word"),
            "{stored}"
        );
    }
    let tricky = "tests/fixtures/valid/tricky-text.json";
    for format in ["srt", "vtt", "ass"] {
        let ran = run(&["export", tricky, "--format", format]);
        assert_eq!(ran.stdout, read(&format!("tests/golden/tricky.{format}")));
    }
}

#[test]
fn the_timeline_can_come_from_standard_input() {
    let input = read(LIFT);
    for args in [&["chunk"][..], &["chunk", "-"]] {
        let ran = run_with_stdin(args, input.as_bytes());
        assert_eq!(ran.code, 0, "{}", ran.stderr);
        assert_eq!(ran.stdout, read("tests/golden/lift.chunks.json"));
    }
    let ran = run_with_stdin(&["validate"], input.as_bytes());
    assert_eq!(
        ran.stdout,
        "valid: standard input: 3 sentences, 31 words, 11 s\n"
    );
    let ran = run_with_stdin(&["validate", "--json", "-"], input.as_bytes());
    assert_eq!(json(&ran)["file"], "-");
    let ran = run_with_stdin(&["export", "--format", "srt"], input.as_bytes());
    assert_eq!(ran.stdout, read("tests/golden/lift.srt"));
    let ran = run_with_stdin(
        &[
            "resolve",
            "--sentence",
            "s01",
            "--token",
            "2",
            "--text",
            "push",
        ],
        input.as_bytes(),
    );
    assert_eq!((ran.code, ran.stdout.as_str()), (0, "0.45\n"));
    // nothing on standard input is an invalid timeline, not a hang or a crash
    let ran = run_with_stdin(&["validate"], b"");
    assert_eq!(ran.code, 1);
    assert!(ran.stdout.contains("the input is empty"));
}

#[test]
fn out_writes_a_file_and_leaves_nothing_else_behind() {
    let dir = scratch("out");
    let chunks = dir.join("chunks.json");
    let ran = run(&["chunk", LIFT, "--out", chunks.to_str().unwrap()]);
    assert_eq!((ran.code, ran.stderr.as_str()), (0, ""));
    assert_eq!(
        ran.stdout,
        format!("17 chunks from 31 words written to {}\n", chunks.display())
    );
    assert_eq!(
        std::fs::read_to_string(&chunks).unwrap(),
        read("tests/golden/lift.chunks.json")
    );

    let captions = dir.join("captions.srt");
    let ran = run(&[
        "export",
        LIFT,
        "--format",
        "srt",
        "-o",
        captions.to_str().unwrap(),
    ]);
    assert_eq!(
        ran.stdout,
        format!(
            "17 captions from 31 words as srt written to {}\n",
            captions.display()
        )
    );
    assert_eq!(
        std::fs::read_to_string(&captions).unwrap(),
        read("tests/golden/lift.srt")
    );

    // an existing file is replaced, and a warning is counted in the summary
    let ran = run(&[
        "export",
        LIFT,
        "--format",
        "srt",
        "--per-word",
        "--out",
        captions.to_str().unwrap(),
    ]);
    assert_eq!(
        ran.stdout,
        format!(
            "31 captions from 31 words as srt written to {} (1 warning)\n",
            captions.display()
        )
    );
    assert!(ran.stderr.starts_with("WS0301 warning "));
    assert_eq!(
        std::fs::read_to_string(&captions).unwrap(),
        read("tests/golden/lift.per-word.srt")
    );
    assert_eq!(listing(&dir), ["captions.srt", "chunks.json"]);

    // --out - is standard output
    let ran = run(&["chunk", LIFT, "--out", "-"]);
    assert_eq!(ran.stdout, read("tests/golden/lift.chunks.json"));
}

#[test]
fn an_invalid_timeline_writes_nothing_and_keeps_the_old_file() {
    let dir = scratch("keep");
    let out = dir.join("captions.vtt");
    std::fs::write(&out, "the old file\n").unwrap();
    for command in [
        &["chunk"][..],
        &["export", "--format", "vtt"],
        &["export", "--format", "ass"],
    ] {
        let mut args = command.to_vec();
        let bad = fixture("words-overlap");
        args.extend_from_slice(&[&bad, "--out", out.to_str().unwrap()]);
        let ran = run(&args);
        assert_eq!(ran.code, 1, "{command:?}");
        assert_eq!(ran.stdout, "");
        assert!(ran
            .stderr
            .starts_with("WS0109 /sentences/0/words/1/start: "));
        assert!(ran
            .stderr
            .ends_with("invalid timeline: 1 problem; nothing written\n"));
    }
    assert_eq!(std::fs::read_to_string(&out).unwrap(), "the old file\n");
    assert_eq!(listing(&dir), ["captions.vtt"]);

    // without --out nothing reaches standard output either
    let ran = run(&["export", &fixture("many-problems"), "--format", "srt"]);
    assert_eq!((ran.code, ran.stdout.as_str()), (1, ""));
    assert_eq!(ran.stderr.lines().count(), 12);
}

#[test]
fn files_that_cannot_be_read_or_written_are_exit_code_2() {
    let dir = scratch("environment");
    let ran = run(&["validate", "no/such/file.json"]);
    assert_eq!((ran.code, ran.stdout.as_str()), (2, ""));
    assert!(ran
        .stderr
        .starts_with("wordstamp: cannot read no/such/file.json: "));
    assert!(!ran.stderr.contains("Try "));

    let ran = run(&["validate", dir.to_str().unwrap()]);
    assert_eq!(ran.code, 2);
    assert!(ran.stderr.ends_with(": it is a directory\n"));

    // a directory that does not exist, and a directory as the target
    let missing = dir.join("missing").join("out.srt");
    let ran = run(&[
        "export",
        LIFT,
        "--format",
        "srt",
        "--out",
        missing.to_str().unwrap(),
    ]);
    assert_eq!((ran.code, ran.stdout.as_str()), (2, ""));
    assert!(ran.stderr.starts_with("wordstamp: cannot write "));
    // a directory as the target is refused, and no temporary file is left beside it
    let leftovers = || -> Vec<String> {
        listing(dir.parent().unwrap())
            .into_iter()
            .filter(|name| name.starts_with(".wordstamp-environment.") && name.ends_with(".tmp"))
            .collect()
    };
    for stale in leftovers() {
        // from an earlier, interrupted run of this test
        std::fs::remove_file(dir.parent().unwrap().join(stale)).unwrap();
    }
    let ran = run(&["chunk", LIFT, "--out", dir.to_str().unwrap()]);
    assert_eq!(ran.code, 2);
    assert!(ran.stderr.ends_with(": it is a directory\n"));
    assert_eq!(listing(&dir), Vec::<String>::new());
    assert_eq!(leftovers(), Vec::<String>::new());
    assert!(dir.is_dir());

    let ran = run(&["validate", "no/such/file.json", "--json"]);
    assert_eq!(ran.code, 2);
    let document = json(&ran);
    assert_eq!(document["ok"], false);
    assert_eq!(document["exit_code"], 2);
    assert_eq!(document["command"], "validate");
    assert_eq!(document["error"]["kind"], "environment");
    assert!(document["error"]["message"]
        .as_str()
        .unwrap()
        .starts_with("cannot read "));
}

#[test]
fn an_input_larger_than_the_limit_is_refused() {
    // 64 MiB and one byte of white space: read, measured and refused, not parsed
    let big = vec![b' '; 64 * 1024 * 1024 + 1];
    let ran = run_with_stdin(&["validate"], &big);
    assert_eq!((ran.code, ran.stdout.as_str()), (2, ""));
    assert_eq!(
        ran.stderr,
        "wordstamp: standard input is larger than 64 MiB; that is not a word timeline\n"
    );
}

#[test]
fn usage_problems_are_exit_code_2_and_reported_together() {
    let cases: &[(&[&str], &[&str])] = &[
        (&[], &["no command given"]),
        (&["frobnicate"], &["unknown command \"frobnicate\"; the commands are validate, chunk, export, resolve"]),
        (
            &[LIFT],
            &["unknown command \"timelines/lift.json\"; the commands are validate, chunk, export, resolve (to check a file: wordstamp validate timelines/lift.json)"],
        ),
        (&["validate", LIFT, "extra.json"], &["unexpected argument \"extra.json\": one timeline file at most"]),
        (&["validate", LIFT, "--frobnicate"], &["unknown option --frobnicate"]),
        (&["chunk", LIFT, "--max-char", "9"], &["unknown option --max-char (did you mean --max-chars?)"]),
        (&["chunk", LIFT, "--output", "x"], &["unknown option --output (did you mean --out?)"]),
        (&["chunk", LIFT, "-x"], &["unknown option -x"]),
        (&["validate", LIFT, "--out", "x.json"], &["--out is not an option of validate"]),
        (&["chunk", LIFT, "--format", "srt"], &["--format is not an option of chunk"]),
        (&["chunk", LIFT, "--per-word"], &["--per-word is not an option of chunk"]),
        (&["export", LIFT, "--format", "srt", "--max-words", "1"], &["--max-words is not an option of export"]),
        (&["export", LIFT], &["export needs --format srt, vtt or ass"]),
        (&["export", LIFT, "--format", "sub"], &["--format \"sub\": expected srt, vtt or ass"]),
        (&["export", LIFT, "--format"], &["--format needs a value"]),
        (&["chunk", LIFT, "--max-hold", "0.3", "--max-hold", "0.5"], &["--max-hold is given more than once"]),
        (&["chunk", LIFT, "--lowercase=yes"], &["unexpected argument for option '--lowercase': \"yes\""]),
        (
            &["chunk", LIFT, "--max-words", "3", "--max-chars", "0", "--max-hold", "-1", "--min-display", "soon"],
            &[
                "--max-words \"3\": expected 1 or 2",
                "--max-chars \"0\": expected a whole number from 1 to 1000",
                "--max-hold \"-1\": expected a number of seconds from 0 to 3600",
                "--min-display \"soon\": expected a number of seconds from 0 to 3600",
            ],
        ),
        (&["chunk", LIFT, "--max-hold", "NaN"], &["--max-hold \"NaN\": expected a number of seconds from 0 to 3600"]),
        (&["chunk", LIFT, "--max-hold", "inf"], &["--max-hold \"inf\": expected a number of seconds from 0 to 3600"]),
        (
            &["export", LIFT, "--format", "srt", "--font", "Arial", "--pop-ms", "50"],
            &["--font applies only to --format ass", "--pop-ms applies only to --format ass"],
        ),
        (
            &["export", LIFT, "--format", "ass", "--play-res", "1080", "--font-size", "0", "--margin-v", "-3", "--pop-ms", "60000"],
            &[
                "--play-res \"1080\": expected a frame as WIDTHxHEIGHT, each from 1 to 16384, for example 1080x1920",
                "--font-size \"0\": expected a whole number from 1 to 16384",
                "--margin-v \"-3\": expected a whole number from 0 to 16384",
                "--pop-ms \"60000\": expected a whole number of milliseconds from 0 to 10000",
            ],
        ),
        (
            &["export", LIFT, "--format", "ass", "--font", "Arial,Bold"],
            &["cannot write the ASS file: found the font name \"Arial,Bold\"; expected 1 to 128 characters without commas, control characters or spaces at the ends"],
        ),
        (
            &["resolve", LIFT],
            &["resolve needs --sentence", "resolve needs --token", "resolve needs --text"],
        ),
        (
            &["resolve", LIFT, "--sentence", "s01", "--token", "two", "--text", "push"],
            &["--token \"two\": expected a position counted from 0"],
        ),
        (
            &["resolve", LIFT, "--sentence", "s01", "--token", "-1", "--text", "push"],
            &["--token \"-1\": expected a position counted from 0"],
        ),
    ];
    for (args, problems) in cases {
        let ran = run(args);
        assert_eq!(ran.code, 2, "{args:?}: {}", ran.stderr);
        assert_eq!(ran.stdout, "", "{args:?}");
        let mut lines: Vec<&str> = ran.stderr.lines().collect();
        let last = lines.pop().unwrap();
        assert!(
            last.starts_with("Try 'wordstamp ") && last.ends_with("--help'."),
            "{args:?}: {last}"
        );
        let got: Vec<&str> = lines
            .iter()
            .map(|l| {
                l.strip_prefix("wordstamp: ")
                    .unwrap_or_else(|| panic!("{args:?}: {l}"))
            })
            .collect();
        assert_eq!(&got, problems, "{args:?}");

        // the same with --json: one document on standard output, same exit code
        let mut with_json = args.to_vec();
        with_json.insert(0, "--json");
        let ran = run(&with_json);
        assert_eq!(ran.code, 2, "{args:?}");
        let document = json(&ran);
        assert_eq!(document["ok"], false, "{args:?}");
        assert_eq!(document["exit_code"], 2);
        assert_eq!(document["error"]["kind"], "usage");
        assert_eq!(
            document["error"]["message"],
            problems.join("\n"),
            "{args:?}"
        );
    }
}

#[test]
fn a_usage_problem_stops_before_any_file_is_touched() {
    let dir = scratch("usage");
    let out = dir.join("out.json");
    let ran = run(&[
        "chunk",
        "no/such/file.json",
        "--max-words",
        "7",
        "--out",
        out.to_str().unwrap(),
    ]);
    assert_eq!(ran.code, 2);
    assert!(ran
        .stderr
        .starts_with("wordstamp: --max-words \"7\": expected 1 or 2\n"));
    assert!(ran.stderr.ends_with("Try 'wordstamp chunk --help'.\n"));
    assert!(!out.exists());
}

#[test]
fn a_file_named_like_an_option_goes_after_two_dashes() {
    let dir = scratch("dashes");
    let path = dir.join("--json");
    std::fs::copy(crate_dir().join(LIFT), &path).unwrap();
    let ran = ran_in(&dir, &["validate", "--", "--json"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert_eq!(ran.stdout, "valid: --json: 3 sentences, 31 words, 11 s\n");
}

fn ran_in(dir: &std::path::Path, args: &[&str]) -> Ran {
    ran(wordstamp().current_dir(dir).args(args).output().unwrap())
}

#[test]
fn a_file_named_like_options_is_a_usage_problem_not_a_request_for_help() {
    // `-dash.json` reads as the options -d -a -s -h ...; the h in it must not turn a check into
    // a help page that ends with exit code 0
    let dir = scratch("dash-file");
    std::fs::copy(crate_dir().join(LIFT), dir.join("-dash.json")).unwrap();
    let ran = ran_in(&dir, &["validate", "-dash.json"]);
    assert_eq!(ran.code, 2, "{}", ran.stdout);
    assert_eq!(ran.stdout, "");
    assert_eq!(
        ran.stderr,
        "wordstamp: unknown option -d (to read the file \"-dash.json\", put it after --)\n\
         Try 'wordstamp validate --help'.\n"
    );
    let ran = ran_in(&dir, &["validate", "--", "-dash.json"]);
    assert_eq!(
        (ran.code, ran.stdout.as_str()),
        (0, "valid: -dash.json: 3 sentences, 31 words, 11 s\n")
    );

    // the same letters when no such file exists: still not help
    let ran = ran_in(&dir, &["chunk", "-xh"]);
    assert_eq!((ran.code, ran.stdout.as_str()), (2, ""));
    assert!(ran.stderr.starts_with("wordstamp: unknown option -x\n"));
    // -h on its own, and after other words, is help as before
    let ran = ran_in(&dir, &["chunk", "-h"]);
    assert_eq!(ran.code, 0);
    assert!(ran.stdout.starts_with("wordstamp chunk "));
}

#[test]
fn resolve_prints_the_start_or_explains_why_not() {
    let ok = run(&[
        "resolve",
        LIFT,
        "--sentence",
        "s01",
        "--token",
        "2",
        "--text",
        "push",
    ]);
    assert_eq!(
        (ok.code, ok.stdout.as_str(), ok.stderr.as_str()),
        (0, "0.45\n", "")
    );
    let ok = run(&[
        "resolve",
        LIFT,
        "--sentence=s03",
        "--token=13",
        "--text=95%",
    ]);
    assert_eq!((ok.code, ok.stdout.as_str()), (0, "9.96\n"));
    // trailing punctuation is ignored
    let ok = run(&[
        "resolve",
        LIFT,
        "--sentence",
        "s01",
        "--token",
        "6",
        "--text",
        "lift",
    ]);
    assert_eq!((ok.code, ok.stdout.as_str()), (0, "1.5\n"));

    let moved = run(&[
        "resolve",
        LIFT,
        "--sentence",
        "s01",
        "--token",
        "1",
        "--text",
        "push",
    ]);
    assert_eq!((moved.code, moved.stdout.as_str()), (1, ""));
    assert_eq!(
        moved.stderr,
        "WS0203 /sentences/0/words/1/text: found \"small\"; expected \"push\", the text of the \
         anchor (hint: \"push\" is token 2 of the sentence now)\n"
    );
    let beyond = run(&[
        "resolve",
        LIFT,
        "--sentence",
        "s01",
        "--token",
        "9",
        "--text",
        "lift",
    ]);
    assert_eq!(beyond.code, 1);
    assert!(beyond
        .stderr
        .starts_with("WS0202 /sentences/0/words: found token 9 asked of a sentence of 7 words"));
    let unknown = run(&[
        "resolve",
        LIFT,
        "--sentence",
        "s09",
        "--token",
        "0",
        "--text",
        "A",
    ]);
    assert_eq!(unknown.code, 1);
    assert_eq!(
        unknown.stderr,
        "WS0201 /sentences: found no sentence with the id \"s09\"; expected one of: s01, s02, s03\n"
    );
    // an invalid timeline resolves nothing
    let bad = run(&[
        "resolve",
        &fixture("words-overlap"),
        "--sentence",
        "s01",
        "--token",
        "0",
        "--text",
        "Push",
    ]);
    assert_eq!((bad.code, bad.stdout.as_str()), (1, ""));
    assert!(bad
        .stderr
        .ends_with("invalid timeline: 1 problem; the anchor was not resolved\n"));
}

#[test]
fn resolve_json() {
    let ok = run(&[
        "resolve",
        LIFT,
        "--sentence",
        "s01",
        "--token",
        "6",
        "--text",
        "lift",
        "--json",
    ]);
    assert_eq!((ok.code, ok.stderr.as_str()), (0, ""));
    assert_eq!(
        json(&ok),
        serde_json::json!({
            "command": "resolve",
            "file": "timelines/lift.json",
            "ok": true,
            "exit_code": 0,
            "diagnostics": [],
            "anchor": {"sentence": "s01", "token": 6, "text": "lift"},
            "start": 1.5,
            "end": 1.95,
            "pointer": "/sentences/0/words/6",
            "word": "lift.",
        })
    );
    let moved = run(&[
        "resolve",
        LIFT,
        "--json",
        "--sentence",
        "s01",
        "--token",
        "1",
        "--text",
        "push",
    ]);
    assert_eq!((moved.code, moved.stderr.as_str()), (1, ""));
    let document = json(&moved);
    assert_eq!(document["ok"], false);
    assert_eq!(document["exit_code"], 1);
    assert!(document.get("start").is_none());
    assert_eq!(
        document["diagnostics"],
        serde_json::json!([{
            "code": "WS0203",
            "severity": "error",
            "pointer": "/sentences/0/words/1/text",
            "found": "\"small\"",
            "expected": "\"push\", the text of the anchor",
            "hint": "\"push\" is token 2 of the sentence now",
        }])
    );
}

#[test]
fn chunk_and_export_json() {
    // without --out the product is in the document
    let ran = run(&["chunk", LIFT, "--json"]);
    assert_eq!((ran.code, ran.stderr.as_str()), (0, ""));
    let document = json(&ran);
    let stored: Value = serde_json::from_str(&read("tests/golden/lift.chunks.json")).unwrap();
    assert_eq!(document["chunks"], stored["chunks"]);
    assert_eq!(document["count"], 17);
    assert_eq!(document["words"], 31);
    assert_eq!(document["out"], Value::Null);
    assert_eq!(document["ok"], true);
    assert_eq!(document["diagnostics"], serde_json::json!([]));

    let ran = run(&["export", LIFT, "--format", "vtt", "--per-word", "--json"]);
    assert_eq!((ran.code, ran.stderr.as_str()), (0, ""));
    let document = json(&ran);
    assert_eq!(document["text"], read("tests/golden/lift.per-word.vtt"));
    assert_eq!(document["format"], "vtt");
    assert_eq!(document["count"], 31);
    // warnings do not fail the run; they are listed
    assert_eq!(document["ok"], true);
    assert_eq!(document["exit_code"], 0);
    let diagnostics = document["diagnostics"].as_array().unwrap();
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0]["code"], "WS0301");
    assert_eq!(diagnostics[0]["severity"], "warning");

    // with --out the document names the file instead
    let dir = scratch("json-out");
    let out = dir.join("captions.ass");
    let ran = run(&[
        "export",
        LIFT,
        "--format",
        "ass",
        "--json",
        "--out",
        out.to_str().unwrap(),
    ]);
    assert_eq!(ran.code, 0);
    let document = json(&ran);
    assert_eq!(document["out"], out.to_str().unwrap());
    assert!(document.get("text").is_none());
    assert_eq!(
        std::fs::read_to_string(&out).unwrap(),
        read("tests/golden/lift.ass")
    );

    // an invalid timeline: the diagnostics, nothing else
    let ran = run(&["chunk", &fixture("text-word-changed"), "--json"]);
    assert_eq!((ran.code, ran.stderr.as_str()), (1, ""));
    let document = json(&ran);
    assert_eq!(document["ok"], false);
    assert!(document.get("chunks").is_none());
    assert_eq!(document["diagnostics"][0]["code"], "WS0110");
}

#[test]
fn output_is_the_same_on_every_run() {
    for args in [
        &["chunk", LIFT][..],
        &["export", LIFT, "--format", "ass"],
        &["validate", LIFT, "--json"],
        &[
            "validate",
            "tests/fixtures/invalid/many-problems.json",
            "--json",
        ],
        &["chunk", LIFT, "--json", "--max-words", "1"],
    ] {
        let first = run(args);
        for _ in 0..2 {
            let again = run(args);
            assert_eq!(again.stdout, first.stdout, "{args:?}");
            assert_eq!(again.stderr, first.stderr, "{args:?}");
        }
    }
}

#[test]
fn a_full_disk_on_standard_output_is_exit_code_2() {
    // /dev/full accepts no byte; where it does not exist there is nothing to check
    let Ok(full) = std::fs::OpenOptions::new().write(true).open("/dev/full") else {
        return;
    };
    let output = wordstamp()
        .args(["export", LIFT, "--format", "srt"])
        .stdout(full)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.starts_with("wordstamp: cannot write to standard output: "),
        "{stderr}"
    );
}

#[test]
fn a_closed_pipe_is_not_an_error() {
    use std::io::Read;
    use std::process::Stdio;
    use wordstamp::{Sentence, Timeline, Word};
    // enough output to fill any pipe buffer: 40 000 words, a few megabytes of JSON
    let sentences: Vec<Sentence> = (0..10_000u32)
        .map(|n| Sentence {
            id: format!("s{n}"),
            text: None,
            words: (0..4u32)
                .map(|w| {
                    let start = f64::from(n * 4 + w) * 0.25;
                    Word {
                        text: "word".to_string(),
                        start,
                        end: start + 0.2,
                    }
                })
                .collect(),
        })
        .collect();
    let dir = scratch("pipe");
    let big = dir.join("big.json");
    std::fs::write(&big, Timeline::new(sentences).unwrap().to_json()).unwrap();

    // read one byte of the output, then close the pipe while the command is still writing.
    // Standard error goes to a file: were it a pipe that nobody reads yet, a command with much to
    // complain about would fill it and wait, and this test would wait with it instead of failing
    let complaints = dir.join("stderr.txt");
    let mut child = wordstamp()
        .args(["chunk", big.to_str().unwrap()])
        .stdout(Stdio::piped())
        .stderr(std::fs::File::create(&complaints).unwrap())
        .spawn()
        .unwrap();
    let mut first = [0u8; 1];
    let read = child.stdout.take().unwrap().read_exact(&mut first);
    let status = child.wait().unwrap();
    let stderr = std::fs::read_to_string(&complaints).unwrap();
    assert!(
        read.is_ok(),
        "nothing on standard output; standard error: {stderr}"
    );
    assert_eq!(&first, b"{");
    assert_eq!(status.code(), Some(0));
    assert_eq!(stderr, "");
}

/// A timeline file whose `sentences` are `n` numbers: `n` problems of the same kind.
fn numbers_for_sentences(n: usize) -> String {
    format!(
        "{{\"format\": \"wordstamp/timeline/0.0\", \"sentences\": [{}]}}",
        vec!["0"; n].join(",")
    )
}

#[test]
fn problems_without_end_are_listed_up_to_a_thousand() {
    let dir = scratch("too-many");
    let path = dir.join("numbers.json");
    std::fs::write(&path, numbers_for_sentences(5000)).unwrap();
    let ran = run(&["validate", path.to_str().unwrap()]);
    assert_eq!((ran.code, ran.stderr.as_str()), (1, ""));
    let lines: Vec<&str> = ran.stdout.lines().collect();
    assert_eq!(lines.len(), 1002);
    assert!(lines[0].starts_with("WS0005 /sentences/0: found 0; "));
    assert!(lines[999].starts_with("WS0005 /sentences/999: found 0; "));
    assert_eq!(
        lines[1000],
        "WS0006 (document): found more than 1000 problems; expected at most 1000, the most that \
         are listed (hint: the check stopped there; fix these and check again)"
    );
    assert_eq!(lines[1001], "invalid timeline: more than 1000 problems");

    let ran = run(&["validate", path.to_str().unwrap(), "--json"]);
    assert_eq!(ran.code, 1);
    let document = json(&ran);
    let diagnostics = document["diagnostics"].as_array().unwrap();
    assert_eq!(diagnostics.len(), 1001);
    assert_eq!(diagnostics[1000]["code"], "WS0006");
    assert_eq!(diagnostics[1000]["pointer"], "");

    // exactly a thousand problems are all listed and counted as before
    std::fs::write(&path, numbers_for_sentences(1000)).unwrap();
    let ran = run(&["validate", path.to_str().unwrap()]);
    assert_eq!(ran.stdout.lines().count(), 1001);
    assert!(ran.stdout.ends_with("\ninvalid timeline: 1000 problems\n"));
    assert!(!ran.stdout.contains("WS0006"));

    // the other commands say the same on standard error and write nothing
    std::fs::write(&path, numbers_for_sentences(1001)).unwrap();
    let ran = run(&["export", path.to_str().unwrap(), "--format", "srt"]);
    assert_eq!((ran.code, ran.stdout.as_str()), (1, ""));
    assert!(ran
        .stderr
        .ends_with("\ninvalid timeline: more than 1000 problems; nothing written\n"));
}

#[test]
fn a_key_cannot_forge_a_line_of_the_report() {
    // a key with a line break and an escape sequence in it
    let hostile = "{\"format\": \"wordstamp/timeline/0.0\", \"sentences\": [], \
                   \"a\\nWS0000 /fake: found x; expected y\\u001b[2J\": 1}";
    let ran = run_with_stdin(&["validate"], hostile.as_bytes());
    assert_eq!(ran.code, 1);
    assert_eq!(
        ran.stdout,
        "WS0003 /a\\u{000a}WS0000 ~1fake: found x; expected y\\u{001b}[2J: found the unknown key \
         \"a\\nWS0000 /fake: found x; expected y\\u{001b}[2J\"; expected one of: format, sentences\n\
         invalid timeline: 1 problem\n"
    );
    assert!(!ran.stdout.contains('\u{1b}'));

    // with --json the pointer is the exact one, escaped by JSON itself
    let ran = run_with_stdin(&["validate", "--json"], hostile.as_bytes());
    assert!(!ran.stdout.contains('\u{1b}'));
    let document = json(&ran);
    assert_eq!(
        document["diagnostics"][0]["pointer"],
        "/a\nWS0000 ~1fake: found x; expected y\u{1b}[2J"
    );
}

#[cfg(unix)]
#[test]
fn out_writes_into_a_named_pipe_and_does_not_replace_it() {
    use std::os::unix::fs::FileTypeExt;
    let dir = scratch("special");
    let pipe = dir.join("captions.pipe");
    // made with the `mkfifo` command; where there is none there is nothing to check
    let made = std::process::Command::new("mkfifo").arg(&pipe).status();
    if !made.is_ok_and(|status| status.success()) {
        eprintln!("note: out_writes_into_a_named_pipe_and_does_not_replace_it skipped: no mkfifo");
        return;
    }
    let is_pipe = || {
        std::fs::symlink_metadata(&pipe)
            .unwrap()
            .file_type()
            .is_fifo()
    };
    assert!(is_pipe());

    // a reader waits on the pipe, as a player or another program would
    let reading = pipe.clone();
    let reader = std::thread::spawn(move || std::fs::read_to_string(reading));
    let ran = run(&[
        "export",
        LIFT,
        "--format",
        "srt",
        "--out",
        pipe.to_str().unwrap(),
    ]);
    // checked before the reader is joined: if the pipe was replaced by a file the reader would
    // wait for ever, and the test should fail instead
    assert!(is_pipe(), "the pipe was replaced by a file");
    assert_eq!((ran.code, ran.stderr.as_str()), (0, ""));
    assert_eq!(
        ran.stdout,
        format!(
            "17 captions from 31 words as srt written to {}\n",
            pipe.display()
        )
    );
    assert_eq!(
        reader.join().unwrap().unwrap(),
        read("tests/golden/lift.srt")
    );
    assert_eq!(listing(&dir), ["captions.pipe"]);
}

#[cfg(unix)]
#[test]
fn out_follows_a_symbolic_link_and_keeps_it() {
    let dir = scratch("link");
    let real = dir.join("real.json");
    std::fs::write(&real, "the old file\n").unwrap();
    let link = dir.join("link.json");
    std::os::unix::fs::symlink("real.json", &link).unwrap();
    let ran = run(&["chunk", LIFT, "--out", link.to_str().unwrap()]);
    assert_eq!((ran.code, ran.stderr.as_str()), (0, ""));
    assert_eq!(
        ran.stdout,
        format!("17 chunks from 31 words written to {}\n", link.display())
    );
    assert!(std::fs::symlink_metadata(&link)
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(
        std::fs::read_to_string(&real).unwrap(),
        read("tests/golden/lift.chunks.json")
    );
    assert_eq!(listing(&dir), ["link.json", "real.json"]);

    // an invalid timeline leaves the link and the file it names alone
    let ran = run(&[
        "chunk",
        &fixture("words-overlap"),
        "--out",
        link.to_str().unwrap(),
    ]);
    assert_eq!(ran.code, 1);
    assert_eq!(
        std::fs::read_to_string(&real).unwrap(),
        read("tests/golden/lift.chunks.json")
    );
    assert_eq!(listing(&dir), ["link.json", "real.json"]);
}
