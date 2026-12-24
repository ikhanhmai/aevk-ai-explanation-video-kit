//! Lint for rendered video files.
//!
//! vidlint answers one question about a finished video file: would a
//! stranger find anything mechanically wrong with it? It reads container and
//! stream facts with `ffprobe`, decodes the picture and the sound once with
//! `ffmpeg`, and does all analysis itself: black, frozen and low-activity
//! stretches of picture, loudness per EBU R 128, true peak, silence,
//! clipping, and the timing and format facts a delivery profile fixes.
//!
//! `ffmpeg` and `ffprobe` must be installed; they are found on `PATH`, or
//! through [`Options`], or through the `VIDLINT_FFMPEG` and
//! `VIDLINT_FFPROBE` environment variables.
//!
//! ```no_run
//! use vidlint::{lint, Options, Profile};
//!
//! let report = lint("clip.mp4", &Profile::shorts(), &Options::default())?;
//! for finding in &report.findings {
//!     println!("{} {}", finding.code, finding.message);
//! }
//! std::process::exit(report.exit_code);
//! # Ok::<(), vidlint::Error>(())
//! ```
//!
//! The analysis modules [`picture`] and [`sound`] work on plain sample
//! arrays and need no ffmpeg, so they can be used on frames and samples
//! that never went through a file.
//!
//! [`tools`] is what vidlint itself uses to find `ffmpeg` and `ffprobe`, to
//! ask them for their version and to run them under a time limit. It is
//! public so that a command built on this library finds and runs the same
//! programs in the same way.
//!
//! When a check cannot run, the [`Error`] says why. [`Error::kind`] sorts
//! the reasons into the five kinds the command's JSON documents use, and
//! [`Error::exit_code`] gives the exit code that goes with each.
//!
//! # Features
//!
//! `cli`, on by default, builds the `vidlint` command and brings its
//! argument parser. The library does not use it: a crate that only calls
//! the library can depend on it with `default-features = false`.

#![warn(missing_docs)]

mod check;
mod error;
mod escape;
mod facts;
pub mod mp4;
pub mod picture;
mod probe;
mod profile;
mod rational;
mod report;
pub mod rules;
pub mod sound;
pub mod tools;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub use error::{install_hint, Error};
pub use facts::{AudioFacts, AvFacts, ContainerFacts, Facts, PictureFacts, SoundFacts, VideoFacts};
pub use profile::{Profile, BUILTIN_PROFILES, KEYS};
pub use rational::Rational;
pub use report::{facts_text, Finding, Report, Summary, Value};
pub use rules::{Rule, Severity};

use check::Decoded;
use facts::{round2, round3};
use picture::{PictureAnalyser, PictureParams, PictureSummary};
use sound::{SoundAnalyser, SoundParams, SoundSummary};

/// Compiles the Rust examples of the README as documentation tests.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeExamples;

/// Sample rate the audio is decoded to for analysis.
const ANALYSIS_SAMPLE_RATE: u32 = 48_000;
/// Width the picture is scaled down to for analysis.
const ANALYSIS_WIDTH: u32 = 160;
/// Frame rates above this are taken to be a container artefact, not a rate
/// to analyse at.
const MAX_ANALYSIS_FPS: f64 = 240.0;

/// How to run: where the tools are and how long they may take.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    /// The `ffmpeg` to run. `None` uses the `VIDLINT_FFMPEG` environment
    /// variable, then `PATH`.
    pub ffmpeg: Option<PathBuf>,
    /// The `ffprobe` to run. `None` uses the `VIDLINT_FFPROBE` environment
    /// variable, then `PATH`.
    pub ffprobe: Option<PathBuf>,
    /// Limit for each single `ffmpeg` or `ffprobe` run. A tool that passes
    /// it is killed and the call returns [`Error::Timeout`].
    pub timeout: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            ffmpeg: None,
            ffprobe: None,
            timeout: Duration::from_secs(600),
        }
    }
}

