//! The demo: a bundled scene and a bundled word timeline, rendered to an MP4 file.
//!
//! No model, no agent and no network are involved. The steps are the ones a real video will go
//! through later, on bundled data: the word timeline is validated and cut into caption chunks
//! (`wordstamp`), the chunks are put into the scene's caption block, the scene is loaded strictly
//! and its layout is checked (`flatshade`), the frames are rendered on several threads and
//! encoded by `ffmpeg`, and the finished file is linted (`vidlint`) before it gets its name.
//!
//! The scene is the renderer crate's example, six seconds of a hydraulic press. The word timeline
//! was written by hand to match the scene's captions. It belongs to no audio: the demo has a
//! silent audio track and no narration yet.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use flatshade::{CheckOptions, CheckReport, FontSet, RenderOptions, Scene};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use wordstamp::{ChunkOptions, Chunks, Timeline};

use crate::encode::{self, Encoder, VideoSpec, AUDIO_ENCODER, VIDEO_ENCODER};
use crate::env::{self, EnvVars, Tool, ToolChoice, Tools};
use crate::error::Error;
use crate::fps::Fps;
use crate::render;

/// The bundled scene: a copy of the renderer crate's example, `scenes/hydraulic-press.json`.
pub const SCENE_JSON: &str = include_str!("../assets/hydraulic-press.json");
/// The bundled word timeline, written by hand to match the captions of [`SCENE_JSON`].
pub const WORDS_JSON: &str = include_str!("../assets/hydraulic-press.words.json");
/// Where the demo is written when no `--out` is given.
pub const DEFAULT_OUT: &str = "demo.mp4";

/// What `aevk demo` was asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    /// The file to write. Its name must end in `.mp4`.
    pub out: PathBuf,
    /// Frame width in pixels; `None` for the scene's own.
    pub width: Option<u32>,
    /// Frame height in pixels; `None` for the scene's own.
    pub height: Option<u32>,
    /// Frame rate; `None` for the scene's own.
    pub fps: Option<Fps>,
    /// Render threads; `None` for one per processor. The frames do not depend on it.
    pub threads: Option<usize>,
    /// The `ffmpeg` and `ffprobe` named on the command line.
    pub tools: ToolChoice,
    /// Time limit for each run of `ffmpeg` or `ffprobe`, the encode included.
    pub limit: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            out: PathBuf::from(DEFAULT_OUT),
            width: None,
            height: None,
            fps: None,
            threads: None,
            tools: ToolChoice::default(),
            limit: Duration::from_secs(600),
        }
    }
}

/// How the demo cuts its word timeline into captions: two words at a time, lower case, without
/// the punctuation of the script, and gone a tenth of a second after the last word of a chunk.
pub fn chunk_options() -> ChunkOptions {
    ChunkOptions {
        max_hold: Duration::from_millis(100),
        lowercase: true,
        strip_punctuation: true,
        ..ChunkOptions::default()
    }
}

/// Puts caption chunks into a scene: returns the scene as JSON text with the `chunks` of its
/// `captions` block replaced.
///
/// The scene must already have a `captions` block, which holds the caption style. The text is
/// read with a plain JSON parser here; strictness comes from loading the result with
/// [`flatshade::Scene::from_json`].
pub fn scene_with_captions(scene_json: &str, chunks: &Chunks) -> Result<String, String> {
    let mut scene: Value =
        serde_json::from_str(scene_json).map_err(|e| format!("the scene is not JSON: {e}"))?;
    let captions = scene
        .get_mut("captions")
        .and_then(Value::as_object_mut)
        .ok_or("the scene has no captions block to put the chunks into")?;
    let list: Vec<Value> = chunks
        .chunks()
        .iter()
        .map(|chunk| {
            let words: Vec<Value> = chunk
                .words
                .iter()
                .map(|word| json!({ "text": word.text, "start": word.start }))
                .collect();
            json!({ "words": words, "end": chunk.end })
        })
        .collect();
    captions.insert("chunks".to_string(), Value::Array(list));
    serde_json::to_string_pretty(&scene).map_err(|e| format!("the scene cannot be written: {e}"))
}

/// A scene that is ready to render, and what went into it.
#[derive(Debug, Clone)]
pub struct Prepared {
    /// The scene, loaded strictly, with the caption chunks in place.
    pub scene: Scene,
    /// The scene as JSON text, as it was loaded.
    pub scene_json: String,
    /// Number of words in the timeline.
    pub words: usize,
    /// Number of caption chunks the words were cut into.
    pub chunks: usize,
    /// What the chunking found worth a look, one line each.
    pub warnings: Vec<String>,
}

