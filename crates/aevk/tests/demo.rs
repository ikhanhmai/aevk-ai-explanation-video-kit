//! `aevk demo`: what it writes, and that it writes nothing when something goes wrong.
//!
//! The renders are small (180x320, ten frames a second) to keep the suite fast.

mod common;

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::Duration;

use aevk::demo::{lint_profile, prepare_bundled, sha256_hex};
use aevk::Fps;
use common::*;
use flatshade::{render_frame, RenderOptions};

const WIDTH: u32 = 180;
const HEIGHT: u32 = 320;
const FPS: u32 = 10;
const FRAMES: usize = 60;

fn small(command: &mut Command) -> &mut Command {
    command.args([
        "--width",
        &WIDTH.to_string(),
        "--height",
        &HEIGHT.to_string(),
        "--fps",
        &FPS.to_string(),
    ])
}

fn fps() -> Fps {
    Fps::new(FPS, 1).unwrap()
}

fn vidlint_options(tools: &aevk::env::Tools) -> vidlint::Options {
    vidlint::Options {
        ffmpeg: Some(tools.ffmpeg.path.clone()),
        ffprobe: Some(tools.ffprobe.path.clone()),
        timeout: Duration::from_secs(120),
    }
}

/// One small demo, rendered once and looked at by several tests.
struct Rendered {
    dir: PathBuf,
    file: PathBuf,
    document: serde_json::Value,
}

fn rendered(test: &str) -> Option<&'static Rendered> {
    tools_or_skip(test)?;
    static DONE: OnceLock<Rendered> = OnceLock::new();
    Some(DONE.get_or_init(|| {
        let dir = scratch("demo-small");
        let file = dir.join("demo.mp4");
        let output = run(small(aevk().args(["demo", "--json", "--out"]).arg(&file)));
        assert_eq!(code(&output), 0, "{}\n{}", stdout(&output), stderr(&output));
        assert!(stderr(&output).is_empty(), "{}", stderr(&output));
        Rendered {
            document: json(&output),
            dir,
            file,
        }
    }))
}

#[test]
fn demo_at_reduced_size_writes_a_file_that_vidlint_passes() {
    let name = "demo_at_reduced_size_writes_a_file_that_vidlint_passes";
    let Some(made) = rendered(name) else { return };
    let tools = tools_or_skip(name).unwrap();
    // the file, and nothing else: no temporary file is left beside it
    assert_eq!(listing(&made.dir), ["demo.mp4"]);

    // an independent run of vidlint, with the profile the demo says it used
    let profile = lint_profile(WIDTH, HEIGHT, fps()).unwrap();
    let report = vidlint::lint(&made.file, &profile, &vidlint_options(tools)).unwrap();
    assert!(report.is_clean(), "{}", report.to_text());
    assert!(report.findings.is_empty(), "{}", report.to_text());

    // the delivery format
    let facts = &report.facts;
    let video = facts.video.as_ref().expect("a video stream");
    assert_eq!(video.codec, "h264");
    assert_eq!(video.profile.as_deref(), Some("High"));
    assert_eq!(video.pixel_format.as_deref(), Some("yuv420p"));
    assert_eq!((video.width, video.height), (WIDTH, HEIGHT));
    assert_eq!(video.frame_rate, vidlint::Rational::new(u64::from(FPS), 1));
    assert_eq!(video.frame_count, Some(FRAMES as u64));
    let audio = facts.audio.as_ref().expect("an audio stream");
    assert_eq!(audio.codec, "aac");
    assert_eq!(audio.sample_rate, Some(48_000));
    assert_eq!(audio.channels, Some(2));
    let container = facts.container.as_ref().expect("a container");
    assert_eq!(
        container.fast_start,
        Some(true),
        "the index is at the front"
    );
    let av = facts.av.as_ref().expect("both lengths");
    assert!(av.audio_minus_video_s.abs() <= 0.05, "{av:?}");

    // the only allowance the demo's profile makes is for the silent track
    let mut strict = vidlint::Profile::shorts();
    strict.set("width", &WIDTH.to_string()).unwrap();
    strict.set("height", &HEIGHT.to_string()).unwrap();
    strict.set("frame_rates", &fps().as_fraction()).unwrap();
    let report = vidlint::lint(&made.file, &strict, &vidlint_options(tools)).unwrap();
    let codes: Vec<&str> = report.findings.iter().map(|f| f.code).collect();
    assert_eq!(codes, ["VL0412", "VL0415"], "{}", report.to_text());
}

