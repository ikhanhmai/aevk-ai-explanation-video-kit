//! Encoding: raw RGBA frames go into one `ffmpeg` process and an MP4 file comes out.
//!
//! The file is H.264 High in yuv420p with BT.709 tags and the index at the front, plus a silent
//! stereo AAC track of the same length so that players treat it like any other video. `ffmpeg`
//! is started directly with an argument vector, never through a shell. It writes to a temporary
//! name beside the target; the file only gets its real name through [`Encoded::commit`]. If
//! anything goes wrong on the way, `ffmpeg` is killed and the temporary file is removed. The whole
//! encode has a time limit, and no step of it waits without one.
//!
//! The target is treated much as a shell redirection would treat it. A symbolic link is followed:
//! the file it names is replaced and the link stays. A file that is replaced passes its
//! permissions on to the new one. Two things differ. The new file takes the place of the old one
//! by a rename, so a file that is read-only is replaced all the same where its directory can be
//! written to. And a directory, a device or a named pipe at the target is refused, because a
//! video cannot be renamed onto it. [`check_target`] finds out before any work is done whether
//! the target can be replaced.

use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::thread;
use std::time::{Duration, Instant};

use crate::error::Error;
use crate::escape::shown;
use crate::fps::Fps;
use crate::process::{self, deadline_after, POLL, STDERR_GRACE, STDERR_LIMIT};

/// The ffmpeg encoder used for the picture.
pub const VIDEO_ENCODER: &str = "libx264";
/// The ffmpeg encoder used for the sound.
pub const AUDIO_ENCODER: &str = "aac";
/// Sample rate of the audio track, in Hz.
pub const AUDIO_SAMPLE_RATE: u32 = 48_000;
/// Smallest frame side that is accepted, in pixels.
pub const MIN_SIDE: u32 = 16;
/// Largest frame side that is accepted, in pixels.
pub const MAX_SIDE: u32 = 4096;

/// x264 quality setting: lower is better and larger.
const CRF: u32 = 18;
/// x264 speed setting.
const PRESET: &str = "medium";
/// Threads the video encoder runs on. A fixed number, because x264 writes different bytes for
/// different thread counts and the file should not depend on the machine it is made on.
const ENCODER_THREADS: u32 = 4;
/// Runs x264's lookahead inside the encode call instead of on a thread of its own, which is what
/// x264 does by default when it has several threads. With the lookahead thread, the same frames
/// were seen to give different files from run to run, depending on how fast they arrived on the
/// pipe; with this setting they did not.
const X264_PARAMS: &str = "sync-lookahead=0";

/// The video settings, in words, for reports.
pub fn video_settings() -> String {
    format!("H.264 High, yuv420p, BT.709, crf {CRF}, preset {PRESET}")
}

/// The audio settings, in words, for reports.
pub fn audio_settings() -> String {
    format!("silent stereo, {} kHz", AUDIO_SAMPLE_RATE / 1000)
}

/// What is going to be encoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoSpec {
    /// Frame width in pixels.
    pub width: u32,
    /// Frame height in pixels.
    pub height: u32,
    /// Frame rate.
    pub fps: Fps,
    /// Number of frames that will be written.
    pub frames: u64,
}

impl VideoSpec {
    /// Bytes of one RGBA frame.
    pub fn frame_bytes(&self) -> usize {
        self.width as usize * self.height as usize * 4
    }

    /// Length of the audio track in samples: the length of the video, to the nearest sample.
    pub fn audio_samples(&self) -> u64 {
        let num = u128::from(self.fps.num());
        let exact =
            u128::from(self.frames) * u128::from(self.fps.den()) * u128::from(AUDIO_SAMPLE_RATE);
        u64::try_from((exact + num / 2) / num).unwrap_or(u64::MAX)
    }

    /// Every reason this cannot be encoded as yuv420p H.264, or nothing.
    ///
    /// yuv420p stores colour at half resolution, so both sides must be even.
    pub fn problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        for (name, side) in [("width", self.width), ("height", self.height)] {
            if !(MIN_SIDE..=MAX_SIDE).contains(&side) || side % 2 != 0 {
                problems.push(format!(
                    "{name} {side}: expected an even number of pixels from {MIN_SIDE} to {MAX_SIDE}"
                ));
            }
        }
        if self.frames == 0 {
            problems.push("there are no frames to encode".to_string());
        }
        problems
    }
}