/// Checks a file against a profile.
///
/// Returns a [`Report`] whenever the check could run, including for a file
/// that is empty, cut off or not a video: those are findings. Returns an
/// [`Error`] when the check could not run: the path does not exist
/// ([`Error::Input`]), a tool is missing or is not the program it is taken
/// for ([`Error::ToolMissing`]), a tool ran past the time limit
/// ([`Error::Timeout`]), or `ffprobe` printed something that is not its
/// output ([`Error::ToolOutput`]).
pub fn lint(path: impl AsRef<Path>, profile: &Profile, options: &Options) -> Result<Report, Error> {
    let path = path.as_ref();
    let (facts, decoded) = measure(path, profile, options, true)?;
    let findings = check::evaluate(&facts, &decoded, profile);
    Ok(Report::new(
        path.to_string_lossy().into_owned(),
        profile.clone(),
        facts,
        findings,
    ))
}

/// Measures a file without judging it: container and stream facts, picture
/// statistics, loudness and peaks.
///
/// `mask_band` is the only setting that changes the result: rows between
/// the two fractions of the frame height are left out of the picture
/// statistics.
pub fn facts(
    path: impl AsRef<Path>,
    mask_band: Option<[f64; 2]>,
    options: &Options,
) -> Result<Facts, Error> {
    let profile = Profile {
        mask_band,
        ..Profile::shorts()
    };
    measure(path.as_ref(), &profile, options, true).map(|(facts, _)| facts)
}

/// Reads container and stream facts only. Nothing is decoded, so the
/// `picture` and `sound` parts of the result are `None`.
pub fn probe(path: impl AsRef<Path>, options: &Options) -> Result<Facts, Error> {
    measure(path.as_ref(), &Profile::shorts(), options, false).map(|(facts, _)| facts)
}

fn input_error(path: &Path, reason: impl Into<String>) -> Error {
    Error::Input {
        path: path.display().to_string(),
        reason: reason.into(),
    }
}

fn os(text: &str) -> OsString {
    OsString::from(text)
}

/// How many threads ffmpeg may decode with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Threads {
    /// As many as ffmpeg chooses. An undamaged stream decodes to the same
    /// data whatever the number.
    Auto,
    /// One. A damaged stream is repaired differently from run to run when
    /// several threads decode it, so it is decoded again with one thread to
    /// make the report the same every time.
    One,
}

/// Arguments that make ffmpeg or ffprobe read `url` as a local file and
/// nothing else: only the `file` protocol is allowed, so a playlist or
/// script inside the input cannot make the tool open a network address.
fn input_args(url: &OsString, threads: Threads) -> Vec<OsString> {
    let mut args = vec![
        os("-hide_banner"),
        os("-v"),
        os("error"),
        os("-protocol_whitelist"),
        os("file"),
    ];
    if threads == Threads::One {
        args.extend([os("-threads"), os("1")]);
    }
    args.extend([os("-i"), url.clone()]);
    args
}

fn probe_args(url: &OsString) -> Vec<OsString> {
    let mut args = vec![
        os("-print_format"),
        os("json"),
        os("-show_format"),
        os("-show_streams"),
    ];
    args.extend(input_args(url, Threads::Auto));
    args
}

fn picture_args(
    url: &OsString,
    stream: u32,
    rate: Rational,
    size: (u32, u32),
    threads: Threads,
) -> Vec<OsString> {
    let mut args = vec![os("-nostdin"), os("-noautorotate")];
    // The scaler cuts a frame into as many slices as there are cores. On a large machine handing them out costs more
    // than scaling them: four are as fast as twenty-eight, for two thirds of the work. The pixels are the same.
    args.extend([os("-filter_threads"), os("4")]);
    args.extend(input_args(url, threads));
    args.extend([
        os("-map"),
        os(&format!("0:{stream}")),
        os("-an"),
        os("-sn"),
        os("-dn"),
        os("-vf"),
        os(&format!(
            "fps={}/{},setpts=N,scale={}:{}:flags=area+accurate_rnd+bitexact,format=gray",
            rate.num(),
            rate.den(),
            size.0,
            size.1
        )),
        os("-f"),
        os("rawvideo"),
        os("-pix_fmt"),
        os("gray"),
        os("pipe:1"),
    ]);
    args
}

/// Whether a channel layout name from ffprobe can be handed back to ffmpeg:
/// a short name of plain characters, such as `stereo`, `5.1(side)` or
/// `FL+FR+LFE`, and not the placeholder for a layout that is not known.
fn usable_layout_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name != "unknown"
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || " .()+-_".contains(c))
}

