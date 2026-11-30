//! Inputs that are damaged, odd or missing must give a clear result:
//! findings for a bad file, an error for a bad environment, never a panic
//! or a hang.

mod common;

use std::time::{Duration, Instant};

use common::{
    codes, pattern, scratch, small_shorts, tone, tools_or_skip, try_ffmpeg, Clip, Recipe, SMALL_H,
    SMALL_W,
};
use vidlint::{facts, lint, probe, Error, Options, Severity};

fn bytes(name: &str, content: &[u8]) -> Clip {
    let path = scratch(name);
    std::fs::write(&path, content).expect("write the test file");
    Clip(path)
}

#[test]
fn zero_byte_file_is_unreadable() {
    if !tools_or_skip("zero_byte_file_is_unreadable") {
        return;
    }
    let clip = bytes("empty.mp4", b"");
    let report = lint(clip.path(), &small_shorts(), &Options::default()).unwrap();
    assert_eq!(codes(&report), ["VL0101"]);
    assert_eq!(report.exit_code, 1);
    assert!(report.findings[0].message.contains("empty (0 bytes)"));
    assert_eq!(report.facts.size_bytes, 0);
    assert!(report.facts.container.is_none());
}

#[test]
fn text_file_is_unreadable() {
    if !tools_or_skip("text_file_is_unreadable") {
        return;
    }
    let clip = bytes("notes.mp4", b"This is a text file, not a video.\n");
    let report = lint(clip.path(), &small_shorts(), &Options::default()).unwrap();
    assert_eq!(codes(&report), ["VL0101"]);
    let reason = report.facts.unreadable.as_deref().unwrap();
    assert!(!reason.is_empty());
    assert!(
        !reason.contains("0x"),
        "no memory addresses in messages: {reason}"
    );
    assert!(
        !reason.contains("notes.mp4"),
        "the reason does not repeat the path: {reason}"
    );
}

#[test]
fn truncated_file_with_index_at_front_decodes_short() {
    if !tools_or_skip("truncated_file_with_index_at_front_decodes_short") {
        return;
    }
    let whole = Recipe::brief().build("to-truncate-front");
    let data = std::fs::read(whole.path()).unwrap();
    let clip = bytes("truncated-front.mp4", &data[..data.len() * 2 / 5]);
    let report = lint(clip.path(), &small_shorts(), &Options::default()).unwrap();
    let found = codes(&report);
    assert!(found.contains(&"VL0104"), "{:#?}", report.findings);
    assert!(
        found.iter().all(|c| ["VL0103", "VL0104"].contains(c)),
        "{found:?}"
    );
    assert_eq!(report.exit_code, 1);
    // The container still declares the full length; the decoders stop early.
    let video = report.facts.video.as_ref().unwrap();
    let picture = report.facts.picture.as_ref().unwrap();
    assert_eq!(video.duration_s, Some(3.0));
    assert!(picture.decoded_s < 2.0, "{picture:?}");
    for f in &report.findings {
        assert!(
            !f.message.contains("0x7") && !f.message.contains("@ 0x"),
            "{}",
            f.message
        );
    }
}

#[test]
fn truncated_file_with_index_at_end_is_unreadable() {
    if !tools_or_skip("truncated_file_with_index_at_end_is_unreadable") {
        return;
    }
    let mut recipe = Recipe::brief();
    recipe.mux_options = Vec::new();
    let whole = recipe.build("to-truncate-end");
    let data = std::fs::read(whole.path()).unwrap();
    let clip = bytes("truncated-end.mp4", &data[..data.len() / 2]);
    let report = lint(clip.path(), &small_shorts(), &Options::default()).unwrap();
    assert_eq!(codes(&report), ["VL0101"]);
}