#[test]
fn the_json_report_describes_the_run() {
    let Some(made) = rendered("the_json_report_describes_the_run") else {
        return;
    };
    let document = &made.document;
    assert_eq!(document["command"], "demo");
    assert_eq!(document["ok"], true);
    assert_eq!(document["exit_code"], 0);
    assert!(document.get("error").is_none());
    assert_eq!(document["captions"]["words"], 12);
    assert_eq!(document["captions"]["chunks"], 6);
    assert_eq!(document["scene"]["width"], WIDTH);
    assert_eq!(document["scene"]["height"], HEIGHT);
    assert_eq!(document["scene"]["fps"], "10/1");
    assert_eq!(document["scene"]["frames"], FRAMES);
    assert_eq!(document["scene"]["duration_s"], 6.0);
    assert_eq!(document["layout"]["errors"], 0);
    // the report of the layout check is the renderer's, with its keys in snake case
    assert!(document["layout"]["entities"][0]["samples_drawn"].is_u64());
    assert!(document["layout"]["findings"][0]["pointer"].is_null());
    assert!(document["captions"]["warnings"]
        .as_array()
        .unwrap()
        .is_empty());
    assert_eq!(document["encode"]["frames"], FRAMES);
    assert_eq!(document["encode"]["video_encoder"], "libx264");
    assert_eq!(document["encode"]["audio_encoder"], "aac");
    assert_eq!(document["encode"]["narration"], false);
    assert_eq!(document["lint"]["passed"], true);
    assert_eq!(document["lint"]["errors"], 0);
    assert_eq!(document["lint"]["profile"], "shorts");
    let overrides: Vec<&str> = document["lint"]["overrides"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o.as_str().unwrap())
        .collect();
    assert_eq!(
        overrides,
        [
            "width=180",
            "height=320",
            "frame_rates=10/1",
            "severity.VL0412=off",
            "severity.VL0415=off"
        ]
    );
    let size = std::fs::metadata(&made.file).unwrap().len();
    assert!(size > 1000);
    assert_eq!(document["output"]["bytes"], size);
    assert_eq!(document["output"]["path"], path_str(&made.file));
    assert!(document["tools"]["ffmpeg"]["version"].is_string());
}

#[test]
fn the_reported_frame_hashes_are_those_of_the_renderer() {
    let Some(made) = rendered("the_reported_frame_hashes_are_those_of_the_renderer") else {
        return;
    };
    let prepared = prepare_bundled().unwrap();
    let options = RenderOptions {
        size: Some((WIDTH, HEIGHT)),
        ..RenderOptions::default()
    };
    for (key, index) in [("first_frame_sha256", 0), ("last_frame_sha256", FRAMES - 1)] {
        let frame = render_frame(&prepared.scene, fps().frame_rate().time_of(index), &options);
        assert_eq!(
            made.document["encode"][key],
            sha256_hex(&frame.rgba),
            "{key}"
        );
    }
    assert_ne!(
        made.document["encode"]["first_frame_sha256"],
        made.document["encode"]["last_frame_sha256"]
    );
}

#[test]
fn the_text_report_names_every_step_and_a_second_run_writes_the_same_bytes() {
    let name = "the_text_report_names_every_step_and_a_second_run_writes_the_same_bytes";
    let Some(made) = rendered(name) else { return };
    let dir = scratch("demo-text");
    let file = dir.join("again.mp4");
    // an existing file is replaced
    std::fs::write(&file, "an older file").unwrap();
    let output = run(small(
        aevk().args(["demo", "--threads", "1", "--out"]).arg(&file),
    ));
    let text = stdout(&output);
    assert_eq!(code(&output), 0, "{text}\n{}", stderr(&output));
    assert!(stderr(&output).is_empty());
    let labels: Vec<&str> = text
        .lines()
        .filter(|line| !line.starts_with(' '))
        .map(|line| line.split_whitespace().next().unwrap())
        .collect();
    assert_eq!(
        labels,
        ["tools", "captions", "scene", "layout", "render", "encoded", "lint", "wrote"]
    );
    for expected in [
        "captions  12 words in 6 chunks from the bundled word timeline\n",
        "scene     valid: 180x320, 6 s, 10 fps, 60 frames, 11 objects\n",
        "render    60 frames on 1 thread, piped to ffmpeg as raw RGBA\n",
        "          video  libx264: H.264 High, yuv420p, BT.709, crf 18, preset medium\n",
        "          audio  aac: silent stereo, 48 kHz. The demo has no narration yet.\n",
        "lint      passed: 0 errors, 0 warnings (vidlint, profile shorts; width=180 height=320 frame_rates=10/1 severity.VL0412=off severity.VL0415=off)\n",
    ] {
        assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
    }
    let bytes = std::fs::read(&file).unwrap();
    assert!(text.ends_with(&format!(
        "wrote     {} ({} bytes)\n",
        file.display(),
        bytes.len()
    )));
    assert_eq!(listing(&dir), ["again.mp4"]);

    // one render thread here, one per processor there: the same file
    assert_eq!(
        sha256_hex(&bytes),
        sha256_hex(&std::fs::read(&made.file).unwrap()),
        "two runs with the same ffmpeg must write the same bytes"
    );
}

/// What BT.709 or BT.601 make of an RGB colour, as limited-range Y, Cb, Cr.
fn ycbcr(rgb: [u8; 3], kr: f64, kb: f64) -> [f64; 3] {
    let [r, g, b] = rgb.map(|v| f64::from(v) / 255.0);
    let y = kr * r + (1.0 - kr - kb) * g + kb * b;
    [
        16.0 + 219.0 * y,
        128.0 + 224.0 * (b - y) / (2.0 * (1.0 - kb)),
        128.0 + 224.0 * (r - y) / (2.0 * (1.0 - kr)),
    ]
}

