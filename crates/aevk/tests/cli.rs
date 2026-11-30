//! The command line: help, version, usage errors, exit codes, and `doctor`.

mod common;

use common::*;

#[test]
fn help_only_prints_help() {
    let dir = scratch("help");
    let plain = run(aevk().arg("--help"));
    assert_eq!(code(&plain), 0);
    assert!(stdout(&plain).starts_with("aevk: the command of the AI Explanation Video Kit\n"));
    assert!(stdout(&plain).contains("Exit codes:"));
    assert!(stderr(&plain).is_empty());
    // Help wins over everything else on the line, valid or not, and nothing else happens.
    let out = dir.join("never.mp4");
    for args in [
        vec!["-h"],
        vec!["help"],
        vec!["demo", "--help"],
        vec!["doctor", "-h"],
        vec![
            "demo",
            "--out",
            path_str(&out),
            "--width",
            "64",
            "--height",
            "64",
            "--help",
        ],
        vec!["demo", "--bogus", "--width", "7", "--help"],
        vec!["--version", "--help"],
        vec!["nonsense", "--help"],
        // inside a group of short options too
        vec!["demo", "-hV"],
        vec!["-Vh", "--bogus"],
    ] {
        let output = run(aevk().args(&args).current_dir(&dir));
        assert_eq!(code(&output), 0, "{args:?}");
        assert_eq!(stdout(&output), stdout(&plain), "{args:?}");
        assert!(stderr(&output).is_empty(), "{args:?}");
    }
    assert!(listing(&dir).is_empty(), "help must not write anything");
    // no option line has lost its indent, and the short form of --out is listed
    let text = stdout(&plain);
    assert!(!text.lines().any(|line| line.starts_with('-')), "{text}");
    assert!(text.contains("\n  -o, --out <FILE> "), "{text}");
    assert!(text.contains("\n  --licences "), "{text}");
}

#[test]
fn the_help_command_prints_text_and_a_mistake_beside_it_is_a_usage_error() {
    // `aevk help` prints what `--help` prints: plain text, with --json too
    let plain = stdout(&run(aevk().arg("--help")));
    for args in [vec!["help"], vec!["help", "--json"], vec!["--json", "help"]] {
        let output = run(aevk().args(&args));
        assert_eq!(code(&output), 0, "{args:?}");
        assert_eq!(stdout(&output), plain, "{args:?}");
        assert!(stderr(&output).is_empty(), "{args:?}");
    }
    // Unlike `--help` it is a command, so a mistake on its line is reported, and the document
    // names the command.
    let output = run(aevk().args(["help", "--bogus", "--json"]));
    assert_eq!(code(&output), 2);
    let document = json(&output);
    assert_eq!(document["command"], "help");
    assert_eq!(document["error"]["kind"], "usage");
    assert_eq!(document["error"]["message"], "unknown option --bogus");
    assert_eq!(document.as_object().unwrap().len(), 4, "{document:#}");
    assert_eq!(
        stderr(&output),
        "aevk: unknown option --bogus\nTry 'aevk --help'.\n"
    );
}

#[test]
fn licences_prints_the_licence_of_the_built_in_fonts() {
    let dir = scratch("licences");
    let plain = run(aevk().arg("--licences").current_dir(&dir));
    assert_eq!(code(&plain), 0);
    assert!(stderr(&plain).is_empty());
    let text = stdout(&plain);
    let introduction = "The aevk program contains the fonts Poppins SemiBold and Poppins ExtraBold,\nwhich are distributed under the SIL Open Font License 1.1:\n\n";
    assert!(text.starts_with(introduction), "{text}");
    // the text is the renderer crate's, whole
    assert_eq!(&text[introduction.len()..], flatshade::BUNDLED_FONT_LICENCE);
    assert!(text.contains("SIL OPEN FONT LICENSE Version 1.1"), "{text}");
    assert!(text.contains("The Poppins Project Authors"), "{text}");
    assert!(text.ends_with('\n'));
    // like --version it is answered wherever it stands, and nothing else happens
    for args in [
        vec!["demo", "--licences"],
        vec!["doctor", "--json", "--licences"],
        vec!["--licences", "--bogus", "nonsense"],
        vec!["--licences=now"],
        // even where an option would have taken it for its value
        vec!["demo", "--out", "--licences"],
    ] {
        let output = run(aevk().args(&args).current_dir(&dir));
        assert_eq!(code(&output), 0, "{args:?}");
        assert_eq!(stdout(&output), text, "{args:?}");
    }
    // help and the version come first
    let output = run(aevk().args(["--licences", "--version"]));
    assert_eq!(
        stdout(&output),
        format!("aevk {}\n", env!("CARGO_PKG_VERSION"))
    );
    let output = run(aevk().args(["--licences", "--help"]));
    assert!(stdout(&output).starts_with("aevk: the command of"));
    // after `--` it is not an option
    let output = run(aevk().args(["demo", "--", "--licences"]));
    assert_eq!(code(&output), 2);
    assert!(listing(&dir).is_empty());
}

