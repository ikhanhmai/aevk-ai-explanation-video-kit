//! Finding ffmpeg and ffprobe among real files: the order of the four sources, what counts as a
//! program, and what happens when a program is something else.
#![cfg(unix)]

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use aevk::env::{locate, probe, require, version_of, EnvVars, Source, ToolChoice, ToolKind};
use common::*;

/// Writes a small shell script that prints `text` and returns its path.
fn script(dir: &Path, name: &str, mode: u32, text: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\necho \"{text}\"\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
    path
}

fn vars(path: &Path) -> EnvVars {
    EnvVars {
        path: Some(path.as_os_str().to_os_string()),
        ..EnvVars::default()
    }
}

/// A script written a moment ago can be refused as "busy" while another thread of the test
/// binary starts a process; ask again until it has run.
fn patiently<T>(mut ask: impl FnMut() -> Result<T, String>) -> Result<T, String> {
    let mut last = ask();
    for _ in 0..500 {
        match &last {
            Err(reason) if reason.contains("cannot start") => {
                std::thread::sleep(Duration::from_millis(10));
                last = ask();
            }
            _ => break,
        }
    }
    last
}

#[test]
fn option_wins_over_the_two_variables_which_win_over_path() {
    let dir = scratch("env-order");
    let on_path = dir.join("bin");
    std::fs::create_dir_all(&on_path).unwrap();
    let from_path = script(&on_path, "ffmpeg", 0o755, "x");
    let by_shared_variable = script(&dir, "ffmpeg-vidlint-variable", 0o755, "x");
    let by_variable = script(&dir, "ffmpeg-variable", 0o755, "x");
    let by_option = script(&dir, "ffmpeg-option", 0o755, "x");
    let mut env = vars(&on_path);
    let mut choice = ToolChoice::default();

    let found = locate(ToolKind::Ffmpeg, &choice, &env).unwrap();
    assert_eq!((found.path, found.source), (from_path, Source::Path));

    // the variable the vidlint command reads is enough ...
    env.vidlint_ffmpeg = Some(by_shared_variable.clone().into_os_string());
    let found = locate(ToolKind::Ffmpeg, &choice, &env).unwrap();
    assert_eq!(
        (found.path, &found.source),
        (
            by_shared_variable,
            &Source::Variable("VIDLINT_FFMPEG".to_string())
        )
    );
    assert_eq!(found.source.describe(ToolKind::Ffmpeg), "VIDLINT_FFMPEG");

    // ... and aevk's own wins over it
    env.ffmpeg = Some(by_variable.clone().into_os_string());
    let found = locate(ToolKind::Ffmpeg, &choice, &env).unwrap();
    assert_eq!(
        (found.path, &found.source),
        (by_variable, &Source::Variable("AEVK_FFMPEG".to_string()))
    );
    assert_eq!(found.source.describe(ToolKind::Ffmpeg), "AEVK_FFMPEG");

    choice.ffmpeg = Some(by_option.clone());
    let found = locate(ToolKind::Ffmpeg, &choice, &env).unwrap();
    assert_eq!((found.path, &found.source), (by_option, &Source::Explicit));
    assert_eq!(found.source.describe(ToolKind::Ffmpeg), "--ffmpeg");

    // the choice of one program says nothing about the other
    assert_eq!(
        locate(ToolKind::Ffprobe, &choice, &env).unwrap_err(),
        "ffprobe is not on PATH"
    );
    // a variable that names nothing usable is the answer: the places after it are not tried
    env.ffprobe = Some(dir.join("not-there").into_os_string());
    env.vidlint_ffprobe = Some(script(&dir, "ffprobe-vidlint-variable", 0o755, "x").into());
    script(&on_path, "ffprobe", 0o755, "x");
    let reason = locate(ToolKind::Ffprobe, &choice, &env).unwrap_err();
    assert!(
        reason.starts_with("AEVK_FFPROBE is ") && reason.ends_with("not an executable file"),
        "{reason}"
    );
}

#[test]
fn the_first_directory_of_path_that_has_the_program_wins() {
    let dir = scratch("env-path-order");
    let (first, second, third) = (dir.join("a"), dir.join("b"), dir.join("c"));
    for d in [&first, &second, &third] {
        std::fs::create_dir_all(d).unwrap();
    }
    let wanted = script(&second, "ffprobe", 0o755, "x");
    script(&third, "ffprobe", 0o755, "x");
    let joined = std::env::join_paths([&first, &second, &third]).unwrap();
    let env = EnvVars {
        path: Some(joined),
        ..EnvVars::default()
    };
    let found = locate(ToolKind::Ffprobe, &ToolChoice::default(), &env).unwrap();
    assert_eq!(found.path, wanted);
}

#[test]
fn a_file_that_cannot_be_executed_is_not_a_program() {
    let dir = scratch("env-mode");
    script(&dir, "ffmpeg", 0o644, "x");
    assert_eq!(
        locate(ToolKind::Ffmpeg, &ToolChoice::default(), &vars(&dir)).unwrap_err(),
        "ffmpeg is not on PATH"
    );
    // a directory with the right name is not one either
    std::fs::create_dir(dir.join("ffprobe")).unwrap();
    assert_eq!(
        locate(ToolKind::Ffprobe, &ToolChoice::default(), &vars(&dir)).unwrap_err(),
        "ffprobe is not on PATH"
    );
    // and naming it does not make it one
    let choice = ToolChoice {
        ffmpeg: Some(dir.join("ffmpeg")),
        ffprobe: None,
    };
    let reason = locate(ToolKind::Ffmpeg, &choice, &vars(&dir)).unwrap_err();
    assert!(
        reason.starts_with("--ffmpeg is ") && reason.ends_with("which is not an executable file")
    );
}

