//! The command line: help, exit codes, JSON output and usage errors.
#![cfg(feature = "cli")]

mod common;

use std::path::Path;
use std::process::{Command, Output, Stdio};

#[cfg(unix)]
use common::script;
use common::{scratch, tools_or_skip, Clip, Recipe};
use vidlint::rules::RULES;
use vidlint::Profile;

fn vidlint() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_vidlint"));
    command.stdin(Stdio::null());
    command
}

fn run(args: &[&str]) -> Output {
    vidlint().args(args).output().expect("run vidlint")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn code(output: &Output) -> i32 {
    output.status.code().expect("vidlint exits with a code")
}

fn json(output: &Output) -> serde_json::Value {
    serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|e| panic!("stdout is not JSON ({e}): {}", stdout(output)))
}

fn small() -> [&'static str; 4] {
    ["--set", "width=270", "--set", "height=480"]
}

fn path_str(path: &Path) -> &str {
    path.to_str().expect("test paths are UTF-8")
}

#[test]
fn help_only_prints_help() {
    let plain = run(&["--help"]);
    assert_eq!(code(&plain), 0);
    assert!(stdout(&plain)
        .starts_with("vidlint: lint for rendered video files. Needs ffmpeg and ffprobe."));
    assert!(stdout(&plain).contains("Exit codes:"));
    assert!(stderr(&plain).is_empty());
    // Help wins over everything else on the line, valid or not.
    for args in [
        vec!["-h"],
        vec!["help"],
        vec!["check", "--help"],
        vec!["check", "/no/such/file.mp4", "--bogus", "--help"],
        vec!["explain", "--help", "VL0000"],
        vec!["--version", "--help"],
        // The help is text, with --json too.
        vec!["--help", "--json"],
        vec!["help", "--json"],
        vec!["profile", "--json", "-h"],
    ] {
        let output = run(&args);
        assert_eq!(code(&output), 0, "{args:?}");
        assert_eq!(stdout(&output), stdout(&plain), "{args:?}");
        assert!(stderr(&output).is_empty(), "{args:?}");
    }
    // After `--`, `--help` is a file name.
    let output = run(&["check", "--", "--help"]);
    assert_eq!(code(&output), 2);
    assert!(stderr(&output).contains("cannot read --help: no such file"));
}

#[test]
fn version_prints_the_version() {
    for args in [
        vec!["--version"],
        vec!["-V"],
        // The version is text, with --json too, and wins over a command.
        vec!["--version", "--json"],
        vec!["check", "/no/such/file.mp4", "--json", "-V"],
    ] {
        let output = run(&args);
        assert_eq!(code(&output), 0, "{args:?}");
        assert_eq!(
            stdout(&output),
            format!("vidlint {}\n", env!("CARGO_PKG_VERSION")),
            "{args:?}"
        );
        assert!(stderr(&output).is_empty(), "{args:?}");
    }
}

#[test]
fn usage_problems_exit_2_and_are_listed_together() {
    let none = run(&[]);
    assert_eq!(code(&none), 2);
    assert!(stderr(&none).contains("no command and no file given"));
    assert!(stderr(&none).contains("Try 'vidlint --help'."));
    assert!(stdout(&none).is_empty());

    let output = run(&[
        "check",
        "a.mp4",
        "b.mp4",
        "--bogus",
        "-x",
        "--timeout",
        "soon",
        "--no-decode",
        "--set",
        "widht=3",
        "--set",
        "novalue",
        "--profile",
        "tall",
    ]);
    assert_eq!(code(&output), 2);
    let text = stderr(&output);
    for expected in [
        "8 problems",
        "unknown option --bogus",
        "unknown option -x",
        "--no-decode does not apply to `vidlint check`",
        "`vidlint check` takes one file, found 2",
        "--timeout: expected a whole number of seconds",
        "`tall` is not a built-in profile",
        "--set unknown key `widht`; did you mean `width`?",
        "--set `novalue`: expected KEY=VALUE",
    ] {
        assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
    }

    for args in [
        vec!["check"],
        vec!["facts"],
        vec!["facts", "a.mp4", "--profile", "wide"],
        vec!["check", "a.mp4", "--set"],
        vec!["check", "a.mp4", "--timeout", "0"],
        vec!["explain", "--set", "width=1"],
        vec!["profile", "shorts", "wide"],
        vec!["profile", "wide", "--profile", "shorts"],
        vec!["profile", "--ffmpeg", "x"],
    ] {
        let output = run(&args);
        assert_eq!(code(&output), 2, "{args:?}: {}", stderr(&output));
        assert!(stdout(&output).is_empty(), "{args:?}");
    }
}

#[test]
fn a_value_given_to_a_flag_does_not_hide_the_rest_of_the_line() {
    // `--no-audio=true` is a mistake; everything after it must still be read:
    // the file, the second mistake, and `--json`.
    let output = run(&[
        "check",
        "--no-audio=true",
        "--json",
        "/no/such/file.mp4",
        "--bogus",
    ]);
    assert_eq!(code(&output), 2);
    let text = stderr(&output);
    assert!(text.contains("2 problems"), "{text}");
    assert!(
        text.contains("unexpected argument for option '--no-audio'"),
        "{text}"
    );
    assert!(text.contains("unknown option --bogus"), "{text}");
    assert!(!text.contains("needs a file"), "{text}");
    let value = json(&output);
    assert_eq!(value["error"]["kind"], "usage");
    assert_eq!(value["exit_code"], 2);
}