#[test]
fn version_prints_the_version() {
    for flag in ["--version", "-V"] {
        let output = run(aevk().args(["demo", flag]));
        assert_eq!(code(&output), 0);
        assert_eq!(
            stdout(&output),
            format!("aevk {}\n", env!("CARGO_PKG_VERSION"))
        );
        assert!(stderr(&output).is_empty());
    }
    // In a group of short options the version wins over a mistake beside it, as it does
    // everywhere on the line; on its own the mistake is reported.
    let output = run(aevk().args(["demo", "-xV"]));
    assert_eq!(code(&output), 0);
    assert_eq!(
        stdout(&output),
        format!("aevk {}\n", env!("CARGO_PKG_VERSION"))
    );
    let output = run(aevk().args(["demo", "-x"]));
    assert_eq!(code(&output), 2);
    assert_eq!(
        stderr(&output),
        "aevk: unknown option -x\nTry 'aevk demo --help'.\n"
    );
}

#[test]
fn a_missing_or_unknown_command_is_a_usage_error() {
    let none = run(&mut aevk());
    assert_eq!(code(&none), 2);
    assert!(stdout(&none).is_empty());
    assert_eq!(
        stderr(&none),
        "aevk: no command given: expected doctor, demo or help\nTry 'aevk --help'.\n"
    );
    let unknown = run(aevk().arg("render"));
    assert_eq!(code(&unknown), 2);
    assert_eq!(
        stderr(&unknown),
        "aevk: unknown command \"render\": expected doctor, demo or help\nTry 'aevk --help'.\n"
    );
    // with a command, the last line names it
    let extra = run(aevk().args(["doctor", "now"]));
    assert_eq!(code(&extra), 2);
    assert_eq!(
        stderr(&extra),
        "aevk: unexpected argument \"now\"\nTry 'aevk doctor --help'.\n"
    );
    // a value that could break the line or steer the terminal is written out
    let odd = run(aevk().arg("de\u{1b}[2Jmo"));
    assert_eq!(code(&odd), 2);
    assert_eq!(
        stderr(&odd),
        "aevk: unknown command \"de\\u{001b}[2Jmo\": expected doctor, demo or help\nTry 'aevk --help'.\n"
    );
}

