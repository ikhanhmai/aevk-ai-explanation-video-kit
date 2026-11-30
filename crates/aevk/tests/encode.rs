//! The encoder on its own: where the file is while it is written, and when it gets its name.

mod common;

use std::path::Path;
use std::time::Duration;

use aevk::encode::{Encoder, VideoSpec};
use aevk::{Error, Fps};
use common::*;

const LIMIT: Duration = Duration::from_secs(120);

fn spec(frames: u64) -> VideoSpec {
    VideoSpec {
        width: 32,
        height: 16,
        fps: Fps::new(5, 1).unwrap(),
        frames,
    }
}

/// A frame of one colour.
fn frame(spec: &VideoSpec, rgb: [u8; 3]) -> Vec<u8> {
    let mut rgba = Vec::with_capacity(spec.frame_bytes());
    for _ in 0..spec.width * spec.height {
        rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
    }
    rgba
}

#[test]
fn a_program_that_cannot_be_started_leaves_no_file() {
    let dir = scratch("encode-no-program");
    let target = dir.join("clip.mp4");
    let error = Encoder::start(Path::new("/no/such/dir/ffmpeg"), &spec(1), &target, LIMIT)
        .err()
        .expect("the encoder must not start");
    assert_eq!(error.exit_code(), 2);
    assert!(
        error
            .to_string()
            .starts_with("cannot start /no/such/dir/ffmpeg"),
        "{error}"
    );
    assert!(listing(&dir).is_empty(), "{:?}", listing(&dir));
}

#[test]
fn the_file_gets_its_name_only_when_it_is_committed() {
    let Some(tools) = tools_or_skip("the_file_gets_its_name_only_when_it_is_committed") else {
        return;
    };
    let dir = scratch("encode-commit");
    let target = dir.join("clip.mp4");
    let spec = spec(5);
    let mut encoder = Encoder::start(&tools.ffmpeg.path, &spec, &target, LIMIT).unwrap();
    // while it is written the file has another, hidden name beside the target
    let temporary = encoder.temporary_path().to_path_buf();
    assert_eq!(temporary.parent(), target.parent());
    assert_eq!(listing(&dir).len(), 1);
    assert!(listing(&dir)[0].starts_with(".clip.mp4.") && listing(&dir)[0].ends_with(".tmp"));
    for shade in 0..5u8 {
        encoder
            .write_frame(frame(&spec, [shade * 50, 80, 160]))
            .unwrap();
    }
    let encoded = encoder.finish().unwrap();
    assert_eq!(encoded.path(), temporary);
    assert_eq!(encoded.frames(), 5);
    assert_eq!(
        encoded.bytes(),
        std::fs::metadata(&temporary).unwrap().len()
    );
    assert!(!target.exists(), "not yet");

    let bytes = encoded.bytes();
    encoded.commit().unwrap();
    assert_eq!(listing(&dir), ["clip.mp4"]);
    assert_eq!(std::fs::metadata(&target).unwrap().len(), bytes);

    // it is a five-frame MP4 with a silent track of the same length
    let options = vidlint::Options {
        ffmpeg: Some(tools.ffmpeg.path.clone()),
        ffprobe: Some(tools.ffprobe.path.clone()),
        timeout: LIMIT,
    };
    let facts = vidlint::probe(&target, &options).unwrap();
    let video = facts.video.unwrap();
    assert_eq!((video.width, video.height), (32, 16));
    assert_eq!(video.frame_count, Some(5));
    assert_eq!(video.duration_s, Some(1.0));
    assert_eq!(facts.audio.unwrap().duration_s, Some(1.0));
}