/// The path as an ffmpeg URL that is always a local file: a leading `-` is not read as an option
/// and a `name:` prefix is not read as a protocol.
fn file_url(path: &Path) -> OsString {
    let mut url = OsString::from("file:");
    url.push(path.as_os_str());
    url
}

/// The arguments `ffmpeg` is started with to encode `spec` from standard input into `output`.
///
/// The colour conversion is spelled out: without it ffmpeg converts RGB with the BT.601 matrix
/// whatever the tags say. The silent track comes from a filter source, so no audio input and no
/// input device is needed, and it is cut to the sample.
///
/// The frame rate is given twice, as `-framerate` to the reader of the raw frames and as `-r` to
/// ffmpeg itself. With the first alone, ffmpeg estimates the rate again from the frames it reads
/// and settles on a common rate that is close: 240000/1001 was encoded as 240 and 999/998 as 1,
/// with frames repeated to fill the difference.
pub fn ffmpeg_args(spec: &VideoSpec, output: &Path) -> Vec<OsString> {
    let graph = format!(
        "[0:v]scale=out_color_matrix=bt709:out_range=tv,format=yuv420p[v];\
         anullsrc=channel_layout=stereo:sample_rate={AUDIO_SAMPLE_RATE},atrim=end_sample={}[a]",
        spec.audio_samples()
    );
    let text: Vec<String> = [
        // general
        "-hide_banner",
        "-nostdin",
        "-loglevel",
        "error",
        "-y",
        // the frames, on standard input
        "-f",
        "rawvideo",
        "-pixel_format",
        "rgba",
        "-video_size",
        &format!("{}x{}", spec.width, spec.height),
        "-framerate",
        &spec.fps.as_fraction(),
        // the rate is what was asked for, not what ffmpeg would estimate from the frames
        "-r",
        &spec.fps.as_fraction(),
        "-i",
        "pipe:0",
        // colour conversion and the silent track; one filter thread, so that the result cannot
        // depend on how many processors the machine has
        "-filter_complex_threads",
        "1",
        "-filter_complex",
        &graph,
        "-map",
        "[v]",
        "-map",
        "[a]",
        // picture
        "-c:v",
        VIDEO_ENCODER,
        "-profile:v",
        "high",
        "-preset",
        PRESET,
        "-crf",
        &CRF.to_string(),
        "-threads:v",
        &ENCODER_THREADS.to_string(),
        "-x264-params",
        X264_PARAMS,
        "-pix_fmt",
        "yuv420p",
        "-color_primaries",
        "bt709",
        "-color_trc",
        "bt709",
        "-colorspace",
        "bt709",
        "-color_range",
        "tv",
        // sound
        "-c:a",
        AUDIO_ENCODER,
        "-b:a",
        "128k",
        // container: index at the front
        "-movflags",
        "+faststart",
        "-f",
        "mp4",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let mut args: Vec<OsString> = text.into_iter().map(OsString::from).collect();
    args.push(file_url(output));
    args
}

/// Whether the text of a path can only name a directory: it ends in a separator, as `out/` does,
/// or in a `.` component, as `out/.` does.
///
/// Such a path still has a last name, so a file could be written beside it, but nothing can be
/// renamed onto it.
pub(crate) fn ends_like_a_directory(path: &Path) -> bool {
    let is_separator = |byte: u8| byte.is_ascii() && std::path::is_separator(char::from(byte));
    match path.as_os_str().as_encoded_bytes() {
        [.., last] if is_separator(*last) => true,
        [.., before, b'.'] => is_separator(*before),
        _ => false,
    }
}

/// A file that is being written under a temporary name beside its target. The temporary file is
/// removed when this is dropped, unless it was moved into place.
#[derive(Debug)]
struct TempOutput {
    tmp: PathBuf,
    /// The file that will be replaced: the target as it was named, or the file a symbolic link
    /// there leads to.
    target: PathBuf,
    /// The target as it was named, on one line, for messages.
    named: String,
    moved: bool,
}

/// The temporary name used beside `target`: `.<name>.<process id>.tmp`, or with a counter after
/// the process id when `attempt` is not 0.
fn temp_path(target: &Path, attempt: u32) -> Option<PathBuf> {
    let name = target.file_name()?;
    let mut tmp = OsString::from(".");
    tmp.push(name);
    tmp.push(format!(".{}", std::process::id()));
    if attempt > 0 {
        tmp.push(format!(".{attempt}"));
    }
    tmp.push(".tmp");
    Some(target.with_file_name(tmp))
}

/// Where a name leads through symbolic links: the path of the file to replace. A link to a file
/// that does not exist yet leads to that missing file. A name that is not a link is returned as
/// it is.
fn through_links(path: &Path) -> std::io::Result<PathBuf> {
    let mut current = path.to_path_buf();
    for _ in 0..32 {
        let is_link = std::fs::symlink_metadata(&current)
            .map(|meta| meta.file_type().is_symlink())
            .unwrap_or(false);
        if !is_link {
            return Ok(current);
        }
        let named = std::fs::read_link(&current)?;
        // a relative link is relative to the directory the link is in
        current = match current.parent() {
            Some(directory) => directory.join(named),
            None => named,
        };
    }
    Err(std::io::Error::other("too many levels of symbolic links"))
}

impl TempOutput {
    /// Creates the empty temporary file. This is also the test that the target can be replaced
    /// and that its directory can be written.
    fn create(target: &Path) -> Result<TempOutput, Error> {
        let named = shown(target);
        let cannot = |reason: String| Error::Output(format!("cannot write {named}: {reason}"));
        // what the name leads to now, through any symbolic links
        if let Ok(meta) = std::fs::metadata(target) {
            if meta.is_dir() {
                return Err(cannot("it is a directory".to_string()));
            }
            if !meta.is_file() {
                // a device or a named pipe: renaming a file onto it would destroy it
                return Err(cannot(
                    "it is not a regular file but a device, a pipe or the like, and the video can only take the place of a file"
                        .to_string(),
                ));
            }
        }
        if ends_like_a_directory(target) {
            return Err(cannot(
                "the name ends like a directory; a file name is needed".to_string(),
            ));
        }
        let target = through_links(target).map_err(|e| cannot(e.to_string()))?;
        if ends_like_a_directory(&target) {
            // a link to `videos/` where there is no such directory: the temporary file could be
            // created beside that name, and the finished video could not be renamed onto it
            return Err(cannot(format!(
                "the symbolic link there leads to {}, a name that ends like a directory; a file name is needed",
                shown(&target)
            )));
        }
        let mut last = String::from("no temporary name is free");
        for attempt in 0..16 {
            let Some(tmp) = temp_path(&target, attempt) else {
                return Err(cannot("it is not a file name".to_string()));
            };
            let created = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&tmp);
            match created {
                Ok(_) => {
                    return Ok(TempOutput {
                        tmp,
                        target,
                        named,
                        moved: false,
                    })
                }
                // a leftover of an earlier run that had the same process id: try the next name
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    last = format!("{} is in the way", shown(&tmp));
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    // "Not found" for a new file means that its directory is missing. A
                    // directory that is there and still answers so does not take files.
                    return Err(cannot(match target.parent() {
                        Some(dir) if !dir.as_os_str().is_empty() => {
                            if dir.is_dir() {
                                format!("no file can be created in the directory {}", shown(dir))
                            } else if dir.exists() {
                                format!("{} is not a directory", shown(dir))
                            } else {
                                format!("the directory {} does not exist", shown(dir))
                            }
                        }
                        _ => "no file can be created in the current directory".to_string(),
                    }));
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotADirectory => {
                    let dir = target.parent().unwrap_or(Path::new("."));
                    return Err(cannot(format!("{} is not a directory", shown(dir))));
                }
                Err(e) => {
                    return Err(cannot(format!(
                        "a temporary file cannot be created beside it: {e}"
                    )))
                }
            }
        }
        Err(cannot(last))
    }

    /// Renames the temporary file to its target, replacing a file that is there. The new file
    /// takes over the permissions of the one it replaces.
    fn commit(mut self) -> Result<(), Error> {
        let cannot = |named: &str, e: std::io::Error| {
            Error::Output(format!("cannot move the finished file to {named}: {e}"))
        };
        if let Ok(old) = std::fs::metadata(&self.target) {
            if old.is_file() {
                std::fs::set_permissions(&self.tmp, old.permissions())
                    .map_err(|e| cannot(&self.named, e))?;
            }
        }
        std::fs::rename(&self.tmp, &self.target).map_err(|e| cannot(&self.named, e))?;
        self.moved = true;
        Ok(())
    }
}