#[test]
fn every_usage_problem_is_reported_in_one_run() {
    let dir = scratch("usage");
    let output = run(aevk()
        .args([
            "demo",
            "--width",
            "271",
            "--height",
            "8",
            "--fps",
            "29.97",
            "--threads",
            "0",
            "--timeout",
            "soon",
            "--bogus",
            "--out",
            "clip.mkv",
            "--fps",
            "30",
        ])
        .current_dir(&dir));
    assert_eq!(code(&output), 2);
    assert!(stdout(&output).is_empty());
    let text = stderr(&output);
    for expected in [
        "aevk: 8 problems\n",
        "--width \"271\": expected an even number of pixels from 16 to 4096\n",
        "--height \"8\": expected an even number of pixels from 16 to 4096\n",
        "--fps \"29.97\": expected a whole number or a fraction such as 30000/1001 (no part above 1001000), from 1 to 240 frames a second\n",
        "--threads \"0\": expected a number from 1 to 256\n",
        "--timeout \"soon\": expected a number of seconds from 1 to 86400\n",
        "unknown option --bogus\n",
        "--fps given more than once\n",
        "--out clip.mkv: the demo is an MP4 file; give a name that ends in .mp4\n",
    ] {
        assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
    }
    assert!(text.ends_with("Try 'aevk demo --help'.\n"));
    assert!(listing(&dir).is_empty());

    // a fraction ffmpeg would round is refused, not rounded
    let output = run(aevk()
        .args(["demo", "--fps", "2000003/1000001"])
        .current_dir(&dir));
    assert_eq!(code(&output), 2);
    assert_eq!(
        stderr(&output),
        "aevk: --fps \"2000003/1000001\": expected a whole number or a fraction such as 30000/1001 (no part above 1001000), from 1 to 240 frames a second\nTry 'aevk demo --help'.\n"
    );
    assert!(listing(&dir).is_empty());

    // options of the demo do not apply to the doctor
    let output = run(aevk().args(["doctor", "--out", "x.mp4", "--fps", "30"]));
    assert_eq!(code(&output), 2);
    assert!(stderr(&output).contains("--out does not apply to `aevk doctor`"));
    assert!(stderr(&output).contains("--fps does not apply to `aevk doctor`"));
    assert!(stderr(&output).ends_with("Try 'aevk doctor --help'.\n"));

    // every option that takes a value may be given once; the short form of --out counts
    for (option, value) in [
        ("--out", "a.mp4"),
        ("--width", "64"),
        ("--height", "64"),
        ("--fps", "30"),
        ("--threads", "2"),
        ("--ffmpeg", "ffmpeg"),
        ("--ffprobe", "ffprobe"),
        ("--timeout", "5"),
    ] {
        let output = run(aevk()
            .args(["demo", option, value, option, value])
            .current_dir(&dir));
        assert_eq!(code(&output), 2, "{option}");
        assert_eq!(
            stderr(&output),
            format!("aevk: {option} given more than once\nTry 'aevk demo --help'.\n")
        );
    }
    assert!(listing(&dir).is_empty());

    // an option without its value, and an empty one
    let output = run(aevk().args(["demo", "--ffmpeg", "", "--out"]));
    assert_eq!(code(&output), 2);
    let text = stderr(&output);
    assert!(
        text.contains("--ffmpeg: expected a path, found an empty value"),
        "{text}"
    );
    assert!(
        text.contains("missing argument for option '--out'"),
        "{text}"
    );
}

#[test]
fn a_usage_error_with_json_is_one_document_and_the_same_message() {
    let output = run(aevk().args(["demo", "--json", "--width", "3"]));
    assert_eq!(code(&output), 2);
    let document = json(&output);
    assert_eq!(document["command"], "demo");
    assert_eq!(document["ok"], false);
    assert_eq!(document["exit_code"], 2);
    assert_eq!(document["error"]["kind"], "usage");
    let message = document["error"]["message"].as_str().unwrap();
    assert_eq!(
        message,
        "--width \"3\": expected an even number of pixels from 16 to 4096"
    );
    // the message on standard error as well, and after it where the help is
    assert_eq!(
        stderr(&output),
        format!("aevk: {message}\nTry 'aevk demo --help'.\n")
    );
    // the error and the three keys every document has, and nothing else
    assert_eq!(document.as_object().unwrap().len(), 4, "{document:#}");

    let output = run(aevk().args(["--json"]));
    assert_eq!(code(&output), 2);
    assert!(json(&output)["command"].is_null());
    assert_eq!(json(&output)["error"]["kind"], "usage");
    let output = run(aevk().args(["render", "--json"]));
    assert_eq!(code(&output), 2);
    assert!(json(&output)["command"].is_null());
}