#[test]
fn colours_are_converted_with_the_bt709_matrix() {
    let name = "colours_are_converted_with_the_bt709_matrix";
    let Some(made) = rendered(name) else { return };
    let tools = tools_or_skip(name).unwrap();
    let (w, h) = (WIDTH as usize, HEIGHT as usize);

    // The first frame as the decoder gives it, without any conversion: planar Y, Cb, Cr.
    let mut url = std::ffi::OsString::from("file:");
    url.push(&made.file);
    let decoded = Command::new(&tools.ffmpeg.path)
        .args(["-hide_banner", "-nostdin", "-v", "error", "-i"])
        .arg(&url)
        .args([
            "-map",
            "0:v:0",
            "-frames:v",
            "1",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "yuv420p",
            "pipe:1",
        ])
        .stdin(Stdio::null())
        .output()
        .expect("run ffmpeg");
    assert!(
        decoded.status.success(),
        "{}",
        String::from_utf8_lossy(&decoded.stderr)
    );
    let (cw, ch) = (w / 2, h / 2);
    assert_eq!(decoded.stdout.len(), w * h + 2 * cw * ch);
    let (luma, chroma) = decoded.stdout.split_at(w * h);
    let (cb, cr) = chroma.split_at(cw * ch);

    // The same frame as it was rendered. The blue of the fluid is a large flat area.
    let prepared = prepare_bundled().unwrap();
    let options = RenderOptions {
        size: Some((WIDTH, HEIGHT)),
        ..RenderOptions::default()
    };
    let frame = render_frame(&prepared.scene, 0.0, &options);
    let fluid = [0x4a, 0xa3, 0xdf];
    let is_fluid = |x: usize, y: usize| frame.rgba[(y * w + x) * 4..][..3] == fluid;
    let mut sums = [0.0f64; 3];
    let mut count = 0.0;
    for y in 4..h - 4 {
        for x in 4..w - 4 {
            // well inside the area, so that neither the outline nor the halved chroma
            // resolution mixes another colour in
            let inside = (y - 4..=y + 4).all(|yy| (x - 4..=x + 4).all(|xx| is_fluid(xx, yy)));
            if inside {
                sums[0] += f64::from(luma[y * w + x]);
                sums[1] += f64::from(cb[(y / 2) * cw + x / 2]);
                sums[2] += f64::from(cr[(y / 2) * cw + x / 2]);
                count += 1.0;
            }
        }
    }
    assert!(count > 200.0, "only {count} pixels well inside the fluid");
    let stored = sums.map(|sum| sum / count);
    let bt709 = ycbcr(fluid, 0.2126, 0.0722);
    let bt601 = ycbcr(fluid, 0.299, 0.114);
    for channel in 0..3 {
        assert!(
            (stored[channel] - bt709[channel]).abs() < 1.5,
            "stored {stored:?}, BT.709 gives {bt709:?}"
        );
    }
    // The file is tagged BT.709; the easy mistake is to tag it so and convert with BT.601.
    assert!(
        (stored[0] - bt601[0]).abs() > 3.0 && (stored[1] - bt601[1]).abs() > 3.0,
        "stored {stored:?} is what BT.601 gives: {bt601:?}"
    );
}

#[test]
fn a_frame_rate_given_as_a_fraction_is_kept_exactly() {
    let name = "a_frame_rate_given_as_a_fraction_is_kept_exactly";
    let Some(tools) = tools_or_skip(name) else {
        return;
    };
    let dir = scratch("demo-fraction");
    let file = dir.join("ntsc.mp4");
    // 15000/1001 is half of the usual 30000/1001: 90 frames for six seconds
    let output = run(aevk()
        .args([
            "demo",
            "--json",
            "--width",
            "180",
            "--height",
            "320",
            "--fps",
            "15000/1001",
            "--out",
        ])
        .arg(&file));
    assert_eq!(code(&output), 0, "{}\n{}", stdout(&output), stderr(&output));
    let document = json(&output);
    assert_eq!(document["scene"]["fps"], "15000/1001");
    assert_eq!(document["scene"]["frames"], 90);
    assert_eq!(document["lint"]["passed"], true);
    let facts = vidlint::probe(&file, &vidlint_options(tools)).unwrap();
    let video = facts.video.unwrap();
    assert_eq!(video.frame_rate, vidlint::Rational::new(15000, 1001));
    assert_eq!(video.frame_count, Some(90));

    // A rate that is close to a common one stays what it is: 999/998 is not one frame a second.
    // If ffmpeg were left to estimate the rate, the lint would stop this run with VL0204.
    let file = dir.join("nearly-one.mp4");
    let output = run(aevk()
        .args([
            "demo", "--json", "--width", "180", "--height", "320", "--fps", "999/998", "--out",
        ])
        .arg(&file));
    assert_eq!(code(&output), 0, "{}\n{}", stdout(&output), stderr(&output));
    let document = json(&output);
    assert_eq!(document["scene"]["fps"], "999/998");
    assert_eq!(document["scene"]["frames"], 6);
    assert_eq!(document["lint"]["passed"], true);
    let video = vidlint::probe(&file, &vidlint_options(tools))
        .unwrap()
        .video
        .unwrap();
    assert_eq!(video.frame_rate, vidlint::Rational::new(999, 998));
    assert_eq!(video.frame_count, Some(6));
}