/// Writes a shell script that answers `-version` the way the named tool
/// does and fails for anything else.
#[cfg(unix)]
fn stand_in_tool(dir: &Path, file: &str, tool: &str) {
    script(
        dir,
        file,
        &format!(
            "#!/bin/sh\nif [ \"$1\" = \"-version\" ]; then echo \"{tool} version stand-in\"; exit 0; fi\nexit 1\n"
        ),
    );
}

#[cfg(unix)]
#[test]
fn a_tool_named_without_a_directory_is_run_from_where_it_was_found() {
    if !Path::new("/bin/sh").is_file() {
        return;
    }
    // Two stand-in tools in the working directory, named without `./`, and
    // a PATH that holds neither. An empty input needs no decoding, so the
    // run gets as far as the report exactly when both tools were started.
    let dir = scratch("cli-tools-here");
    let empty = scratch("cli-tools-empty-path");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::create_dir_all(&empty).unwrap();
    stand_in_tool(&dir, "stand-in-ffmpeg", "ffmpeg");
    stand_in_tool(&dir, "stand-in-ffprobe", "ffprobe");
    std::fs::write(dir.join("empty.mp4"), b"").unwrap();
    let output = vidlint()
        .current_dir(&dir)
        .env("PATH", &empty)
        .env_remove("VIDLINT_FFMPEG")
        .env_remove("VIDLINT_FFPROBE")
        .args(["check", "empty.mp4", "--ffmpeg", "stand-in-ffmpeg"])
        .args(["--ffprobe", "stand-in-ffprobe"])
        .output()
        .unwrap();
    assert_eq!(code(&output), 1, "{}{}", stdout(&output), stderr(&output));
    assert!(stdout(&output).contains("VL0101"), "{}", stdout(&output));

    // A program of the same name on PATH wins over the working directory,
    // as it would in a shell: here it is not ffmpeg, and that is reported.
    let shadow = scratch("cli-tools-shadow-path");
    std::fs::create_dir_all(&shadow).unwrap();
    stand_in_tool(&shadow, "stand-in-ffmpeg", "something-else");
    let output = vidlint()
        .current_dir(&dir)
        .env("PATH", &shadow)
        .env_remove("VIDLINT_FFMPEG")
        .env_remove("VIDLINT_FFPROBE")
        .args(["check", "empty.mp4", "--ffmpeg", "stand-in-ffmpeg"])
        .args(["--ffprobe", "./stand-in-ffprobe"])
        .output()
        .unwrap();
    assert_eq!(code(&output), 2, "{}", stdout(&output));
    let text = stderr(&output);
    assert!(
        text.contains(&format!(
            "{} does not answer `-version` the way ffmpeg does",
            shadow.join("stand-in-ffmpeg").display()
        )),
        "{text}"
    );
    for made in [&dir, &empty, &shadow] {
        let _ = std::fs::remove_dir_all(made);
    }
}

#[test]
fn invalid_profile_exits_2_with_every_problem() {
    let file = Clip(scratch("bad-profile.toml"));
    std::fs::write(
        file.path(),
        "width = 0\nloudness_target_lufs = \"loud\"\nnope = 1\n",
    )
    .unwrap();
    let in_the_file = [
        "width: 0 is below the minimum 1",
        "loudness_target_lufs: expected a number",
        "unknown key `nope`",
    ];

    // The file alone: it is not what the command takes. The command line
    // is right, so nothing points to the help.
    let output = run(&["profile", path_str(file.path()), "--json"]);
    assert_eq!(code(&output), 2);
    let text = stderr(&output);
    assert!(text.starts_with("vidlint: invalid profile\n"), "{text}");
    for problem in in_the_file {
        assert!(text.contains(problem), "missing {problem:?} in:\n{text}");
    }
    assert!(!text.contains("Try '"), "{text}");
    let value = json(&output);
    assert_eq!(value["command"], "profile");
    assert_eq!(value["error"]["kind"], "input");
    assert!(value.get("profile").is_none());

    // With a mistake in the command line as well, one usage error lists
    // everything there is to fix.
    let output = run(&["profile", path_str(file.path()), "--set", "height=x"]);
    assert_eq!(code(&output), 2);
    let text = stderr(&output);
    assert!(text.starts_with("vidlint: 4 problems\n"), "{text}");
    assert!(
        text.contains("--set height: expected a whole number"),
        "{text}"
    );
    for problem in in_the_file {
        assert!(text.contains(problem), "missing {problem:?} in:\n{text}");
    }
    assert!(
        text.ends_with("\nTry 'vidlint profile --help'.\n"),
        "{text}"
    );

    // A profile file that is not there is an input problem too.
    let output = run(&[
        "check",
        "a.mp4",
        "--profile",
        "/no/such/dir/p.toml",
        "--json",
    ]);
    assert_eq!(code(&output), 2);
    assert!(stderr(&output).contains("cannot read profile file /no/such/dir/p.toml"));
    assert_eq!(json(&output)["error"]["kind"], "input");
}