#[test]
fn doctor_without_ffmpeg_exits_2_with_the_fix_line() {
    let dir = scratch("doctor-none");
    let empty = dir.join("empty-path");
    let work = dir.join("work");
    std::fs::create_dir_all(&empty).unwrap();
    std::fs::create_dir_all(&work).unwrap();

    let output = run(aevk_without_tools(&empty).arg("doctor").current_dir(&work));
    assert_eq!(code(&output), 2);
    assert!(stderr(&output).is_empty(), "{}", stderr(&output));
    let text = stdout(&output);
    assert!(
        text.contains("  ffmpeg            FAIL     ffmpeg is not on PATH\n"),
        "{text}"
    );
    assert!(
        text.contains("  ffprobe           FAIL     ffprobe is not on PATH\n"),
        "{text}"
    );
    // the fix line: how to install, and the two ways to name a program
    let fix = text
        .lines()
        .find(|line| line.trim_start().starts_with("fix: install ffmpeg: "))
        .unwrap_or_else(|| panic!("no fix line in:\n{text}"));
    assert!(
        fix.contains("--ffmpeg <PATH>") && fix.contains("AEVK_FFMPEG"),
        "{fix}"
    );
    assert!(
        text.contains("  H.264 encoder     skipped  needs ffmpeg\n"),
        "{text}"
    );
    assert!(
        text.contains("  AAC encoder       skipped  needs ffmpeg\n"),
        "{text}"
    );
    // what needs no ffmpeg still passes
    assert!(
        text.contains("  output directory  ok       the current directory can be written to; aevk demo writes demo.mp4 there\n"),
        "{text}"
    );
    assert!(
        text.contains("  fonts             ok       Poppins 600, Poppins 800"),
        "{text}"
    );
    assert!(
        text.contains("  demo scene        ok       valid: 1080x1920"),
        "{text}"
    );
    assert!(
        text.contains("2 of 7 checks failed, 2 skipped. Nothing was downloaded.\n"),
        "{text}"
    );
    assert!(
        text.ends_with("When every check passes: aevk demo\n"),
        "{text}"
    );
    // the check of the output directory cleaned up after itself
    assert!(listing(&work).is_empty());

    let output = run(aevk_without_tools(&empty)
        .args(["doctor", "--json"])
        .current_dir(&work));
    assert_eq!(code(&output), 2);
    let document = json(&output);
    assert_eq!(document["command"], "doctor");
    assert_eq!(document["ok"], false);
    assert_eq!(document["exit_code"], 2);
    // the doctor did its work: the checks are the report, and there is no `error`
    assert!(document.get("error").is_none());
    assert_eq!(document["summary"]["failed"], 2);
    assert_eq!(document["summary"]["skipped"], 2);
    assert_eq!(document["summary"]["passed"], 3);
    let checks = document["checks"].as_array().unwrap();
    let ids: Vec<&str> = checks.iter().map(|c| c["id"].as_str().unwrap()).collect();
    assert_eq!(
        ids,
        [
            "ffmpeg",
            "ffprobe",
            "encoder-h264",
            "encoder-aac",
            "output-dir",
            "fonts",
            "demo-scene"
        ]
    );
    assert_eq!(checks[0]["status"], "fail");
    assert!(checks[0]["fix"]
        .as_str()
        .unwrap()
        .starts_with("install ffmpeg: "));
    assert_eq!(checks[2]["status"], "skipped");
    assert_eq!(checks[4]["status"], "ok");
    assert_eq!(document["next"], "aevk demo");
    assert!(listing(&work).is_empty());
}

#[test]
fn doctor_reports_a_named_program_that_is_not_there() {
    let dir = scratch("doctor-named");
    let output = run(aevk_without_tools(&dir)
        .args(["doctor", "--ffmpeg", "/no/such/dir/ffmpeg"])
        .env("AEVK_FFPROBE", "/no/such/dir/ffprobe")
        .current_dir(&dir));
    assert_eq!(code(&output), 2);
    let text = stdout(&output);
    assert!(
        text.contains("--ffmpeg is /no/such/dir/ffmpeg, which is not an executable file"),
        "{text}"
    );
    assert!(
        text.contains("AEVK_FFPROBE is /no/such/dir/ffprobe, which is not an executable file"),
        "{text}"
    );
    assert!(
        text.ends_with("aevk demo with the same --ffmpeg and --ffprobe options\n"),
        "{text}"
    );
}

#[test]
fn the_variables_of_vidlint_name_the_programs_when_those_of_aevk_do_not() {
    let dir = scratch("doctor-shared-variables");
    // a machine set up for the vidlint command
    let output = run(aevk_without_tools(&dir)
        .args(["doctor", "--json"])
        .env("VIDLINT_FFMPEG", "/no/such/dir/shared-ffmpeg")
        .env("VIDLINT_FFPROBE", "/no/such/dir/shared-ffprobe")
        .current_dir(&dir));
    assert_eq!(code(&output), 2);
    let document = json(&output);
    assert_eq!(
        document["checks"][0]["detail"],
        "VIDLINT_FFMPEG is /no/such/dir/shared-ffmpeg, which is not an executable file"
    );
    assert_eq!(
        document["checks"][1]["detail"],
        "VIDLINT_FFPROBE is /no/such/dir/shared-ffprobe, which is not an executable file"
    );
    // aevk's own variable wins over it, and an empty one counts as not set
    let output = run(aevk_without_tools(&dir)
        .args(["doctor", "--json"])
        .env("VIDLINT_FFMPEG", "/no/such/dir/shared-ffmpeg")
        .env("AEVK_FFMPEG", "/no/such/dir/own-ffmpeg")
        .env("VIDLINT_FFPROBE", "/no/such/dir/shared-ffprobe")
        .env("AEVK_FFPROBE", "")
        .current_dir(&dir));
    let document = json(&output);
    assert_eq!(
        document["checks"][0]["detail"],
        "AEVK_FFMPEG is /no/such/dir/own-ffmpeg, which is not an executable file"
    );
    assert_eq!(
        document["checks"][1]["detail"],
        "VIDLINT_FFPROBE is /no/such/dir/shared-ffprobe, which is not an executable file"
    );
    // and the option over both
    let output = run(aevk_without_tools(&dir)
        .args(["doctor", "--json", "--ffmpeg", "/no/such/dir/named"])
        .env("VIDLINT_FFMPEG", "/no/such/dir/shared-ffmpeg")
        .env("AEVK_FFMPEG", "/no/such/dir/own-ffmpeg")
        .current_dir(&dir));
    assert_eq!(
        json(&output)["checks"][0]["detail"],
        "--ffmpeg is /no/such/dir/named, which is not an executable file"
    );
}

