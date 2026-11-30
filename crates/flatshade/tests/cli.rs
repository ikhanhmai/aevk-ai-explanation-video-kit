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
    assert!(doc["error"].as_str().unwrap().contains("no-such-file.json"));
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
    assert!(json(&out)["error"].as_str().unwrap().contains("Unicode"));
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
    // an option's value may start with a dash as before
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
