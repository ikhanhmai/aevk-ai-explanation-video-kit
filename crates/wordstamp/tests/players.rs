//! The exported files, read by a real subtitle reader and drawn by a real renderer.
//!
//! These tests run `ffmpeg` (its SubRip and WebVTT readers, and libass through the `ass` filter).
//! Where ffmpeg is not installed, or was built without libass, or no font can be found, they print
//! a note and pass without checking anything.

mod common;
use common::*;
use std::path::Path;
use wordstamp::{ass, chunk, srt, webvtt, AssOptions, ChunkOptions, MaxWords, Timeline};

/// Says why a test checked nothing. Written straight to standard error, so that the note is seen
/// in an ordinary `cargo test` run and not only with `--nocapture`.
fn skip(test: &str, why: &str) {
    use std::io::Write;
    let _ = writeln!(std::io::stderr(), "note: {test} skipped: {why}");
}

/// Captions as ffmpeg reads them from `file` and writes them back as SubRip: start, end, text.
fn read_with_ffmpeg(dir: &Path, file: &str) -> Vec<(String, String, String)> {
    let output = ffmpeg()
        .unwrap()
        .current_dir(dir)
        .args(["-i", file, "-f", "srt", "-"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "ffmpeg could not read {file}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8(output.stdout)
        .unwrap()
        .replace("\r\n", "\n");
    text.split("\n\n")
        .filter(|block| !block.trim().is_empty())
        .map(|block| {
            let mut lines = block.trim_matches('\n').lines();
            let _number = lines.next().unwrap();
            let (start, end) = lines.next().unwrap().split_once(" --> ").unwrap();
            let text: Vec<&str> = lines.collect();
            (start.to_string(), end.to_string(), text.join("\n"))
        })
        .collect()
}

#[test]
fn ffmpeg_reads_the_srt_and_webvtt_exports_with_the_same_times_and_words() {
    let test = "ffmpeg_reads_the_srt_and_webvtt_exports_with_the_same_times_and_words";
    if ffmpeg().is_none() {
        return skip(test, "ffmpeg is not installed");
    }
    let dir = scratch("players-read");
    for (name, options) in [
        ("chunks", ChunkOptions::default()),
        (
            "words",
            ChunkOptions {
                max_words: MaxWords::One,
                ..ChunkOptions::default()
            },
        ),
    ] {
        let chunks = chunk(&lift(), &options);
        let wanted: Vec<(String, String, String)> = parse_srt(&srt(&chunks).text)
            .into_iter()
            .map(|cue| {
                let stamp = |ms: u64| {
                    format!(
                        "{:02}:{:02}:{:02},{:03}",
                        ms / 3_600_000,
                        ms / 60_000 % 60,
                        ms / 1000 % 60,
                        ms % 1000
                    )
                };
                (stamp(cue.start_ms), stamp(cue.end_ms), cue.text)
            })
            .collect();
        assert_eq!(wanted.len(), chunks.chunks().len());

        let srt_file = format!("{name}.srt");
        std::fs::write(dir.join(&srt_file), srt(&chunks).text).unwrap();
        assert_eq!(read_with_ffmpeg(&dir, &srt_file), wanted, "{srt_file}");

        let vtt_file = format!("{name}.vtt");
        std::fs::write(dir.join(&vtt_file), webvtt(&chunks).text).unwrap();
        assert_eq!(read_with_ffmpeg(&dir, &vtt_file), wanted, "{vtt_file}");
    }
}

#[test]
fn ffmpeg_reads_a_word_with_an_arrow_as_text() {
    let test = "ffmpeg_reads_a_word_with_an_arrow_as_text";
    if ffmpeg().is_none() {
        return skip(test, "ffmpeg is not installed");
    }
    let dir = scratch("players-arrow");
    let t = timeline(&[&[
        ("a-->b", 0.5, 0.9),
        ("-->", 2.0, 2.4),
        ("R&D", 4.0, 4.4),
        ("plain", 6.0, 6.4),
    ]]);
    let chunks = chunk(&t, &ChunkOptions::default());
    std::fs::write(dir.join("arrow.srt"), srt(&chunks).text).unwrap();
    std::fs::write(dir.join("arrow.vtt"), webvtt(&chunks).text).unwrap();
    for file in ["arrow.srt", "arrow.vtt"] {
        let read = read_with_ffmpeg(&dir, file);
        let texts: Vec<&str> = read.iter().map(|(_, _, text)| text.as_str()).collect();
        assert_eq!(texts, ["a-->b", "-->", "R&D", "plain"], "{file}");
        assert_eq!(read[1].0, "00:00:02,000", "{file}");
    }
}

/// Frames of `captions.ass` drawn by libass over black, as rows of 8-bit grey.
struct Frames {
    width: usize,
    height: usize,
    fps: usize,
    data: Vec<u8>,
}

impl Frames {
    fn frame(&self, seconds: f64) -> &[u8] {
        let index = (seconds * self.fps as f64).round() as usize;
        let size = self.width * self.height;
        &self.data[index * size..(index + 1) * size]
    }

    /// The number of bright pixels at a time: the fill of the text, which is white.
    fn ink(&self, seconds: f64) -> usize {
        self.frame(seconds).iter().filter(|&&v| v > 128).count()
    }

    /// The bounding box of the bright pixels: left, top, width, height.
    fn bounds(&self, seconds: f64) -> Option<(usize, usize, usize, usize)> {
        let frame = self.frame(seconds);
        let mut bright = (0..frame.len()).filter(|&i| frame[i] > 128).peekable();
        bright.peek()?;
        let (mut left, mut right, mut top, mut bottom) = (usize::MAX, 0, usize::MAX, 0);
        for i in bright {
            let (x, y) = (i % self.width, i / self.width);
            left = left.min(x);
            right = right.max(x);
            top = top.min(y);
            bottom = bottom.max(y);
        }
        Some((left, top, right - left + 1, bottom - top + 1))
    }
}

/// Whether the installed ffmpeg lists a filter called `ass`.
fn has_ass_filter() -> bool {
    let Some(mut command) = ffmpeg() else {
        return false;
    };
    let Ok(output) = command.arg("-filters").output() else {
        return false;
    };
    // Each filter is a line of the form ` T.. name  in->out  description`.
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .any(|line| line.split_whitespace().nth(1) == Some("ass"))
}

/// Draws the ASS export of a timeline with ffmpeg. `None`, with a note, when that cannot be done
/// on this machine.
fn draw(test: &str, timeline: &Timeline, options: &ChunkOptions, seconds: u32) -> Option<Frames> {
    let Some(mut command) = ffmpeg() else {
        skip(test, "ffmpeg is not installed");
        return None;
    };
    if !has_ass_filter() {
        skip(
            test,
            "this ffmpeg has no ass filter (it was built without libass)",
        );
        return None;
    }
    let (width, height, fps) = (320usize, 180usize, 50usize);
    let dir = scratch(&format!("players-{test}"));
    let export = ass(
        &chunk(timeline, options),
        &AssOptions {
            play_res: (width as u32, height as u32),
            font_size: 40,
            margin_v: Some(60),
            ..AssOptions::default()
        },
    )
    .unwrap();
    std::fs::write(dir.join("captions.ass"), export.text).unwrap();
    let output = command
        .current_dir(&dir)
        .args(["-f", "lavfi", "-i"])
        .arg(format!(
            "color=c=black:s={width}x{height}:r={fps}:d={seconds}"
        ))
        .args([
            "-vf",
            "ass=filename=captions.ass",
            "-pix_fmt",
            "gray",
            "-f",
            "rawvideo",
            "-",
        ])
        .output()
        .unwrap();
    if !output.status.success() {
        let message = String::from_utf8_lossy(&output.stderr);
        // an ffmpeg built without libass, or without the test source used as the picture
        for missing in ["No such filter", "Filter not found", "Unknown input format"] {
            if message.contains(missing) {
                skip(
                    test,
                    &format!("this ffmpeg cannot do it: {}", message.trim()),
                );
                return None;
            }
        }
        panic!("ffmpeg failed: {message}");
    }
    let frames = Frames {
        width,
        height,
        fps,
        data: output.stdout,
    };
    assert_eq!(
        frames.data.len(),
        width * height * fps * seconds as usize,
        "one frame per fiftieth of a second"
    );
    Some(frames)
}

#[test]
fn libass_shows_each_word_from_its_start_and_keeps_the_first_word_in_place() {
    let test = "libass_shows_each_word_from_its_start_and_keeps_the_first_word_in_place";
    // one chunk: on screen from 0.2 s to 1.2 s, the second word from 0.6 s
    let t = timeline(&[&[("small", 0.2, 0.45), ("push", 0.6, 0.9)]]);
    let Some(frames) = draw(test, &t, &ChunkOptions::default(), 2) else {
        return;
    };
    let first_word = frames.ink(0.3);
    if first_word == 0 {
        return skip(test, "libass drew nothing: no font found on this machine");
    }
    assert_eq!(frames.ink(0.1), 0, "nothing before the chunk");
    assert_eq!(frames.ink(0.18), 0, "nothing one frame before the chunk");
    assert_eq!(
        frames.ink(0.2),
        first_word,
        "the first word from the start of the chunk"
    );
    assert_eq!(
        frames.ink(0.58),
        first_word,
        "only the first word until 0.6 s"
    );
    let both = frames.ink(0.62);
    assert!(
        both > first_word + first_word / 3,
        "the second word appears at its start: {both} against {first_word} bright pixels"
    );
    assert_eq!(frames.ink(0.9), both);
    assert_eq!(frames.ink(1.18), both, "both words until the chunk ends");
    assert_eq!(frames.ink(1.22), 0, "nothing after the chunk");
    assert_eq!(frames.ink(1.9), 0);

    // the line is laid out once: the first word does not move when the second appears
    let (alone_left, alone_top, alone_width, _) = frames.bounds(0.3).unwrap();
    let (both_left, both_top, both_width, _) = frames.bounds(0.9).unwrap();
    assert_eq!(alone_left, both_left);
    assert!(
        alone_top.abs_diff(both_top) <= 12,
        "same line: {alone_top} and {both_top}"
    );
    assert!(both_width > alone_width + alone_width / 3);
    // and the line is centred as a whole, so the first word alone sits left of the middle
    assert!(alone_left + alone_width / 2 < frames.width / 2);
    assert!((both_left + both_width / 2).abs_diff(frames.width / 2) <= 4);
}

#[test]
fn libass_draws_braces_and_backslashes_as_text() {
    let test = "libass_draws_braces_and_backslashes_as_text";
    // one word per second, each alone on screen from n.0 to n.9
    let words = [
        "x",        // 0: the reference for braces
        "{x}",      // 1
        "aNb",      // 2: the reference for the line break
        "a\\Nb",    // 3
        "a\\hb",    // 4
        "x\\y",     // 5
        "{\\an8}x", // 6: would move the text to the top of the frame as an override
        "back\\",   // 7
        "back",     // 8
    ];
    let timed: Vec<(&str, f64, f64)> = words
        .iter()
        .enumerate()
        .map(|(n, w)| (*w, n as f64, n as f64 + 0.9))
        .collect();
    let per_word = ChunkOptions {
        max_words: MaxWords::One,
        max_hold: std::time::Duration::ZERO,
        ..ChunkOptions::default()
    };
    let t = timeline(&[&timed]);
    let Some(frames) = draw(test, &t, &per_word, 9) else {
        return;
    };
    let at = |n: usize| n as f64 + 0.5;
    if frames.ink(at(0)) == 0 {
        return skip(test, "libass drew nothing: no font found on this machine");
    }
    let (_, x_top, x_width, _) = frames.bounds(at(0)).unwrap();

    // {x}: more ink than x alone, wider and taller, so the braces are drawn and not read as tags
    let (_, _, braces_width, braces_height) = frames.bounds(at(1)).unwrap();
    assert!(frames.ink(at(1)) > frames.ink(at(0)) * 2);
    assert!(
        braces_width > x_width * 2,
        "{braces_width} against {x_width}"
    );
    assert!(braces_height > 0);

    // a\Nb: one line, wider than aNb because the backslash is drawn
    let (_, _, plain_width, plain_height) = frames.bounds(at(2)).unwrap();
    let (_, _, width, height) = frames.bounds(at(3)).unwrap();
    assert!(
        height < plain_height * 3 / 2,
        "a line break: {height} against {plain_height}"
    );
    assert!(width > plain_width, "{width} against {plain_width}");
    assert!(frames.ink(at(3)) > frames.ink(at(2)));

    // a\hb: the same, where \h would have been a space
    let (_, _, hard_space_width, hard_space_height) = frames.bounds(at(4)).unwrap();
    assert!(hard_space_height < plain_height * 3 / 2);
    assert!(hard_space_width > plain_width * 4 / 5);
    assert!(frames.ink(at(4)) > frames.ink(at(2)) * 2 / 3);

    // x\y: the joiner after the backslash draws nothing; the word is there and on one line
    assert!(frames.ink(at(5)) > frames.ink(at(0)) * 2);

    // {\an8}x: still at the bottom of the frame, with its braces
    let (_, top, tag_width, _) = frames.bounds(at(6)).unwrap();
    assert!(top.abs_diff(x_top) <= 20, "moved to {top} from {x_top}");
    assert!(top > frames.height / 3);
    assert!(tag_width > x_width * 4);

    // a backslash at the end of a word is drawn
    assert!(frames.ink(at(7)) > frames.ink(at(8)));
}
