//! Text over picture frames that were drawn elsewhere: [`Overlay`] against the same frames made step by step without
//! its shortcuts, against ffmpeg, and through the `overlay` command.
#![cfg(all(feature = "text", feature = "bundled-fonts"))]

mod common;
use common::*;
use flatshade::{Fade, Frame, FrameRate, Overlay, RenderOptions, Renderer, Scene};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const SIZE: (usize, usize) = (160, 96);

/// Only text, on `background`: a label with an outline and a shadow that pops up and goes, one that slides out over the
/// left edge at positions between the pixels, one on top of both, and captions at the bottom edge.
fn text_scene(background: &str) -> Scene {
    parse(&TEXT_SCENE.replace("BACKGROUND", background))
}

const TEXT_SCENE: &str = r##"{
  "format": "flatshade/0.0",
  "meta": { "width": 160, "height": 96, "duration": 2.0, "fps": 30 },
  "style": { "background": "BACKGROUND", "outline": { "color": "#111111", "px": 1.5 } },
  "camera": { "fov": 30, "position": [0, 0, 30], "target": [0, 0, 0], "near": 1, "far": 200 },
  "objects": [
    { "id": "title", "type": "label", "text": "Flat\nshade", "pos": [0.5, 0.3],
      "font": { "family": "Poppins", "weight": 800, "size": 18 }, "letterSpacing": 1,
      "fill": "#ffd166", "stroke": "#0b132b", "strokePx": 2,
      "shadow": { "color": "#00000080", "blur": 4, "dy": 2 } },
    { "id": "slides", "type": "label", "text": "left", "pos": [0.31, 0.62],
      "font": { "family": "Poppins", "weight": 600, "size": 13 },
      "fill": "#2ec4b6", "stroke": "#ffffff", "strokePx": 1 },
    { "id": "top", "type": "label", "text": "over", "pos": [0.42, 0.44],
      "font": { "family": "Poppins", "weight": 600, "size": 11 },
      "fill": "#ffffff", "stroke": "#5b21b6", "strokePx": 1 }
  ],
  "timeline": [
    { "do": "pop-label", "target": "title", "at": 0.3, "dur": 0.3 },
    { "do": "tween", "target": "slides", "prop": "pos", "to": [-0.05, 0.6], "at": 0.7, "dur": 0.6, "ease": "linear" },
    { "do": "pop-label", "target": "top", "at": 0.9, "dur": 0.2 }
  ],
  "captions": {
    "style": {
      "font": { "family": "Poppins", "weight": 600, "size": 12 },
      "fill": "#ffffff", "stroke": "#161616", "strokePx": 1, "y": 0.95
    },
    "chunks": [
      { "words": [{ "text": "small", "start": 0.1 }, { "text": "push", "start": 0.5 }], "end": 0.95 },
      { "words": [{ "text": "lift", "start": 1.0 }], "end": 1.8 }
    ]
  }
}"##;

const FADES: [Fade; 2] = [
    Fade {
        out: false,
        start: 0.0,
        duration: 0.3,
        color: [0, 0, 0],
    },
    Fade {
        out: true,
        start: 1.6,
        duration: 0.35,
        color: [0x22, 0x30, 0x18],
    },
];

/// Picture frames of random pixels, an animation of sorts: most repeat the frame before, whole or but for a few pixels.
fn pictures(rng: &mut Rng, (w, h): (usize, usize), count: usize) -> Vec<Vec<u8>> {
    let mut frame = vec![0u8; w * h * 4];
    (0..count)
        .map(|k| {
            let share = if k == 0 {
                1.0
            } else {
                rng.pick(&[0.0, 0.0, 0.004, 0.02, 1.0])
            };
            for p in frame.chunks_exact_mut(4) {
                if rng.unit() < share {
                    p.copy_from_slice(&(rng.next() as u32).to_le_bytes());
                }
            }
            frame.clone()
        })
        .collect()
}