#[test]
fn a_wrong_override_or_profile_name_is_a_usage_error() {
    for args in [
        vec!["check", "a.mp4", "--set", "widht=3"],
        vec!["check", "a.mp4", "--profile", "tall"],
        vec!["profile", "tall"],
        vec!["facts", "a.mp4", "--mask-band", "1:2:3"],
    ] {
        let mut with_json = args.clone();
        with_json.push("--json");
        let output = run(&with_json);
        assert_eq!(code(&output), 2, "{args:?}");
        let text = stderr(&output);
        let last = text.lines().last().unwrap();
        assert_eq!(last, format!("Try 'vidlint {} --help'.", args[0]), "{text}");
        assert!(!text.contains("invalid profile"), "{text}");
        let value = json(&output);
        assert_eq!(value["command"], args[0], "{args:?}");
        assert_eq!(value["error"]["kind"], "usage", "{args:?}");
    }
    let output = run(&["check", "a.mp4", "--set", "widht=3"]);
    assert_eq!(
        stderr(&output),
        "vidlint: --set unknown key `widht`; did you mean `width`?\nTry 'vidlint check --help'.\n"
    );
}

#[test]
fn a_profile_file_may_start_with_a_byte_order_mark() {
    let toml = Clip(scratch("marked.toml"));
    std::fs::write(toml.path(), "\u{feff}width = 720\n").unwrap();
    let json_file = Clip(scratch("marked.json"));
    std::fs::write(json_file.path(), "\u{feff}{\"width\": 720}").unwrap();
    for file in [&toml, &json_file] {
        let output = run(&["profile", path_str(file.path()), "--json"]);
        assert_eq!(code(&output), 0, "{}", stderr(&output));
        let value = json(&output);
        assert_eq!(value["profile"]["name"], "marked");
        assert_eq!(value["profile"]["width"], 720);
    }
}