#[test]
fn demo_without_ffmpeg_exits_2_and_writes_nothing() {
    let dir = scratch("demo-none");
    let empty = dir.join("empty-path");
    let out = dir.join("out");
    std::fs::create_dir_all(&empty).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let output = run(small(
        aevk_without_tools(&empty)
            .args(["demo", "--out"])
            .arg(out.join("demo.mp4")),
    ));
    assert_eq!(code(&output), 2);
    assert!(stdout(&output).is_empty(), "{}", stdout(&output));
    let text = stderr(&output);
    assert!(
        text.starts_with("aevk: ffmpeg is needed and was not found: ffmpeg is not on PATH\n  fix: install ffmpeg: "),
        "{text}"
    );
    assert!(
        text.contains("ffprobe is needed and was not found"),
        "{text}"
    );
    assert!(
        text.ends_with("Run `aevk doctor` for the full table of checks.\n"),
        "{text}"
    );
    assert!(listing(&out).is_empty());

    let output = run(small(
        aevk_without_tools(&empty)
            .args(["demo", "--json", "--out"])
            .arg(out.join("demo.mp4")),
    ));
    assert_eq!(code(&output), 2);
    let document = json(&output);
    assert_eq!(document["ok"], false);
    assert_eq!(document["exit_code"], 2);
    assert_eq!(document["error"]["kind"], "environment");
    // with --json the message is on standard error as well
    assert!(stderr(&output).starts_with("aevk: ffmpeg is needed and was not found: "));
    assert_eq!(
        format!("aevk: {}\n", document["error"]["message"].as_str().unwrap()),
        stderr(&output)
    );
    assert!(listing(&out).is_empty());
}

#[test]
fn an_output_directory_that_does_not_exist_is_refused_before_any_work() {
    // No ffmpeg is on PATH here: the target is looked at before the programs are.
    let dir = scratch("demo-nodir");
    let target = dir.join("missing").join("demo.mp4");
    let output = run(aevk_without_tools(&dir)
        .args(["demo", "--out"])
        .arg(&target));
    assert_eq!(code(&output), 2);
    assert!(stdout(&output).is_empty());
    // the machine is the problem, not the command line: no pointer to the help
    assert_eq!(
        stderr(&output),
        format!(
            "aevk: cannot write {}: the directory {} does not exist\n",
            target.display(),
            dir.join("missing").display()
        )
    );
    assert!(listing(&dir).is_empty());

    let output = run(aevk_without_tools(&dir)
        .args(["demo", "--json", "--out"])
        .arg(&target));
    assert_eq!(code(&output), 2);
    let document = json(&output);
    assert_eq!(document["error"]["kind"], "output");
    assert_eq!(document.as_object().unwrap().len(), 4, "{document:#}");
    assert!(listing(&dir).is_empty());
}

