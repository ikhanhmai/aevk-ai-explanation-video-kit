//! The loudness numbers are checked against ffmpeg's own `ebur128` filter
//! on two signals. ffmpeg prints one decimal, so agreement is asserted to
//! within its rounding plus a small margin.

mod common;

use std::process::{Command, Stdio};

use common::{ffmpeg, scratch, tools_or_skip, try_ffmpeg, Clip};
use vidlint::{facts, Options};

/// What ffmpeg's `ebur128=peak=true` summary says about a file.
#[derive(Debug)]
struct Reference {
    integrated: f64,
    range: f64,
    true_peak: f64,
}

fn reference(path: &std::path::Path) -> Reference {
    let mut url = std::ffi::OsString::from("file:");
    url.push(path);
    let output = Command::new(ffmpeg())
        .args(["-hide_banner", "-nostdin", "-nostats", "-i"])
        .arg(url)
        .args(["-af", "ebur128=peak=true", "-f", "null", "-"])
        .stdin(Stdio::null())
        .output()
        .expect("run ffmpeg");
    let log = String::from_utf8_lossy(&output.stderr);
    let summary = &log[log.rfind("Summary:").expect("ebur128 prints a summary")..];
    let field = |label: &str| -> f64 {
        let rest =
            &summary[summary.find(label).unwrap_or_else(|| panic!("no {label}")) + label.len()..];
        rest.split_whitespace()
            .next()
            .and_then(|v| v.parse().ok())
            .unwrap_or_else(|| panic!("no number after {label}"))
    };
    Reference {
        integrated: field("I:"),
        range: field("LRA:"),
        true_peak: field("Peak:"),
    }
}

fn wav(name: &str, graph: &str) -> Clip {
    let out = scratch(name);
    let args: Vec<String> = ["-f", "lavfi", "-i", graph, "-c:a", "pcm_s24le"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    try_ffmpeg(&args, &out).unwrap_or_else(|e| panic!("ffmpeg could not build {name}: {e}"));
    Clip(out)
}

fn compare(name: &str, graph: &str) {
    let clip = wav(name, graph);
    let theirs = reference(clip.path());
    let ours = facts(clip.path(), None, &Options::default())
        .unwrap()
        .sound
        .expect("the sound was measured");
    let integrated = ours.integrated_lufs.unwrap();
    let range = ours.loudness_range_lu.unwrap();
    let true_peak = ours.true_peak_dbtp.unwrap();
    println!(
        "{name}: integrated {integrated:.2} LUFS (ffmpeg {:.1}), range {range:.2} LU (ffmpeg {:.1}), \
         true peak {true_peak:.2} dBTP (ffmpeg {:.1})",
        theirs.integrated, theirs.range, theirs.true_peak
    );
    assert!(
        (integrated - theirs.integrated).abs() <= 0.1,
        "{name}: {integrated} against {theirs:?}"
    );
    assert!(
        (range - theirs.range).abs() <= 0.3,
        "{name}: {range} against {theirs:?}"
    );
    assert!(
        (true_peak - theirs.true_peak).abs() <= 0.3,
        "{name}: {true_peak} against {theirs:?}"
    );
}

#[test]
fn steady_tone_matches_ffmpeg() {
    if !tools_or_skip("steady_tone_matches_ffmpeg") {
        return;
    }
    // 1 kHz in the left channel and 440 Hz, 6 dB lower, in the right.
    compare(
        "tone.wav",
        "aevalsrc=0.25*sin(2*PI*1000*t)|0.125*sin(2*PI*440*t):s=48000:d=10",
    );
}

#[test]
fn stepped_pink_noise_matches_ffmpeg() {
    if !tools_or_skip("stepped_pink_noise_matches_ffmpeg") {
        return;
    }
    // Pink noise at 44.1 kHz whose level drops by 12 dB every other four
    // seconds: a non-zero loudness range, peaks between the samples, and a
    // sample rate that has to be converted for analysis.
    compare(
        "noise.wav",
        "anoisesrc=color=pink:seed=7:amplitude=0.5:r=44100:d=16,\
         volume='if(lt(mod(t,8),4),1,0.25)':eval=frame,aformat=channel_layouts=stereo",
    );
}

#[test]
fn five_one_matches_ffmpeg() {
    if !tools_or_skip("five_one_matches_ffmpeg") {
        return;
    }
    // Pink noise at a different level in each of the six channels of a 5.1
    // track, the low-frequency channel included: the surround channels are
    // weighted up and the low-frequency channel is left out.
    compare(
        "surround.wav",
        "anoisesrc=color=pink:seed=11:amplitude=0.4:r=48000:d=8,\
         pan=5.1|c0=c0|c1=0.5*c0|c2=0.7*c0|c3=c0|c4=0.3*c0|c5=0.2*c0",
    );
}

#[test]
fn layouts_that_are_not_the_default_for_their_channel_count_match_ffmpeg() {
    if !tools_or_skip("layouts_that_are_not_the_default_for_their_channel_count_match_ffmpeg") {
        return;
    }
    // Three front channels, and four channels with side surrounds. For
    // three and four channels ffmpeg's default layouts are 2.1 and 4.0, so
    // decoding these by channel count alone would remix them, and both the
    // loudness and the peak would come out wrong. The channels must be
    // analysed as stored.
    compare(
        "three-front.wav",
        "anoisesrc=color=pink:seed=5:amplitude=0.4:r=48000:d=8,\
         pan=3.0|c0=c0|c1=0.5*c0|c2=0.7*c0",
    );
    compare(
        "quad-side.wav",
        "anoisesrc=color=pink:seed=9:amplitude=0.4:r=48000:d=8,\
         pan=quad(side)|c0=c0|c1=0.5*c0|c2=0.7*c0|c3=0.2*c0",
    );
}