#[test]
fn the_file_has_the_frame_rate_that_was_asked_for_and_not_one_that_is_close() {
    let name = "the_file_has_the_frame_rate_that_was_asked_for_and_not_one_that_is_close";
    let Some(tools) = tools_or_skip(name) else {
        return;
    };
    let dir = scratch("encode-rates");
    let options = vidlint::Options {
        ffmpeg: Some(tools.ffmpeg.path.clone()),
        ffprobe: Some(tools.ffprobe.path.clone()),
        timeout: LIMIT,
    };
    // Left to estimate the rate from the frames, ffmpeg takes the first five of these for 1, 1,
    // 120, 120 and 240 frames a second and repeats frames to fill the time. The sixth has the
    // largest parts a rate may have. The last two are common rates.
    for (rate, frames) in [
        ("999/998", 6u64),
        ("1001/1000", 6),
        ("239/2", 60),
        ("120000/1001", 60),
        ("240000/1001", 60),
        ("1001000/4171", 60),
        ("30000/1001", 30),
        ("30", 30),
    ] {
        let fps = Fps::parse(rate).expect(rate);
        let spec = VideoSpec {
            width: 32,
            height: 16,
            fps,
            frames,
        };
        let target = dir.join(format!("{}.mp4", rate.replace('/', "-")));
        let mut encoder = Encoder::start(&tools.ffmpeg.path, &spec, &target, LIMIT).unwrap();
        for shade in 0..frames {
            encoder
                .write_frame(frame(&spec, [(shade * 4) as u8, 80, 160]))
                .unwrap();
        }
        encoder.finish().unwrap().commit().unwrap();

        let video = vidlint::probe(&target, &options).unwrap().video.unwrap();
        assert_eq!(
            video.frame_rate,
            vidlint::Rational::new(u64::from(fps.num()), u64::from(fps.den())),
            "the rate of the file for {rate}"
        );
        assert_eq!(
            video.frame_count,
            Some(frames),
            "{rate}: no frame may be repeated or dropped"
        );
        let seconds = frames as f64 / fps.as_f64();
        let stored = video.duration_s.expect("a length");
        assert!(
            (stored - seconds).abs() < 0.0015,
            "{rate}: {stored} s stored, {seconds} s of frames"
        );
    }
}

#[test]
fn names_that_look_like_options_protocols_or_patterns_are_plain_files() {
    let name = "names_that_look_like_options_protocols_or_patterns_are_plain_files";
    let Some(tools) = tools_or_skip(name) else {
        return;
    };
    let dir = scratch("encode-odd-names");
    let spec = spec(2);
    let mut names = vec!["-y.mp4", "frame%03d.mp4", "two words; $(echo no).mp4"];
    // A Windows file name cannot hold a colon: there it selects an alternate data stream.
    if !cfg!(windows) {
        names.push("pipe:1.mp4");
    }
    for name in names.iter().copied() {
        let target = dir.join(name);
        let mut encoder = Encoder::start(&tools.ffmpeg.path, &spec, &target, LIMIT).unwrap();
        encoder.write_frame(frame(&spec, [10, 20, 30])).unwrap();
        encoder.write_frame(frame(&spec, [40, 50, 60])).unwrap();
        encoder.finish().unwrap().commit().unwrap();
        assert!(target.is_file(), "{name}");
    }
    let mut expected = names;
    expected.sort();
    assert_eq!(listing(&dir), expected);
}

#[test]
fn a_finished_file_that_is_not_committed_is_removed() {
    let Some(tools) = tools_or_skip("a_finished_file_that_is_not_committed_is_removed") else {
        return;
    };
    let dir = scratch("encode-drop-finished");
    let spec = spec(2);
    let mut encoder =
        Encoder::start(&tools.ffmpeg.path, &spec, &dir.join("clip.mp4"), LIMIT).unwrap();
    encoder.write_frame(frame(&spec, [10, 20, 30])).unwrap();
    encoder.write_frame(frame(&spec, [40, 50, 60])).unwrap();
    let encoded = encoder.finish().unwrap();
    assert!(encoded.path().is_file());
    drop(encoded);
    assert!(listing(&dir).is_empty(), "{:?}", listing(&dir));
}

#[test]
fn an_encoder_that_is_dropped_half_way_stops_ffmpeg_and_removes_the_file() {
    let name = "an_encoder_that_is_dropped_half_way_stops_ffmpeg_and_removes_the_file";
    let Some(tools) = tools_or_skip(name) else {
        return;
    };
    let dir = scratch("encode-drop-running");
    let spec = spec(100);
    let mut encoder =
        Encoder::start(&tools.ffmpeg.path, &spec, &dir.join("clip.mp4"), LIMIT).unwrap();
    encoder.write_frame(frame(&spec, [200, 100, 0])).unwrap();
    assert_eq!(listing(&dir).len(), 1);
    drop(encoder);
    // ffmpeg was killed and reaped before the file was removed, so nothing can write it again
    assert!(listing(&dir).is_empty(), "{:?}", listing(&dir));
}

#[test]
fn too_few_frames_are_not_a_finished_file() {
    let Some(tools) = tools_or_skip("too_few_frames_are_not_a_finished_file") else {
        return;
    };
    let dir = scratch("encode-short");
    let spec = spec(3);
    let mut encoder =
        Encoder::start(&tools.ffmpeg.path, &spec, &dir.join("clip.mp4"), LIMIT).unwrap();
    encoder.write_frame(frame(&spec, [1, 2, 3])).unwrap();
    let error = encoder.finish().unwrap_err();
    assert_eq!(
        error,
        Error::Internal("1 frames were written where 3 were announced".to_string())
    );
    assert!(listing(&dir).is_empty());
}