/// Validates a word timeline, cuts it into caption chunks with `options`, puts the chunks into
/// the scene and loads the scene strictly.
///
/// On failure every diagnostic that was found is returned, one line each.
pub fn prepare(
    scene_json: &str,
    words_json: &str,
    options: &ChunkOptions,
) -> Result<Prepared, Vec<String>> {
    let lines = |what: &str, found: Vec<String>| -> Vec<String> {
        let mut out = vec![format!("{what}:")];
        out.extend(found);
        out
    };
    let timeline = Timeline::from_json(words_json).map_err(|diagnostics| {
        lines(
            "the word timeline is not valid",
            diagnostics.iter().map(|d| d.to_string()).collect(),
        )
    })?;
    let chunks = wordstamp::chunk(&timeline, options);
    let scene_json = scene_with_captions(scene_json, &chunks)
        .map_err(|reason| lines("the scene cannot take the captions", vec![reason]))?;
    let scene = Scene::from_json(&scene_json, &FontSet::bundled()).map_err(|diagnostics| {
        lines(
            "the scene is not valid",
            diagnostics.iter().map(|d| d.to_string()).collect(),
        )
    })?;
    Ok(Prepared {
        scene,
        scene_json,
        words: timeline.word_count(),
        chunks: chunks.chunks().len(),
        warnings: chunks.warnings().iter().map(|d| d.to_string()).collect(),
    })
}

/// [`prepare`] for the bundled scene and word timeline. A failure here is a fault in aevk.
pub fn prepare_bundled() -> Result<Prepared, Error> {
    prepare(SCENE_JSON, WORDS_JSON, &chunk_options()).map_err(|lines| {
        Error::Internal(format!(
            "the bundled demo does not load: {}",
            lines.join("\n  ")
        ))
    })
}

/// The vidlint profile the demo file is checked against: the built-in `shorts` profile at the
/// size and frame rate that were rendered, with the two rules about silent or quiet audio
/// switched off, because the demo has no narration yet.
pub fn lint_profile(width: u32, height: u32, fps: Fps) -> Result<vidlint::Profile, String> {
    let mut profile = vidlint::Profile::shorts();
    profile.set("width", &width.to_string())?;
    profile.set("height", &height.to_string())?;
    profile.set("frame_rates", &fps.as_fraction())?;
    // too-quiet (which includes "the track is silent") and silence
    profile.set("severity.VL0412", "off")?;
    profile.set("severity.VL0415", "off")?;
    Ok(profile)
}