fn enlarged(picture: &[u8], width: usize) -> Vec<u8> {
    let block = SIZE.0 / width;
    let at = |x: usize, y: usize| (y / block * width + x / block) * 4;
    (0..SIZE.0 * SIZE.1)
        .flat_map(|i| {
            let k = at(i % SIZE.0, i / SIZE.0);
            [picture[k], picture[k + 1], picture[k + 2], 255]
        })
        .collect()
}

/// Every frame of the text scene on a background, as RGBA.
fn plates(background: &str) -> Vec<Vec<u8>> {
    let scene = text_scene(background);
    let rate = FrameRate::of(&scene);
    let (mut renderer, mut frame) = (Renderer::new(), Frame::default());
    (0..rate.frame_count(&scene))
        .map(|i| {
            renderer.render(
                &scene,
                rate.time_of(i),
                &RenderOptions::default(),
                &mut frame,
            );
            frame.rgba.clone()
        })
        .collect()
}

/// A frame as the module's documentation defines it, every pixel of it, with nothing kept from the frame before.
fn defined(picture: &[u8], black: &[u8], white: &[u8], fades: &[Fade], index: i64) -> Vec<u8> {
    let (w, h) = SIZE;
    let mut rgb = vec![[0i64; 3]; w * h];
    for (i, out) in rgb.iter_mut().enumerate() {
        for (c, out) in out.iter_mut().enumerate() {
            let (p, k, w) = (picture[i * 4 + c], black[i * 4 + c], white[i * 4 + c]);
            *out = (p as i64 * (w as i64 - k as i64).abs() / 255 + k as i64).min(255);
            for f in fades {
                let since = index - (f.start * 30.0).round() as i64;
                let length = (f.duration * 30.0).round() as i64;
                let done = (since * 65535 / length).clamp(0, 65535);
                let left = if f.out { 65535 - done } else { done };
                let colour = f.color[c] as i64;
                *out = ((colour << 16) + (*out - colour) * left + 32768) >> 16;
            }
        }
    }
    let mut yuv: Vec<u8> = (rgb.iter())
        .map(|[r, g, b]| {
            let bits15 = ((5983 * r + 20127 * g + 2032 * b + (0x801 << 8)) >> 9) * 2;
            ((bits15 + 64) >> 7) as u8
        })
        .collect();
    for weights in [[-3298, -11094, 14392], [14392, -13073, -1320]] {
        let pair = |x: usize, y: usize| {
            let (a, b) = (rgb[y * w + 2 * x], rgb[y * w + 2 * x + 1]);
            let sum: i64 = (0..3).map(|c| weights[c] * (a[c] + b[c])).sum();
            ((sum + (256 << 15) + (1 << 9)) >> 10) * 2
        };
        for y in 0..h as i64 / 2 {
            for x in 0..w / 2 {
                let taps = [-58, -172, 492, 1786, 1786, 492, -172, -58];
                let row = |k: usize| (2 * y - 3 + k as i64).clamp(0, h as i64 - 1) as usize;
                let sum: i64 = (0..8).map(|k| taps[k] * pair(x, row(k))).sum();
                yuv.push(((sum + (64 << 12)) >> 19).clamp(0, 255) as u8);
            }
        }
    }
    yuv
}

/// Where two frames differ first, for a message: the plane and the position in it.
fn first_difference(a: &[u8], b: &[u8]) -> Option<(usize, u8, u8)> {
    (0..a.len())
        .find(|&i| a[i] != b[i])
        .map(|i| (i, a[i], b[i]))
}