#[test]
fn doctor_checks_the_directory_the_demo_writes_to_and_not_the_one_for_temporary_files() {
    let dir = scratch("doctor-output");
    // A directory for temporary files that does not exist is nothing the demo would notice:
    // it writes beside its target. So no check of the doctor fails for it.
    let output = run(aevk_without_tools(&dir)
        .args(["doctor", "--json"])
        .env("TMPDIR", dir.join("missing"))
        .env("TMP", dir.join("missing"))
        .env("TEMP", dir.join("missing"))
        .current_dir(&dir));
    let document = json(&output);
    let check = &document["checks"][4];
    assert_eq!(check["id"], "output-dir");
    assert_eq!(check["title"], "output directory");
    assert_eq!(check["status"], "ok");
    assert!(check["fix"].is_null());
    assert!(listing(&dir).is_empty());

    // What would stop `aevk demo` stops the check: here, a directory where demo.mp4 would go.
    std::fs::create_dir(dir.join("demo.mp4")).unwrap();
    let output = run(aevk_without_tools(&dir)
        .args(["doctor", "--json"])
        .current_dir(&dir));
    assert_eq!(code(&output), 2);
    let document = json(&output);
    let check = &document["checks"][4];
    assert_eq!(check["status"], "fail");
    assert_eq!(check["detail"], "cannot write demo.mp4: it is a directory");
    assert!(check["fix"]
        .as_str()
        .unwrap()
        .contains("give `aevk demo` another place with --out <FILE>"));
    assert_eq!(listing(&dir), ["demo.mp4"]);
}

#[cfg(target_os = "linux")]
#[test]
fn doctor_fails_in_a_directory_that_takes_no_files() {
    // /proc/self is a directory in which no file can be created, whoever asks.
    if !std::path::Path::new("/proc/self").is_dir() {
        return; // no /proc on this machine: nothing to try it with
    }
    let dir = scratch("doctor-unwritable");
    let output = run(aevk_without_tools(&dir)
        .arg("doctor")
        .current_dir("/proc/self"));
    assert_eq!(code(&output), 2);
    let text = stdout(&output);
    assert!(
        text.contains("  output directory  FAIL     cannot write demo.mp4: no file can be created in the current directory\n"),
        "{text}"
    );
    assert!(
        text.contains("fix: run aevk in a directory you can write to, or give `aevk demo` another place with --out <FILE>\n"),
        "{text}"
    );
    assert!(text.contains("3 of 7 checks failed, 2 skipped."), "{text}");
}

#[cfg(unix)]
#[test]
fn a_reader_that_goes_away_is_not_an_error_for_the_doctor() {
    // as in `aevk doctor | head -0`: nobody reads the table
    let dir = scratch("doctor-closed-pipe");
    let mut child = aevk_without_tools(&dir)
        .arg("doctor")
        .current_dir(&dir)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("run aevk");
    drop(child.stdout.take());
    let output = child.wait_with_output().unwrap();
    // the exit code is the doctor's own: here, no ffmpeg
    assert_eq!(code(&output), 2);
    assert!(stderr(&output).is_empty(), "{}", stderr(&output));
}

#[cfg(target_os = "linux")]
#[test]
fn a_table_that_cannot_be_printed_is_exit_code_2() {
    let dir = scratch("doctor-full-stdout");
    for mode in [None, Some("--json")] {
        let Some(full) = full_device() else {
            return; // no /dev/full on this machine
        };
        let output = run(aevk_without_tools(&dir)
            .arg("doctor")
            .args(mode)
            .current_dir(&dir)
            .stdout(full));
        assert_eq!(code(&output), 2, "{mode:?}");
        assert!(
            stderr(&output).starts_with("aevk: cannot write to standard output: "),
            "{}",
            stderr(&output)
        );
        assert_eq!(stderr(&output).lines().count(), 1);
    }
    // the same for the help, the version and the licence text
    for flag in ["--help", "--version", "--licences"] {
        let full = full_device().unwrap();
        let output = run(aevk().arg(flag).stdout(full));
        assert_eq!(code(&output), 2, "{flag}");
        assert!(stderr(&output).starts_with("aevk: cannot write to standard output: "));
    }
}