#[test]
fn a_bare_name_is_looked_up_on_path() {
    let dir = scratch("env-bare");
    let other = script(&dir, "ffmpeg6", 0o755, "x");
    let choice = ToolChoice {
        ffmpeg: Some(PathBuf::from("ffmpeg6")),
        ffprobe: None,
    };
    let found = locate(ToolKind::Ffmpeg, &choice, &vars(&dir)).unwrap();
    assert_eq!((found.path, found.source), (other, Source::Explicit));
}

#[test]
fn the_version_is_asked_of_the_program_itself() {
    let dir = scratch("env-version");
    let ffmpeg = script(
        &dir,
        "ffmpeg",
        0o755,
        "ffmpeg version 7.1-test Copyright (c) the developers",
    );
    let limit = Duration::from_secs(30);
    assert_eq!(
        patiently(|| version_of(ToolKind::Ffmpeg, &ffmpeg, limit)).as_deref(),
        Ok("7.1-test")
    );
    let tool =
        patiently(|| probe(ToolKind::Ffmpeg, &ToolChoice::default(), &vars(&dir), limit)).unwrap();
    assert_eq!(tool.version, "7.1-test");
    assert_eq!((tool.path, tool.source), (ffmpeg.clone(), Source::Path));

    // the same program is not ffprobe
    let reason = patiently(|| version_of(ToolKind::Ffprobe, &ffmpeg, limit)).unwrap_err();
    assert!(
        reason.ends_with("does not answer `-version` the way ffprobe does"),
        "{reason}"
    );
    // a program that prints something else is not ffmpeg
    let other = script(&dir, "other", 0o755, "GNU other, version 5.2");
    let reason = patiently(|| version_of(ToolKind::Ffmpeg, &other, limit)).unwrap_err();
    assert!(
        reason.ends_with("does not answer `-version` the way ffmpeg does"),
        "{reason}"
    );
    let reason = version_of(
        ToolKind::Ffmpeg,
        Path::new("/no/such/dir/ffmpeg"),
        Duration::from_secs(1),
    )
    .unwrap_err();
    assert!(
        reason.starts_with("cannot start /no/such/dir/ffmpeg: "),
        "{reason}"
    );
}

#[test]
fn a_program_that_does_not_answer_is_given_up_after_the_time_limit() {
    let dir = scratch("env-silent");
    let silent = dir.join("ffmpeg");
    std::fs::write(&silent, "#!/bin/sh\nexec sleep 30\n").unwrap();
    std::fs::set_permissions(&silent, std::fs::Permissions::from_mode(0o755)).unwrap();
    let started = std::time::Instant::now();
    let reason =
        patiently(|| version_of(ToolKind::Ffmpeg, &silent, Duration::from_secs(1))).unwrap_err();
    assert_eq!(
        reason,
        format!("{} did not answer `-version` within 1 s", silent.display())
    );
    let reason =
        aevk::env::encoders(&silent, Duration::from_secs(1)).expect_err("it lists nothing");
    assert_eq!(
        reason,
        format!("{} did not list its encoders within 1 s", silent.display())
    );
    assert!(started.elapsed() < Duration::from_secs(20));
}

#[test]
fn every_missing_piece_is_in_one_error() {
    let empty = scratch("env-require-none");
    let err = require(
        &ToolChoice::default(),
        &vars(&empty),
        Duration::from_secs(5),
        &["libx264", "aac"],
    )
    .unwrap_err();
    assert_eq!(err.exit_code(), 2);
    let text = err.to_string();
    assert!(
        text.contains("ffmpeg is needed and was not found: ffmpeg is not on PATH"),
        "{text}"
    );
    assert!(
        text.contains("ffprobe is needed and was not found: ffprobe is not on PATH"),
        "{text}"
    );
    assert!(text.contains("--ffmpeg <PATH>"), "{text}");
    assert!(text.contains("AEVK_FFPROBE"), "{text}");
    assert!(text.ends_with("Run `aevk doctor` for the full table of checks."));
}

#[test]
fn every_missing_encoder_is_in_one_error() {
    let tools = stand_ins();
    let choice = ToolChoice {
        ffmpeg: Some(tools.ffmpeg_without_h264.clone()),
        ffprobe: Some(tools.ffprobe.clone()),
    };
    let limit = Duration::from_secs(30);
    let err = require(
        &choice,
        &EnvVars::default(),
        limit,
        &["libx264", "aac", "libopus"],
    )
    .unwrap_err();
    assert_eq!(err.exit_code(), 2);
    let text = err.to_string();
    assert!(text.contains("has no libx264 encoder\n  fix: "), "{text}");
    assert!(text.contains("has no libopus encoder\n  fix: "), "{text}");
    assert!(!text.contains("no aac encoder"), "{text}");

    // with what it does have, it is accepted
    let found = require(&choice, &EnvVars::default(), limit, &["aac", "mpeg4"]).unwrap();
    assert_eq!(found.ffmpeg.version, "0.0-standin");
    assert_eq!(found.ffprobe.version, "0.0-standin");
    assert_eq!(found.ffmpeg.source, Source::Explicit);
}
