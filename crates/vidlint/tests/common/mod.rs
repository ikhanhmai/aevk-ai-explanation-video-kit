//! Helpers shared by the tests that build clips with ffmpeg.
//!
//! Clips are made at test time from ffmpeg's built-in test sources, so the
//! repository holds no media files. When ffmpeg, ffprobe or a needed encoder
//! is missing, [`tools_or_skip`] prints a note and the test returns early,
//! unless `VIDLINT_REQUIRE_FFMPEG=1` is set, in which case the test fails.

#![allow(dead_code)]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

use vidlint::Profile;

/// Width of the small test clips.
pub const SMALL_W: u32 = 270;
/// Height of the small test clips.
pub const SMALL_H: u32 = 480;

fn tool(name: &str, variable: &str) -> PathBuf {
    std::env::var_os(variable)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(name))
}

/// The ffmpeg the tests build clips with.
pub fn ffmpeg() -> PathBuf {
    tool("ffmpeg", "VIDLINT_FFMPEG")
}

fn check_tools() -> Result<(), String> {
    let encoders = Command::new(ffmpeg())
        .args(["-hide_banner", "-encoders"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|e| format!("ffmpeg cannot be started ({e})"))?;
    let listing = String::from_utf8_lossy(&encoders.stdout).into_owned();
    for needed in [" libx264 ", " aac ", " pcm_s16le "] {
        if !listing.contains(needed) {
            return Err(format!("this ffmpeg has no{needed}encoder"));
        }
    }
    Command::new(tool("ffprobe", "VIDLINT_FFPROBE"))
        .arg("-version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("ffprobe cannot be started ({e})"))?;
    Ok(())
}

/// Prints `note: ` and the text, for a test that passes without having done
/// all of its work.
///
/// The line is written straight to standard error so that it shows even
/// though the test passes: what a test prints with `eprintln!` is shown only
/// when the test fails.
pub fn note(text: &str) {
    let line = format!("note: {text}\n");
    let _ = std::io::stderr().lock().write_all(line.as_bytes());
}

/// Writes an executable shell script and returns its path once it can be
/// started.
///
/// The script must answer `-version` and exit: it is run that way here, to
/// wait until it is ready.
#[cfg(unix)]
pub fn script(dir: &Path, file: &str, text: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(file);
    std::fs::write(&path, text).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    // A script that was written a moment ago can be refused as "busy" while
    // another thread of the test binary is starting a process. Wait until
    // it runs.
    for _ in 0..500 {
        match Command::new(&path)
            .arg("-version")
            .stdin(Stdio::null())
            .output()
        {
            Ok(_) => return path,
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(10)),
        }
    }
    panic!("{} cannot be started", path.display());
}

/// Returns `true` when the tools the clip tests need are present. Otherwise
/// prints a note that the named test was skipped and returns `false`.
pub fn tools_or_skip(test: &str) -> bool {
    static CHECK: OnceLock<Result<(), String>> = OnceLock::new();
    match CHECK.get_or_init(check_tools) {
        Ok(()) => true,
        Err(why) => {
            // A CI job that must not skip sets VIDLINT_REQUIRE_FFMPEG=1.
            let required = std::env::var_os("VIDLINT_REQUIRE_FFMPEG").is_some_and(|v| v == "1");
            assert!(
                !required,
                "{test} needs ffmpeg and VIDLINT_REQUIRE_FFMPEG=1 is set: {why}"
            );
            note(&format!("skipped {test}: {why}"));
            false
        }
    }
}

/// A generated file that is removed when the test ends without a panic, and
/// left in place for inspection when it fails.
pub struct Clip(pub PathBuf);

impl Clip {
    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Clip {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = std::fs::remove_file(&self.0);
        }
    }
}

/// A fresh path for a test file, inside the build's temporary directory.
pub fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("vidlint-clips");
    std::fs::create_dir_all(&dir).expect("create the scratch directory");
    let path = dir.join(name);
    let _ = std::fs::remove_file(&path);
    path
}

/// Runs ffmpeg with `args` followed by the output path.
pub fn try_ffmpeg(args: &[String], out: &Path) -> Result<(), String> {
    let output = Command::new(ffmpeg())
        .args(["-hide_banner", "-nostdin", "-v", "error", "-y"])
        .args(args)
        .arg(out)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).into_owned())
    }
}