#[test]
fn audio_only_file_has_no_video() {
    if !tools_or_skip("audio_only_file_has_no_video") {
        return;
    }
    let out = scratch("audio-only.m4a");
    let args: Vec<String> = [
        "-f",
        "lavfi",
        "-i",
        &tone(0.2, 3.0),
        "-c:a",
        "aac",
        "-movflags",
        "+faststart",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    try_ffmpeg(&args, &out).unwrap();
    let clip = Clip(out);
    let report = lint(clip.path(), &small_shorts(), &Options::default()).unwrap();
    assert_eq!(codes(&report), ["VL0102"]);
    assert!(report.facts.video.is_none() && report.facts.picture.is_none());
    // The sound is still measured.
    let loudness = report
        .facts
        .sound
        .as_ref()
        .unwrap()
        .integrated_lufs
        .unwrap();
    assert!((loudness + 14.0).abs() < 0.3, "{loudness}");
}

#[test]
fn variable_frame_rate_is_reported() {
    if !tools_or_skip("variable_frame_rate_is_reported") {
        return;
    }
    // Half a second of frames is removed and the gap is kept in the timestamps.
    let mut recipe = Recipe::brief();
    recipe.video.push_str(",select='not(between(n\\,30\\,44))'");
    recipe.mux_options = vec!["-movflags", "+faststart", "-fps_mode", "vfr"];
    let clip = match recipe.try_build("vfr") {
        Ok(clip) => clip,
        Err(_) => {
            // ffmpeg before 5.1 spells the option -vsync.
            recipe.mux_options = vec!["-movflags", "+faststart", "-vsync", "vfr"];
            recipe.build("vfr")
        }
    };
    let report = lint(clip.path(), &small_shorts(), &Options::default()).unwrap();
    assert_eq!(
        codes(&report),
        ["VL0205", "VL0206"],
        "{:#?}",
        report.findings
    );
    let video = report.facts.video.as_ref().unwrap();
    assert_eq!(video.frame_rate.unwrap().to_string(), "30/1");
    assert_eq!(video.avg_frame_rate.unwrap().to_string(), "25/1");
    assert_eq!(
        (video.frame_count, video.expected_frame_count),
        (Some(75), Some(90))
    );
    // The picture is analysed at the nominal rate: the gap shows as held frames.
    assert_eq!(report.facts.picture.as_ref().unwrap().frames, 90);
}

#[test]
fn very_short_file_gets_a_warning_not_a_failure() {
    if !tools_or_skip("very_short_file_gets_a_warning_not_a_failure") {
        return;
    }
    let mut recipe = Recipe::brief();
    recipe.video = pattern(SMALL_W, SMALL_H, 30, 0.1);
    recipe.audio = Some(tone(0.2, 0.1));
    let clip = recipe.build("very-short");
    let report = lint(clip.path(), &small_shorts(), &Options::default()).unwrap();
    assert_eq!(codes(&report), ["VL0416"], "{:#?}", report.findings);
    assert_eq!(report.findings[0].severity, Severity::Warning);
    assert_eq!(report.exit_code, 0);
    assert_eq!(report.facts.picture.as_ref().unwrap().frames, 3);
    assert_eq!(report.facts.sound.as_ref().unwrap().integrated_lufs, None);
}

#[test]
fn single_frame_without_audio_is_handled() {
    if !tools_or_skip("single_frame_without_audio_is_handled") {
        return;
    }
    let mut recipe = Recipe::brief();
    recipe.video = pattern(SMALL_W, SMALL_H, 30, 0.03);
    recipe.audio = None;
    let clip = recipe.build("one-frame");
    let report = lint(clip.path(), &small_shorts(), &Options::default()).unwrap();
    assert_eq!(codes(&report), ["VL0401"]);
    let picture = report.facts.picture.as_ref().unwrap();
    assert_eq!(picture.frames, 1);
    assert_eq!(picture.activity_median, None);
}

#[test]
fn still_image_is_judged_as_a_video_file() {
    if !tools_or_skip("still_image_is_judged_as_a_video_file") {
        return;
    }
    let out = scratch("picture.png");
    let args: Vec<String> = [
        "-f",
        "lavfi",
        "-i",
        &pattern(SMALL_W, SMALL_H, 30, 1.0),
        "-frames:v",
        "1",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    try_ffmpeg(&args, &out).unwrap();
    let clip = Clip(out);
    let report = lint(clip.path(), &small_shorts(), &Options::default()).unwrap();
    let found = codes(&report);
    assert!(found.contains(&"VL0201"), "{found:?}");
    assert!(found.contains(&"VL0401"), "{found:?}");
    assert_eq!(report.exit_code, 1);
}

#[test]
fn a_script_that_points_to_another_file_is_not_followed() {
    if !tools_or_skip("a_script_that_points_to_another_file_is_not_followed") {
        return;
    }
    // A clean clip, and beside it a concatenation script that names it.
    // The script is a few lines of text: it must not pass as the clip.
    let target = Recipe::brief().build("script-target");
    let name = target.path().file_name().unwrap().to_str().unwrap();
    let script = bytes(
        "script.mp4",
        format!("ffconcat version 1.0\nfile '{name}'\n").as_bytes(),
    );
    let report = lint(script.path(), &small_shorts(), &Options::default()).unwrap();
    assert_eq!(codes(&report), ["VL0101"], "{:#?}", report.findings);
    assert_eq!(report.exit_code, 1);
    let reason = report.facts.unreadable.as_deref().unwrap();
    assert!(reason.contains("concat"), "{reason}");
    assert!(reason.contains("points to other files"), "{reason}");
    // Nothing about the file it names is reported or decoded.
    assert!(report.facts.container.is_none() && report.facts.video.is_none());
    assert!(report.facts.picture.is_none() && report.facts.sound.is_none());
}

#[test]
fn odd_file_names_are_read_as_files() {
    if !tools_or_skip("odd_file_names_are_read_as_files") {
        return;
    }
    let source = Recipe::brief().build("to-rename");
    let mut names = vec!["-leading dash and spaces.mp4", "percent %03d é.mp4"];
    // A Windows file name cannot hold a colon or a vertical bar.
    if !cfg!(windows) {
        names.push("concat:a|b.mp4");
    }
    for name in names {
        let clip = Clip(scratch(name));
        std::fs::copy(source.path(), clip.path()).unwrap();
        let report = lint(clip.path(), &small_shorts(), &Options::default()).unwrap();
        assert_eq!(
            codes(&report),
            [] as [&str; 0],
            "{name}: {:#?}",
            report.findings
        );
        assert!(report.file.ends_with(name));
    }
}

#[test]
fn probe_reads_container_facts_without_decoding() {
    if !tools_or_skip("probe_reads_container_facts_without_decoding") {
        return;
    }
    let clip = Recipe::brief().build("probe-only");
    let quick = probe(clip.path(), &Options::default()).unwrap();
    assert!(quick.picture.is_none() && quick.sound.is_none());
    assert_eq!(quick.video.as_ref().unwrap().frame_count, Some(90));
    assert_eq!(quick.av.as_ref().unwrap().basis, "declared");
    let full = facts(clip.path(), None, &Options::default()).unwrap();
    assert_eq!(full.video, quick.video);
    assert_eq!(full.container, quick.container);
    assert!(full.picture.is_some() && full.sound.is_some());
}

#[test]
fn results_are_the_same_on_every_run() {
    if !tools_or_skip("results_are_the_same_on_every_run") {
        return;
    }
    let mut recipe = Recipe::brief();
    recipe.mux_options = Vec::new();
    recipe
        .video
        .push_str(",drawbox=x=0:y=0:w=iw:h=ih:color=black:t=fill:enable='between(t,1,1.5)'");
    let clip = recipe.build("repeat");
    let first = lint(clip.path(), &small_shorts(), &Options::default()).unwrap();
    let second = lint(clip.path(), &small_shorts(), &Options::default()).unwrap();
    assert_eq!(first.to_json(), second.to_json());
    assert_eq!(first.to_text(), second.to_text());
    assert_eq!(codes(&first), ["VL0105", "VL0301"]);
}

/// Every number in a JSON value, with the path to it.
fn numbers(value: &serde_json::Value, path: &str, out: &mut Vec<(String, f64)>) {
    match value {
        serde_json::Value::Number(n) => out.push((path.to_string(), n.as_f64().unwrap())),
        serde_json::Value::Array(items) => {
            for (i, item) in items.iter().enumerate() {
                numbers(item, &format!("{path}/{i}"), out);
            }
        }
        serde_json::Value::Object(map) => {
            for (key, item) in map {
                numbers(item, &format!("{path}/{key}"), out);
            }
        }
        _ => {}
    }
}

#[test]
fn no_number_in_a_report_has_more_than_six_decimals() {
    if !tools_or_skip("no_number_in_a_report_has_more_than_six_decimals") {
        return;
    }
    // A clip whose faults start and end between frames and whose levels are
    // not round: a black stretch from a third of a second on, a quiet tone,
    // 29.97 frames a second, audio a little longer than the picture.
    let mut recipe = Recipe::brief();
    recipe.video = format!(
        "testsrc2=s={SMALL_W}x{SMALL_H}:r=30000/1001:d=2.9,\
         drawbox=x=0:y=0:w=iw:h=ih:color=black:t=fill:enable='between(t,1/3,1.7)'"
    );
    recipe.audio = Some(tone(0.0123, 3.21));
    recipe.mux_options = Vec::new();
    let clip = recipe.build("six-decimals");
    let report = lint(clip.path(), &small_shorts(), &Options::default()).unwrap();
    assert!(
        report
            .findings
            .iter()
            .filter(|f| f.start_s.is_some())
            .count()
            >= 2,
        "findings with a place in time: {:#?}",
        report.findings
    );
    let document: serde_json::Value = serde_json::from_str(&report.to_json()).unwrap();
    let mut found = Vec::new();
    numbers(&document, "", &mut found);
    assert!(found.len() > 60, "the report has numbers to look at");
    for (path, number) in found {
        let rounded = (number * 1.0e6).round() / 1.0e6;
        assert!(
            number == rounded,
            "{path} is {number}, which has more than six decimals"
        );
    }
}

#[test]
fn a_damaged_file_gives_the_same_report_on_every_run() {
    if !tools_or_skip("a_damaged_file_gives_the_same_report_on_every_run") {
        return;
    }
    // Picture only, encoded with the default preset so that frames refer to
    // each other in both directions and the decoder has damage to repair.
    // With several decoding threads that repair differs from run to run;
    // the report must not.
    let mut recipe = Recipe::brief();
    recipe.audio = None;
    recipe.video_options = vec!["-c:v", "libx264", "-pix_fmt", "yuv420p"];
    let whole = recipe.build("to-damage");
    let mut data = std::fs::read(whole.path()).unwrap();
    // Flip one bit in each of 120 bytes spread over the media data, leaving
    // the index at the front of the file alone. A fixed sequence of
    // positions, so the damaged file is the same on every test run.
    let start = data.len() / 5;
    let span = (data.len() - start) as u64;
    let mut state: u64 = 0x2545_F491_4F6C_DD1D;
    for _ in 0..120 {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let at = start + ((state >> 33) % span) as usize;
        data[at] ^= 1 << ((state >> 29) & 7);
    }
    let clip = bytes("damaged.mp4", &data);
    let first = lint(clip.path(), &small_shorts(), &Options::default()).unwrap();
    assert!(
        codes(&first).contains(&"VL0103"),
        "the damage must show as decode errors: {:#?}",
        first.findings
    );
    assert_eq!(first.exit_code, 1);
    for run in 2..=4 {
        let again = lint(clip.path(), &small_shorts(), &Options::default()).unwrap();
        assert_eq!(first.to_json(), again.to_json(), "run {run} differs");
    }
}

#[test]
fn a_tool_that_takes_too_long_is_stopped() {
    if !tools_or_skip("a_tool_that_takes_too_long_is_stopped") {
        return;
    }
    let clip = Recipe::brief().build("timeout");
    let options = Options {
        timeout: Duration::from_nanos(1),
        ..Options::default()
    };
    let started = Instant::now();
    let err = lint(clip.path(), &small_shorts(), &options).unwrap_err();
    assert!(matches!(err, Error::Timeout { .. }), "{err:?}");
    assert_eq!(err.exit_code(), 2);
    assert!(started.elapsed() < Duration::from_secs(10));
}

#[test]
fn missing_or_wrong_tools_are_an_environment_error() {
    let clip = bytes("for-missing-tools.mp4", b"not empty");
    let options = Options {
        ffmpeg: Some("/no/such/ffmpeg".into()),
        ffprobe: Some("/no/such/ffprobe".into()),
        ..Options::default()
    };
    let err = lint(clip.path(), &small_shorts(), &options).unwrap_err();
    match &err {
        Error::ToolMissing { tools, .. } => assert_eq!(tools, &["ffmpeg", "ffprobe"]),
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!(err.exit_code(), 2);
    assert!(err.to_string().contains(vidlint::install_hint()));

    // A program that exists but is not ffmpeg must not be blamed on the file.
    let shell = std::path::Path::new("/bin/sh");
    if shell.is_file() {
        let options = Options {
            ffmpeg: Some(shell.into()),
            ffprobe: Some(shell.into()),
            ..Options::default()
        };
        let err = lint(clip.path(), &small_shorts(), &options).unwrap_err();
        assert!(matches!(err, Error::ToolMissing { .. }), "{err:?}");
    }
}

#[test]
fn missing_file_and_directory_are_input_errors() {
    let dir = scratch("a-directory");
    std::fs::create_dir_all(&dir).unwrap();
    for path in [scratch("does-not-exist.mp4"), dir.clone()] {
        let err = lint(&path, &small_shorts(), &Options::default()).unwrap_err();
        assert!(matches!(err, Error::Input { .. }), "{err:?}");
        assert_eq!(err.exit_code(), 2);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