impl Drop for TempOutput {
    fn drop(&mut self) {
        if !self.moved {
            let _ = std::fs::remove_file(&self.tmp);
        }
    }
}

/// Finds out, before any work is done, whether a video can be written to `target`: creates the
/// temporary file the encoder would write to, beside the target, and removes it again.
///
/// The error says what is in the way: the directory does not exist or does not take files, or
/// what is at the target is a directory, a device or a pipe.
pub fn check_target(target: &Path) -> Result<(), Error> {
    TempOutput::create(target).map(drop)
}

/// The running `ffmpeg`. It is killed and reaped when this is dropped.
struct Running {
    child: Child,
    stderr: Receiver<Vec<u8>>,
    deadline: Instant,
    limit: Duration,
}

impl Running {
    fn start(
        program: &Path,
        args: &[OsString],
        limit: Duration,
    ) -> Result<(Running, ChildStdin), Error> {
        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| Error::Encoder(format!("cannot start {}: {e}", shown(program))))?;
        let (stdin, stderr) = (child.stdin.take(), child.stderr.take());
        let running = Running {
            stderr: match stderr {
                Some(stderr) => process::drain(stderr, STDERR_LIMIT),
                None => mpsc::channel().1,
            },
            child,
            deadline: deadline_after(limit),
            limit,
        };
        match stdin {
            Some(stdin) => Ok((running, stdin)),
            None => Err(Error::Internal(
                "the pipe to ffmpeg was not created".to_string(),
            )),
        }
    }

    /// The time that is left until the limit.
    fn left(&self) -> Duration {
        self.deadline.saturating_duration_since(Instant::now())
    }

    /// Stops the process and returns the error for a run that passed its time limit.
    fn out_of_time(&mut self) -> Error {
        let _ = self.child.kill();
        let _ = self.child.wait();
        Error::Timeout(format!(
            "ffmpeg did not finish within {} s and was stopped; raise --timeout if the machine is slow",
            self.limit.as_secs()
        ))
    }

    /// Waits for the process to exit, until the time limit.
    fn wait(&mut self) -> Result<ExitStatus, Error> {
        loop {
            match self.child.try_wait() {
                Ok(Some(status)) => return Ok(status),
                Ok(None) if self.left().is_zero() => return Err(self.out_of_time()),
                Ok(None) => thread::sleep(POLL),
                Err(e) => return Err(Error::Internal(format!("waiting for ffmpeg failed: {e}"))),
            }
        }
    }

    /// The error for a process that ended, or has to be ended, before its work was done.
    fn failure(&mut self, when: &str) -> Error {
        // Make sure it is gone, then see how it went.
        let _ = self.child.kill();
        let how = match self.child.wait() {
            Ok(status) => describe_status(status),
            Err(e) => return Error::Internal(format!("waiting for ffmpeg failed: {e}")),
        };
        let said = self.stderr.recv_timeout(STDERR_GRACE).unwrap_or_default();
        let said = process::last_lines(&String::from_utf8_lossy(&said), 3);
        Error::Encoder(if said.is_empty() {
            format!("ffmpeg stopped {when} ({how}) without a message")
        } else {
            format!("ffmpeg stopped {when} ({how}): {said}")
        })
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn describe_status(status: ExitStatus) -> String {
    match status.code() {
        Some(code) => format!("exit status {code}"),
        None => "ended by a signal".to_string(),
    }
}

/// How a write to the pipe ended, with the buffer that was written.
type Written = (Vec<u8>, std::io::Result<()>);

/// Writes to `ffmpeg`'s standard input on a thread of its own.
///
/// A write to a pipe blocks for as long as the other side does not read, and nothing can call it
/// back. With the write on another thread, the caller waits for it with a time limit instead, and
/// walks away from a write that never returns: for instance when the program that was started is
/// a wrapper script, and the process it started in turn still holds the pipe after the wrapper
/// was killed.
struct Feeder {
    /// Frames for the writing thread. Dropping it closes `ffmpeg`'s input.
    frames: SyncSender<Vec<u8>>,
    written: Receiver<Written>,
}

impl Feeder {
    fn start(mut stdin: ChildStdin) -> Feeder {
        let (frames, incoming) = mpsc::sync_channel::<Vec<u8>>(1);
        let (outcome, written) = mpsc::channel::<Written>();
        thread::spawn(move || {
            for frame in incoming {
                let result = stdin.write_all(&frame);
                let failed = result.is_err();
                if outcome.send((frame, result)).is_err() || failed {
                    break;
                }
            }
            // `stdin` is dropped here, which is the end of input for ffmpeg
        });
        Feeder { frames, written }
    }
}

/// An `ffmpeg` process that is being fed frames.
///
/// Dropping an encoder that was not finished kills the process and removes the temporary file.
pub struct Encoder {
    // Declared before `output` so that the process is gone before its file is removed.
    running: Running,
    feeder: Feeder,
    output: TempOutput,
    spec: VideoSpec,
    written: u64,
}

impl Encoder {
    /// Creates the temporary file beside `target` and starts `ffmpeg`. When `target` is a
    /// symbolic link, the temporary file is beside the file the link names.
    ///
    /// `limit` is the time the whole encode may take, from now until [`Encoder::finish`]
    /// returns. When it passes, `ffmpeg` is killed and the call that was waiting returns an
    /// error.
    pub fn start(
        ffmpeg: &Path,
        spec: &VideoSpec,
        target: &Path,
        limit: Duration,
    ) -> Result<Encoder, Error> {
        let problems = spec.problems();
        if !problems.is_empty() {
            return Err(Error::Usage(problems.join("\n")));
        }
        let output = TempOutput::create(target)?;
        let (running, stdin) = Running::start(ffmpeg, &ffmpeg_args(spec, &output.tmp), limit)?;
        Ok(Encoder {
            running,
            feeder: Feeder::start(stdin),
            output,
            spec: *spec,
            written: 0,
        })
    }

    /// The temporary file `ffmpeg` writes to.
    pub fn temporary_path(&self) -> &Path {
        &self.output.tmp
    }

    /// Hands the next frame to `ffmpeg` and waits until it is written: `width * height * 4`
    /// bytes, rows top to bottom, red, green, blue, alpha.
    ///
    /// The frame is taken as a buffer and not copied; the buffer comes back to be filled with
    /// the next frame.
    pub fn write_frame(&mut self, rgba: Vec<u8>) -> Result<Vec<u8>, Error> {
        if rgba.len() != self.spec.frame_bytes() {
            return Err(Error::Internal(format!(
                "frame {} has {} bytes; a {}x{} RGBA frame has {}",
                self.written,
                rgba.len(),
                self.spec.width,
                self.spec.height,
                self.spec.frame_bytes()
            )));
        }
        if self.written >= self.spec.frames {
            return Err(Error::Internal(format!(
                "more than the {} frames that were announced",
                self.spec.frames
            )));
        }
        let when = format!(
            "while frame {} of {} was written",
            self.written + 1,
            self.spec.frames
        );
        if self.feeder.frames.send(rgba).is_err() {
            // The writing thread has ended, which it only does after a failed write.
            return Err(self.running.failure(&when));
        }
        match self.feeder.written.recv_timeout(self.running.left()) {
            Ok((buffer, Ok(()))) => {
                self.written += 1;
                Ok(buffer)
            }
            // The pipe is closed: ffmpeg has stopped reading.
            Ok((_, Err(_))) | Err(RecvTimeoutError::Disconnected) => {
                Err(self.running.failure(&when))
            }
            Err(RecvTimeoutError::Timeout) => Err(self.running.out_of_time()),
        }
    }

    /// Closes the input, waits for `ffmpeg` to finish the file and checks that it did.
    pub fn finish(self) -> Result<Encoded, Error> {
        let Encoder {
            mut running,
            feeder,
            output,
            spec,
            written,
        } = self;
        if written != spec.frames {
            // Stop ffmpeg before `output` is dropped and removes the temporary file.
            drop(running);
            drop(feeder);
            return Err(Error::Internal(format!(
                "{written} frames were written where {} were announced",
                spec.frames
            )));
        }
        // No more frames: the writing thread ends and closes ffmpeg's input.
        drop(feeder);
        let status = running.wait()?;
        if !status.success() {
            return Err(running.failure("before the file was complete"));
        }
        let bytes = std::fs::metadata(&output.tmp).map(|m| m.len()).unwrap_or(0);
        if bytes == 0 {
            return Err(Error::Encoder(
                "ffmpeg reported success but wrote an empty file".to_string(),
            ));
        }
        drop(running);
        Ok(Encoded {
            output,
            bytes,
            frames: written,
        })
    }
}

/// A complete file that still has its temporary name.
///
/// Dropping it removes the file; [`Encoded::commit`] gives it its real name.
#[derive(Debug)]
pub struct Encoded {
    output: TempOutput,
    bytes: u64,
    frames: u64,
}

impl Encoded {
    /// Where the file is now.
    pub fn path(&self) -> &Path {
        &self.output.tmp
    }

    /// Size of the file in bytes.
    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    /// Number of frames that were encoded.
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// Renames the file to the target it was made for, replacing a file that is there. The new
    /// file takes over the permissions of the one it replaces. When the target is a symbolic
    /// link, the file the link names is the one replaced.
    pub fn commit(self) -> Result<(), Error> {
        self.output.commit()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(width: u32, height: u32, fps: &str, frames: u64) -> VideoSpec {
        VideoSpec {
            width,
            height,
            fps: Fps::parse(fps).unwrap(),
            frames,
        }
    }

    fn strings(args: &[OsString]) -> Vec<String> {
        args.iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    }

    fn value_of<'a>(args: &'a [String], option: &str) -> &'a str {
        let at = args
            .iter()
            .position(|a| a == option)
            .unwrap_or_else(|| panic!("{option} is missing"));
        &args[at + 1]
    }

    #[test]
    fn the_audio_is_as_long_as_the_video_to_the_sample() {
        assert_eq!(spec(1080, 1920, "30", 180).audio_samples(), 288_000);
        assert_eq!(spec(270, 480, "10", 60).audio_samples(), 288_000);
        // 180 frames at 30000/1001 are 6.006 s
        assert_eq!(spec(270, 480, "30000/1001", 180).audio_samples(), 288_288);
        // one frame at 7 fps is 6857.14 samples
        assert_eq!(spec(16, 16, "7", 1).audio_samples(), 6857);
        assert_eq!(spec(16, 16, "1", u64::MAX).audio_samples(), u64::MAX);
    }

    #[test]
    fn odd_and_out_of_range_sizes_are_all_reported() {
        assert!(spec(1080, 1920, "30", 180).problems().is_empty());
        assert!(spec(16, 4096, "30", 1).problems().is_empty());
        let problems = spec(271, 4098, "30", 0).problems();
        assert_eq!(
            problems,
            [
                "width 271: expected an even number of pixels from 16 to 4096",
                "height 4098: expected an even number of pixels from 16 to 4096",
                "there are no frames to encode",
            ]
        );
        assert_eq!(spec(14, 480, "30", 1).problems().len(), 1);
    }

    #[test]
    fn the_arguments_describe_the_input_and_the_delivery_format() {
        let args = strings(&ffmpeg_args(
            &spec(270, 480, "30000/1001", 180),
            Path::new("out/.demo.mp4.1.tmp"),
        ));
        assert_eq!(value_of(&args, "-video_size"), "270x480");
        assert_eq!(value_of(&args, "-framerate"), "30000/1001");
        // the rate is also forced on the input, so that ffmpeg does not estimate it
        assert_eq!(value_of(&args, "-r"), "30000/1001");
        assert_eq!(args.iter().filter(|a| *a == "-r").count(), 1);
        assert_eq!(value_of(&args, "-pixel_format"), "rgba");
        assert_eq!(value_of(&args, "-i"), "pipe:0");
        assert_eq!(value_of(&args, "-c:v"), "libx264");
        assert_eq!(value_of(&args, "-profile:v"), "high");
        assert_eq!(value_of(&args, "-pix_fmt"), "yuv420p");
        for tag in ["-color_primaries", "-color_trc", "-colorspace"] {
            assert_eq!(value_of(&args, tag), "bt709");
        }
        assert_eq!(value_of(&args, "-color_range"), "tv");
        assert_eq!(value_of(&args, "-c:a"), "aac");
        assert_eq!(value_of(&args, "-movflags"), "+faststart");
        assert_eq!(value_of(&args, "-f"), "rawvideo");
        let graph = value_of(&args, "-filter_complex");
        assert!(graph.contains("scale=out_color_matrix=bt709:out_range=tv"));
        assert!(graph.contains("anullsrc=channel_layout=stereo:sample_rate=48000"));
        assert!(graph.contains("atrim=end_sample=288288[a]"));
        assert!(args.contains(&"-nostdin".to_string()));
        // the input comes before the output options, and the forced rate belongs to the input
        let input = args.iter().position(|a| a == "-i").unwrap();
        let codec = args.iter().position(|a| a == "-c:v").unwrap();
        let rate = args.iter().position(|a| a == "-r").unwrap();
        assert!(rate < input && input < codec);
    }

    #[test]
    fn the_output_is_one_argument_that_is_always_a_file() {
        for name in ["-y.mp4", "pipe:1.mp4", "my clip;rm -rf.mp4", "a%03d.mp4"] {
            let args = strings(&ffmpeg_args(&spec(16, 16, "30", 1), Path::new(name)));
            assert_eq!(args.last().unwrap(), &format!("file:{name}"));
            assert_eq!(args.iter().filter(|a| a.contains(name)).count(), 1);
            assert_eq!(args[args.len() - 2], "mp4");
            assert_eq!(args[args.len() - 3], "-f");
        }
    }

    #[test]
    fn the_file_does_not_depend_on_the_machine_or_on_timing() {
        let args = strings(&ffmpeg_args(&spec(16, 16, "30", 1), Path::new("a.mp4")));
        assert_eq!(value_of(&args, "-threads:v"), "4");
        assert_eq!(value_of(&args, "-filter_complex_threads"), "1");
        // nor on how fast the frames arrive: no lookahead thread
        assert_eq!(value_of(&args, "-x264-params"), "sync-lookahead=0");
    }

    #[test]
    fn temporary_names_are_hidden_files_beside_the_target() {
        let pid = std::process::id();
        assert_eq!(
            temp_path(Path::new("out/demo.mp4"), 0).unwrap(),
            Path::new("out").join(format!(".demo.mp4.{pid}.tmp"))
        );
        assert_eq!(
            temp_path(Path::new("demo.mp4"), 2).unwrap(),
            PathBuf::from(format!(".demo.mp4.{pid}.2.tmp"))
        );
        assert_eq!(temp_path(Path::new("/"), 0), None);
        assert_eq!(temp_path(Path::new("out/.."), 0), None);
    }

    #[test]
    fn a_target_without_a_directory_cannot_be_written() {
        let err = TempOutput::create(Path::new("/no/such/dir/demo.mp4")).unwrap_err();
        assert_eq!(
            err,
            Error::Output(
                "cannot write /no/such/dir/demo.mp4: the directory /no/such/dir does not exist"
                    .to_string()
            )
        );
        let err = TempOutput::create(Path::new("/")).unwrap_err();
        assert_eq!(err.exit_code(), 2);
        assert!(err.to_string().contains("it is a directory"), "{err}");
    }

    #[test]
    fn a_name_that_ends_like_a_directory_is_not_a_file_name() {
        for name in [
            "demo.mp4/",
            "out/demo.mp4/",
            "demo.mp4/.",
            "demo.mp4//",
            "/",
            "./",
        ] {
            assert!(ends_like_a_directory(Path::new(name)), "{name}");
        }
        for name in [
            "demo.mp4",
            "./demo.mp4",
            "out/./demo.mp4",
            "out/demo.mp4.",
            "out/..mp4",
            ".",
            "",
        ] {
            assert!(!ends_like_a_directory(Path::new(name)), "{name}");
        }
        // Nothing could be renamed onto such a name, so no temporary file is made for it.
        let dir = std::env::temp_dir();
        let target = dir.join(format!("aevk-no-such-{}.mp4/", std::process::id()));
        let err = TempOutput::create(&target).unwrap_err();
        assert_eq!(err.exit_code(), 2);
        assert!(
            err.to_string()
                .ends_with("the name ends like a directory; a file name is needed"),
            "{err}"
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_directory_that_takes_no_files_is_not_called_missing() {
        // /proc/self is a directory, and creating a file in it fails with "not found".
        if !Path::new("/proc/self").is_dir() {
            return; // no /proc on this machine: nothing to try it with
        }
        let err = TempOutput::create(Path::new("/proc/self/demo.mp4")).unwrap_err();
        assert_eq!(
            err,
            Error::Output(
                "cannot write /proc/self/demo.mp4: no file can be created in the directory /proc/self"
                    .to_string()
            )
        );
    }

    #[test]
    fn a_bad_size_is_refused_before_anything_is_started() {
        let err = Encoder::start(
            Path::new("/no/such/dir/ffmpeg"),
            &spec(271, 480, "30", 1),
            Path::new("/no/such/dir/demo.mp4"),
            Duration::from_secs(5),
        )
        .err()
        .expect("the encoder must not start");
        assert!(matches!(err, Error::Usage(_)), "{err:?}");
    }
}