#[cfg(unix)]
#[test]
fn doctor_names_a_missing_encoder_and_how_to_fix_it() {
    let dir = scratch("doctor-encoder");
    let tools = stand_ins();
    let output = run(aevk_without_tools(&dir)
        .args(["doctor", "--ffmpeg"])
        .arg(&tools.ffmpeg_without_h264)
        .arg("--ffprobe")
        .arg(&tools.ffprobe)
        .current_dir(&dir));
    assert_eq!(code(&output), 2);
    let text = stdout(&output);
    assert!(
        text.contains("  ffmpeg            ok       0.0-standin at "),
        "{text}"
    );
    assert!(
        text.contains("  ffprobe           ok       0.0-standin at "),
        "{text}"
    );
    assert!(text.contains("  H.264 encoder     FAIL     "), "{text}");
    assert!(text.contains("has no libx264 encoder\n"), "{text}");
    assert!(
        text.contains("fix: use an ffmpeg that was built with the libx264 encoder"),
        "{text}"
    );
    assert!(
        text.contains("  AAC encoder       ok       aac\n"),
        "{text}"
    );
    assert!(text.contains("1 of 7 checks failed, 0 skipped."), "{text}");
}

#[cfg(unix)]
#[test]
fn doctor_does_not_take_another_program_for_ffmpeg() {
    use std::os::unix::fs::PermissionsExt;
    let dir = scratch("doctor-impostor");
    // a program that answers `-version` with nothing at all
    let impostor = dir.join("ffmpeg");
    std::fs::write(&impostor, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&impostor, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut answer = None;
    for _ in 0..200 {
        let output = run(aevk_without_tools(&dir)
            .args(["doctor", "--json"])
            .current_dir(&dir));
        let document = json(&output);
        let detail = document["checks"][0]["detail"]
            .as_str()
            .unwrap()
            .to_string();
        // a script written a moment ago can be "busy" for an instant; see the helpers
        if !detail.contains("cannot start") {
            answer = Some((code(&output), document));
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let (exit, document) = answer.expect("the stand-in can be started");
    assert_eq!(exit, 2);
    assert_eq!(document["checks"][0]["status"], "fail");
    assert!(document["checks"][0]["detail"]
        .as_str()
        .unwrap()
        .ends_with("does not answer `-version` the way ffmpeg does"));
    assert_eq!(document["checks"][2]["status"], "skipped");
}

#[test]
fn doctor_passes_with_real_tools_and_offers_the_demo() {
    if tools_or_skip("doctor_passes_with_real_tools_and_offers_the_demo").is_none() {
        return;
    }
    let dir = scratch("doctor-real");
    let output = run(aevk().arg("doctor").current_dir(&dir));
    let text = stdout(&output);
    assert_eq!(code(&output), 0, "{text}");
    assert!(stderr(&output).is_empty());
    assert!(text.starts_with(&format!("aevk doctor {}\n\n", env!("CARGO_PKG_VERSION"))));
    assert!(
        text.contains("  H.264 encoder     ok       libx264\n"),
        "{text}"
    );
    assert!(
        text.contains("  AAC encoder       ok       aac\n"),
        "{text}"
    );
    assert!(
        !text.contains("FAIL") && !text.contains("skipped"),
        "{text}"
    );
    assert!(
        text.contains("All 7 checks passed. Nothing was downloaded.\nNext: aevk demo\n"),
        "{text}"
    );
    assert!(listing(&dir).is_empty());

    let output = run(aevk().args(["doctor", "--json"]).current_dir(&dir));
    assert_eq!(code(&output), 0);
    let document = json(&output);
    assert_eq!(document["ok"], true);
    assert_eq!(document["summary"]["passed"], 7);
    assert_eq!(document["downloads"], 0);
    let ffmpeg = &document["checks"][0];
    assert!(ffmpeg["version"].as_str().is_some_and(|v| !v.is_empty()));
    assert!(ffmpeg["path"].as_str().is_some_and(|p| !p.is_empty()));
}