#[test]
fn something_at_the_target_that_is_not_a_file_is_refused_before_any_work() {
    let dir = scratch("demo-not-a-file");
    std::fs::create_dir(dir.join("demo.mp4")).unwrap();
    // the default target, in the working directory
    let output = run(aevk_without_tools(&dir).arg("demo").current_dir(&dir));
    assert_eq!(code(&output), 2);
    assert!(stdout(&output).is_empty(), "{}", stdout(&output));
    assert_eq!(
        stderr(&output),
        "aevk: cannot write demo.mp4: it is a directory\n"
    );
    assert_eq!(listing(&dir), ["demo.mp4"]);

    #[cfg(unix)]
    {
        use std::os::unix::fs::FileTypeExt;
        let made = Command::new("mkfifo").arg(dir.join("pipe.mp4")).status();
        if made.is_ok_and(|status| status.success()) {
            let output = run(aevk_without_tools(&dir)
                .args(["demo", "-o", "pipe.mp4"])
                .current_dir(&dir));
            assert_eq!(code(&output), 2);
            assert!(stdout(&output).is_empty(), "{}", stdout(&output));
            assert_eq!(
                stderr(&output),
                "aevk: cannot write pipe.mp4: it is not a regular file but a device, a pipe or the like, and the video can only take the place of a file\n"
            );
            let kind = std::fs::symlink_metadata(dir.join("pipe.mp4"))
                .unwrap()
                .file_type();
            assert!(kind.is_fifo(), "the pipe was replaced");
        }
        // a link to a name that can only be a directory, where there is none: the video could
        // be encoded beside that name, and could not be renamed onto it
        std::os::unix::fs::symlink("videos/", dir.join("link.mp4")).unwrap();
        let before = listing(&dir);
        let output = run(aevk_without_tools(&dir)
            .args(["demo", "-o", "link.mp4"])
            .current_dir(&dir));
        assert_eq!(code(&output), 2);
        assert!(stdout(&output).is_empty(), "{}", stdout(&output));
        assert_eq!(
            stderr(&output),
            "aevk: cannot write link.mp4: the symbolic link there leads to videos/, a name that ends like a directory; a file name is needed\n"
        );
        assert_eq!(listing(&dir), before);
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_directory_that_takes_no_files_stops_the_demo_at_once() {
    // /proc/self is a directory in which no file can be created, whoever asks. The demo has to
    // find that out at once, and not when the encoder is started, after the layout check.
    if !std::path::Path::new("/proc/self").is_dir() {
        return; // no /proc on this machine: nothing to try it with
    }
    let dir = scratch("demo-unwritable");
    let started = std::time::Instant::now();
    let output = run(small(aevk_without_tools(&dir).args([
        "demo",
        "--out",
        "/proc/self/demo.mp4",
    ])));
    let took = started.elapsed();
    assert_eq!(code(&output), 2);
    // not one step was reported: nothing was looked for, loaded or checked before
    assert!(stdout(&output).is_empty(), "{}", stdout(&output));
    assert_eq!(
        stderr(&output),
        "aevk: cannot write /proc/self/demo.mp4: no file can be created in the directory /proc/self\n"
    );
    assert!(took < Duration::from_secs(5), "took {took:?}");
}

#[test]
fn an_output_name_that_ends_like_a_directory_is_refused_before_any_work() {
    // Nothing can be renamed onto such a name. Without this check everything would be rendered,
    // encoded and linted, and only the rename at the very end would fail.
    let dir = scratch("demo-trailing-separator");
    for name in ["demo.mp4/", "demo.mp4/."] {
        let output = run(small(aevk().args(["demo", "--out", name])).current_dir(&dir));
        assert_eq!(code(&output), 2, "{name}");
        assert!(stdout(&output).is_empty(), "{name}: {}", stdout(&output));
        assert_eq!(
            stderr(&output),
            format!(
                "aevk: --out {name}: the name ends like a directory; give the name of a file\nTry 'aevk demo --help'.\n"
            )
        );
        assert!(listing(&dir).is_empty(), "{name}: {:?}", listing(&dir));
    }
}

#[test]
fn a_file_argument_is_answered_with_where_to_render_a_scene_of_ones_own() {
    let dir = scratch("demo-file-argument");
    let output = run(aevk().args(["demo", "my-scene.json"]).current_dir(&dir));
    assert_eq!(code(&output), 2);
    assert!(stdout(&output).is_empty());
    assert_eq!(
        stderr(&output),
        "aevk: unexpected argument \"my-scene.json\": aevk demo renders only the bundled scene; to render a scene of your own, use the flatshade command\nTry 'aevk demo --help'.\n"
    );
    assert!(listing(&dir).is_empty());
}

#[test]
fn the_short_form_of_out_and_a_name_with_a_line_break() {
    let name = "the_short_form_of_out_and_a_name_with_a_line_break";
    if tools_or_skip(name).is_none() {
        return;
    }
    let dir = scratch("demo-short-out");
    // a line break cannot be in a Windows file name; a tab cannot either
    let file_name = if cfg!(windows) {
        "plain.mp4"
    } else {
        "two\nlines\tand a tab.mp4"
    };
    let shown = file_name
        .replace('\n', "\\u{000a}")
        .replace('\t', "\\u{0009}");
    let output = run(small(aevk().args(["demo", "-o", file_name])).current_dir(&dir));
    let text = stdout(&output);
    assert_eq!(code(&output), 0, "{text}\n{}", stderr(&output));
    assert_eq!(listing(&dir), [file_name]);
    let bytes = std::fs::metadata(dir.join(file_name)).unwrap().len();
    // the name is on the one line of its step, and no line of the report is broken by it
    assert!(
        text.ends_with(&format!("\nwrote     {shown} ({bytes} bytes)\n")),
        "{text}"
    );
    let labels: Vec<&str> = text
        .lines()
        .filter(|line| !line.starts_with(' '))
        .map(|line| line.split_whitespace().next().unwrap())
        .collect();
    assert_eq!(
        labels,
        ["tools", "captions", "scene", "layout", "render", "encoded", "lint", "wrote"]
    );
    // the JSON report has the name exactly
    let output = run(small(aevk().args(["demo", "--json", "-o", file_name])).current_dir(&dir));
    assert_eq!(code(&output), 0, "{}", stderr(&output));
    assert_eq!(json(&output)["output"]["path"], file_name);

    // both forms at once are the same option twice
    let output = run(aevk()
        .args(["demo", "-o", "a.mp4", "--out", "b.mp4"])
        .current_dir(&dir));
    assert_eq!(code(&output), 2);
    assert_eq!(
        stderr(&output),
        "aevk: --out given more than once\nTry 'aevk demo --help'.\n"
    );
    assert_eq!(listing(&dir), [file_name]);
}

#[cfg(unix)]
#[test]
fn the_demo_follows_a_link_and_keeps_the_permissions_of_the_file_it_replaces() {
    use std::os::unix::fs::PermissionsExt;
    let name = "the_demo_follows_a_link_and_keeps_the_permissions_of_the_file_it_replaces";
    if tools_or_skip(name).is_none() {
        return;
    }
    let dir = scratch("demo-link");
    std::fs::create_dir(dir.join("real")).unwrap();
    let real = dir.join("real").join("target.mp4");
    std::fs::write(&real, "old").unwrap();
    std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o600)).unwrap();
    std::os::unix::fs::symlink("real/target.mp4", dir.join("link.mp4")).unwrap();

    let output = run(small(aevk().args(["demo", "--out", "link.mp4"])).current_dir(&dir));
    assert_eq!(code(&output), 0, "{}", stderr(&output));
    let link = std::fs::symlink_metadata(dir.join("link.mp4")).unwrap();
    assert!(link.file_type().is_symlink(), "the link was replaced");
    let replaced = std::fs::metadata(&real).unwrap();
    assert!(
        replaced.len() > 1000,
        "the file the link names is the video"
    );
    assert_eq!(replaced.permissions().mode() & 0o777, 0o600);
    assert_eq!(listing(&dir), ["link.mp4", "real"]);
    assert_eq!(listing(&dir.join("real")), ["target.mp4"]);
    // the report names the file as it was asked for
    assert!(
        stdout(&output).ends_with(&format!("wrote     link.mp4 ({} bytes)\n", replaced.len())),
        "{}",
        stdout(&output)
    );
}