/// Lower-case hexadecimal SHA-256 of some bytes.
pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// One finished step of the demo, in the order the steps happen.
#[derive(Debug, Clone)]
pub enum Event {
    /// `ffmpeg` and `ffprobe` were found and `ffmpeg` has the encoders.
    Tools(Tools),
    /// The word timeline was valid and was cut into caption chunks.
    Captions {
        /// Words in the timeline.
        words: usize,
        /// Chunks they were cut into.
        chunks: usize,
        /// What the chunking found worth a look.
        warnings: Vec<String>,
    },
    /// The scene, with the chunks in place, loaded strictly.
    Scene {
        /// Frame width that will be rendered.
        width: u32,
        /// Frame height that will be rendered.
        height: u32,
        /// Frame rate that will be rendered.
        fps: Fps,
        /// Number of frames.
        frames: usize,
        /// Length of the video in seconds: frames divided by frame rate.
        seconds: f64,
        /// Number of objects in the scene.
        objects: usize,
    },
    /// The layout check ran at the size that will be rendered.
    Layout(CheckReport),
    /// Rendering starts.
    Rendering {
        /// Number of frames.
        frames: usize,
        /// Number of render threads.
        threads: usize,
    },
    /// Every frame was rendered and `ffmpeg` finished the file.
    Encoded {
        /// Number of frames.
        frames: usize,
        /// Wall-clock time of rendering and encoding together, in seconds.
        seconds: f64,
        /// Version of the `ffmpeg` that encoded.
        ffmpeg_version: String,
        /// SHA-256 of the first frame's RGBA bytes.
        first_frame_sha256: String,
        /// SHA-256 of the last frame's RGBA bytes.
        last_frame_sha256: String,
    },
    /// The file was linted.
    Lint(Box<vidlint::Report>),
    /// The file has its name.
    Written {
        /// The file.
        path: PathBuf,
        /// Its size in bytes.
        bytes: u64,
    },
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// A number of seconds without floating-point noise such as `0.30000000000000004`.
fn seconds_text(t: f64) -> String {
    let text = format!("{t:.4}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text.is_empty() {
        "0".to_string()
    } else {
        text.to_string()
    }
}

fn tool_text(tool: &Tool) -> String {
    format!(
        "{} {} ({}, from {})",
        tool.kind.name(),
        tool.version,
        tool.path.display(),
        tool.source.describe(tool.kind)
    )
}

fn tool_json(tool: &Tool) -> Value {
    json!({
        "path": tool.path.display().to_string(),
        "source": tool.source.describe(tool.kind),
        "version": tool.version,
    })
}

/// The label column of the text report is this wide.
const LABEL: usize = 10;

fn line(label: &str, text: &str) -> String {
    format!("{label:<LABEL$}{text}\n")
}

impl Event {
    /// The step as text for people: one or more lines, each ending in a line break.
    pub fn text(&self) -> String {
        match self {
            Event::Tools(tools) => line(
                "tools",
                &format!(
                    "{}, {}",
                    tool_text(&tools.ffmpeg),
                    tool_text(&tools.ffprobe)
                ),
            ),
            Event::Captions {
                words,
                chunks,
                warnings,
            } => {
                let mut out = line(
                    "captions",
                    &format!(
                        "{} in {} from the bundled word timeline",
                        plural(*words, "word", "words"),
                        plural(*chunks, "chunk", "chunks")
                    ),
                );
                for warning in warnings {
                    out += &line("", warning);
                }
                out
            }
            Event::Scene {
                width,
                height,
                fps,
                frames,
                seconds,
                objects,
            } => line(
                "scene",
                &format!(
                    "valid: {width}x{height}, {fps} fps, {} s, {}, {}",
                    seconds_text(*seconds),
                    plural(*frames, "frame", "frames"),
                    plural(*objects, "object", "objects")
                ),
            ),
            Event::Layout(report) => {
                let mut out = line(
                    "layout",
                    &format!(
                        "{}, {} in {}",
                        plural(report.errors(), "error", "errors"),
                        plural(report.warnings(), "warning", "warnings"),
                        plural(report.samples, "sample", "samples")
                    ),
                );
                for finding in &report.findings {
                    let who = match &finding.other {
                        Some(other) => format!("{} x {other}", finding.entity),
                        None => finding.entity.clone(),
                    };
                    // the columns of `flatshade check`
                    out += &line(
                        "",
                        &format!(
                            "{:<7} {} {:<15} {who}: {} ({} s to {} s, {})",
                            finding.rule.severity().name(),
                            finding.rule.code(),
                            finding.rule.name(),
                            finding.detail,
                            seconds_text(finding.from),
                            seconds_text(finding.to),
                            plural(finding.samples, "sample", "samples")
                        ),
                    );
                }
                out
            }
            Event::Rendering { frames, threads } => line(
                "render",
                &format!(
                    "{} on {}, piped to ffmpeg as raw RGBA",
                    plural(*frames, "frame", "frames"),
                    plural(*threads, "thread", "threads")
                ),
            ),
            Event::Encoded {
                frames,
                seconds,
                ffmpeg_version,
                first_frame_sha256,
                last_frame_sha256,
            } => {
                let rate = if *seconds > 0.0 {
                    format!(" ({:.1} frames/s)", *frames as f64 / seconds)
                } else {
                    String::new()
                };
                line(
                    "encoded",
                    &format!(
                        "{} in {seconds:.2} s{rate} by ffmpeg {ffmpeg_version}",
                        plural(*frames, "frame", "frames")
                    ),
                ) + &line(
                    "",
                    &format!("video  {VIDEO_ENCODER}: {}", encode::video_settings()),
                ) + &line(
                    "",
                    &format!(
                        "audio  {AUDIO_ENCODER}: {}. The demo has no narration yet.",
                        encode::audio_settings()
                    ),
                ) + &line("", &format!("first frame sha256 {first_frame_sha256}"))
                    + &line("", &format!("last frame  sha256 {last_frame_sha256}"))
            }
            Event::Lint(report) => {
                let verdict = if report.is_clean() {
                    "passed"
                } else {
                    "FAILED"
                };
                let mut out = line(
                    "lint",
                    &format!(
                        "{verdict}: {}, {} (vidlint, profile {}; {})",
                        plural(report.summary.errors, "error", "errors"),
                        plural(report.summary.warnings, "warning", "warnings"),
                        report.profile.name,
                        report.profile.overrides.join(" ")
                    ),
                );
                for finding in &report.findings {
                    let when = match (finding.start_s, finding.end_s) {
                        (Some(start), Some(end)) => format!(" at {start:.3}-{end:.3} s"),
                        _ => String::new(),
                    };
                    out += &line(
                        "",
                        &format!(
                            "{} {}{when}: {}",
                            finding.code,
                            finding.severity.as_str(),
                            finding.message
                        ),
                    );
                }
                out
            }
            Event::Written { path, bytes } => {
                line("wrote", &format!("{} ({bytes} bytes)", path.display()))
            }
        }
    }

