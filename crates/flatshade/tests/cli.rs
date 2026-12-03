//! The `flatshade` command: exit codes, help, machine output, and files on disk.
#![cfg(feature = "cli")]

mod common;
use common::*;
use flatshade::{render_frame, RenderOptions};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_flatshade");

/// A fresh, empty directory for one test.
fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("flatshade-cli-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn fixture_path(name: &str) -> String {
    crate_dir()
        .join("tests/fixtures")
        .join(name)
        .to_str()
        .unwrap()
        .to_string()
}

fn run_in(dir: &Path, args: &[&str]) -> Output {
    Command::new(BIN)
        .args(args)
        .current_dir(dir)
        .output()
        .expect("the binary runs")
}

fn run(args: &[&str]) -> Output {
    run_in(&crate_dir(), args)
}

fn code(out: &Output) -> i32 {
    out.status.code().expect("an exit code")
}

fn stdout(out: &Output) -> String {
    String::from_utf8(out.stdout.clone()).expect("UTF-8 on standard output")
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn json(out: &Output) -> Value {
    serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|e| panic!("not JSON ({e}): {}", stdout(out)))
}

fn entries(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// Width and height from a PNG file's header.
fn png_size(path: &Path) -> (u32, u32) {
    let bytes = std::fs::read(path).unwrap();
    assert_eq!(
        &bytes[..8],
        b"\x89PNG\r\n\x1a\n",
        "{} is not a PNG",
        path.display()
    );
    let be = |i: usize| u32::from_be_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]);
    (be(16), be(20))
}