/// Arguments that decode one audio stream to 48 kHz float samples with its
/// channels exactly as stored.
///
/// The output is given the layout the stream has. Asking for a channel
/// count alone is not enough: ffmpeg then picks its default layout for
/// that count (2.1 for three channels, 4.0 for four) and remixes a stream
/// that is laid out differently. The count is only used when the layout is
/// not known, in which case ffmpeg assumes the same default on both sides.
fn sound_args(
    url: &OsString,
    stream: u32,
    channels: u32,
    layout: Option<&str>,
    threads: Threads,
) -> Vec<OsString> {
    let mut args = vec![os("-nostdin")];
    args.extend(input_args(url, threads));
    args.extend([
        os("-map"),
        os(&format!("0:{stream}")),
        os("-vn"),
        os("-sn"),
        os("-dn"),
        os("-c:a"),
        os("pcm_f32le"),
        os("-ar"),
        os(&ANALYSIS_SAMPLE_RATE.to_string()),
    ]);
    match layout.filter(|name| usable_layout_name(name)) {
        Some(name) => args.extend([os("-channel_layout"), os(name)]),
        None => args.extend([os("-ac"), os(&channels.to_string())]),
    }
    args.extend([os("-f"), os("f32le"), os("pipe:1")]);
    args
}

/// The error lines of a finished tool run, with a line for a failure status
/// that came without any message.
fn error_lines(finished: &tools::Finished, url: &OsString) -> Vec<String> {
    let mut lines = tools::clean_lines(&finished.stderr, url);
    if !finished.status.success() && lines.is_empty() {
        lines.push(match finished.status.code() {
            Some(code) => format!("ffmpeg exited with status {code}"),
            None => "ffmpeg was stopped by a signal".to_string(),
        });
    }
    lines
}

/// Names the kind of playlist or script when ffprobe's format name is one
/// that is not media itself but a list of other files to read.
///
/// Such a file must not be followed: the report would describe the files it
/// names, and a few lines of text would pass as a video.
fn reference_format(format: &str) -> Option<&'static str> {
    format.split(',').find_map(|name| match name.trim() {
        "concat" => Some("concat"),
        "hls" | "applehttp" => Some("hls"),
        "dash" => Some("dash"),
        "imf" => Some("imf"),
        _ => None,
    })
}

/// The frame rate the picture is analysed at: the nominal rate when it is
/// plausible, otherwise the average rate, otherwise 30.
fn analysis_rate(video: &VideoFacts) -> Rational {
    let plausible = |r: &Rational| r.as_f64() <= MAX_ANALYSIS_FPS;
    video
        .frame_rate
        .filter(plausible)
        .or(video.avg_frame_rate.filter(plausible))
        .unwrap_or(Rational::THIRTY)
}

struct PictureRun {
    summary: PictureSummary,
    rate: Rational,
    size: (u32, u32),
    errors: Vec<String>,
}

/// Decodes and analyses the picture. A stream that decodes with errors is
/// decoded a second time with one thread, and that result is the one used.
fn decode_picture(
    tools: &tools::Tools,
    url: &OsString,
    video: &VideoFacts,
    profile: &Profile,
    timeout: Duration,
) -> Result<PictureRun, Error> {
    let run = decode_picture_once(tools, url, video, profile, timeout, Threads::Auto)?;
    if run.errors.is_empty() {
        return Ok(run);
    }
    decode_picture_once(tools, url, video, profile, timeout, Threads::One)
}

fn decode_picture_once(
    tools: &tools::Tools,
    url: &OsString,
    video: &VideoFacts,
    profile: &Profile,
    timeout: Duration,
    threads: Threads,
) -> Result<PictureRun, Error> {
    let rate = analysis_rate(video);
    let size = picture::analysis_size(video.width, video.height, ANALYSIS_WIDTH);
    let mut analyser = PictureAnalyser::new(&PictureParams {
        width: size.0 as usize,
        height: size.1 as usize,
        black_pixel_level: profile.black_pixel_level,
        black_pixel_ratio: profile.black_pixel_ratio,
        frozen_tolerance: profile.frozen_tolerance,
        sample_step: picture::sample_step_for(rate.as_f64()),
        mask_band: profile.mask_band,
    });
    let frame_len = analyser.frame_len().max(1);
    let mut pending: Vec<u8> = Vec::with_capacity(frame_len * 2);
    let finished = tools::run_streaming(
        &tools.ffmpeg,
        &picture_args(url, video.index, rate, size, threads),
        timeout,
        |chunk| {
            pending.extend_from_slice(chunk);
            let whole = pending.len() - pending.len() % frame_len;
            for frame in pending[..whole].chunks_exact(frame_len) {
                analyser.push_frame(frame);
            }
            pending.drain(..whole);
            Ok(())
        },
    )?;
    Ok(PictureRun {
        summary: analyser.finish(),
        rate,
        size,
        errors: error_lines(&finished, url),
    })
}