#[test]
fn a_frame_is_the_picture_with_the_text_on_it_whatever_came_before() {
    let scene = text_scene("#808080");
    let rate = FrameRate::of(&scene);
    let (black, white) = (plates("#000000"), plates("#ffffff"));
    let with_text = (black.iter().zip(&white))
        .filter(|(b, w)| b.iter().zip(*w).any(|(b, w)| b == w && *b != 255));
    assert!(
        with_text.count() > 40,
        "the scene shows text for most of its frames"
    );
    let mut rng = Rng(0x0E_41A7);
    for (block, fades) in [
        (1, &FADES[..]),
        (2, &[]),
        (4, &FADES),
        (8, &[]),
        (16, &FADES),
    ] {
        let size = (SIZE.0 / block, SIZE.1 / block);
        let pictures = pictures(&mut rng, size, black.len());
        let new = || Overlay::new(&scene, (size.0 as u32, size.1 as u32), rate, fades).unwrap();
        let mut in_order = new();
        for (i, picture) in pictures.iter().enumerate() {
            let want = defined(
                &enlarged(picture, size.0),
                &black[i],
                &white[i],
                fades,
                i as i64,
            );
            let got = in_order.frame(i, picture);
            assert_eq!(
                first_difference(got, &want),
                None,
                "block {block}, frame {i}"
            );
        }
        // backwards and with jumps, and on its own
        let mut jumps = new();
        for k in 0..20 {
            let i = if k < 8 {
                59 - 3 * k
            } else {
                rng.range(0, 59) as usize
            };
            let want = new().frame(i, &pictures[i]).to_vec();
            let got = jumps.frame(i, &pictures[i]);
            assert_eq!(
                first_difference(got, &want),
                None,
                "block {block}, jump {k} to frame {i}"
            );
        }
    }
}

#[test]
fn sizes_that_cannot_be_put_together_are_refused() {
    let scene = text_scene("#000000");
    let rate = FrameRate::of(&scene);
    for (w, h) in [(0, 0), (161, 96), (100, 96), (80, 96), (40, 48), (320, 192)] {
        let error = Overlay::new(&scene, (w, h), rate, &[])
            .err()
            .unwrap_or_else(|| panic!("{w}x{h} was taken"));
        assert!(error.contains(&format!("{w}x{h}")), "{error}");
    }
    let odd = parse(
        &TEXT_SCENE
            .replace("BACKGROUND", "#000000")
            .replace("\"height\": 96", "\"height\": 95"),
    );
    assert!(Overlay::new(&odd, (160, 95), rate, &[]).is_err_and(|e| e.contains("even")));
}

// ---- the command ----

const BIN: &str = env!("CARGO_BIN_EXE_flatshade");

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("flatshade-overlay-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("text.json"),
        TEXT_SCENE.replace("BACKGROUND", "#808080"),
    )
    .unwrap();
    dir
}

/// Runs a program with `stdin`; its exit code, what it wrote, and its messages.
fn run(program: &str, dir: &Path, args: &[&str], stdin: Vec<u8>) -> (i32, Vec<u8>, String) {
    let mut child = Command::new(program)
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("{program}: {e}"));
    let mut pipe = child.stdin.take().unwrap();
    // a program that refuses its input closes the pipe before all of it is written
    let writer = std::thread::spawn(move || drop(pipe.write_all(&stdin)));
    let out = child.wait_with_output().unwrap();
    writer.join().unwrap();
    let messages = String::from_utf8_lossy(&out.stderr).to_string();
    (out.status.code().unwrap_or(-1), out.stdout, messages)
}

/// Frames as `flatshade-gl render --packed` writes them.
fn packed(frames: &[Vec<u8>], (w, h): (usize, usize)) -> Vec<u8> {
    let words = |bytes: &[u8]| -> Vec<u32> {
        (bytes.chunks_exact(4))
            .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
            .collect()
    };
    let mut out = b"FSGLPACK".to_vec();
    out.extend(
        [w as u32, h as u32, frames.len() as u32]
            .iter()
            .flat_map(|v| v.to_le_bytes()),
    );
    let mut before = vec![0u32; w * h];
    for (k, frame) in frames.iter().enumerate() {
        let now = words(frame);
        let mut body = Vec::new();
        let mut at = 0;
        while at < now.len() {
            let same = (at..now.len()).take_while(|&i| now[i] == before[i]).count();
            let from = at + same;
            let changed = (from..now.len())
                .take_while(|&i| now[i] != before[i])
                .count();
            body.extend([same as u32, changed as u32]);
            body.extend(&now[from..from + changed]);
            at = from + changed;
        }
        let sum = now
            .iter()
            .fold(0x811c_9dc5u32, |h, p| (h ^ p).wrapping_mul(0x0100_0193));
        let head = [body.len() as u32, sum, u32::from(k == 0)];
        out.extend(head.iter().chain(&body).flat_map(|v| v.to_le_bytes()));
        before = now;
    }
    out
}