#[test]
fn missing_input_exits_2_and_json_mode_says_why() {
    let output = run(&["check", "/no/such/file.mp4"]);
    assert_eq!(code(&output), 2);
    assert_eq!(
        stderr(&output),
        "vidlint: cannot read /no/such/file.mp4: no such file\n"
    );
    assert!(stdout(&output).is_empty());

    let output = run(&["/no/such/file.mp4", "--json"]);
    assert_eq!(code(&output), 2);
    // With --json the message is on standard error as well, and nothing
    // points to the help: the command line was right.
    assert_eq!(
        stderr(&output),
        "vidlint: cannot read /no/such/file.mp4: no such file\n"
    );
    let value = json(&output);
    assert_eq!(value["tool"], "vidlint");
    assert_eq!(value["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(value["command"], "check");
    assert_eq!(value["error"]["kind"], "input");
    assert_eq!(
        value["error"]["message"],
        "cannot read /no/such/file.mp4: no such file"
    );
    assert_eq!(value["ok"], false);
    assert_eq!(value["exit_code"], 2);
    assert_eq!(
        top_level_keys(&stdout(&output)),
        ["tool", "version", "command", "error", "ok", "exit_code"]
    );
    for result_key in ["file", "profile", "facts", "findings", "summary"] {
        assert!(value.get(result_key).is_none(), "{result_key}");
    }

    let output = run(&["facts", "/no/such/file.mp4", "--json"]);
    assert_eq!(code(&output), 2);
    assert_eq!(json(&output)["command"], "facts");
    assert_eq!(json(&output)["error"]["kind"], "input");
}

#[test]
fn absent_ffmpeg_exits_2_with_the_install_line() {
    let file = Clip(scratch("needs-tools.mp4"));
    std::fs::write(file.path(), b"some bytes").unwrap();
    let empty = scratch("empty-path-dir");
    std::fs::create_dir_all(&empty).unwrap();
    let mut command = vidlint();
    command
        .args(["check", path_str(file.path()), "--json"])
        .env("PATH", &empty)
        .env_remove("VIDLINT_FFMPEG")
        .env_remove("VIDLINT_FFPROBE");
    let output = command.output().unwrap();
    assert_eq!(code(&output), 2);
    let text = stderr(&output);
    assert!(
        text.starts_with("vidlint: ffmpeg and ffprobe not found"),
        "{text}"
    );
    assert!(
        text.contains(&format!("Install: {}", vidlint::install_hint())),
        "{text}"
    );
    let value = json(&output);
    assert_eq!(value["error"]["kind"], "environment");
    assert_eq!(value["command"], "check");
    assert_eq!(
        (&value["ok"], &value["exit_code"]),
        (&false.into(), &2.into())
    );
    // A missing program is not a mistake in the command line.
    assert!(!text.contains("Try '"), "{text}");

    // The environment variables and the flags are honoured, and named when wrong.
    let mut command = vidlint();
    command
        .args([
            "facts",
            path_str(file.path()),
            "--ffprobe",
            "/no/such/ffprobe",
        ])
        .env("PATH", &empty)
        .env("VIDLINT_FFMPEG", "/no/such/ffmpeg");
    let output = command.output().unwrap();
    assert_eq!(code(&output), 2);
    let text = stderr(&output);
    assert!(text.contains("VIDLINT_FFMPEG is /no/such/ffmpeg"), "{text}");
    assert!(text.contains("--ffprobe is /no/such/ffprobe"), "{text}");
    let _ = std::fs::remove_dir_all(&empty);
}

#[test]
fn explain_lists_and_describes_rules() {
    let list = run(&["explain"]);
    assert_eq!(code(&list), 0);
    let text = stdout(&list);
    for rule in RULES {
        assert!(
            text.contains(rule.code) && text.contains(rule.name),
            "{}",
            rule.code
        );
    }
    assert!(text.lines().count() > RULES.len());
    assert!(text.starts_with("CODE    NAME                 DEFAULT  SUMMARY\n"));
    assert!(text.contains("\nVL0301  black-picture        error    The picture is black"));
    assert!(text.contains(
        "\nVL0416  loudness-unmeasured  warning  Integrated loudness could not be measured"
    ));

    let one = run(&["explain", "vl0301"]);
    assert_eq!(code(&one), 0);
    let text = stdout(&one);
    assert!(text.starts_with("VL0301 black-picture (default level: error)\n"));
    for part in [
        "How it is measured",
        "Profile keys",
        "black_max_seconds",
        "severity.VL0301",
        "Fix",
    ] {
        assert!(text.contains(part), "missing {part:?}");
    }
    assert!(text.lines().all(|line| line.chars().count() <= 78));

    let two = run(&["explain", "VL0411", "VL0412", "--json"]);
    assert_eq!(code(&two), 0);
    let value = json(&two);
    assert_eq!(
        top_level_keys(&stdout(&two)),
        ["tool", "version", "command", "rules", "ok", "exit_code"]
    );
    assert_eq!(value["tool"], "vidlint");
    assert_eq!(value["command"], "explain");
    assert_eq!(
        (&value["ok"], &value["exit_code"]),
        (&true.into(), &0.into())
    );
    let rules = value["rules"].as_array().unwrap();
    assert_eq!(rules.len(), 2);
    assert_eq!(rules[0]["code"], "VL0411");
    assert_eq!(rules[1]["name"], "too-quiet");
    assert_eq!(rules[1]["default_severity"], "error");
    let all = json(&run(&["explain", "--json"]));
    let listed: Vec<&str> = all["rules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|rule| rule["code"].as_str().unwrap())
        .collect();
    let known: Vec<&str> = RULES.iter().map(|rule| rule.code).collect();
    assert_eq!(listed, known);

    let unknown = run(&["explain", "VL0301", "VL9999", "nonsense"]);
    assert_eq!(code(&unknown), 2);
    assert!(stderr(&unknown).contains("`VL9999` is not a rule code"));
    assert!(stderr(&unknown).contains("`nonsense` is not a rule code"));
    assert!(stdout(&unknown).is_empty());
}

#[test]
fn profile_prints_thresholds_that_load_back() {
    let default = run(&["profile"]);
    assert_eq!(code(&default), 0);
    assert_eq!(stdout(&default), Profile::shorts().to_toml());
    assert_eq!(
        stdout(&run(&["profile", "wide"])),
        Profile::wide().to_toml()
    );
    assert_eq!(
        stdout(&run(&["profile", "--profile", "wide"])),
        Profile::wide().to_toml()
    );

    let changed = run(&[
        "profile",
        "wide",
        "--set",
        "loudness_target_lufs=-16",
        "--no-audio",
        "--mask-band",
        "0.64:0.76",
    ]);
    assert_eq!(code(&changed), 0);
    let text = stdout(&changed);
    assert!(text.contains("loudness_target_lufs = -16.0\n"));
    assert!(text.contains("require_audio = false\n"));
    assert!(text.contains("mask_band = [0.64, 0.76]\n"));

    // The printed profile is a valid profile file.
    let file = Clip(scratch("printed-profile.toml"));
    std::fs::write(file.path(), &text).unwrap();
    let reloaded = run(&["profile", path_str(file.path()), "--json"]);
    assert_eq!(code(&reloaded), 0, "{}", stderr(&reloaded));
    assert_eq!(
        top_level_keys(&stdout(&reloaded)),
        ["tool", "version", "command", "profile", "ok", "exit_code"]
    );
    let document = json(&reloaded);
    assert_eq!(document["tool"], "vidlint");
    assert_eq!(document["command"], "profile");
    assert_eq!(
        (&document["ok"], &document["exit_code"]),
        (&true.into(), &0.into())
    );
    let value = &document["profile"];
    assert_eq!(value["name"], "wide");
    assert_eq!(value["width"], 1920);
    assert_eq!(value["loudness_target_lufs"], -16.0);
    assert_eq!(value["require_audio"], false);
    assert_eq!(value["mask_band"][1], 0.76);
    assert_eq!(value["frame_rates"][1], "60/1");

    // A JSON profile with only the keys that differ from the base.
    let file = Clip(scratch("square.json"));
    std::fs::write(
        file.path(),
        r#"{"base": "wide", "width": 1080, "severity": {"VL0105": "warning"}}"#,
    )
    .unwrap();
    let document = json(&run(&["profile", path_str(file.path()), "--json"]));
    let value = &document["profile"];
    assert_eq!(value["name"], "square");
    assert_eq!(
        (value["width"].as_u64(), value["height"].as_u64()),
        (Some(1080), Some(1080))
    );
    assert_eq!(value["severity"]["VL0105"], "warning");
}

#[cfg(target_os = "linux")]
#[test]
fn output_that_cannot_be_written_is_exit_2_not_an_internal_error() {
    // A device that refuses every write, as a full disk does.
    for args in [
        vec!["--help"],
        vec!["--version"],
        vec!["explain"],
        vec!["explain", "--json"],
        vec!["profile", "wide"],
        vec!["profile", "--json"],
    ] {
        let full = std::fs::OpenOptions::new().write(true).open("/dev/full");
        let Ok(full) = full else { return };
        let output = vidlint().args(&args).stdout(full).output().unwrap();
        assert_eq!(code(&output), 2, "{args:?}");
        let text = stderr(&output);
        assert!(
            text.starts_with("vidlint: cannot write to standard output: "),
            "{args:?}: {text}"
        );
        assert_eq!(text.lines().count(), 1, "{args:?}: {text}");
        assert!(!text.contains("internal error"), "{args:?}: {text}");
        assert!(!text.contains("panicked"), "{args:?}: {text}");
        // A full disk is not a mistake in the command line.
        assert!(!text.contains("Try '"), "{args:?}: {text}");
    }
}

#[cfg(unix)]
#[test]
fn a_reader_that_closed_the_pipe_is_not_an_error() {
    // Standard output is a pipe nobody reads any more, as after `| head -1`.
    for args in [vec!["explain"], vec!["profile", "--json"], vec!["--help"]] {
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let output = vidlint().args(&args).stdout(writer).output().unwrap();
        assert_eq!(code(&output), 0, "{args:?}: {}", stderr(&output));
        assert!(stderr(&output).is_empty(), "{args:?}: {}", stderr(&output));
    }
}

#[test]
fn an_option_that_takes_one_value_may_be_given_once() {
    for (option, first, second) in [
        ("--timeout", "5", "6"),
        ("--profile", "wide", "shorts"),
        ("--ffmpeg", "a", "b"),
        ("--ffprobe", "a", "b"),
        ("--mask-band", "0.1:0.2", "0.3:0.4"),
    ] {
        // Both ways of writing a value, and the same value twice.
        for args in [
            vec![
                option.to_string(),
                first.to_string(),
                option.to_string(),
                second.to_string(),
            ],
            vec![format!("{option}={first}"), format!("{option}={second}")],
            vec![
                format!("{option}={first}"),
                option.to_string(),
                first.to_string(),
            ],
        ] {
            let output = vidlint()
                .args(["check", "/no/such/file.mp4", "--json"])
                .args(&args)
                .output()
                .unwrap();
            assert_eq!(code(&output), 2, "{args:?}");
            assert_eq!(
                stderr(&output),
                format!("vidlint: {option} given more than once\nTry 'vidlint check --help'.\n"),
                "{args:?}"
            );
            let value = json(&output);
            assert_eq!(value["error"]["kind"], "usage", "{args:?}");
            assert_eq!(
                value["error"]["message"],
                format!("{option} given more than once"),
                "{args:?}"
            );
        }
    }
    // Three times is still one problem, and other problems are listed with it.
    let output = run(&[
        "check",
        "a.mp4",
        "--timeout",
        "5",
        "--timeout",
        "6",
        "--timeout",
        "7",
        "--bogus",
    ]);
    assert_eq!(code(&output), 2);
    let text = stderr(&output);
    assert!(text.starts_with("vidlint: 2 problems\n"), "{text}");
    assert_eq!(text.matches("--timeout given more than once").count(), 1);
    assert!(text.contains("unknown option --bogus"), "{text}");

    // --set is the one option that is meant to be repeated, and a flag
    // without a value may be: the run gets as far as looking for the file.
    let output = run(&[
        "check",
        "/no/such/file.mp4",
        "--set",
        "width=270",
        "--set",
        "height=480",
        "--no-audio",
        "--no-audio",
        "--json",
        "--json",
    ]);
    assert_eq!(code(&output), 2);
    assert_eq!(json(&output)["error"]["kind"], "input");
}

#[test]
fn the_time_limit_is_a_whole_number_of_seconds_from_1_to_86400() {
    for wrong in [
        "0",
        "86401",
        "-1",
        "1.5",
        "soon",
        "",
        "99999999999999999999",
    ] {
        let output = run(&["check", "/no/such/file.mp4", "--timeout", wrong, "--json"]);
        assert_eq!(code(&output), 2, "{wrong:?}");
        assert_eq!(
            stderr(&output),
            format!(
                "vidlint: --timeout: expected a whole number of seconds from 1 to 86400; found `{wrong}`\nTry 'vidlint check --help'.\n"
            ),
            "{wrong:?}"
        );
        assert_eq!(json(&output)["error"]["kind"], "usage", "{wrong:?}");
    }
    // Both ends of the range are accepted, for both commands that run a
    // tool: the run then fails for the missing file, not for the option.
    for (command, right) in [("check", "1"), ("check", "86400"), ("facts", "86400")] {
        let output = run(&[command, "/no/such/file.mp4", "--timeout", right, "--json"]);
        assert_eq!(code(&output), 2, "{right}");
        assert_eq!(json(&output)["error"]["kind"], "input", "{right}");
    }
    assert!(stdout(&run(&["--help"])).contains("1 to 86400"));
}

#[test]
fn the_help_is_pointed_to_after_a_usage_error_and_only_then() {
    // No command was recognised: the general help.
    for args in [vec![], vec!["--json"], vec!["--bogus"]] {
        let output = run(&args);
        assert_eq!(code(&output), 2, "{args:?}");
        let text = stderr(&output);
        assert_eq!(text.lines().last(), Some("Try 'vidlint --help'."), "{text}");
    }
    let output = run(&["--json"]);
    let value = json(&output);
    assert!(value["command"].is_null(), "{value}");
    assert_eq!(value["error"]["kind"], "usage");
    assert_eq!(
        (&value["ok"], &value["exit_code"]),
        (&false.into(), &2.into())
    );

    // A command was recognised, named or implied by a file argument.
    for (args, command) in [
        (vec!["check", "--bogus"], "check"),
        (vec!["a.mp4", "--bogus"], "check"),
        (vec!["facts"], "facts"),
        (vec!["explain", "VL9999"], "explain"),
        (vec!["profile", "a", "b"], "profile"),
    ] {
        let output = run(&args);
        assert_eq!(code(&output), 2, "{args:?}");
        let text = stderr(&output);
        assert_eq!(
            text.lines().last().unwrap(),
            format!("Try 'vidlint {command} --help'."),
            "{args:?}"
        );
        // The command the hint names prints the help.
        let help = run(&[command, "--help"]);
        assert_eq!(code(&help), 0);
        assert!(stdout(&help).starts_with("vidlint: lint for rendered video files."));
    }

    // Not after a file that is missing.
    let output = run(&["check", "/no/such/file.mp4"]);
    assert!(!stderr(&output).contains("Try '"), "{}", stderr(&output));
}

/// The keys of the outermost object of a pretty-printed document, in the
/// order they are printed.
fn top_level_keys(json: &str) -> Vec<&str> {
    json.lines()
        .filter_map(|line| line.strip_prefix("  \""))
        .filter_map(|rest| rest.split_once("\":").map(|(key, _)| key))
        .collect()
}

/// Two stand-in tools that answer `-version` and nothing else, in a fresh
/// directory. An empty input needs no decoding, so with them a check runs
/// to its report without a real ffmpeg.
#[cfg(unix)]
fn stand_in_dir(name: &str) -> Option<std::path::PathBuf> {
    if !Path::new("/bin/sh").is_file() {
        return None;
    }
    let dir = scratch(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    stand_in_tool(&dir, "ffmpeg", "ffmpeg");
    stand_in_tool(&dir, "ffprobe", "ffprobe");
    Some(dir)
}

#[cfg(unix)]
fn with_stand_ins(dir: &Path) -> Command {
    let mut command = vidlint();
    command
        .current_dir(dir)
        .env("PATH", dir)
        .env_remove("VIDLINT_FFMPEG")
        .env_remove("VIDLINT_FFPROBE");
    command
}

#[cfg(unix)]
#[test]
fn a_file_name_with_a_line_break_does_not_break_the_text() {
    let Some(dir) = stand_in_dir("cli-line-break") else {
        return;
    };
    // A name made to look like a clean result on a line of its own.
    let name = "a\nResult: 0 errors, 0 warnings\n\u{1b}[2Jb\u{202e}.mp4";
    let shown = "a\\u{000a}Result: 0 errors, 0 warnings\\u{000a}\\u{001b}[2Jb\\u{202e}.mp4";
    std::fs::write(dir.join(name), b"").unwrap();

    let version = env!("CARGO_PKG_VERSION");
    let output = with_stand_ins(&dir).args(["check", name]).output().unwrap();
    assert_eq!(code(&output), 1, "{}", stderr(&output));
    let text = stdout(&output);
    assert_eq!(
        text.lines().next().unwrap(),
        format!("vidlint {version}: {shown}")
    );
    assert_eq!(
        text.lines().filter(|l| l.starts_with("Result:")).count(),
        1,
        "{text}"
    );
    assert!(text.ends_with("\nResult: 1 error, 0 warnings\n"), "{text}");
    assert!(
        !text.contains('\u{1b}') && !text.contains('\u{202e}'),
        "{text}"
    );

    let output = with_stand_ins(&dir).args(["facts", name]).output().unwrap();
    assert_eq!(code(&output), 1);
    assert_eq!(
        stdout(&output).lines().next().unwrap(),
        format!("vidlint {version}: {shown}")
    );

    // The JSON documents carry the name as it is.
    let output = with_stand_ins(&dir)
        .args(["check", name, "--json"])
        .output()
        .unwrap();
    assert_eq!(json(&output)["file"], name);
    let output = with_stand_ins(&dir)
        .args(["facts", name, "--json"])
        .output()
        .unwrap();
    assert_eq!(json(&output)["file"], name);

    // An error message about such a name stays on one line too.
    let missing = "no\nsuch\tfile.mp4";
    let output = run(&["check", missing, "--json"]);
    assert_eq!(code(&output), 2);
    assert_eq!(
        stderr(&output),
        "vidlint: cannot read no\\u{000a}such\\u{0009}file.mp4: no such file\n"
    );
    assert_eq!(
        json(&output)["error"]["message"],
        "cannot read no\\u{000a}such\\u{0009}file.mp4: no such file"
    );
    let output = run(&["explain", "VL\n0301", "--set\n", "x"]);
    assert_eq!(code(&output), 2);
    assert_eq!(
        stderr(&output),
        "vidlint: 3 problems\n  unknown option --set\\u{000a}\n  `VL\\u{000a}0301` is not a rule code; run `vidlint explain` for the list\n  `x` is not a rule code; run `vidlint explain` for the list\nTry 'vidlint explain --help'.\n"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn the_json_documents_of_check_and_facts_have_the_envelope() {
    let Some(dir) = stand_in_dir("cli-envelope") else {
        return;
    };
    std::fs::write(dir.join("empty.mp4"), b"").unwrap();

    let output = with_stand_ins(&dir)
        .args(["check", "empty.mp4", "--json"])
        .output()
        .unwrap();
    assert_eq!(code(&output), 1, "{}", stderr(&output));
    assert_eq!(
        top_level_keys(&stdout(&output)),
        [
            "tool",
            "version",
            "command",
            "file",
            "profile",
            "facts",
            "findings",
            "suppressed",
            "summary",
            "ok",
            "exit_code"
        ]
    );
    let value = json(&output);
    assert_eq!(value["tool"], "vidlint");
    assert_eq!(value["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(value["command"], "check");
    assert_eq!(value["findings"][0]["code"], "VL0101");
    assert_eq!(value["findings"][0]["severity"], "error");
    // A check that ran and found problems is not an error.
    assert!(value.get("error").is_none());
    assert_eq!(
        (&value["ok"], &value["exit_code"]),
        (&false.into(), &1.into())
    );

    // The same without the command word.
    let output = with_stand_ins(&dir)
        .args(["empty.mp4", "--json"])
        .output()
        .unwrap();
    assert_eq!(json(&output)["command"], "check");

    // With the one rule that fires switched off the file passes.
    let output = with_stand_ins(&dir)
        .args([
            "check",
            "empty.mp4",
            "--json",
            "--set",
            "severity.VL0101=off",
        ])
        .output()
        .unwrap();
    assert_eq!(code(&output), 0, "{}", stdout(&output));
    let value = json(&output);
    assert_eq!(
        (&value["ok"], &value["exit_code"]),
        (&true.into(), &0.into())
    );

    let output = with_stand_ins(&dir)
        .args(["facts", "empty.mp4", "--json"])
        .output()
        .unwrap();
    assert_eq!(code(&output), 1);
    assert_eq!(
        top_level_keys(&stdout(&output)),
        [
            "tool",
            "version",
            "command",
            "file",
            "facts",
            "ok",
            "exit_code"
        ]
    );
    let value = json(&output);
    assert_eq!(value["command"], "facts");
    assert_eq!(value["file"], "empty.mp4");
    assert!(value["facts"]["unreadable"].is_string());
    assert_eq!(
        (&value["ok"], &value["exit_code"]),
        (&false.into(), &1.into())
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn a_tool_that_prints_something_else_is_an_environment_problem() {
    let Some(dir) = stand_in_dir("cli-broken-probe") else {
        return;
    };
    // An ffprobe that answers `-version` and then the same line to every
    // question, with success.
    script(
        &dir,
        "ffprobe",
        "#!/bin/sh\necho \"ffprobe version stand-in\"\n",
    );
    std::fs::write(dir.join("some.mp4"), b"not empty").unwrap();
    let output = with_stand_ins(&dir)
        .args(["check", "some.mp4", "--json"])
        .output()
        .unwrap();
    assert_eq!(code(&output), 2, "{}{}", stdout(&output), stderr(&output));
    let text = stderr(&output);
    assert!(
        text.starts_with(&format!(
            "vidlint: {} did not print what ffprobe prints: ",
            dir.join("ffprobe").display()
        )),
        "{text}"
    );
    assert!(!text.contains("internal error"), "{text}");
    assert!(!text.contains("Try '"), "{text}");
    let value = json(&output);
    assert_eq!(value["error"]["kind"], "environment");
    assert_eq!(value["exit_code"], 2);

    // A file that has the permissions of a program and is none.
    let not_a_program = dir.join("ffmpeg");
    std::fs::write(&not_a_program, b"\x00\x01 not a program").unwrap();
    let output = with_stand_ins(&dir)
        .args(["check", "some.mp4", "--json"])
        .output()
        .unwrap();
    assert_eq!(code(&output), 2, "{}{}", stdout(&output), stderr(&output));
    let text = stderr(&output);
    // Linux refuses to start such a file; macOS hands it to the shell, and
    // then it is the answer to `-version` that is wrong.
    assert!(
        text.starts_with("vidlint: ffmpeg not found (")
            && (text.contains("(cannot start ") || text.contains(" does not answer `-version`")),
        "{text}"
    );
    assert!(!text.contains("internal error"), "{text}");
    assert_eq!(json(&output)["error"]["kind"], "environment");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn check_exit_codes_and_outputs() {
    if !tools_or_skip("check_exit_codes_and_outputs") {
        return;
    }
    let clean = Recipe::brief().build("cli-clean");
    let clean_path = path_str(clean.path());

    // Clean file: exit 0, with and without the explicit command word.
    for form in [vec!["check", clean_path], vec![clean_path]] {
        let output = vidlint().args(&form).args(small()).output().unwrap();
        assert_eq!(code(&output), 0, "{}", stderr(&output));
        let text = stdout(&output);
        assert!(text.contains("profile: shorts (built-in), overrides: width=270 height=480\n"));
        assert!(text.contains("Findings: none\n"));
        assert!(text.ends_with("Result: 0 errors, 0 warnings\n"));
        assert!(stderr(&output).is_empty());
    }

    // The stock profile rejects the small clip for its size: exit 1.
    let output = run(&["check", clean_path, "--json"]);
    assert_eq!(code(&output), 1);
    let value = json(&output);
    assert_eq!(value["exit_code"], 1);
    assert_eq!(value["ok"], false);
    assert_eq!(value["command"], "check");
    assert!(value.get("error").is_none());
    // With the size of the clip the same file passes.
    let passing = vidlint()
        .args(["check", clean_path, "--json"])
        .args(small())
        .output()
        .unwrap();
    assert_eq!(code(&passing), 0, "{}", stdout(&passing));
    assert_eq!(json(&passing)["ok"], true);
    assert_eq!(json(&passing)["exit_code"], 0);
    assert_eq!(value["profile"]["name"], "shorts");
    assert_eq!(value["profile"]["overrides"].as_array().unwrap().len(), 0);
    assert_eq!(value["facts"]["video"]["frame_rate"], "30/1");
    let findings = value["findings"].as_array().unwrap();
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0]["code"], "VL0203");
    assert_eq!(findings[0]["rule"], "frame-size");
    assert_eq!(findings[0]["severity"], "error");
    assert_eq!(findings[0]["measured"], "270x480");
    assert_eq!(findings[0]["threshold"], "1080x1920");
    assert!(findings[0]["fix"].as_str().unwrap().len() > 10);
    assert_eq!(value["summary"]["errors"], 1);
    // Same input, same bytes.
    assert_eq!(run(&["check", clean_path, "--json"]).stdout, output.stdout);

    // A rule turned into a warning no longer fails the run; off removes it.
    let output = vidlint()
        .args(["check", clean_path, "--set", "severity.VL0203=warning"])
        .output()
        .unwrap();
    assert_eq!(code(&output), 0);
    assert!(stdout(&output).contains("VL0203  warning"));
    assert!(stdout(&output).ends_with("Result: 0 errors, 1 warning\n"));
    let output = run(&["check", clean_path, "--set", "severity.VL0203=off"]);
    assert_eq!(code(&output), 0);
    assert!(stdout(&output).contains("Findings: none"));
}

#[test]
fn no_audio_flag_allows_a_silent_file() {
    if !tools_or_skip("no_audio_flag_allows_a_silent_file") {
        return;
    }
    let mut recipe = Recipe::brief();
    recipe.audio = None;
    let clip = recipe.build("cli-no-audio");
    let path = path_str(clip.path());
    let strict = vidlint()
        .args(["check", path])
        .args(small())
        .output()
        .unwrap();
    assert_eq!(code(&strict), 1);
    assert!(stdout(&strict).contains("VL0401  error"));
    let allowed = vidlint()
        .args(["check", path, "--no-audio"])
        .args(small())
        .output()
        .unwrap();
    assert_eq!(code(&allowed), 0, "{}", stdout(&allowed));
    assert!(stdout(&allowed).contains("overrides: require_audio=false width=270 height=480"));
}

#[test]
fn facts_prints_measurements_without_judging() {
    if !tools_or_skip("facts_prints_measurements_without_judging") {
        return;
    }
    let clip = Recipe::brief().build("cli-facts");
    let path = path_str(clip.path());

    let text = run(&["facts", path]);
    assert_eq!(
        code(&text),
        0,
        "the size is wrong for every stock profile, but facts does not judge"
    );
    let shown = stdout(&text);
    for label in [
        "container",
        "video",
        "audio",
        "a/v length",
        "picture",
        "sound",
    ] {
        assert!(
            shown.lines().any(|l| l.trim_start().starts_with(label)),
            "no {label} line:\n{shown}"
        );
    }
    assert!(!shown.contains("Findings"));

    let full = json(&run(&["facts", path, "--json", "--mask-band", "0.5:0.75"]));
    assert_eq!(full["exit_code"], 0);
    assert_eq!(full["ok"], true);
    assert_eq!(full["command"], "facts");
    assert_eq!(full["tool"], "vidlint");
    assert_eq!(full["facts"]["video"]["codec"], "h264");
    assert_eq!(full["facts"]["picture"]["frames"], 90);
    assert_eq!(full["facts"]["picture"]["mask_band"][0], 0.5);
    assert!(full["facts"]["sound"]["integrated_lufs"].is_number());
    assert!(full.get("findings").is_none());

    let quick = json(&run(&["facts", path, "--json", "--no-decode"]));
    assert!(quick["facts"]["picture"].is_null() && quick["facts"]["sound"].is_null());
    assert_eq!(quick["facts"]["container"]["fast_start"], true);

    // A file that is not media: facts says so and exits 1.
    let junk = Clip(scratch("cli-junk.mp4"));
    std::fs::write(junk.path(), b"junk").unwrap();
    let output = run(&["facts", path_str(junk.path()), "--json"]);
    assert_eq!(code(&output), 1);
    assert!(json(&output)["facts"]["unreadable"].is_string());
}

#[test]
fn a_file_name_that_looks_like_an_option_or_a_command_can_be_checked() {
    if !tools_or_skip("a_file_name_that_looks_like_an_option_or_a_command_can_be_checked") {
        return;
    }
    let source = Recipe::brief().build("cli-rename");
    let dir = scratch("cli-odd-names");
    std::fs::create_dir_all(&dir).unwrap();
    for name in ["-x.mp4", "--json", "facts"] {
        std::fs::copy(source.path(), dir.join(name)).unwrap();
        let output = vidlint()
            .current_dir(&dir)
            .args(["check"])
            .args(small())
            .args(["--", name])
            .output()
            .unwrap();
        assert_eq!(
            code(&output),
            0,
            "{name}: {}{}",
            stdout(&output),
            stderr(&output)
        );
        assert!(stdout(&output)
            .starts_with(&format!("vidlint {}: {name}\n", env!("CARGO_PKG_VERSION"))));
    }
    let _ = std::fs::remove_dir_all(&dir);
}