    /// The step for the JSON report: the key it goes under, and its value. `None` for a step
    /// that only announces the next one.
    pub fn json(&self) -> Option<(&'static str, Value)> {
        Some(match self {
            Event::Tools(tools) => (
                "tools",
                json!({ "ffmpeg": tool_json(&tools.ffmpeg), "ffprobe": tool_json(&tools.ffprobe) }),
            ),
            Event::Captions {
                words,
                chunks,
                warnings,
            } => (
                "captions",
                json!({ "words": words, "chunks": chunks, "warnings": warnings }),
            ),
            Event::Scene {
                width,
                height,
                fps,
                frames,
                seconds,
                objects,
            } => (
                "scene",
                json!({
                    "width": width,
                    "height": height,
                    "fps": fps.as_fraction(),
                    "frames": frames,
                    "duration_s": seconds,
                    "objects": objects,
                }),
            ),
            Event::Layout(report) => ("layout", report.to_json()),
            Event::Rendering { .. } => return None,
            Event::Encoded {
                frames,
                seconds,
                ffmpeg_version,
                first_frame_sha256,
                last_frame_sha256,
            } => (
                "encode",
                json!({
                    "frames": frames,
                    "seconds": (seconds * 1000.0).round() / 1000.0,
                    "ffmpeg_version": ffmpeg_version,
                    "video_encoder": VIDEO_ENCODER,
                    "video_settings": encode::video_settings(),
                    "audio_encoder": AUDIO_ENCODER,
                    "audio_settings": encode::audio_settings(),
                    "narration": false,
                    "first_frame_sha256": first_frame_sha256,
                    "last_frame_sha256": last_frame_sha256,
                }),
            ),
            Event::Lint(report) => (
                "lint",
                json!({
                    "passed": report.is_clean(),
                    "errors": report.summary.errors,
                    "warnings": report.summary.warnings,
                    "profile": report.profile.name,
                    "overrides": report.profile.overrides,
                    "findings": serde_json::to_value(&report.findings).unwrap_or(Value::Null),
                    "suppressed": report.suppressed,
                }),
            ),
            Event::Written { path, bytes } => (
                "output",
                json!({ "path": path.display().to_string(), "bytes": bytes }),
            ),
        })
    }
}

/// Every reason `out` cannot be the demo's output file, found without writing anything.
pub fn target_problems(out: &Path) -> Vec<String> {
    let mut problems = Vec::new();
    let shown = out.display();
    let is_mp4 = out
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("mp4"));
    if out.file_name().is_none() {
        problems.push(format!("--out {shown}: expected a file name"));
    } else if !is_mp4 {
        problems.push(format!(
            "--out {shown}: the demo is an MP4 file; give a name that ends in .mp4"
        ));
    }
    if out.is_dir() {
        problems.push(format!("--out {shown}: it is a directory"));
    } else if out.file_name().is_some() && encode::ends_like_a_directory(out) {
        // `demo.mp4/` has a last name that ends in .mp4, and no file can have that name
        problems.push(format!(
            "--out {shown}: the name ends like a directory; give the name of a file"
        ));
    } else if let Some(dir) = out.parent().filter(|dir| !dir.as_os_str().is_empty()) {
        if dir.exists() && !dir.is_dir() {
            problems.push(format!(
                "--out {shown}: {} is not a directory",
                dir.display()
            ));
        } else if !dir.is_dir() {
            problems.push(format!(
                "--out {shown}: the directory {} does not exist",
                dir.display()
            ));
        }
    }
    problems
}