const FADE_OPTIONS: [&str; 4] = ["--fade", "in:0:0.3", "--fade", "out:1.6:0.35:#223018"];

#[cfg(feature = "cli")]
#[test]
fn raw_and_packed_pictures_give_the_same_frames() {
    let dir = scratch("inputs");
    let size = (40, 24);
    let frames = pictures(&mut Rng(77), size, 60);
    let args =
        |inputs: &[&'static str]| [&["overlay", "text.json"], inputs, &FADE_OPTIONS].concat();
    let (code, raw, messages) = run(BIN, &dir, &args(&["--picture", "40x24"]), frames.concat());
    assert_eq!(code, 0, "{messages}");
    assert_eq!(raw.len(), 60 * SIZE.0 * SIZE.1 * 3 / 2);
    let scene = text_scene("#808080");
    let mut overlay = Overlay::new(&scene, (40, 24), FrameRate::of(&scene), &FADES).unwrap();
    let want: Vec<u8> = (frames.iter().enumerate())
        .flat_map(|(i, p)| overlay.frame(i, p).to_vec())
        .collect();
    assert!(raw == want, "the command writes the frames of the library");

    // in one file, and in three that follow each other
    std::fs::write(dir.join("all"), packed(&frames, size)).unwrap();
    for (name, part) in [("a", 0..17), ("b", 17..18), ("c", 18..60)] {
        std::fs::write(dir.join(name), packed(&frames[part], size)).unwrap();
    }
    for files in [
        &["--packed", "all"][..],
        &["--packed", "a", "--packed", "b", "--packed", "c"],
    ] {
        let (code, out, messages) = run(BIN, &dir, &args(files), Vec::new());
        assert_eq!(code, 0, "{messages}");
        assert!(out == raw, "{files:?}");
    }
}

#[cfg(feature = "cli")]
#[test]
fn a_picture_that_is_not_whole_is_refused() {
    let dir = scratch("faults");
    let size = (40, 24);
    let frames = pictures(&mut Rng(78), size, 61);
    let refused = |inputs: &[&str], stdin: Vec<u8>, says: &str| {
        let (code, _, messages) = run(
            BIN,
            &dir,
            &[&["overlay", "text.json"], inputs].concat(),
            stdin,
        );
        assert!(
            code != 0 && messages.contains(says),
            "{inputs:?}: exit {code}, {messages}"
        );
    };
    refused(&["--picture", "40x24"], frames[..59].concat(), "59 of 60");
    refused(&["--picture", "40x24"], frames.concat(), "more than");
    refused(&["--picture", "30x24"], frames.concat(), "30x24");
    refused(&["--picture", "40"], Vec::new(), "WIDTHxHEIGHT");
    refused(&[], Vec::new(), "--packed");
    refused(
        &["--picture", "40x24", "--fade", "out:1"],
        frames.concat(),
        "--fade",
    );

    let file = |name: &str, bytes: &[u8]| std::fs::write(dir.join(name), bytes).unwrap();
    let whole = packed(&frames[..60], size);
    let input = ["--packed", "x"];
    file("x", &packed(&frames[..59], size));
    refused(&input, Vec::new(), "59 of the scene's 60");
    file("x", &packed(&frames, size));
    refused(&input, Vec::new(), "more than the scene's 60");
    file("x", &whole[..whole.len() - 4]);
    refused(&input, Vec::new(), "ends early");
    file("x", &[&whole[..], &[0; 4]].concat());
    refused(&input, Vec::new(), "more frames follow");
    file("x", b"something else entirely, but long enough");
    refused(&input, Vec::new(), "does not start as");
    refused(&["--packed", "missing"], Vec::new(), "cannot open");
    // one pixel of the first frame; its head is five words of the stream and three of the frame, then come two counts
    let mut damaged = whole.clone();
    damaged[10 * 4 + 5] ^= 1;
    file("x", &damaged);
    refused(&input, Vec::new(), "damaged");
    // another size in the second file
    file("x", &packed(&frames[..30], size));
    file("y", &packed(&pictures(&mut Rng(5), (80, 48), 30), (80, 48)));
    refused(&["--packed", "x", "--packed", "y"], Vec::new(), "80x48");
}

// ---- ffmpeg ----

/// The ffmpeg to compare with: `FLATSHADE_FFMPEG`, else the one on the path. Without one the test is skipped, unless
/// FLATSHADE_REQUIRE_FFMPEG=1 is set. It is always skipped off Apple silicon: ffmpeg's scaler has code of its own for
/// other systems, which may round a value differently.
fn ffmpeg_or_skip(test: &str) -> Option<String> {
    let note = |why: &str| {
        let _ = std::io::stderr()
            .lock()
            .write_all(format!("note: skipped {test}: {why}\n").as_bytes());
    };
    if !cfg!(all(target_arch = "aarch64", target_os = "macos")) {
        note("ffmpeg's scaler may have other code on this system");
        return None;
    }
    let name = std::env::var("FLATSHADE_FFMPEG").unwrap_or_else(|_| "ffmpeg".to_string());
    if Command::new(&name)
        .arg("-version")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        return Some(name);
    }
    let required = std::env::var_os("FLATSHADE_REQUIRE_FFMPEG").is_some_and(|v| v == "1");
    assert!(
        !required,
        "{test} needs ffmpeg and FLATSHADE_REQUIRE_FFMPEG=1 is set"
    );
    note(&format!("no {name}"));
    None
}

