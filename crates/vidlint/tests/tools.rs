//! The public tool API, used the way a command built on the library uses
//! it: find the two programs, ask them for their version, run them under a
//! time limit.

mod common;

use std::cell::RefCell;
use std::ffi::{OsStr, OsString};
use std::path::Path;
use std::time::{Duration, Instant};

use common::tools_or_skip;
use vidlint::tools::{locate, run, search_path, version, Located, Source, Tool, VERSION_LIMIT};
use vidlint::Error;

/// The environment of this process, as [`locate`] reads it.
fn process_env(name: &str) -> Option<OsString> {
    std::env::var_os(name)
}

/// The installed program, found the way vidlint itself finds it.
fn installed(tool: Tool) -> Located {
    let variable = match tool {
        Tool::Ffmpeg => "VIDLINT_FFMPEG",
        Tool::Ffprobe => "VIDLINT_FFPROBE",
    };
    locate(tool, None, &[variable], &process_env).unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn only_the_named_variables_and_path_are_read() {
    let asked = RefCell::new(Vec::new());
    let env = |name: &str| -> Option<OsString> {
        asked.borrow_mut().push(name.to_string());
        None
    };
    let err = locate(Tool::Ffmpeg, None, &["FIRST", "SECOND"], &env).unwrap_err();
    assert_eq!(*asked.borrow(), ["FIRST", "SECOND", "PATH"]);
    match &err {
        Error::ToolMissing { tools, detail } => {
            assert_eq!(tools, &["ffmpeg"]);
            assert_eq!(detail, "ffmpeg is not on PATH");
        }
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!((err.exit_code(), err.kind()), (2, "environment"));

    // An explicit path settles it: no variable is looked at.
    asked.borrow_mut().clear();
    let err = locate(
        Tool::Ffprobe,
        Some(Path::new("/no/such/dir/ffprobe")),
        &["FIRST"],
        &env,
    )
    .unwrap_err();
    assert!(!asked.borrow().iter().any(|name| name == "FIRST"));
    match err {
        Error::ToolMissing { tools, detail } => {
            assert_eq!(tools, ["ffprobe"]);
            assert_eq!(
                detail,
                "--ffprobe is /no/such/dir/ffprobe, which is not an executable file"
            );
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn a_variable_that_names_nothing_is_the_error_and_path_is_not_tried() {
    // PATH is the real one, so the real ffmpeg may well be on it.
    let env = |name: &str| match name {
        "MINE" => Some(OsString::from("/no/such/dir/ffmpeg")),
        other => std::env::var_os(other),
    };
    match locate(Tool::Ffmpeg, None, &["MINE"], &env) {
        Err(Error::ToolMissing { detail, .. }) => assert_eq!(
            detail,
            "MINE is /no/such/dir/ffmpeg, which is not an executable file"
        ),
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn the_installed_tools_are_found_and_tell_their_version() {
    if !tools_or_skip("the_installed_tools_are_found_and_tell_their_version") {
        return;
    }
    for tool in [Tool::Ffmpeg, Tool::Ffprobe] {
        let found = installed(tool);
        // The path can be started as it is: it has a directory part.
        assert!(found.path.parent().is_some_and(|dir| dir != Path::new("")));
        assert!(found.path.is_file(), "{}", found.path.display());
        match &found.source {
            Source::Path => {
                assert_eq!(found.source.describe(tool), "PATH");
                // What a search of PATH by hand gives.
                let path_var = std::env::var_os("PATH");
                assert_eq!(
                    search_path(OsStr::new(tool.name()), path_var.as_deref()),
                    Some(found.path.clone())
                );
            }
            Source::Variable(name) => assert!(name.starts_with("VIDLINT_FF"), "{name}"),
            Source::Explicit => panic!("no explicit path was given"),
        }
        let reported = version(tool, &found.path, Duration::from_secs(600)).unwrap();
        assert!(!reported.is_empty() && !reported.contains(char::is_whitespace));
        assert!(
            reported.chars().any(|c| c.is_ascii_digit()),
            "a version has a digit: {reported}"
        );
        // An explicit path is taken as given.
        let again = locate(tool, Some(&found.path), &[], &process_env).unwrap();
        assert_eq!((again.path, again.source), (found.path, Source::Explicit));
    }
    // ffmpeg is not ffprobe, and says so when asked.
    let ffmpeg = installed(Tool::Ffmpeg).path;
    match version(Tool::Ffprobe, &ffmpeg, VERSION_LIMIT) {
        Err(Error::ToolMissing { tools, detail }) => {
            assert_eq!(tools, ["ffprobe"]);
            assert_eq!(
                detail,
                format!(
                    "{} does not answer `-version` the way ffprobe does",
                    ffmpeg.display()
                )
            );
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn a_tool_is_run_to_its_end_and_its_output_returned() {
    if !tools_or_skip("a_tool_is_run_to_its_end_and_its_output_returned") {
        return;
    }
    let ffmpeg = installed(Tool::Ffmpeg).path;
    let listing = run(
        &ffmpeg,
        &["-hide_banner", "-encoders"],
        Duration::from_secs(60),
    )
    .unwrap();
    assert!(listing.status.success());
    let text = String::from_utf8_lossy(&listing.stdout);
    assert!(
        text.contains(" libx264 ") && text.contains(" aac "),
        "{text}"
    );

    // A failure status is a result, not an error: the caller reads it, and
    // what the tool said about it.
    let refused = run(
        &ffmpeg,
        &["-hide_banner", "-no-such-option"],
        Duration::from_secs(60),
    )
    .unwrap();
    assert!(!refused.status.success());
    assert!(refused.stdout.is_empty());
    assert!(!refused.stderr.trim().is_empty());
}

#[test]
fn a_tool_that_runs_past_the_limit_is_stopped() {
    if !tools_or_skip("a_tool_that_runs_past_the_limit_is_stopped") {
        return;
    }
    let ffmpeg = installed(Tool::Ffmpeg).path;
    // Ten seconds of test picture read at its own pace (-re) and written
    // nowhere: ten seconds on any machine, and next to no work.
    let args = [
        "-hide_banner",
        "-nostdin",
        "-v",
        "error",
        "-re",
        "-f",
        "lavfi",
        "-i",
        "testsrc2=s=160x90:r=10:d=10",
        "-f",
        "null",
        "-",
    ];
    let started = Instant::now();
    let err = run(&ffmpeg, &args, Duration::from_millis(400)).unwrap_err();
    match &err {
        Error::Timeout { tool, seconds } => {
            assert_eq!(tool, "ffmpeg");
            assert_eq!(*seconds, 0);
        }
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!((err.exit_code(), err.kind()), (2, "environment"));
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "waited {:?} with a limit of 400 ms",
        started.elapsed()
    );
}

#[test]
fn a_program_that_is_not_there_cannot_be_run_or_asked() {
    let nowhere = Path::new("/no/such/dir/ffmpeg");
    let none: [&str; 0] = [];
    for result in [
        run(nowhere, &none, Duration::from_secs(5)).map(|_| ()),
        version(Tool::Ffmpeg, nowhere, Duration::from_secs(5)).map(|_| ()),
    ] {
        match result {
            Err(Error::ToolMissing { tools, detail }) => {
                assert_eq!(tools, ["ffmpeg"]);
                assert!(
                    detail.starts_with("cannot start /no/such/dir/ffmpeg: "),
                    "{detail}"
                );
            }
            other => panic!("unexpected {other:?}"),
        }
    }
}