fn lint_error(error: vidlint::Error) -> Error {
    match error {
        vidlint::Error::ToolMissing { tools, detail } => Error::ToolsMissing(format!(
            "the lint could not run {}: {detail}",
            tools.join(" and ")
        )),
        vidlint::Error::Timeout { tool, seconds } => Error::Timeout(format!(
            "the lint stopped: {tool} did not finish within {seconds} s; raise --timeout if the machine is slow"
        )),
        vidlint::Error::Input { reason, .. } => Error::Output(format!(
            "the lint cannot read the encoded file: {reason}"
        )),
        vidlint::Error::Internal(message) => {
            Error::Internal(format!("the lint failed: {message}"))
        }
        other => Error::Internal(format!("the lint refused its settings: {other}")),
    }
}

/// Renders the bundled demo.
///
/// `on_event` is called after each finished step, in order, so that a caller can print progress
/// as it happens. On an error the steps that were finished have been reported, the `ffmpeg` that
/// was started has been killed if it was still running, and no file, partial or temporary, is
/// left behind. An existing file at `options.out` is only replaced when everything succeeded.
///
/// This holds for errors that are returned and for panics. It does not hold when the process is
/// ended by a signal: then the hidden temporary file stays beside the target.
pub fn run(
    options: &Options,
    vars: &EnvVars,
    on_event: &mut dyn FnMut(&Event),
) -> Result<(), Error> {
    let problems = target_problems(&options.out);
    if !problems.is_empty() {
        return Err(Error::Usage(problems.join("\n")));
    }
    let tools = env::require(
        &options.tools,
        vars,
        options.limit,
        &[VIDEO_ENCODER, AUDIO_ENCODER],
    )?;
    on_event(&Event::Tools(tools.clone()));

    let prepared = prepare_bundled()?;
    on_event(&Event::Captions {
        words: prepared.words,
        chunks: prepared.chunks,
        warnings: prepared.warnings.clone(),
    });
    let scene = &prepared.scene;
    let width = options.width.unwrap_or(scene.width());
    let height = options.height.unwrap_or(scene.height());
    let fps = match options.fps {
        Some(fps) => fps,
        None => Fps::from_whole(scene.fps()).ok_or_else(|| {
            Error::Internal(format!(
                "the bundled scene has a frame rate of {}, which is not a whole number from 1 to {}",
                scene.fps(),
                Fps::MAX
            ))
        })?,
    };
    let frames = scene.frame_count_at(fps.as_f64());
    let spec = VideoSpec {
        width,
        height,
        fps,
        frames: frames as u64,
    };
    let problems = spec.problems();
    if !problems.is_empty() {
        return Err(Error::Usage(problems.join("\n")));
    }
    on_event(&Event::Scene {
        width,
        height,
        fps,
        frames,
        seconds: frames as f64 / fps.as_f64(),
        objects: scene.object_ids().len(),
    });

    let size = Some((width, height));
    let layout = flatshade::check(
        scene,
        &CheckOptions {
            size,
            ..CheckOptions::default()
        },
    );
    let layout_errors = layout.errors();
    on_event(&Event::Layout(layout));
    if layout_errors > 0 {
        return Err(Error::Layout(format!(
            "the layout check found {} at {width}x{height}, so nothing was rendered; the bundled scene is laid out for {}x{}: keep that shape, for example --width {} --height {}",
            plural(layout_errors, "error", "errors"),
            scene.width(),
            scene.height(),
            scene.width() / 2,
            scene.height() / 2
        )));
    }

    let threads = render::threads_used(
        options.threads.unwrap_or_else(render::default_threads),
        frames,
        width,
        height,
    );
    on_event(&Event::Rendering { frames, threads });
    let started = Instant::now();
    let mut encoder = Encoder::start(&tools.ffmpeg.path, &spec, &options.out, options.limit)?;
    let render_options = RenderOptions {
        size,
        ..RenderOptions::default()
    };
    let mut first = String::new();
    let mut last = String::new();
    render::frames_in_order(
        scene,
        &render_options,
        fps,
        frames,
        threads,
        &mut |index, rgba| {
            if index == 0 {
                first = sha256_hex(&rgba);
            }
            if index + 1 == frames {
                last = sha256_hex(&rgba);
            }
            encoder.write_frame(rgba)
        },
    )?;
    let encoded = encoder.finish()?;
    on_event(&Event::Encoded {
        frames,
        seconds: started.elapsed().as_secs_f64(),
        ffmpeg_version: tools.ffmpeg.version.clone(),
        first_frame_sha256: first,
        last_frame_sha256: last,
    });

    let profile = lint_profile(width, height, fps)
        .map_err(|reason| Error::Internal(format!("the lint profile is not valid: {reason}")))?;
    let lint_options = vidlint::Options {
        ffmpeg: Some(tools.ffmpeg.path.clone()),
        ffprobe: Some(tools.ffprobe.path.clone()),
        timeout: options.limit,
    };
    let report = vidlint::lint(encoded.path(), &profile, &lint_options).map_err(lint_error)?;
    let lint_errors = report.summary.errors;
    on_event(&Event::Lint(Box::new(report)));
    if lint_errors > 0 {
        return Err(Error::Lint(format!(
            "the encoded file did not pass the lint ({}), so {} was not written",
            plural(lint_errors, "error", "errors"),
            options.out.display()
        )));
    }

    let bytes = encoded.bytes();
    encoded.commit()?;
    on_event(&Event::Written {
        path: options.out.clone(),
        bytes,
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bundled_demo_loads() {
        let prepared = prepare_bundled().expect("the bundled demo must load");
        assert_eq!((prepared.words, prepared.chunks), (12, 6));
        assert!(prepared.warnings.is_empty(), "{:?}", prepared.warnings);
        assert_eq!(
            (prepared.scene.width(), prepared.scene.height()),
            (1080, 1920)
        );
        assert_eq!(prepared.scene.frame_count(), 180);
    }

    #[test]
    fn a_broken_timeline_is_reported_with_every_diagnostic() {
        let broken = WORDS_JSON
            .replace("\"start\": 0.55", "\"start\": 0.45")
            .replace("\"s02\"", "\"s01\"");
        let lines = prepare(SCENE_JSON, &broken, &chunk_options()).unwrap_err();
        assert_eq!(lines[0], "the word timeline is not valid:");
        assert!(lines.iter().any(|l| l.starts_with("WS0109 ")), "{lines:#?}");
        assert!(lines.iter().any(|l| l.starts_with("WS0103 ")), "{lines:#?}");
    }

    #[test]
    fn a_scene_the_renderer_refuses_is_reported_with_every_diagnostic() {
        let broken = SCENE_JSON.replace("\"#737b86\"", "\"grey\"").replace(
            "\"grow-arrow\", \"target\": \"lift\"",
            "\"grow-arrow\", \"target\": \"nothing\"",
        );
        let lines = prepare(&broken, WORDS_JSON, &chunk_options()).unwrap_err();
        assert_eq!(lines[0], "the scene is not valid:");
        assert!(lines.iter().any(|l| l.starts_with("FS0102 ")), "{lines:#?}");
        assert!(lines.iter().any(|l| l.starts_with("FS0201 ")), "{lines:#?}");
        // a caption word the font cannot draw is caught by the same strict load
        let words = WORDS_JSON
            .replace(
                "\"Small push, long stroke.\"",
                "\"Smαll push, long stroke.\"",
            )
            .replace("\"Small\"", "\"Smαll\"");
        let lines = prepare(SCENE_JSON, &words, &chunk_options()).unwrap_err();
        assert!(lines.iter().any(|l| l.starts_with("FS0302 ")), "{lines:#?}");
    }

    #[test]
    fn a_scene_without_a_caption_block_cannot_take_chunks() {
        let timeline = Timeline::from_json(WORDS_JSON).unwrap();
        let chunks = wordstamp::chunk(&timeline, &chunk_options());
        assert_eq!(
            scene_with_captions("{\"format\": \"flatshade/0.0\"}", &chunks).unwrap_err(),
            "the scene has no captions block to put the chunks into"
        );
        assert!(scene_with_captions("[1, 2", &chunks)
            .unwrap_err()
            .starts_with("the scene is not JSON"));
        let lines = prepare("{}", WORDS_JSON, &chunk_options()).unwrap_err();
        assert_eq!(lines[0], "the scene cannot take the captions:");
    }

    #[test]
    fn the_lint_profile_allows_silence_and_nothing_else() {
        let fps = Fps::parse("30000/1001").unwrap();
        let profile = lint_profile(270, 480, fps).unwrap();
        assert_eq!(
            profile.overrides,
            [
                "width=270",
                "height=480",
                "frame_rates=30000/1001",
                "severity.VL0412=off",
                "severity.VL0415=off"
            ]
        );
        let shorts = vidlint::Profile::shorts();
        assert_eq!((profile.width, profile.height), (270, 480));
        assert!(profile.require_audio && profile.require_fast_start);
        assert_eq!(profile.video_codecs, shorts.video_codecs);
        assert_eq!(profile.pixel_formats, shorts.pixel_formats);
        assert_eq!(profile.black_max_seconds, shorts.black_max_seconds);
        assert_eq!(profile.severity.len(), 2);
    }

    #[test]
    fn the_output_must_be_an_mp4_file_name() {
        assert!(target_problems(Path::new("demo.mp4")).is_empty());
        assert!(target_problems(Path::new("Demo.MP4")).is_empty());
        assert!(target_problems(Path::new("./demo.mp4")).is_empty());
        for bad in ["demo.mkv", "demo", "mp4", ".mp4", "demo.mp4.txt"] {
            let problems = target_problems(Path::new(bad));
            assert_eq!(problems.len(), 1, "{bad}: {problems:?}");
            assert!(problems[0].contains("ends in .mp4"), "{problems:?}");
        }
        let problems = target_problems(Path::new("/"));
        assert!(
            problems.iter().any(|p| p.contains("expected a file name")),
            "{problems:?}"
        );
        assert!(
            problems.iter().any(|p| p.contains("it is a directory")),
            "{problems:?}"
        );
        assert_eq!(
            target_problems(Path::new("/no/such/dir/demo.mp4")),
            ["--out /no/such/dir/demo.mp4: the directory /no/such/dir does not exist"]
        );
        // a name with a separator or a `.` component at its end could never be renamed onto
        for bad in ["demo.mp4/", "demo.mp4/.", "/no/such/dir/demo.mp4/"] {
            assert_eq!(
                target_problems(Path::new(bad)),
                [format!(
                    "--out {bad}: the name ends like a directory; give the name of a file"
                )]
            );
        }
    }

    #[test]
    fn seconds_are_printed_without_noise() {
        assert_eq!(seconds_text(0.1 + 0.2), "0.3");
        assert_eq!(seconds_text(6.0), "6");
        assert_eq!(seconds_text(0.0), "0");
        assert_eq!(seconds_text(6.006), "6.006");
    }

    #[test]
    fn sha256_is_lower_case_hex() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn every_reporting_step_has_text_and_json() {
        let prepared = prepare_bundled().unwrap();
        let layout = flatshade::check(
            &prepared.scene,
            &CheckOptions {
                size: Some((90, 160)),
                step: 0.5,
                ..CheckOptions::default()
            },
        );
        let events = [
            Event::Captions {
                words: 12,
                chunks: 6,
                warnings: vec!["WS0301 warning".to_string()],
            },
            Event::Scene {
                width: 1080,
                height: 1920,
                fps: Fps::new(30, 1).unwrap(),
                frames: 180,
                seconds: 6.0,
                objects: 11,
            },
            Event::Layout(layout),
            Event::Encoded {
                frames: 180,
                seconds: 4.5,
                ffmpeg_version: "6.1.1".to_string(),
                first_frame_sha256: "aa".to_string(),
                last_frame_sha256: "bb".to_string(),
            },
            Event::Written {
                path: PathBuf::from("demo.mp4"),
                bytes: 7,
            },
        ];
        let mut keys = Vec::new();
        for event in &events {
            let text = event.text();
            assert!(text.ends_with('\n') && !text.contains("\n\n"), "{text:?}");
            let (key, value) = event.json().expect("a reporting step");
            assert!(value.is_object(), "{key}");
            keys.push(key);
        }
        assert_eq!(keys, ["captions", "scene", "layout", "encode", "output"]);
        assert_eq!(
            events[1].text(),
            "scene     valid: 1080x1920, 30 fps, 6 s, 180 frames, 11 objects\n"
        );
        assert!(events[3].text().contains("The demo has no narration yet."));
        assert_eq!(events[4].text(), "wrote     demo.mp4 (7 bytes)\n");
        let announce = Event::Rendering {
            frames: 1,
            threads: 1,
        };
        assert!(announce.json().is_none());
        assert_eq!(
            announce.text(),
            "render    1 frame on 1 thread, piped to ffmpeg as raw RGBA\n"
        );
    }
}
