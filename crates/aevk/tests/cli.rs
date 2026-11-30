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
    assert!(stderr(&output).starts_with("aevk: unknown option -x\n"));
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
    assert!(stderr(&unknown).starts_with("aevk: unknown command \"render\""));
    let extra = run(aevk().args(["doctor", "now"]));
    assert_eq!(code(&extra), 2);
    assert!(stderr(&extra).contains("unexpected argument \"now\""));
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
    assert!(text.ends_with("Try 'aevk --help'.\n"));
    assert!(listing(&dir).is_empty());

    // a fraction ffmpeg would round is refused, not rounded
    let output = run(aevk()
        .args(["demo", "--fps", "2000003/1000001"])
        .current_dir(&dir));
    assert_eq!(code(&output), 2);
    assert_eq!(
        stderr(&output),
        "aevk: --fps \"2000003/1000001\": expected a whole number or a fraction such as 30000/1001 (no part above 1001000), from 1 to 240 frames a second\nTry 'aevk --help'.\n"
    );
    assert!(listing(&dir).is_empty());

    // options of the demo do not apply to the doctor
    let output = run(aevk().args(["doctor", "--out", "x.mp4", "--fps", "30"]));
    assert_eq!(code(&output), 2);
    assert!(stderr(&output).contains("--out does not apply to `aevk doctor`"));
    assert!(stderr(&output).contains("--fps does not apply to `aevk doctor`"));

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
    assert!(stderr(&output).contains(message));

    let output = run(aevk().args(["--json"]));
    assert_eq!(code(&output), 2);
    assert!(json(&output)["command"].is_null());
}

#[test]
fn doctor_without_ffmpeg_exits_2_with_the_fix_line() {
    let dir = scratch("doctor-none");
    let empty = dir.join("empty-path");
    let temp = dir.join("temp");
    std::fs::create_dir_all(&empty).unwrap();
    std::fs::create_dir_all(&temp).unwrap();

    let output = run(aevk_without_tools(&empty)
        .arg("doctor")
        .env("TMPDIR", &temp));
    assert_eq!(code(&output), 2);
    assert!(stderr(&output).is_empty(), "{}", stderr(&output));
    let text = stdout(&output);
    assert!(
        text.contains("  ffmpeg           FAIL     ffmpeg is not on PATH\n"),
        "{text}"
    );
    assert!(
        text.contains("  ffprobe          FAIL     ffprobe is not on PATH\n"),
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
        text.contains("  H.264 encoder    skipped  needs ffmpeg\n"),
        "{text}"
    );
    assert!(
        text.contains("  AAC encoder      skipped  needs ffmpeg\n"),
        "{text}"
    );
    // what needs no ffmpeg still passes
    assert!(
        text.contains("  fonts            ok       Poppins 600, Poppins 800"),
        "{text}"
    );
    assert!(
        text.contains("  demo scene       ok       valid: 1080x1920"),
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
    // the check of the temporary directory cleaned up after itself
    assert!(listing(&temp).is_empty());

    let output = run(aevk_without_tools(&empty)
        .args(["doctor", "--json"])
        .env("TMPDIR", &temp));
    assert_eq!(code(&output), 2);
    let document = json(&output);
    assert_eq!(document["command"], "doctor");
    assert_eq!(document["ok"], false);
    assert_eq!(document["exit_code"], 2);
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
            "temp-dir",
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
}

#[test]
fn doctor_reports_a_named_program_that_is_not_there() {
    let dir = scratch("doctor-named");
    let output = run(aevk_without_tools(&dir)
        .args(["doctor", "--ffmpeg", "/no/such/dir/ffmpeg"])
        .env("AEVK_FFPROBE", "/no/such/dir/ffprobe")
        .env("TMPDIR", &dir));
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
fn doctor_fails_when_the_temporary_directory_cannot_be_written() {
    let dir = scratch("doctor-temp");
    let output = run(aevk_without_tools(&dir)
        .args(["doctor", "--json"])
        .env("TMPDIR", dir.join("missing")));
    // TMPDIR is how the directory is chosen on Unix; elsewhere this test has nothing to say.
    if !cfg!(unix) {
        return;
    }
    assert_eq!(code(&output), 2);
    let document = json(&output);
    let temp = &document["checks"][4];
    assert_eq!(temp["id"], "temp-dir");
    assert_eq!(temp["status"], "fail");
    assert!(temp["fix"].as_str().unwrap().contains("TMPDIR"));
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
        .env("TMPDIR", &dir));
    assert_eq!(code(&output), 2);
    let text = stdout(&output);
    assert!(
        text.contains("  ffmpeg           ok       0.0-standin at "),
        "{text}"
    );
    assert!(
        text.contains("  ffprobe          ok       0.0-standin at "),
        "{text}"
    );
    assert!(text.contains("  H.264 encoder    FAIL     "), "{text}");
    assert!(text.contains("has no libx264 encoder\n"), "{text}");
    assert!(
        text.contains("fix: use an ffmpeg that was built with the libx264 encoder"),
        "{text}"
    );
    assert!(text.contains("  AAC encoder      ok       aac\n"), "{text}");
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
            .env("TMPDIR", &dir));
        let document = json(&output);
        let detail = document["checks"][0]["detail"]
            .as_str()
            .unwrap()
            .to_string();
        // a script written a moment ago can be "busy" for an instant; see the helpers
        if !detail.contains("cannot be started") {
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
    let output = run(aevk().arg("doctor").env("TMPDIR", &dir));
    let text = stdout(&output);
    assert_eq!(code(&output), 0, "{text}");
    assert!(stderr(&output).is_empty());
    assert!(text.starts_with(&format!("aevk doctor {}\n\n", env!("CARGO_PKG_VERSION"))));
    assert!(
        text.contains("  H.264 encoder    ok       libx264\n"),
        "{text}"
    );
    assert!(text.contains("  AAC encoder      ok       aac\n"), "{text}");
    assert!(
        !text.contains("FAIL") && !text.contains("skipped"),
        "{text}"
    );
    assert!(
        text.contains("All 7 checks passed. Nothing was downloaded.\nNext: aevk demo\n"),
        "{text}"
    );
    assert!(listing(&dir).is_empty());

    let output = run(aevk().args(["doctor", "--json"]).env("TMPDIR", &dir));
    assert_eq!(code(&output), 0);
    let document = json(&output);
    assert_eq!(document["ok"], true);
    assert_eq!(document["summary"]["passed"], 7);
    assert_eq!(document["downloads"], 0);
    let ffmpeg = &document["checks"][0];
    assert!(ffmpeg["version"].as_str().is_some_and(|v| !v.is_empty()));
    assert!(ffmpeg["path"].as_str().is_some_and(|p| !p.is_empty()));
}