struct SoundRun {
    summary: Option<SoundSummary>,
    errors: Vec<String>,
}

/// Decodes and analyses the sound. As for the picture, a stream that
/// decodes with errors is decoded a second time with one thread.
fn decode_sound(
    tools: &tools::Tools,
    url: &OsString,
    audio: &AudioFacts,
    profile: &Profile,
    timeout: Duration,
) -> Result<SoundRun, Error> {
    let Some(channels) = audio.channels else {
        return Ok(SoundRun {
            summary: None,
            errors: vec![
                "the audio stream was not decoded: the channel count is unknown".to_string(),
            ],
        });
    };
    let run = decode_sound_once(tools, url, audio, channels, profile, timeout, Threads::Auto)?;
    if run.errors.is_empty() || run.summary.is_none() {
        return Ok(run);
    }
    decode_sound_once(tools, url, audio, channels, profile, timeout, Threads::One)
}

fn decode_sound_once(
    tools: &tools::Tools,
    url: &OsString,
    audio: &AudioFacts,
    channels: u32,
    profile: &Profile,
    timeout: Duration,
    threads: Threads,
) -> Result<SoundRun, Error> {
    let analyser = SoundAnalyser::new(&SoundParams {
        channels,
        sample_rate: ANALYSIS_SAMPLE_RATE,
        clip_level: profile.clip_level,
        clip_min_samples: profile.clip_min_samples,
        silence_level_dbfs: profile.silence_level_dbfs,
        silence_max_seconds: profile.silence_max_seconds,
    });
    let mut analyser = match analyser {
        Ok(analyser) => analyser,
        Err(reason) => {
            return Ok(SoundRun {
                summary: None,
                errors: vec![format!("the audio stream was not decoded: {reason}")],
            })
        }
    };
    let frame_bytes = (analyser.channels() * 4).max(1);
    let mut pending: Vec<u8> = Vec::new();
    let mut samples: Vec<f32> = Vec::new();
    let finished = tools::run_streaming(
        &tools.ffmpeg,
        &sound_args(
            url,
            audio.index,
            channels,
            audio.channel_layout.as_deref(),
            threads,
        ),
        timeout,
        |chunk| {
            pending.extend_from_slice(chunk);
            let whole = pending.len() - pending.len() % frame_bytes;
            samples.clear();
            samples.extend(
                pending[..whole]
                    .chunks_exact(4)
                    .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])),
            );
            pending.drain(..whole);
            analyser.push(&samples).map_err(Error::Internal)
        },
    )?;
    Ok(SoundRun {
        summary: Some(analyser.finish()),
        errors: error_lines(&finished, url),
    })
}