#[test]
fn the_frames_are_those_of_an_ffmpeg_filter_graph() {
    let Some(ffmpeg) = ffmpeg_or_skip("the_frames_are_those_of_an_ffmpeg_filter_graph") else {
        return;
    };
    let dir = scratch("ffmpeg");
    let (black, white) = (plates("#000000"), plates("#ffffff"));
    let frames = pictures(&mut Rng(79), (40, 24), black.len());
    let large: Vec<u8> = frames.iter().flat_map(|p| enlarged(p, 40)).collect();
    for (name, bytes) in [
        ("picture", large),
        ("black", black.concat()),
        ("white", white.concat()),
    ] {
        std::fs::write(dir.join(name), bytes).unwrap();
    }
    let raw = [
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgba",
        "-video_size",
        "160x96",
        "-framerate",
        "30",
        "-i",
    ];
    let graph = "[0:v]format=gbrp[p];[1:v]format=gbrp,split[k1][k2];[2:v]format=gbrp[w];\
                 [w][k1]blend=all_mode=difference[hole];[p][hole]blend=all_mode=multiply[held];\
                 [held][k2]blend=all_mode=addition,fade=t=in:st=0:d=0.3,\
                 fade=t=out:st=1.6:d=0.35:color=#223018,scale=out_color_matrix=bt709:out_range=tv,format=yuv420p[v]";
    let inputs = ["picture", "black", "white"]
        .iter()
        .flat_map(|f| [&raw[..], &[f]].concat());
    let args: Vec<&str> = ["-v", "error", "-nostdin"]
        .into_iter()
        .chain(inputs)
        .chain([
            "-filter_complex",
            graph,
            "-map",
            "[v]",
            "-f",
            "rawvideo",
            "-",
        ])
        .collect();
    let (code, want, messages) = run(&ffmpeg, &dir, &args, Vec::new());
    assert_eq!(code, 0, "{messages}");
    let frame_bytes = SIZE.0 * SIZE.1 * 3 / 2;
    assert_eq!(want.len(), black.len() * frame_bytes);

    let scene = text_scene("#808080");
    let mut overlay = Overlay::new(&scene, (40, 24), FrameRate::of(&scene), &FADES).unwrap();
    for (i, (picture, want)) in frames
        .iter()
        .zip(want.chunks_exact(frame_bytes))
        .enumerate()
    {
        let got = overlay.frame(i, picture);
        assert_eq!(first_difference(got, want), None, "frame {i}");
    }
}