#[test]
fn frames_of_the_wrong_size_or_number_are_refused() {
    let Some(tools) = tools_or_skip("frames_of_the_wrong_size_or_number_are_refused") else {
        return;
    };
    let dir = scratch("encode-wrong");
    let spec = spec(1);
    let mut encoder =
        Encoder::start(&tools.ffmpeg.path, &spec, &dir.join("clip.mp4"), LIMIT).unwrap();
    let error = encoder.write_frame(vec![0u8; 7]).unwrap_err();
    assert_eq!(error.exit_code(), 3);
    assert!(error.to_string().contains("frame 0 has 7 bytes"), "{error}");
    encoder.write_frame(frame(&spec, [9, 9, 9])).unwrap();
    let error = encoder.write_frame(frame(&spec, [9, 9, 9])).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("more than the 1 frames that were announced"),
        "{error}"
    );
    drop(encoder);
    assert!(listing(&dir).is_empty());
}

#[test]
fn a_size_ffmpeg_could_not_encode_is_refused_before_it_is_started() {
    let dir = scratch("encode-odd");
    let odd = VideoSpec {
        width: 33,
        ..spec(1)
    };
    let error = Encoder::start(
        Path::new("/no/such/dir/ffmpeg"),
        &odd,
        &dir.join("clip.mp4"),
        LIMIT,
    )
    .err()
    .expect("the encoder must not start");
    assert_eq!(
        error,
        Error::Usage("width 33: expected an even number of pixels from 16 to 4096".to_string())
    );
    assert!(listing(&dir).is_empty());
}

#[cfg(unix)]
#[test]
fn an_encoder_that_exits_early_is_reported_with_what_it_said() {
    let tools = stand_ins();
    let dir = scratch("encode-early-exit");
    let big = VideoSpec {
        width: 256,
        height: 256,
        fps: Fps::new(5, 1).unwrap(),
        frames: 50,
    };
    let mut encoder =
        Encoder::start(&tools.ffmpeg_that_fails, &big, &dir.join("clip.mp4"), LIMIT).unwrap();
    let rgba = frame(&big, [1, 2, 3]);
    let mut failure = None;
    for _ in 0..50 {
        if let Err(error) = encoder.write_frame(rgba.clone()) {
            failure = Some(error);
            break;
        }
    }
    let error = match failure {
        Some(error) => {
            drop(encoder);
            error
        }
        // every frame fitted into the pipe before the program exited: finishing tells
        None => encoder.finish().unwrap_err(),
    };
    assert_eq!(error.exit_code(), 2);
    let text = error.to_string();
    assert!(text.starts_with("ffmpeg stopped "), "{text}");
    assert!(
        text.ends_with("(exit status 1): the stand-in encoder gave up"),
        "{text}"
    );
    assert!(listing(&dir).is_empty(), "{:?}", listing(&dir));
}

#[cfg(unix)]
#[test]
fn a_write_that_never_returns_is_given_up_at_the_time_limit() {
    use std::time::Instant;
    let tools = stand_ins();
    for (name, program) in [
        ("encode-stall", &tools.ffmpeg_that_stalls),
        // here the process that holds the pipe survives the kill
        ("encode-wrapper-stall", &tools.ffmpeg_wrapper_that_stalls),
    ] {
        let dir = scratch(name);
        let big = VideoSpec {
            width: 256,
            height: 256,
            fps: Fps::new(5, 1).unwrap(),
            frames: 50,
        };
        let started = Instant::now();
        let mut encoder =
            Encoder::start(program, &big, &dir.join("clip.mp4"), Duration::from_secs(1)).unwrap();
        let rgba = frame(&big, [1, 2, 3]);
        // nobody reads: the pipe fills up after a frame or so, and the write stops returning
        let error = (0..50)
            .find_map(|_| encoder.write_frame(rgba.clone()).err())
            .expect("a write must fail");
        assert!(
            started.elapsed() < Duration::from_secs(15),
            "{name} took {:?}",
            started.elapsed()
        );
        assert_eq!(
            error,
            Error::Timeout(
                "ffmpeg did not finish within 1 s and was stopped; raise --timeout if the machine is slow"
                    .to_string()
            ),
            "{name}"
        );
        drop(encoder);
        assert!(listing(&dir).is_empty(), "{name}: {:?}", listing(&dir));
    }
}