#[cfg(target_os = "linux")]
#[test]
fn a_report_that_cannot_be_printed_is_exit_code_2_and_says_the_video_was_written() {
    let name = "a_report_that_cannot_be_printed_is_exit_code_2_and_says_the_video_was_written";
    if tools_or_skip(name).is_none() {
        return;
    }
    let dir = scratch("demo-full-stdout");
    // the same in both modes: the video is made, and the exit code says the report was not
    for (mode, file) in [(None, "text.mp4"), (Some("--json"), "json.mp4")] {
        let Some(full) = full_device() else {
            return; // no /dev/full on this machine
        };
        let mut command = aevk();
        command.args(["demo", "--out", file]).args(mode);
        let output = run(small(&mut command).current_dir(&dir).stdout(full));
        assert_eq!(code(&output), 2, "{file}: {}", stderr(&output));
        let message = stderr(&output);
        assert!(
            message.starts_with("aevk: cannot write to standard output: "),
            "{file}: {message}"
        );
        assert!(
            message.ends_with(&format!("; the video was written to {file}\n")),
            "{file}: {message}"
        );
        assert_eq!(message.lines().count(), 1, "{message}");
        assert!(std::fs::metadata(dir.join(file)).unwrap().len() > 1000);
    }
    assert_eq!(listing(&dir), ["json.mp4", "text.mp4"]);

    // a run that fails says what failed and that the report could not be printed, and does
    // not say that a video was written
    let full = full_device().unwrap();
    let output = run(aevk()
        .args(["demo", "--width", "90", "--height", "320", "--fps", "10"])
        .args(["--out", "narrow.mp4"])
        .current_dir(&dir)
        .stdout(full));
    assert_eq!(code(&output), 2, "{}", stderr(&output));
    let message = stderr(&output);
    assert!(
        message.starts_with("aevk: the layout check found "),
        "{message}"
    );
    assert!(
        message.contains("\naevk: cannot write to standard output: "),
        "{message}"
    );
    assert!(!message.contains("the video was written"), "{message}");
    assert_eq!(listing(&dir), ["json.mp4", "text.mp4"]);
}