fn measure(
    path: &Path,
    profile: &Profile,
    options: &Options,
    decode: bool,
) -> Result<(Facts, Decoded), Error> {
    let meta = std::fs::metadata(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => input_error(path, "no such file"),
        _ => input_error(path, e.to_string()),
    })?;
    if meta.is_dir() {
        return Err(input_error(path, "it is a directory"));
    }
    if !meta.is_file() {
        return Err(input_error(path, "it is not a regular file"));
    }
    let mut file =
        std::fs::File::open(path).map_err(|e| input_error(path, format!("cannot open: {e}")))?;
    let tools = tools::locate_both(options.ffmpeg.as_deref(), options.ffprobe.as_deref())?;
    tools::verify(&tools, options.timeout)?;

    let mut facts = Facts {
        size_bytes: meta.len(),
        unreadable: None,
        container: None,
        video: None,
        audio: None,
        av: None,
        picture: None,
        sound: None,
    };
    let mut decoded = Decoded::default();
    if meta.len() == 0 {
        facts.unreadable = Some("the file is empty (0 bytes)".to_string());
        return Ok((facts, decoded));
    }

    let url = tools::file_url(path);
    let probed = tools::run(&tools.ffprobe, &probe_args(&url), options.timeout)?;
    let parsed = if probed.status.success() {
        // A program that exits with success and prints something else is
        // not a working ffprobe: nothing can be said about the file.
        probe::parse(&String::from_utf8_lossy(&probed.stdout)).map_err(|reason| {
            Error::ToolOutput {
                tool: "ffprobe".to_string(),
                detail: format!(
                    "{} did not print what ffprobe prints: {reason}",
                    tools.ffprobe.display()
                ),
            }
        })?
    } else {
        None
    };
    let Some(found) = parsed else {
        let reason = tools::clean_lines(&probed.stderr, &url)
            .pop()
            .unwrap_or_else(|| "ffprobe found no streams".to_string());
        facts.unreadable = Some(reason);
        return Ok((facts, decoded));
    };

    if let Some(kind) = reference_format(&found.container.format) {
        facts.unreadable = Some(format!(
            "it is a {kind} playlist or script, which points to other files"
        ));
        return Ok((facts, decoded));
    }

    let mut container = found.container;
    if container.format.contains("mp4") || container.format.contains("mov") {
        container.fast_start = mp4::moov_before_mdat(&mut file);
    }
    drop(file);
    facts.container = Some(container);
    facts.video = found.video;
    facts.audio = found.audio;

    if decode {
        let timeout = options.timeout;
        let (tools, url) = (&tools, &url);
        let video = facts.video.as_ref().filter(|v| v.width > 0 && v.height > 0);
        let audio = facts.audio.as_ref();
        // The two streams are decoded at the same time, each by its own ffmpeg.
        let (picture_run, sound_run) = std::thread::scope(|scope| {
            let picture =
                scope.spawn(move || video.map(|v| decode_picture(tools, url, v, profile, timeout)));
            let sound = audio.map(|a| decode_sound(tools, url, a, profile, timeout));
            let picture = picture.join().unwrap_or_else(|_| {
                Some(Err(Error::Internal(
                    "the picture analysis stopped unexpectedly".to_string(),
                )))
            });
            (picture, sound)
        });

        if let Some(run) = picture_run.transpose()? {
            let seconds = run.summary.frames as f64 * run.rate.den() as f64 / run.rate.num() as f64;
            facts.picture = Some(PictureFacts {
                analysis_width: run.size.0,
                analysis_height: run.size.1,
                analysis_frame_rate: run.rate,
                frames: run.summary.frames,
                decoded_s: round3(seconds),
                activity_step_frames: run.summary.sample_step as u32,
                activity_median: picture::quantile(&run.summary.activity, 0.5).map(round3),
                activity_p10: picture::quantile(&run.summary.activity, 0.1).map(round3),
                mask_band: profile.mask_band,
            });
            decoded.picture_errors = run.errors;
            decoded.picture = Some((run.summary, run.rate));
        }
        if let Some(run) = sound_run.transpose()? {
            decoded.sound_errors = run.errors;
            if let Some(summary) = run.summary {
                // Loudness is only reported for layouts whose channels the
                // meter weights correctly; a wrong number is worse than none.
                let weighted = facts.audio.as_ref().is_some_and(|audio| {
                    sound::loudness_layout_supported(
                        audio.channels.unwrap_or(0),
                        audio.channel_layout.as_deref(),
                    )
                });
                facts.sound = Some(SoundFacts {
                    decoded_s: round3(summary.frames as f64 / f64::from(ANALYSIS_SAMPLE_RATE)),
                    integrated_lufs: summary.integrated_lufs.filter(|_| weighted).map(round2),
                    loudness_range_lu: summary.loudness_range_lu.filter(|_| weighted).map(round2),
                    true_peak_dbtp: summary.true_peak_dbtp.map(round2),
                    sample_peak_dbfs: summary.sample_peak_dbfs.map(round2),
                });
                decoded.sound = Some((summary, ANALYSIS_SAMPLE_RATE));
            }
        }
    }

    facts.av = av_facts(&facts);
    Ok((facts, decoded))
}