/// A stand-in encoder that writes its process id to `pid_file`, never reads its input and would
/// run for ten minutes. Closing its input does not stop it; only a kill does.
#[cfg(unix)]
fn encoder_that_only_a_kill_stops(dir: &Path, pid_file: &Path) -> std::path::PathBuf {
    script(
        dir,
        "ffmpeg-ignores-everything",
        &format!(
            "#!/bin/sh\nif [ \"$1\" = -version ]; then exit 0; fi\necho \"$$\" > '{}'\nexec sleep 600\n",
            pid_file.display()
        ),
    )
}

/// The process id the stand-in wrote down, once it has.
#[cfg(unix)]
fn process_id_in(pid_file: &Path) -> u32 {
    for _ in 0..1000 {
        if let Some(pid) = std::fs::read_to_string(pid_file)
            .ok()
            .and_then(|text| text.trim().parse().ok())
        {
            return pid;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("the stand-in encoder did not start");
}

/// On Linux a process that is running, or is waiting to be reaped, has a directory under /proc.
#[cfg(target_os = "linux")]
fn still_there(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
}

#[cfg(target_os = "linux")]
#[test]
fn an_encoder_that_is_given_up_is_killed_whether_by_an_error_or_by_a_panic() {
    // This is what happens when rendering fails: the encoder is dropped before it was finished,
    // either because an error is returned past it or because a panic unwinds through it.
    // Closing the pipe is not enough; the program here would run on for ten minutes.
    if !Path::new("/proc/self").exists() {
        let note = "note: skipped an_encoder_that_is_given_up_is_killed_whether_by_an_error_or_by_a_panic: /proc is not there to look processes up in\n";
        let _ = std::io::Write::write_all(&mut std::io::stderr().lock(), note.as_bytes());
        return;
    }
    let dir = scratch("encode-given-up");
    let spec = spec(100);

    let pid_file = dir.join("first.pid");
    let program = encoder_that_only_a_kill_stops(&dir, &pid_file);
    let out = dir.join("returned");
    std::fs::create_dir_all(&out).unwrap();
    let mut encoder = Encoder::start(&program, &spec, &out.join("clip.mp4"), LIMIT).unwrap();
    encoder.write_frame(frame(&spec, [1, 2, 3])).unwrap();
    let pid = process_id_in(&pid_file);
    assert!(still_there(pid), "the stand-in runs while it is fed");
    assert_eq!(listing(&out).len(), 1, "its temporary file is there");
    drop(encoder);
    assert!(!still_there(pid), "the encoder {pid} was not killed");
    assert!(listing(&out).is_empty(), "{:?}", listing(&out));

    let pid_file = dir.join("second.pid");
    let program = encoder_that_only_a_kill_stops(&dir, &pid_file);
    let out = dir.join("unwound");
    std::fs::create_dir_all(&out).unwrap();
    let target = out.join("clip.mp4");
    let unwound = std::panic::catch_unwind(|| {
        let mut encoder = Encoder::start(&program, &spec, &target, LIMIT).unwrap();
        encoder.write_frame(frame(&spec, [1, 2, 3])).unwrap();
        // the encoder has started before the "renderer" fails
        process_id_in(&pid_file);
        panic!("a render thread failed (on purpose, in a test)");
    });
    assert!(unwound.is_err());
    let pid = process_id_in(&pid_file);
    assert!(!still_there(pid), "the encoder {pid} was not killed");
    assert!(listing(&out).is_empty(), "{:?}", listing(&out));
}

#[cfg(unix)]
#[test]
fn an_encoder_that_never_exits_is_stopped_when_finishing() {
    use std::time::Instant;
    // it reads nothing, but one small frame fits into the pipe, so the write returns
    let tools = stand_ins();
    let dir = scratch("encode-never-exits");
    let spec = spec(1);
    let started = Instant::now();
    let mut encoder = Encoder::start(
        &tools.ffmpeg_that_stalls,
        &spec,
        &dir.join("clip.mp4"),
        Duration::from_secs(1),
    )
    .unwrap();
    encoder.write_frame(frame(&spec, [1, 2, 3])).unwrap();
    let error = encoder.finish().unwrap_err();
    assert!(started.elapsed() < Duration::from_secs(15));
    assert!(
        error
            .to_string()
            .starts_with("ffmpeg did not finish within 1 s"),
        "{error}"
    );
    assert!(listing(&dir).is_empty(), "{:?}", listing(&dir));
}