#[test]
fn help_prints_help_and_does_nothing_else() {
    let dir = scratch("help");
    let small = fixture_path("small.json");
    let cases: [&[&str]; 9] = [
        &["--help"],
        &["-h"],
        &["help"],
        &["validate", "--help"],
        &["still", "--help"],
        &["render", "--help"],
        &["check", "--help"],
        &["hash", "--help"],
        // a complete command line with --help in it must still only print help
        &[
            "still",
            &small,
            "--at",
            "0",
            "--out",
            "should-not-exist",
            "--help",
        ],
    ];
    for args in cases {
        let out = run_in(&dir, args);
        assert_eq!(code(&out), 0, "{args:?}: {}", stderr(&out));
        assert!(stdout(&out).contains("flatshade"), "{args:?}");
        assert!(out.stderr.is_empty(), "{args:?}: {}", stderr(&out));
    }
    assert!(stdout(&run_in(&dir, &["still", "--help"])).contains("--at"));
    assert!(stdout(&run_in(&dir, &["render", "--help"])).contains("--raw"));
    assert!(stdout(&run_in(&dir, &["check", "--help"])).contains("--persist"));
    assert_eq!(
        entries(&dir),
        Vec::<String>::new(),
        "help must not write files"
    );
    let version = run(&["--version"]);
    assert_eq!(code(&version), 0);
    assert_eq!(
        stdout(&version),
        format!("flatshade {}\n", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn usage_and_environment_problems_exit_with_2() {
    let dir = scratch("usage");
    let small = fixture_path("small.json");
    let cases: [&[&str]; 22] = [
        &[],
        &["frobnicate"],
        &["validate"],
        &["validate", "no-such-file.json"],
        &["validate", &small, "extra.json"],
        &["validate", &small, "--frames"],
        &["validate", &small, "-x"],
        &["still", &small],
        &["still", &small, "--at", "0"],
        &["still", &small, "--at", "9", "--out", "o"],
        &["still", &small, "--at", "soon", "--out", "o"],
        &["still", &small, "--at", "0,1", "--out", "one.png"],
        &["still", &small, "--at", "0", "--out", "o", "--samples", "9"],
        &["still", &small, "--at", "0", "--out", "o", "--aa", "blurry"],
        &["still", &small, "--at", "0", "--out", "o", "--size", "0x10"],
        &[
            "still", &small, "--at", "0", "--out", "o", "--size", "64x64", "--scale", "2",
        ],
        &["still", &small, "--at", "0", "--out", "o", "--scale", "100"],
        &["render", &small],
        &["render", &small, "--out", "o", "--raw"],
        &["render", &small, "--out", "o", "--fps", "0"],
        &["hash", &small, "--threads", "0"],
        &["check", &small, "--step", "0"],
    ];
    for args in cases {
        let out = run_in(&dir, args);
        assert_eq!(code(&out), 2, "{args:?}: {}{}", stdout(&out), stderr(&out));
        assert!(
            stderr(&out).starts_with("flatshade: "),
            "{args:?}: {}",
            stderr(&out)
        );
        assert!(out.stdout.is_empty(), "{args:?}");
    }
    assert_eq!(
        entries(&dir),
        Vec::<String>::new(),
        "a refused command must not write files"
    );
    // with --json the error is a JSON document on standard output
    let out = run_in(&dir, &["validate", "no-such-file.json", "--json"]);
    assert_eq!(code(&out), 2);
    let doc = json(&out);
    assert_eq!(doc["ok"], false);
    assert_eq!(doc["command"], "validate");
    assert!(doc["error"]["message"]
        .as_str()
        .unwrap()
        .contains("no-such-file.json"));
}

/// The keys of a JSON object, sorted.
fn keys(v: &Value) -> Vec<&str> {
    v.as_object()
        .unwrap_or_else(|| panic!("not an object: {v}"))
        .keys()
        .map(String::as_str)
        .collect()
}

#[test]
fn every_json_document_has_the_command_the_outcome_and_the_exit_code() {
    let dir = scratch("envelope");
    let small = fixture_path("small.json");
    let faults = fixture_path("faults.json");
    let bad = fixture_path("invalid/colour-five-digits.json");
    // (arguments, exit code, the keys beside command, ok and exit_code)
    let cases: [(&[&str], i32, &[&str]); 9] = [
        (&["validate", &small], 0, &["diagnostics", "scene"]),
        (&["validate", &bad], 1, &["diagnostics"]),
        (&["hash", &bad], 1, &["diagnostics"]),
        (
            &[
                "still", &small, "--at", "0.5", "--out", "s", "--scale", "0.5",
            ],
            0,
            &["stills"],
        ),
        (
            &[
                "render", &small, "--out", "f", "--scale", "0.25", "--fps", "2",
            ],
            0,
            &["output", "render"],
        ),
        (
            &["hash", &small, "--scale", "0.25", "--fps", "2"],
            0,
            &["digest", "fps", "frames", "height", "width"],
        ),
        (&["check", &small, "--scale", "0.5"], 0, &["check"]),
        (&["check", &faults, "--scale", "0.5"], 1, &["check"]),
        (&["validate", "no-such-file.json"], 2, &["error"]),
    ];
    for (args, want, own) in cases {
        let mut with_json = args.to_vec();
        with_json.push("--json");
        let out = run_in(&dir, &with_json);
        assert_eq!(code(&out), want, "{args:?}: {}", stderr(&out));
        let doc = json(&out);
        assert_eq!(doc["command"], args[0], "{args:?}");
        assert_eq!(doc["ok"], want == 0, "{args:?}");
        assert_eq!(doc["exit_code"], want, "{args:?}");
        let mut expected: Vec<&str> = own.to_vec();
        expected.extend(["command", "exit_code", "ok"]);
        expected.sort_unstable();
        assert_eq!(keys(&doc), expected, "{args:?}");
        // one document and nothing else on standard output
        assert!(stdout(&out).starts_with("{\n") && stdout(&out).ends_with("\n}\n"));
    }
    // no command, or a word that is not one: the command is null
    for args in [&["--json"][..], &["frobnicate", "--json"]] {
        let out = run_in(&dir, args);
        assert_eq!(code(&out), 2);
        let doc = json(&out);
        assert_eq!(doc["command"], Value::Null, "{args:?}");
        assert_eq!(keys(&doc), ["command", "error", "exit_code", "ok"]);
        assert_eq!(doc["error"]["kind"], "usage");
    }
}

#[test]
fn an_error_document_says_what_kind_of_problem_stopped_the_command() {
    let dir = scratch("kinds");
    let small = fixture_path("small.json");
    std::fs::write(dir.join("blocker"), "a file where a directory is wanted").unwrap();
    let not_a_font = fixture_path("small.json");
    // (arguments, kind, a part of the message)
    let cases: [(&[&str], &str, &str); 11] = [
        (&["validate"], "usage", "no scene file given"),
        (
            &["validate", &small, "--frames"],
            "usage",
            "unknown option --frames",
        ),
        (
            &["hash", &small, "--threads", "0"],
            "usage",
            "--threads \"0\"",
        ),
        (
            &["hash", &small, "--scale", "0.5", "--scale", "0.25"],
            "usage",
            "--scale given more than once",
        ),
        (
            &["still", &small, "--at", "9", "--out", "o"],
            "usage",
            "--at \"9\"",
        ),
        (
            &["validate", "no-such-file.json"],
            "input",
            "cannot read no-such-file.json",
        ),
        (
            &["validate", &small, "--font", "no-such-font.ttf"],
            "input",
            "cannot read font no-such-font.ttf",
        ),
        (
            &["validate", &small, "--font", &not_a_font],
            "input",
            "not a readable TrueType or OpenType font",
        ),
        (
            &["still", &small, "--at", "0", "--out", "missing/still.png"],
            "output",
            "the directory missing does not exist",
        ),
        (
            &["still", &small, "--at", "0", "--out", "blocker/still.png"],
            "output",
            "blocker is not a directory",
        ),
        (
            &["render", &small, "--out", "blocker", "--fps", "1"],
            "output",
            "cannot create directory blocker",
        ),
    ];
    for (args, kind, part) in cases {
        // in text mode: the message on standard error, and the hint line after usage errors only
        let out = run_in(&dir, args);
        assert_eq!(code(&out), 2, "{args:?}: {}{}", stdout(&out), stderr(&out));
        assert!(out.stdout.is_empty(), "{args:?}");
        let text = stderr(&out);
        let lines: Vec<&str> = text.lines().collect();
        assert!(
            lines[0].starts_with("flatshade: ") && lines[0].contains(part),
            "{args:?}: {text}"
        );
        let hint = format!("Try 'flatshade {} --help'.", args[0]);
        if kind == "usage" {
            assert_eq!(lines[1..], [hint.as_str()], "{args:?}: {text}");
        } else {
            assert_eq!(lines.len(), 1, "{args:?}: {text}");
        }
        // with --json: the same lines on standard error, and the document on standard output
        let mut with_json = args.to_vec();
        with_json.push("--json");
        let out = run_in(&dir, &with_json);
        assert_eq!(code(&out), 2, "{args:?}");
        assert_eq!(stderr(&out), text, "{args:?}");
        let doc = json(&out);
        assert_eq!(
            keys(&doc),
            ["command", "error", "exit_code", "ok"],
            "{args:?}"
        );
        assert_eq!(keys(&doc["error"]), ["kind", "message"], "{args:?}");
        assert_eq!(doc["error"]["kind"], kind, "{args:?}");
        assert_eq!(
            format!("flatshade: {}", doc["error"]["message"].as_str().unwrap()),
            lines[0],
            "{args:?}"
        );
        assert_eq!(
            (&doc["ok"], &doc["exit_code"]),
            (&Value::Bool(false), &Value::from(2))
        );
    }
    assert_eq!(entries(&dir), ["blocker"], "nothing was written");
    // without a command the hint names the program alone
    for args in [&[][..], &["frobnicate"], &["--json"]] {
        let text = stderr(&run_in(&dir, args));
        assert!(
            text.ends_with("\nTry 'flatshade --help'.\n"),
            "{args:?}: {text}"
        );
    }
    // `render --raw` keeps standard output for the frames: its document goes to standard error,
    // and nothing else does
    let out = run_in(&dir, &["render", "no-such-file.json", "--raw", "--json"]);
    assert_eq!(code(&out), 2);
    assert!(out.stdout.is_empty());
    let doc: Value = serde_json::from_slice(&out.stderr)
        .unwrap_or_else(|e| panic!("not JSON ({e}): {}", stderr(&out)));
    assert_eq!(doc["error"]["kind"], "input");
    assert_eq!(doc["exit_code"], 2);
}

#[test]
fn a_still_into_a_missing_directory_is_refused_before_anything_is_rendered() {
    let dir = scratch("missing-directory");
    let small = fixture_path("small.json");
    let out = run_in(
        &dir,
        &["still", &small, "--at", "0.5", "--out", "out/still.png"],
    );
    assert_eq!(code(&out), 2);
    assert_eq!(
        stderr(&out).replace('\\', "/"),
        "flatshade: cannot write out/still.png: the directory out does not exist\n"
    );
    assert_eq!(entries(&dir), Vec::<String>::new());
    // once the directory is there the same command works
    std::fs::create_dir(dir.join("out")).unwrap();
    let out = run_in(
        &dir,
        &["still", &small, "--at", "0.5", "--out", "out/still.png"],
    );
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert_eq!(entries(&dir.join("out")), ["still.png"]);
}

#[test]
fn dash_o_is_the_short_form_of_out_and_an_option_given_twice_is_refused() {
    let dir = scratch("dash-o");
    let small = fixture_path("small.json");
    let out = run_in(&dir, &["still", &small, "--at", "0.5", "-o", "one.png"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let out = run_in(&dir, &["still", &small, "--at", "0.5", "-o=two.png"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let out = run_in(&dir, &["render", &small, "-o", "frames", "--fps", "1"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert_eq!(entries(&dir), ["frames", "one.png", "two.png"]);
    assert_eq!(
        entries(&dir.join("frames")),
        ["frame_000000.png", "frame_000001.png"]
    );
    for args in [
        &[
            "still", &small, "--at", "0", "-o", "a.png", "--out", "b.png",
        ][..],
        &["still", &small, "--at", "0", "-o", "a.png", "-o", "b.png"],
        &["render", &small, "--out", "a", "-o", "b"],
    ] {
        let out = run_in(&dir, args);
        assert_eq!(code(&out), 2, "{args:?}");
        assert_eq!(
            stderr(&out),
            format!(
                "flatshade: --out given more than once\nTry 'flatshade {} --help'.\n",
                args[0]
            )
        );
    }
    // the other options, in every command that takes them
    for (args, option) in [
        (
            &["still", &small, "--at", "0", "--at", "1", "--out", "x"][..],
            "--at",
        ),
        (
            &["render", &small, "--out", "x", "--fps", "1", "--fps", "2"],
            "--fps",
        ),
        (
            &["hash", &small, "--threads", "1", "--threads", "2"],
            "--threads",
        ),
        (
            &["hash", &small, "--samples", "1", "--samples=2"],
            "--samples",
        ),
        (
            &["check", &small, "--step", "0.5", "--step", "0.5"],
            "--step",
        ),
        (
            &["check", &small, "--margin", "1", "--margin", "2"],
            "--margin",
        ),
    ] {
        let out = run_in(&dir, args);
        assert_eq!(code(&out), 2, "{args:?}");
        assert!(
            stderr(&out).starts_with(&format!("flatshade: {option} given more than once\n")),
            "{args:?}: {}",
            stderr(&out)
        );
    }
    assert_eq!(entries(&dir), ["frames", "one.png", "two.png"]);
    // it is the first thing said, even when the scene file is missing as well
    let out = run_in(
        &dir,
        &["hash", "no-such-file.json", "--scale", "1", "--scale", "2"],
    );
    assert_eq!(code(&out), 2);
    assert!(stderr(&out).starts_with("flatshade: --scale given more than once\n"));
    // --font is the one option that may be repeated
    let fonts = crate_dir().join("fonts");
    let out = run_in(
        &dir,
        &[
            "validate",
            &small,
            "--font",
            fonts.join("OFL.txt").to_str().unwrap(),
            "--font",
            "no-such-font.ttf",
        ],
    );
    assert_eq!(code(&out), 2);
    assert!(
        stderr(&out).starts_with("flatshade: cannot use font "),
        "{}",
        stderr(&out)
    );
    // a command without --out does not take -o
    let out = run_in(&dir, &["hash", &small, "-o", "x"]);
    assert_eq!(code(&out), 2);
    assert!(stderr(&out).starts_with("flatshade: unknown option -o"));
    // and the help of the commands that take it says so
    for command in ["still", "render"] {
        assert!(
            stdout(&run_in(&dir, &[command, "--help"])).contains("  -o, --out <"),
            "{command}"
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_report_that_cannot_be_written_is_exit_code_2() {
    // /dev/full takes no byte: the report is lost, and the exit code must say so
    let small = fixture_path("small.json");
    let bad = fixture_path("invalid/colour-five-digits.json");
    let cases: [(&[&str], bool); 6] = [
        (&["validate", &small], false),
        (&["validate", &small, "--json"], false),
        (&["validate", &bad], false),
        (&["hash", &small, "--scale", "0.25", "--fps", "2"], false),
        (&["check", &small, "--scale", "0.5"], false),
        (
            &["render", &small, "--raw", "--scale", "0.25", "--fps", "2"],
            true,
        ),
    ];
    for (args, frames) in cases {
        let full = std::fs::OpenOptions::new()
            .write(true)
            .open("/dev/full")
            .unwrap();
        let out = Command::new(BIN)
            .args(args)
            .stdout(full)
            .output()
            .expect("the binary runs");
        assert_eq!(code(&out), 2, "{args:?}: {}", stderr(&out));
        let text = stderr(&out);
        let what = if frames {
            "flatshade: cannot write frames to standard output: "
        } else {
            "flatshade: cannot write output: "
        };
        assert!(text.starts_with(what), "{args:?}: {text}");
        assert_eq!(
            text.lines().count(),
            1,
            "no hint after a failed write: {text}"
        );
    }
}

#[test]
fn licences_prints_the_licence_of_the_built_in_fonts() {
    let dir = scratch("licences");
    let out = run_in(&dir, &["--licences"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(out.stderr.is_empty());
    let text = stdout(&out);
    assert!(text.ends_with(flatshade::BUNDLED_FONT_LICENCE), "{text}");
    // the constant is the licence file that ships beside the fonts
    let file = std::fs::read_to_string(crate_dir().join("fonts/OFL.txt")).unwrap();
    assert_eq!(
        flatshade::BUNDLED_FONT_LICENCE.replace("\r\n", "\n"),
        file.replace("\r\n", "\n")
    );
    assert!(text.starts_with("The flatshade program contains the fonts Poppins SemiBold"));
    assert!(text.contains("Copyright 2020 The Poppins Project Authors"));
    assert!(text.contains("SIL OPEN FONT LICENSE Version 1.1 - 26 February 2007"));
    // like --version it does nothing else, wherever it stands
    let small = fixture_path("small.json");
    let out = run_in(
        &dir,
        &["still", &small, "--at", "0", "--out", "x.png", "--licences"],
    );
    assert_eq!(code(&out), 0);
    assert_eq!(stdout(&out), text);
    assert_eq!(entries(&dir), Vec::<String>::new());
    assert!(stdout(&run_in(&dir, &["--help"])).contains("  --licences "));
}

#[test]
fn a_byte_order_mark_at_the_start_of_the_scene_file_is_ignored() {
    let dir = scratch("bom");
    let mut bytes = vec![0xef, 0xbb, 0xbf];
    bytes.extend(std::fs::read(fixture_path("small.json")).unwrap());
    std::fs::write(dir.join("bom.json"), bytes).unwrap();
    let out = run_in(&dir, &["validate", "bom.json"]);
    assert_eq!(code(&out), 0, "{}{}", stdout(&out), stderr(&out));
    assert_eq!(
        stdout(&out),
        "valid: bom.json: 96x128, 2 s, 30 fps, 60 frames, 4 objects\n"
    );
    // the frames are those of the file without the mark
    let hash = |file: &str| {
        let out = run_in(&dir, &["hash", file, "--fps", "2", "--scale", "0.5"]);
        assert_eq!(code(&out), 0, "{}", stderr(&out));
        stdout(&out)
    };
    assert_eq!(hash("bom.json"), hash(&fixture_path("small.json")));
}

#[test]
fn values_from_a_file_cannot_break_a_line_of_a_message() {
    let dir = scratch("escapes");
    // a caption word with a bell, a line break and a zero-width space, and a key with a line break
    let text = fixture_text("small.json")
        .replace(
            r#"{ "text": "lift", "start": 1.0 }"#,
            r#"{ "text": "li\u0007f\nt\u200b", "start": 1.0, "ex\ntra": 1 }"#,
        )
        .replace(
            r#""family": "Poppins", "weight": 600"#,
            r#""family": "Pop\npins", "weight": 600"#,
        );
    std::fs::write(dir.join("odd.json"), text).unwrap();
    let out = run_in(&dir, &["validate", "odd.json"]);
    assert_eq!(code(&out), 1);
    let report = stdout(&out);
    assert_eq!(
        report.lines().collect::<Vec<_>>(),
        [
            "FS0301 /captions/style/font: found Pop\\u{000a}pins 600; expected a loaded font: Poppins 600, Poppins 800 (hint: fonts are matched by exact family name and weight; there is no fallback)",
            "FS0003 /captions/chunks/1/words/0/ex\\u{000a}tra: found the unknown key \"ex\\u{000a}tra\"; expected one of: start, text",
            "invalid scene: 2 problems",
        ],
        "{report}"
    );
    // the document carries the values as they are; JSON has its own escapes
    let doc = json(&run_in(&dir, &["validate", "odd.json", "--json"]));
    assert_eq!(doc["diagnostics"][0]["found"], "Pop\npins 600");
    assert_eq!(
        doc["diagnostics"][1]["pointer"],
        "/captions/chunks/1/words/0/ex\ntra"
    );
    for d in doc["diagnostics"].as_array().unwrap() {
        assert_eq!(d["severity"], "error");
    }
    // with the font in place the word itself is looked at: every character without a glyph is
    // named by its number, and the ones that cannot be shown are not printed
    let text = std::fs::read_to_string(dir.join("odd.json"))
        .unwrap()
        .replace("Pop\\npins", "Poppins")
        .replace(r#", "ex\ntra": 1"#, "");
    std::fs::write(dir.join("odd.json"), text).unwrap();
    let out = run_in(&dir, &["validate", "odd.json"]);
    assert_eq!(code(&out), 1);
    assert_eq!(
        stdout(&out).lines().next().unwrap(),
        "FS0302 /captions/chunks/1/words/0/text: found \"li\\u{0007}f\\u{000a}t\\u{200b}\" with U+0007, U+000A, U+200B; expected only characters that Poppins 600 has a glyph for (hint: change the text or load a font that covers it; nothing is substituted)"
    );
    // an argument is shown the same way
    let out = run_in(&dir, &["validate", "odd.json", "second\tfile.json"]);
    assert_eq!(code(&out), 2);
    assert_eq!(
        stderr(&out).lines().next().unwrap(),
        "flatshade: unexpected argument \"second\\u{0009}file.json\": give exactly one scene file"
    );
    let small = fixture_path("small.json");
    let out = run_in(&dir, &["still", &small, "--at", "1\u{200b}", "--out", "o"]);
    assert_eq!(code(&out), 2);
    assert_eq!(
        stderr(&out).lines().next().unwrap(),
        "flatshade: --at \"1\\u{200b}\": expected a time from 0 to 2 seconds"
    );
    assert_eq!(entries(&dir), ["odd.json"]);
}

#[cfg(unix)]
#[test]
fn a_file_name_with_a_line_break_stays_on_one_line() {
    let dir = scratch("odd-names");
    std::fs::copy(fixture_path("small.json"), dir.join("two\nlines.json")).unwrap();
    let out = run_in(&dir, &["validate", "two\nlines.json"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert_eq!(
        stdout(&out),
        "valid: two\\u{000a}lines.json: 96x128, 2 s, 30 fps, 60 frames, 4 objects\n"
    );
    let doc = json(&run_in(&dir, &["validate", "two\nlines.json", "--json"]));
    assert_eq!(doc["scene"]["path"], "two\nlines.json");
    let out = run_in(&dir, &["validate", "no\nsuch\u{1b}file.json"]);
    assert_eq!(code(&out), 2);
    let text = stderr(&out);
    assert_eq!(text.lines().count(), 1, "{text}");
    assert!(
        text.starts_with("flatshade: cannot read no\\u{000a}such\\u{001b}file.json: "),
        "{text}"
    );
    let out = run_in(
        &dir,
        &[
            "still",
            "two\nlines.json",
            "--at",
            "0",
            "--out",
            "a\nb",
            "--scale",
            "0.25",
        ],
    );
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(
        stdout(&out).starts_with("a\\u{000a}b/still_0.000.png  t=0  24x32  sha256 "),
        "{}",
        stdout(&out)
    );
}

#[test]
fn a_font_file_that_cannot_be_used_is_an_environment_problem() {
    let small = fixture_path("small.json");
    let fonts = crate_dir().join("fonts");
    let not_a_font = fonts.join("OFL.txt");
    let out = run(&["validate", &small, "--font", not_a_font.to_str().unwrap()]);
    assert_eq!(code(&out), 2);
    assert!(stderr(&out).contains("not a readable"), "{}", stderr(&out));
    // Poppins 600 is built in: loading it again would make the lookup ambiguous
    let built_in = fonts.join("Poppins-SemiBold.ttf");
    let out = run(&["validate", &small, "--font", built_in.to_str().unwrap()]);
    assert_eq!(code(&out), 2);
    assert!(
        stderr(&out).contains("Poppins 600 is already loaded"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn validate_reports_a_valid_scene_and_every_problem_of_an_invalid_one() {
    let small = fixture_path("small.json");
    let out = run(&["validate", &small]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(stdout(&out).starts_with("valid: "), "{}", stdout(&out));
    assert!(stdout(&out).contains("96x128, 2 s, 30 fps, 60 frames, 4 objects"));
    let doc = json(&run(&["validate", &small, "--json"]));
    assert_eq!(doc["ok"], true);
    assert_eq!(doc["scene"]["frames"], 60);
    assert_eq!(doc["diagnostics"].as_array().unwrap().len(), 0);

    let bad = fixture_path("invalid/seven-problems-at-once.json");
    let out = run(&["validate", &bad]);
    assert_eq!(code(&out), 1);
    let text = stdout(&out);
    assert_eq!(text.lines().count(), 8, "{text}");
    assert!(
        text.contains("FS0102 /objects/1/fill: found \"steel\""),
        "{text}"
    );
    assert!(text.ends_with("invalid scene: 7 problems\n"), "{text}");
    let out = run(&["validate", &bad, "--json"]);
    assert_eq!(code(&out), 1);
    let doc = json(&out);
    assert_eq!(doc["ok"], false);
    let diags = doc["diagnostics"].as_array().unwrap();
    assert_eq!(diags.len(), 7);
    for d in diags {
        for key in ["code", "pointer", "found", "expected"] {
            assert!(d[key].is_string(), "{d}");
        }
        assert!(d.get("hint").is_some());
    }
}

#[test]
fn an_invalid_scene_stops_every_command_before_it_writes_anything() {
    let dir = scratch("invalid");
    let bad = fixture_path("invalid/unknown-font-family.json");
    let cases: [&[&str]; 5] = [
        &["still", &bad, "--at", "0", "--out", "stills"],
        &["render", &bad, "--out", "frames"],
        &["render", &bad, "--raw"],
        &["hash", &bad],
        &["check", &bad],
    ];
    for args in cases {
        let out = run_in(&dir, args);
        assert_eq!(code(&out), 1, "{args:?}");
        assert!(
            stderr(&out).contains("FS0301 /objects/3/font"),
            "{args:?}: {}",
            stderr(&out)
        );
        assert!(
            out.stdout.is_empty(),
            "{args:?}: nothing on standard output"
        );
    }
    assert_eq!(entries(&dir), Vec::<String>::new());
}

#[test]
fn still_writes_png_files_and_reports_their_frame_hashes() {
    let dir = scratch("still");
    let small = fixture_path("small.json");
    let out = run_in(&dir, &["still", &small, "--at", "0,1.5", "--out", "stills"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert_eq!(
        entries(&dir.join("stills")),
        ["still_0.000.png", "still_1.500.png"]
    );
    assert_eq!(png_size(&dir.join("stills/still_1.500.png")), (96, 128));
    let expected = sha(&render_frame(
        &fixture("small.json"),
        1.5,
        &RenderOptions::default(),
    ));
    assert!(
        stdout(&out)
            .lines()
            .nth(1)
            .unwrap()
            .ends_with(&format!("sha256 {expected}")),
        "{}",
        stdout(&out)
    );

    // one time, one named file, another size, machine output
    let out = run_in(
        &dir,
        &[
            "still", &small, "--at", "1.5", "--out", "one.png", "--scale", "0.5", "--json",
        ],
    );
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert_eq!(png_size(&dir.join("one.png")), (48, 64));
    let doc = json(&out);
    assert_eq!(doc["ok"], true);
    assert_eq!(doc["stills"][0]["width"], 48);
    assert_eq!(doc["stills"][0]["t"], 1.5);
    assert_eq!(doc["stills"][0]["sha256"].as_str().unwrap().len(), 64);
    // no temporary files are left behind
    assert_eq!(entries(&dir), ["one.png", "stills"]);
}

#[test]
fn render_writes_every_frame_in_order() {
    let dir = scratch("render");
    let small = fixture_path("small.json");
    let out = run_in(
        &dir,
        &[
            "render",
            &small,
            "--out",
            "frames",
            "--scale",
            "0.5",
            "--threads",
            "3",
        ],
    );
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let names = entries(&dir.join("frames"));
    assert_eq!(names.len(), 60);
    assert_eq!(
        (names[0].as_str(), names[59].as_str()),
        ("frame_000000.png", "frame_000059.png")
    );
    assert!(names
        .iter()
        .all(|n| png_size(&dir.join("frames").join(n)) == (48, 64)));
    assert!(
        stdout(&out).starts_with("60 frames of 48x64 at 30 fps written to frames"),
        "{}",
        stdout(&out)
    );

    // a shorter render into the same directory would leave old frames behind: refused
    let out = run_in(
        &dir,
        &[
            "render", &small, "--out", "frames", "--scale", "0.5", "--fps", "24",
        ],
    );
    assert_eq!(code(&out), 2);
    assert!(
        stderr(&out).contains("frame_000048.png"),
        "{}",
        stderr(&out)
    );
    // a render of the same length replaces the frames
    let out = run_in(
        &dir,
        &[
            "render", &small, "--out", "frames", "--scale", "0.5", "--json",
        ],
    );
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert_eq!(json(&out)["render"]["frames"], 60);
    assert_eq!(entries(&dir.join("frames")).len(), 60);
}

#[test]
fn render_raw_streams_rgba_frames_in_order() {
    let small = fixture_path("small.json");
    let scene = fixture("small.json");
    let opts = RenderOptions {
        size: Some((48, 64)),
        ..RenderOptions::default()
    };
    for threads in ["1", "4"] {
        let out = run(&[
            "render",
            &small,
            "--raw",
            "--scale",
            "0.5",
            "--fps",
            "12",
            "--threads",
            threads,
        ]);
        assert_eq!(code(&out), 0, "{}", stderr(&out));
        let frame_bytes = 48 * 64 * 4;
        assert_eq!(out.stdout.len(), 24 * frame_bytes);
        for i in [0, 7, 23] {
            let expected = render_frame(&scene, i as f64 / 12.0, &opts);
            assert!(
                out.stdout[i * frame_bytes..(i + 1) * frame_bytes] == expected.rgba[..],
                "frame {i}, {threads} threads"
            );
        }
        assert_eq!(
            stderr(&out),
            "24 frames of 48x64 RGBA at 12 fps written to standard output\n"
        );
    }
    // with --json the report still goes to standard error, because the frames own standard output
    let out = run(&[
        "render", &small, "--raw", "--scale", "0.25", "--fps", "2", "--json",
    ]);
    assert_eq!(code(&out), 0);
    assert_eq!(out.stdout.len(), 4 * 24 * 32 * 4);
    let doc: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(doc["ok"], true);
    assert_eq!(doc["render"]["frames"], 4);
}

#[test]
fn hash_prints_one_line_per_frame_and_is_the_same_for_any_thread_count() {
    let workout = fixture_path("workout.json");
    let run_hash = |threads: &str| {
        let out = run(&["hash", &workout, "--scale", "0.5", "--threads", threads]);
        assert_eq!(code(&out), 0, "{}", stderr(&out));
        stdout(&out)
    };
    let one = run_hash("1");
    let lines: Vec<&str> = one.lines().collect();
    assert_eq!(lines.len(), 91, "90 frames and a digest");
    assert!(lines[0].starts_with("000000 ") && lines[0].len() == 7 + 64);
    assert!(lines[89].starts_with("000089 "));
    assert!(lines[90].starts_with("digest ") && lines[90].len() == 7 + 64);
    for threads in ["2", "3", "4"] {
        assert_eq!(run_hash(threads), one, "{threads} threads");
    }
    assert_eq!(run_hash("1"), one, "a second run");

    // the lines are the hashes the library gives
    let scene = fixture("workout.json");
    let opts = RenderOptions {
        size: Some((80, 120)),
        ..RenderOptions::default()
    };
    for i in [0, 41, 89] {
        let expected = sha(&render_frame(&scene, i as f64 / 30.0, &opts));
        assert_eq!(lines[i], format!("{i:06} {expected}"));
    }

    // other frame rates, as a number or a fraction
    let count = |fps: &str| {
        stdout(&run(&["hash", &workout, "--scale", "0.25", "--fps", fps]))
            .lines()
            .count()
            - 1
    };
    assert_eq!(count("24"), 72);
    assert_eq!(count("29.97"), 90);
    assert_eq!(count("30000/1001"), 90);
    assert_eq!(count("59.94"), 180);
    assert_eq!(count("60"), 180);
    let doc = json(&run(&[
        "hash", &workout, "--scale", "0.25", "--fps", "24", "--json",
    ]));
    assert_eq!(doc["frames"].as_array().unwrap().len(), 72);
    assert_eq!(doc["width"], 40);
    assert_eq!(doc["digest"].as_str().unwrap().len(), 64);
}

#[test]
fn the_numbers_of_a_document_are_rounded_to_six_decimals() {
    let dir = scratch("rounded");
    let small = fixture_path("small.json");
    // 30000/1001 is 29.97002997002997...
    let doc = json(&run_in(
        &dir,
        &[
            "hash",
            &small,
            "--scale",
            "0.25",
            "--fps",
            "30000/1001",
            "--json",
        ],
    ));
    assert_eq!(doc["fps"].to_string(), "29.97003");
    let doc = json(&run_in(
        &dir,
        &[
            "render",
            &small,
            "--out",
            "frames",
            "--scale",
            "0.25",
            "--fps",
            "30000/1001",
            "--json",
        ],
    ));
    assert_eq!(doc["render"]["fps"].to_string(), "29.97003");
    // a time that is not a short decimal, as a sum of steps gives it
    let out = run_in(
        &dir,
        &[
            "still",
            &small,
            "--at",
            "1.9000000000000001",
            "--out",
            "stills",
            "--scale",
            "0.25",
            "--json",
        ],
    );
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert_eq!(json(&out)["stills"][0]["t"].to_string(), "1.9");
    // and the facts of a scene whose own numbers are long
    let text = fixture_text("small.json")
        .replace("\"duration\": 2.0", "\"duration\": 2.0000000001")
        .replace("\"fps\": 30", "\"fps\": 29.97002997002997");
    std::fs::write(dir.join("long.json"), text).unwrap();
    let out = run_in(&dir, &["validate", "long.json", "--json"]);
    assert_eq!(code(&out), 0, "{}", stdout(&out));
    let doc = json(&out);
    assert_eq!(doc["scene"]["duration"].to_string(), "2.0");
    assert_eq!(doc["scene"]["fps"].to_string(), "29.97003");
    // and no trace of the long numbers is left anywhere in that document
    assert!(!stdout(&out).contains("0000000") && !stdout(&out).contains("2997002"));
}

#[test]
fn a_frame_rate_written_with_huge_numbers_is_refused() {
    let dir = scratch("huge-rate");
    let small = fixture_path("small.json");
    // 1.5e308/5e306 is 30 frames a second, but the time of frame 36 could not be computed
    for rate in ["1.5e308/5e306", "3e16/1e15", "1e400/1e399"] {
        for args in [
            &["hash", &small, "--scale", "0.25", "--fps", rate][..],
            &["render", &small, "--out", "frames", "--fps", rate],
        ] {
            let out = run_in(&dir, args);
            assert_eq!(code(&out), 2, "{args:?}: {}", stdout(&out));
            assert_eq!(
                stderr(&out),
                format!(
                    "flatshade: --fps \"{rate}\": expected a frame rate above 0 and at most 240, such as 30, 29.97 or 30000/1001, written with numbers of at most 1e15\nTry 'flatshade {} --help'.\n",
                    args[0]
                )
            );
        }
    }
    assert_eq!(entries(&dir), Vec::<String>::new());
    // the same rate written with numbers inside the limit gives the frames of the scene's own
    let hash = |rate: &str| {
        let out = run_in(&dir, &["hash", &small, "--scale", "0.25", "--fps", rate]);
        assert_eq!(code(&out), 0, "{rate}: {}", stderr(&out));
        stdout(&out)
    };
    assert_eq!(hash("1e15/3.125e13"), hash("32"));
    assert_eq!(hash("3e14/1e13"), hash("30"));
}

#[test]
fn check_exits_with_1_when_it_finds_an_error() {
    let faults = fixture_path("faults.json");
    let out = run(&["check", &faults]);
    assert_eq!(code(&out), 1);
    let text = stdout(&out);
    assert!(
        text.contains("error   FS0502 hidden          buried: 73% hidden"),
        "{text}"
    );
    assert!(
        text.contains("warning FS0507 text-over-arrow tag x good"),
        "{text}"
    );
    assert!(text.ends_with("check: 8 errors, 2 warnings in 20 samples (200x300, step 0.1 s, margin 4 px, persist 2)\n"), "{text}");
    let out = run(&[
        "check",
        &faults,
        "--json",
        "--step",
        "0.5",
        "--margin",
        "0",
        "--persist",
        "1",
    ]);
    assert_eq!(code(&out), 1);
    let doc = json(&out);
    assert_eq!(doc["ok"], false);
    assert_eq!(doc["check"]["samples"], 4);
    assert_eq!(doc["check"]["margin"], 0.0);
    assert_eq!(doc["check"]["errors"], 7);

    let small = fixture_path("small.json");
    let out = run(&["check", &small]);
    assert_eq!(code(&out), 0, "{}", stdout(&out));
    assert_eq!(
        stdout(&out),
        "check: 0 errors, 0 warnings in 20 samples (96x128, step 0.1 s, margin 2 px, persist 2)\n"
    );
    let out = run(&["check", &small, "--json", "--scale", "0.5"]);
    assert_eq!(code(&out), 0);
    assert_eq!(json(&out)["ok"], true);
    assert_eq!(json(&out)["check"]["size"], serde_json::json!([48, 64]));
}

#[cfg(unix)]
#[test]
fn an_argument_that_is_not_unicode_is_a_usage_problem_not_a_crash() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let dir = scratch("not-unicode");
    let small = fixture_path("small.json");
    let bad = OsStr::from_bytes(b"sc\xffne.json");
    let cases: [Vec<&OsStr>; 4] = [
        vec![OsStr::new("validate"), bad],
        vec![bad],
        vec![
            OsStr::new("validate"),
            OsStr::new(&small),
            OsStr::new("--font"),
            bad,
        ],
        vec![
            OsStr::new("still"),
            OsStr::new(&small),
            OsStr::new("--at"),
            OsStr::new("0"),
            OsStr::new("--out"),
            bad,
        ],
    ];
    for args in &cases {
        let out = Command::new(BIN)
            .args(args)
            .current_dir(&dir)
            .output()
            .expect("the binary runs");
        assert_eq!(code(&out), 2, "{args:?}: {}{}", stdout(&out), stderr(&out));
        assert!(
            stderr(&out).starts_with("flatshade: the argument ")
                && stderr(&out).contains("is not valid Unicode"),
            "{args:?}: {}",
            stderr(&out)
        );
        assert!(!stderr(&out).contains("panicked"), "{}", stderr(&out));
        assert!(out.stdout.is_empty(), "{args:?}");
    }
    assert_eq!(entries(&dir), Vec::<String>::new());
    // with --json the error is a document, and --help still only prints help
    let out = Command::new(BIN)
        .args([OsStr::new("validate"), bad, OsStr::new("--json")])
        .output()
        .unwrap();
    assert_eq!(code(&out), 2);
    assert_eq!(json(&out)["ok"], false);
    assert_eq!(json(&out)["error"]["kind"], "usage");
    assert!(json(&out)["error"]["message"]
        .as_str()
        .unwrap()
        .contains("Unicode"));
    let out = Command::new(BIN)
        .args([OsStr::new("validate"), bad, OsStr::new("--help")])
        .output()
        .unwrap();
    assert_eq!(code(&out), 0);
    assert!(stdout(&out).contains("flatshade validate"));
}

#[test]
fn a_scene_file_whose_name_starts_with_a_dash_can_be_named() {
    let dir = scratch("dash");
    std::fs::copy(fixture_path("small.json"), dir.join("-scene.json")).unwrap();
    // on its own it reads as an option, and the message says what to write instead
    let out = run_in(&dir, &["validate", "-scene.json"]);
    assert_eq!(code(&out), 2);
    assert!(stderr(&out).contains("./-scene.json"), "{}", stderr(&out));
    let out = run_in(&dir, &["validate", "./-scene.json"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    // after a bare -- everything is the scene file
    let out = run_in(&dir, &["validate", "--", "-scene.json"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(stdout(&out).starts_with("valid: -scene.json: 96x128"));
    let out = run_in(&dir, &["validate", "--json", "--", "-scene.json"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert_eq!(json(&out)["ok"], true);
    // even something that looks like --help or --json
    let out = run_in(&dir, &["validate", "--", "--help"]);
    assert_eq!(code(&out), 2);
    assert!(
        stderr(&out).contains("cannot read --help"),
        "{}",
        stderr(&out)
    );
    let out = run_in(&dir, &["validate", "--", "--json"]);
    assert_eq!(code(&out), 2);
    assert!(stderr(&out).starts_with("flatshade: cannot read --json"));
    // an option's value may still start with a dash
    let out = run_in(
        &dir,
        &["still", "--at", "0", "--out", "-out", "--", "-scene.json"],
    );
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert_eq!(entries(&dir.join("-out")), ["still_0.000.png"]);
    // two scene files are still one too many
    let out = run_in(&dir, &["validate", "--", "-scene.json", "-scene.json"]);
    assert_eq!(code(&out), 2);
}

#[test]
fn still_refuses_times_that_would_share_a_file_name() {
    let dir = scratch("still-names");
    let small = fixture_path("small.json");
    // file names carry three decimals: these two would both be still_0.000.png
    let out = run_in(
        &dir,
        &["still", &small, "--at", "0.0001,0.0004", "--out", "o"],
    );
    assert_eq!(code(&out), 2, "{}", stdout(&out));
    assert!(stderr(&out).contains("still_0.000.png"), "{}", stderr(&out));
    assert_eq!(entries(&dir), Vec::<String>::new(), "nothing was written");
    let out = run_in(&dir, &["still", &small, "--at", "1.5,1.5", "--out", "o"]);
    assert_eq!(code(&out), 2);
    // a thousandth apart is enough
    let out = run_in(
        &dir,
        &["still", &small, "--at", "0.001,0.002", "--out", "o"],
    );
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert_eq!(
        entries(&dir.join("o")),
        ["still_0.001.png", "still_0.002.png"]
    );
    // a single named file takes any one time
    let out = run_in(&dir, &["still", &small, "--at", "0.0004", "--out", "x.png"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    // minus zero is zero, in the file name and in the report
    let out = run_in(&dir, &["still", &small, "--at", "-0", "--out", "z"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert_eq!(entries(&dir.join("z")), ["still_0.000.png"]);
    assert!(stdout(&out).contains("  t=0  "), "{}", stdout(&out));
}

#[test]
fn check_counts_one_sample_in_the_singular() {
    let small = fixture_path("small.json");
    // one sample, at t = 0, where neither the arrow nor the label has appeared yet
    let out = run(&["check", &small, "--step", "5"]);
    assert_eq!(code(&out), 1);
    let text = stdout(&out);
    assert!(text.contains("(0 s to 0 s, 1 sample)"), "{text}");
    assert!(text.contains(" in 1 sample (96x128"), "{text}");
    assert!(!text.contains("1 samples"), "{text}");
}

#[test]
fn the_command_supersamples_the_whole_frame_unless_asked_for_the_adaptive_mode() {
    // a scene in which the two modes give different pixels (solids that pass through each other)
    let workout = fixture_path("workout.json");
    let digest = |extra: &[&str]| {
        let mut args = vec!["hash", workout.as_str(), "--fps", "2"];
        args.extend_from_slice(extra);
        let out = run(&args);
        assert_eq!(code(&out), 0, "{}", stderr(&out));
        stdout(&out).lines().last().unwrap().to_string()
    };
    let default = digest(&[]);
    assert!(default.starts_with("digest "));
    assert_eq!(default, digest(&["--aa", "full"]));
    assert_ne!(default, digest(&["--aa", "adaptive"]));
}

#[cfg(unix)]
#[test]
fn files_are_written_under_another_name_and_renamed_into_place() {
    // If the target were opened and written directly, a symbolic link in its place would be
    // followed and the file it points at overwritten. Renaming a finished file into place
    // replaces the link itself and leaves that file alone.
    let dir = scratch("rename");
    let small = fixture_path("small.json");
    std::fs::create_dir(dir.join("o")).unwrap();
    std::fs::write(dir.join("keep.txt"), "keep").unwrap();
    for name in ["still_0.500.png", "frame_000000.png"] {
        std::os::unix::fs::symlink(dir.join("keep.txt"), dir.join("o").join(name)).unwrap();
    }
    let out = run_in(&dir, &["still", &small, "--at", "0.5", "--out", "o"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let out = run_in(&dir, &["render", &small, "--out", "o", "--fps", "1"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert_eq!(
        std::fs::read_to_string(dir.join("keep.txt")).unwrap(),
        "keep"
    );
    for name in ["still_0.500.png", "frame_000000.png", "frame_000001.png"] {
        let path = dir.join("o").join(name);
        assert!(
            std::fs::symlink_metadata(&path).unwrap().is_file(),
            "{name} must be a file of its own"
        );
        assert_eq!(png_size(&path), (96, 128));
    }
    // and nothing else is left in the directory
    assert_eq!(
        entries(&dir.join("o")),
        ["frame_000000.png", "frame_000001.png", "still_0.500.png"]
    );
}

/// Decodes a PNG into (colour type, bit depth, width, height, bytes).
fn decode_png(path: &Path) -> (png::ColorType, png::BitDepth, u32, u32, Vec<u8>) {
    let decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).unwrap()));
    let mut reader = decoder.read_info().unwrap();
    let mut buf = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut buf).unwrap();
    buf.truncate(info.buffer_size());
    (
        info.color_type,
        info.bit_depth,
        info.width,
        info.height,
        buf,
    )
}

#[test]
fn still_ids_writes_the_id_buffer_as_an_indexed_png_with_its_table() {
    let dir = scratch("ids-indexed");
    let small = fixture_path("small.json");
    let out = run_in(
        &dir,
        &[
            "still", &small, "--at", "1.2", "--out", "s.png", "--ids", "ids.png",
        ],
    );
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let (color, depth, w, h, bytes) = decode_png(&dir.join("ids.png"));
    assert_eq!(
        (color, depth),
        (png::ColorType::Indexed, png::BitDepth::Eight)
    );
    let frame = render_frame(&fixture("small.json"), 1.2, &RenderOptions::default());
    assert_eq!((w, h), (frame.width, frame.height));
    let want: Vec<u8> = frame.ids.iter().map(|&id| id as u8).collect();
    assert_eq!(bytes, want);

    let table: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("ids.json")).unwrap()).unwrap();
    assert_eq!(table["encoding"], "indexed8");
    let ids: Vec<&str> = table["entities"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["ground", "block", "push", "term", "captions"]);
    assert_eq!(table["entities"][1]["value"], 2);
    assert_eq!(table["entities"][1]["kind"], "scenery");
}

#[test]
fn still_ids_of_a_scene_with_many_entities_is_16_bit_grayscale() {
    let dir = scratch("ids-gray16");
    let objects: Vec<String> = (0..300)
        .map(|i| {
            let (x, y) = ((i % 20) as f64 * 1.5 - 14.0, (i / 20) as f64 * 1.5 - 11.0);
            format!(
                r##"{{"id":"p{i}","type":"polygon","z":0,"fill":"#4aa3df","profile":[[{x},{y}],[{},{y}],[{},{}]]}}"##,
                x + 1.2,
                x + 0.6,
                y + 1.2
            )
        })
        .collect();
    let scene = format!(
        r##"{{"format":"flatshade/0.0","meta":{{"width":160,"height":120,"duration":1,"fps":10}},
        "style":{{"background":"#ffffff","outline":{{"color":"#111111","px":1}}}},
        "camera":{{"fov":30,"position":[0,0,60],"target":[0,0,0]}},"objects":[{}]}}"##,
        objects.join(",")
    );
    std::fs::write(dir.join("many.json"), &scene).unwrap();
    let out = run_in(
        &dir,
        &[
            "still",
            "many.json",
            "--at",
            "0",
            "--out",
            "s.png",
            "--ids",
            "ids.png",
        ],
    );
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let (color, depth, _, _, bytes) = decode_png(&dir.join("ids.png"));
    assert_eq!(
        (color, depth),
        (png::ColorType::Grayscale, png::BitDepth::Sixteen)
    );
    let frame = render_frame(&parse(&scene), 0.0, &RenderOptions::default());
    let want: Vec<u8> = frame.ids.iter().flat_map(|id| id.to_be_bytes()).collect();
    assert_eq!(bytes, want);
    assert!(
        frame.ids.iter().any(|&id| id > 255),
        "the test needs ids above 255"
    );
    let table: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("ids.json")).unwrap()).unwrap();
    assert_eq!(table["encoding"], "gray16");
    assert_eq!(table["entities"].as_array().unwrap().len(), 300);
}

#[test]
fn still_ids_needs_one_time_and_a_png_name() {
    let dir = scratch("ids-usage");
    let small = fixture_path("small.json");
    for args in [
        &[
            "still", &small, "--at", "0,1", "--out", "o", "--ids", "ids.png",
        ][..],
        &[
            "still", &small, "--at", "0", "--out", "o", "--ids", "ids.txt",
        ][..],
        &[
            "still",
            &small,
            "--at",
            "0",
            "--out",
            "o",
            "--ids",
            "missing/ids.png",
        ][..],
    ] {
        let out = run_in(&dir, args);
        assert_eq!(code(&out), 2, "{args:?}: {}", stderr(&out));
    }
    assert!(
        entries(&dir).is_empty(),
        "nothing is written: {:?}",
        entries(&dir)
    );
}