#[cfg(unix)]
#[test]
fn a_reader_that_goes_away_does_not_stop_the_demo() {
    use std::io::Read;
    let name = "a_reader_that_goes_away_does_not_stop_the_demo";
    if tools_or_skip(name).is_none() {
        return;
    }
    let dir = scratch("demo-closed-pipe");
    // as in `aevk demo | head -1`: the first line is read and the pipe is closed
    let mut child = small(aevk().args(["demo", "--out", "piped.mp4"]))
        .current_dir(&dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run aevk");
    let mut first = [0u8; 5];
    let mut reader = child.stdout.take().unwrap();
    reader.read_exact(&mut first).unwrap();
    assert_eq!(&first, b"tools");
    drop(reader);
    let output = child.wait_with_output().unwrap();
    assert_eq!(code(&output), 0, "{}", stderr(&output));
    assert!(stderr(&output).is_empty(), "{}", stderr(&output));
    assert_eq!(listing(&dir), ["piped.mp4"]);
    assert!(std::fs::metadata(dir.join("piped.mp4")).unwrap().len() > 1000);
}

#[cfg(unix)]
mod with_stand_ins {
    use super::*;
    use std::path::Path;
    use std::time::Instant;

    /// `aevk demo` at the small size with a stand-in ffmpeg, writing into `out_dir`.
    fn demo(ffmpeg: &Path, ffprobe: &Path, out_dir: &Path, log: &Path) -> Command {
        let mut command = aevk();
        command
            .arg("demo")
            .arg("--ffmpeg")
            .arg(ffmpeg)
            .arg("--ffprobe")
            .arg(ffprobe)
            .arg("--out")
            .arg(out_dir.join("demo.mp4"))
            .env("AEVK_TEST_LOG", log);
        small(&mut command);
        command
    }

    fn dirs(name: &str) -> (PathBuf, PathBuf) {
        let dir = scratch(name);
        let out = dir.join("out");
        std::fs::create_dir_all(&out).unwrap();
        (out, dir.join("encoder-saw.log"))
    }

    #[test]
    fn the_temporary_file_is_gone_after_a_forced_encoder_failure() {
        let tools = stand_ins();
        let (out, log) = dirs("demo-encoder-fails");
        let output = run(&mut demo(
            &tools.ffmpeg_that_fails,
            &tools.ffprobe,
            &out,
            &log,
        ));
        assert_eq!(code(&output), 2, "{}", stderr(&output));
        // the steps before the encode were reported, and then one message
        let text = stdout(&output);
        assert!(text.contains("render    60 frames on "), "{text}");
        assert!(
            !text.contains("encoded") && !text.contains("wrote"),
            "{text}"
        );
        let message = stderr(&output);
        assert!(
            message.starts_with(
                "aevk: ffmpeg stopped while frame 1 of 60 was written (exit status 1): "
            ),
            "{message}"
        );
        assert!(
            message.ends_with("the stand-in encoder gave up\n"),
            "{message}"
        );
        assert_eq!(message.lines().count(), 1, "{message}");

        // While it ran, the encoder was writing to a temporary name beside the target ...
        let seen = std::fs::read_to_string(&log).expect("the stand-in saw its output file");
        let seen = Path::new(seen.trim());
        assert_eq!(seen.parent(), Some(out.as_path()));
        let name = seen.file_name().unwrap().to_string_lossy();
        assert!(
            name.starts_with(".demo.mp4.") && name.ends_with(".tmp"),
            "{name}"
        );
        // ... and now neither that file nor the target exists.
        assert!(listing(&out).is_empty(), "{:?}", listing(&out));
    }

    #[test]
    fn a_file_that_is_already_there_survives_a_failed_run() {
        let tools = stand_ins();
        let (out, log) = dirs("demo-keeps-old");
        std::fs::write(out.join("demo.mp4"), "the file from last time").unwrap();
        let output = run(&mut demo(
            &tools.ffmpeg_that_fails,
            &tools.ffprobe,
            &out,
            &log,
        ));
        assert_eq!(code(&output), 2);
        assert_eq!(listing(&out), ["demo.mp4"]);
        assert_eq!(
            std::fs::read_to_string(out.join("demo.mp4")).unwrap(),
            "the file from last time"
        );
    }

    #[test]
    fn a_stalled_encoder_is_stopped_at_the_time_limit() {
        let tools = stand_ins();
        let (out, log) = dirs("demo-encoder-stalls");
        let pid_file = out.with_file_name("encoder.pid");
        let started = Instant::now();
        let output = run(demo(&tools.ffmpeg_that_stalls, &tools.ffprobe, &out, &log)
            .args(["--timeout", "2", "--json"])
            .env("AEVK_TEST_PID", &pid_file));
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "took {:?}",
            started.elapsed()
        );
        assert_eq!(code(&output), 2);
        assert_eq!(
            stderr(&output),
            "aevk: ffmpeg did not finish within 2 s and was stopped; raise --timeout if the machine is slow\n"
        );
        let document = json(&output);
        assert_eq!(document["error"]["kind"], "environment");
        assert_eq!(
            document["error"]["message"],
            "ffmpeg did not finish within 2 s and was stopped; raise --timeout if the machine is slow"
        );
        assert_eq!(document["exit_code"], 2);
        // a run that could not do its work has the error and no results, not even of the steps
        // that were finished
        let mut keys: Vec<&str> = document
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort();
        assert_eq!(keys, ["command", "error", "exit_code", "ok"]);
        assert!(listing(&out).is_empty(), "{:?}", listing(&out));

        // The encoder was killed, not left running: the stand-in wrote down its process id, and
        // on Linux a process that is gone has no directory under /proc.
        let pid = std::fs::read_to_string(&pid_file).expect("the stand-in ran");
        let pid: u32 = pid.trim().parse().expect("a process id");
        if cfg!(target_os = "linux") {
            assert!(
                !Path::new(&format!("/proc/{pid}")).exists(),
                "the stalled encoder {pid} is still running"
            );
        }
    }

    #[test]
    fn a_wrapper_that_leaves_its_process_behind_cannot_hold_the_demo_open() {
        let tools = stand_ins();
        let (out, log) = dirs("demo-wrapper-stalls");
        let started = Instant::now();
        let output = run(demo(
            &tools.ffmpeg_wrapper_that_stalls,
            &tools.ffprobe,
            &out,
            &log,
        )
        .args(["--timeout", "2"]));
        // The process the wrapper started holds the pipe for 30 s. The demo must not wait for it.
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "took {:?}",
            started.elapsed()
        );
        assert_eq!(code(&output), 2);
        assert_eq!(
            stderr(&output),
            "aevk: ffmpeg did not finish within 2 s and was stopped; raise --timeout if the machine is slow\n"
        );
        assert!(listing(&out).is_empty(), "{:?}", listing(&out));
    }

    #[test]
    fn an_encoder_that_reports_success_without_a_file_is_not_believed() {
        let tools = stand_ins();
        let (out, log) = dirs("demo-encoder-writes-nothing");
        let output = run(&mut demo(
            &tools.ffmpeg_that_writes_nothing,
            &tools.ffprobe,
            &out,
            &log,
        ));
        assert_eq!(code(&output), 2);
        assert_eq!(
            stderr(&output),
            "aevk: ffmpeg reported success but wrote an empty file\n"
        );
        assert!(listing(&out).is_empty());

        // an encoder that exits early is the same kind of error
        let output = run(demo(&tools.ffmpeg_that_fails, &tools.ffprobe, &out, &log).arg("--json"));
        assert_eq!(code(&output), 2);
        assert_eq!(json(&output)["error"]["kind"], "environment");
        assert!(listing(&out).is_empty());
    }

    #[test]
    fn a_file_that_fails_the_lint_is_not_given_its_name() {
        let name = "a_file_that_fails_the_lint_is_not_given_its_name";
        // the lint needs a real ffprobe to tell that the file is not a video
        let Some(real) = tools_or_skip(name) else {
            return;
        };
        let tools = stand_ins();
        let (out, log) = dirs("demo-lint-fails");
        let output = run(demo(
            &tools.ffmpeg_that_writes_rubbish,
            &real.ffprobe.path,
            &out,
            &log,
        )
        .arg("--json"));
        assert_eq!(code(&output), 1, "{}", stderr(&output));
        let document = json(&output);
        assert_eq!(document["ok"], false);
        assert_eq!(document["exit_code"], 1);
        // a check that found problems is not an error: the findings are the report
        assert!(document.get("error").is_none(), "{document:#}");
        assert_eq!(document["lint"]["passed"], false);
        assert_eq!(document["lint"]["findings"][0]["code"], "VL0101");
        assert_eq!(document["lint"]["findings"][0]["severity"], "error");
        assert!(document["encode"]["frames"].is_u64());
        assert!(document.get("output").is_none());
        let message = stderr(&output);
        assert!(
            message.starts_with("aevk: the encoded file did not pass the lint (1 error), so "),
            "{message}"
        );
        assert!(message.ends_with("demo.mp4 was not written\n"), "{message}");
        assert!(listing(&out).is_empty(), "{:?}", listing(&out));
    }

    #[test]
    fn a_size_the_layout_check_refuses_is_not_rendered() {
        let tools = stand_ins();
        let (out, log) = dirs("demo-layout");
        // half as wide as the scene's shape allows: captions and a label leave the frame
        let mut command = aevk();
        command
            .args(["demo", "--width", "90", "--height", "320", "--fps", "10"])
            .arg("--ffmpeg")
            .arg(&tools.ffmpeg_that_fails)
            .arg("--ffprobe")
            .arg(&tools.ffprobe)
            .arg("--out")
            .arg(out.join("demo.mp4"))
            .env("AEVK_TEST_LOG", &log);
        let output = run(&mut command);
        assert_eq!(code(&output), 1, "{}", stderr(&output));
        let text = stdout(&output);
        assert!(text.contains("\nlayout    "), "{text}");
        assert!(
            text.contains("          error   FS0503 off-frame       captions: "),
            "{text}"
        );
        assert!(!text.contains("\nrender"), "{text}");
        let message = stderr(&output);
        assert!(
            message.starts_with("aevk: the layout check found "),
            "{message}"
        );
        assert!(
            message.ends_with(
                "at 90x320, so nothing was rendered; the bundled scene is laid out for 1080x1920: keep that shape, for example --width 540 --height 960\n"
            ),
            "{message}"
        );
        // the encoder was never started
        assert!(!log.exists());
        assert!(listing(&out).is_empty());

        let output = run(command.arg("--json"));
        assert_eq!(code(&output), 1);
        let document = json(&output);
        assert_eq!(document["ok"], false);
        assert_eq!(document["exit_code"], 1);
        // not an error: the findings of the layout check are the report
        assert!(document.get("error").is_none(), "{document:#}");
        assert!(document["layout"]["errors"].as_u64().unwrap() > 0);
        assert_eq!(document["layout"]["ok"], false);
        let findings = document["layout"]["findings"].as_array().unwrap();
        // a caption that does not fit is reported for its chunk, with a pointer to it
        let caption = findings
            .iter()
            .find(|f| f["entity"] == "captions")
            .expect("a caption finding");
        assert!(
            caption["pointer"]
                .as_str()
                .is_some_and(|p| p.starts_with("/captions/chunks/")),
            "{caption:#}"
        );
        assert_eq!(caption["severity"], "error");
        assert!(document.get("encode").is_none());
        // the message is on standard error in this mode too
        assert!(stderr(&output).starts_with("aevk: the layout check found "));
        assert!(listing(&out).is_empty());
    }

    #[test]
    fn an_ffprobe_that_prints_something_else_is_a_problem_of_the_machine() {
        // The lint runs ffprobe on the encoded file. An ffprobe that answers `-version` and then
        // prints what ffprobe never prints is a fault of the program that is installed: exit
        // code 2, and not 3 as if aevk had a fault.
        let name = "an_ffprobe_that_prints_something_else_is_a_problem_of_the_machine";
        let Some(real) = tools_or_skip(name) else {
            return;
        };
        let tools = stand_ins();
        let (out, log) = dirs("demo-broken-ffprobe");
        let output = run(demo(
            &real.ffmpeg.path,
            &tools.ffprobe_that_prints_rubbish,
            &out,
            &log,
        )
        .arg("--json"));
        assert_eq!(code(&output), 2, "{}", stderr(&output));
        let document = json(&output);
        assert_eq!(document["error"]["kind"], "environment");
        let message = document["error"]["message"].as_str().unwrap();
        assert!(message.starts_with("the lint stopped: "), "{message}");
        assert!(
            message.contains("ffprobe-rubbish did not print what ffprobe prints"),
            "{message}"
        );
        assert!(!message.contains("internal error"), "{message}");
        assert_eq!(stderr(&output), format!("aevk: {message}\n"));
        assert!(listing(&out).is_empty(), "{:?}", listing(&out));
    }
}