/// A stereo 1 kHz tone at `amplitude` (1.0 is full scale) for `seconds`.
pub fn tone(amplitude: f64, seconds: f64) -> String {
    format!(
        "aevalsrc={amplitude}*sin(2*PI*1000*t)|{amplitude}*sin(2*PI*1000*t):s=48000:d={seconds}"
    )
}

/// A moving test pattern.
pub fn pattern(width: u32, height: u32, fps: u32, seconds: f64) -> String {
    format!("testsrc2=s={width}x{height}:r={fps}:d={seconds}")
}

/// How to build one clip. [`Recipe::clean`] passes the reduced `shorts`
/// profile; each defect test changes one field.
pub struct Recipe {
    /// lavfi graph for the picture.
    pub video: String,
    /// lavfi graph for the sound, or `None` for a file without audio.
    pub audio: Option<String>,
    pub video_options: Vec<&'static str>,
    pub audio_options: Vec<&'static str>,
    pub mux_options: Vec<&'static str>,
    pub extension: &'static str,
}

/// Length of the standard test clip in seconds.
pub const CLIP_SECONDS: f64 = 6.0;
/// Length of the shorter clip in seconds.
pub const BRIEF_SECONDS: f64 = 3.0;
/// Tone amplitude that reads -14 LUFS in stereo.
pub const TONE_AT_TARGET: f64 = 0.2;

impl Recipe {
    /// A 6 s clip: 270x480 at 30 frames a second, H.264 yuv420p, moving
    /// picture, a steady tone at -14 LUFS in AAC, index at the front.
    pub fn clean() -> Self {
        Self {
            video: pattern(SMALL_W, SMALL_H, 30, CLIP_SECONDS),
            audio: Some(tone(TONE_AT_TARGET, CLIP_SECONDS)),
            video_options: vec![
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-pix_fmt",
                "yuv420p",
            ],
            audio_options: vec!["-c:a", "aac", "-b:a", "128k"],
            mux_options: vec!["-movflags", "+faststart"],
            extension: "mp4",
        }
    }

    /// The same as [`Recipe::clean`] but 3 s long, for tests where only the
    /// kind of file matters.
    pub fn brief() -> Self {
        Self {
            video: pattern(SMALL_W, SMALL_H, 30, BRIEF_SECONDS),
            audio: Some(tone(TONE_AT_TARGET, BRIEF_SECONDS)),
            ..Self::clean()
        }
    }

    fn args(&self) -> Vec<String> {
        let mut args: Vec<String> =
            vec!["-f".into(), "lavfi".into(), "-i".into(), self.video.clone()];
        if let Some(audio) = &self.audio {
            args.extend(["-f".into(), "lavfi".into(), "-i".into(), audio.clone()]);
        }
        args.extend(self.video_options.iter().map(|s| s.to_string()));
        if self.audio.is_some() {
            args.extend(self.audio_options.iter().map(|s| s.to_string()));
        }
        args.extend(self.mux_options.iter().map(|s| s.to_string()));
        args
    }

    /// Builds the clip, or says why ffmpeg refused.
    pub fn try_build(&self, name: &str) -> Result<Clip, String> {
        let out = scratch(&format!("{name}.{}", self.extension));
        try_ffmpeg(&self.args(), &out).map(|()| Clip(out))
    }

    /// Builds the clip; a failure of ffmpeg fails the test.
    pub fn build(&self, name: &str) -> Clip {
        self.try_build(name)
            .unwrap_or_else(|e| panic!("ffmpeg could not build {name}: {e}"))
    }
}

/// The `shorts` profile with the frame size of the small test clips.
pub fn small_shorts() -> Profile {
    let mut profile = Profile::shorts();
    profile.set("width", &SMALL_W.to_string()).unwrap();
    profile.set("height", &SMALL_H.to_string()).unwrap();
    profile
}

/// The rule codes of a report's findings, in report order.
pub fn codes(report: &vidlint::Report) -> Vec<&'static str> {
    report.findings.iter().map(|f| f.code).collect()
}