/// Audio length against video length: from the durations the container
/// declares when both streams have one, otherwise from the decoded lengths.
fn av_facts(facts: &Facts) -> Option<AvFacts> {
    let video = facts.video.as_ref()?;
    let audio = facts.audio.as_ref()?;
    let decoded = (
        facts.picture.as_ref().map(|p| p.decoded_s),
        facts.sound.as_ref().map(|s| s.decoded_s),
    );
    let (video_s, audio_s, basis) = match ((video.duration_s, audio.duration_s), decoded) {
        ((Some(v), Some(a)), _) => (v, a, "declared"),
        (_, (Some(v), Some(a))) => (v, a, "decoded"),
        _ => return None,
    };
    Some(AvFacts {
        audio_minus_video_s: round3(audio_s - video_s),
        video_s,
        audio_s,
        basis,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(args: &[OsString]) -> Vec<String> {
        args.iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn tool_arguments_pass_the_path_as_one_file_url() {
        let url = tools::file_url(Path::new("-my clip;rm -rf.mp4"));
        for args in [
            probe_args(&url),
            picture_args(&url, 0, Rational::THIRTY, (160, 284), Threads::Auto),
            sound_args(&url, 1, 2, Some("stereo"), Threads::One),
        ] {
            let args = strings(&args);
            let at = args.iter().position(|a| a == "-i").unwrap();
            assert_eq!(args[at + 1], "file:-my clip;rm -rf.mp4");
            assert_eq!(
                args.iter().filter(|a| a.contains("my clip")).count(),
                1,
                "the path appears once, as a single argument"
            );
            let wl = args
                .iter()
                .position(|a| a == "-protocol_whitelist")
                .unwrap();
            assert_eq!(args[wl + 1], "file");
            assert!(wl < at, "the whitelist must apply to the input");
        }
    }

    #[test]
    fn picture_arguments_fix_rate_size_and_format() {
        let url = tools::file_url(Path::new("a.mp4"));
        let args = strings(&picture_args(
            &url,
            3,
            Rational::new(30000, 1001).unwrap(),
            (160, 90),
            Threads::Auto,
        ));
        assert!(args.contains(&"0:3".to_string()));
        assert!(args.contains(
            &"fps=30000/1001,setpts=N,scale=160:90:flags=area+accurate_rnd+bitexact,format=gray"
                .to_string()
        ));
        assert_eq!(args.last().unwrap(), "pipe:1");
        assert!(args.contains(&"-nostdin".to_string()));
    }

    #[test]
    fn sound_arguments_keep_the_stored_channels() {
        let url = tools::file_url(Path::new("a.mp4"));
        // A known layout is named, so that ffmpeg does not remix to its
        // default layout for the channel count.
        let args = strings(&sound_args(&url, 1, 4, Some("quad(side)"), Threads::Auto));
        let layout = args.iter().position(|a| a == "-channel_layout").unwrap();
        assert_eq!(args[layout + 1], "quad(side)");
        assert!(!args.contains(&"-ac".to_string()));
        let ar = args.iter().position(|a| a == "-ar").unwrap();
        assert_eq!(args[ar + 1], "48000");
        assert!(args.contains(&"f32le".to_string()));
        assert_eq!(args.last().unwrap(), "pipe:1");
        // Without a usable layout name the channel count is given instead.
        for layout in [None, Some("unknown"), Some(""), Some("-y"), Some("a;b")] {
            let args = strings(&sound_args(&url, 1, 6, layout, Threads::Auto));
            let ac = args.iter().position(|a| a == "-ac").unwrap();
            assert_eq!(args[ac + 1], "6", "{layout:?}");
            assert!(!args.contains(&"-channel_layout".to_string()), "{layout:?}");
        }
    }

    #[test]
    fn one_decoding_thread_is_asked_for_before_the_input() {
        let url = tools::file_url(Path::new("a.mp4"));
        for args in [
            picture_args(&url, 0, Rational::THIRTY, (160, 284), Threads::One),
            sound_args(&url, 1, 2, None, Threads::One),
        ] {
            let args = strings(&args);
            let threads = args.iter().position(|a| a == "-threads").unwrap();
            let input = args.iter().position(|a| a == "-i").unwrap();
            assert_eq!(args[threads + 1], "1");
            assert!(threads < input, "the limit must apply to the decoder");
        }
        for args in [
            probe_args(&url),
            picture_args(&url, 0, Rational::THIRTY, (160, 284), Threads::Auto),
            sound_args(&url, 1, 2, None, Threads::Auto),
        ] {
            assert!(!strings(&args).contains(&"-threads".to_string()));
        }
    }

    #[test]
    fn layout_names_from_ffprobe_are_recognised() {
        for name in [
            "mono",
            "stereo",
            "5.1(side)",
            "7.1(wide-side)",
            "FL+FR+LFE",
            "ambisonic 1",
            "22.2",
        ] {
            assert!(usable_layout_name(name), "{name}");
        }
        for name in [
            "",
            "unknown",
            "-ac",
            "a=b",
            "a:b",
            "a,b",
            "a\nb",
            &"x".repeat(65),
        ] {
            assert!(!usable_layout_name(name), "{name:?}");
        }
    }

    fn video(rate: Option<Rational>, average: Option<Rational>) -> VideoFacts {
        VideoFacts {
            index: 0,
            codec: "h264".into(),
            profile: None,
            pixel_format: None,
            width: 2,
            height: 2,
            frame_rate: rate,
            avg_frame_rate: average,
            frame_count: None,
            expected_frame_count: None,
            duration_s: None,
        }
    }

    #[test]
    fn analysis_rate_falls_back_when_the_nominal_rate_is_implausible() {
        let r = |n, d| Rational::new(n, d);
        assert_eq!(analysis_rate(&video(r(60, 1), r(60, 1))), r(60, 1).unwrap());
        assert_eq!(
            analysis_rate(&video(r(90000, 1), r(2997, 100))),
            r(2997, 100).unwrap()
        );
        assert_eq!(analysis_rate(&video(None, None)), Rational::THIRTY);
        assert_eq!(
            analysis_rate(&video(r(1000, 1), r(1000, 1))),
            Rational::THIRTY
        );
    }

    #[test]
    fn playlists_and_scripts_are_told_from_media_formats() {
        assert_eq!(reference_format("concat"), Some("concat"));
        assert_eq!(reference_format("hls"), Some("hls"));
        assert_eq!(reference_format("hls,applehttp"), Some("hls"));
        assert_eq!(reference_format("dash"), Some("dash"));
        assert_eq!(reference_format("imf"), Some("imf"));
        for media in [
            "mov,mp4,m4a,3gp,3g2,mj2",
            "matroska,webm",
            "mpegts",
            "wav",
            "image2",
            "unknown",
            "",
        ] {
            assert_eq!(reference_format(media), None, "{media}");
        }
    }

    #[test]
    fn missing_input_is_an_input_error() {
        let options = Options::default();
        for path in ["/no/such/file.mp4", "/", ""] {
            let err = lint(path, &Profile::shorts(), &options).unwrap_err();
            assert!(matches!(err, Error::Input { .. }), "{path}: {err:?}");
            assert_eq!(err.exit_code(), 2);
        }
    }

    #[test]
    fn av_facts_prefer_declared_lengths() {
        let mut facts = Facts {
            size_bytes: 1,
            unreadable: None,
            container: None,
            video: Some(VideoFacts {
                duration_s: Some(4.0),
                ..video(None, None)
            }),
            audio: Some(AudioFacts {
                index: 1,
                codec: "aac".into(),
                profile: None,
                sample_rate: None,
                channels: None,
                channel_layout: None,
                duration_s: Some(3.0),
            }),
            av: None,
            picture: None,
            sound: None,
        };
        let av = av_facts(&facts).unwrap();
        assert_eq!((av.audio_minus_video_s, av.basis), (-1.0, "declared"));
        facts.audio.as_mut().unwrap().duration_s = None;
        assert_eq!(av_facts(&facts), None);
        facts.picture = Some(PictureFacts {
            analysis_width: 2,
            analysis_height: 2,
            analysis_frame_rate: Rational::THIRTY,
            frames: 120,
            decoded_s: 4.0,
            activity_step_frames: 3,
            activity_median: None,
            activity_p10: None,
            mask_band: None,
        });
        facts.sound = Some(SoundFacts {
            decoded_s: 4.25,
            integrated_lufs: None,
            loudness_range_lu: None,
            true_peak_dbtp: None,
            sample_peak_dbfs: None,
        });
        let av = av_facts(&facts).unwrap();
        assert_eq!((av.audio_minus_video_s, av.basis), (0.25, "decoded"));
        facts.video = None;
        assert_eq!(av_facts(&facts), None);
    }
}
