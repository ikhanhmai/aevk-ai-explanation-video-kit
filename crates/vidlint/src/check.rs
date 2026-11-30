//! Turning facts and detections into findings.

use crate::facts::{round2, round3, Facts};
use crate::picture::{low_activity_runs, PictureSummary, Run};
use crate::profile::Profile;
use crate::rational::Rational;
use crate::report::{Finding, Value};
use crate::rules::{self, Severity};
use crate::sound::{loudness_layout_supported, SoundSummary, LOUDNESS_LAYOUTS};

/// Integrated loudness needs one full gating block of this length.
const LOUDNESS_MIN_SECONDS: f64 = 0.4;

/// What decoding produced, beyond the numbers kept in [`Facts`].
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Decoded {
    /// Runs found in the picture, and the frame rate it was analysed at.
    pub picture: Option<(PictureSummary, Rational)>,
    /// Runs found in the sound, and the sample rate it was analysed at.
    pub sound: Option<(SoundSummary, u32)>,
    /// Error lines ffmpeg printed while decoding the video stream.
    pub picture_errors: Vec<String>,
    /// Error lines ffmpeg printed while decoding the audio stream.
    pub sound_errors: Vec<String>,
}

/// Collects findings, dropping those whose rule the profile switches off.
struct Findings<'a> {
    profile: &'a Profile,
    list: Vec<Finding>,
}

impl Findings<'_> {
    fn add(
        &mut self,
        code: &'static str,
        range: Option<(f64, f64)>,
        measured: Option<Value>,
        threshold: Option<Value>,
        unit: Option<&'static str>,
        message: String,
    ) {
        let Some(rule) = rules::rule(code) else {
            return;
        };
        let severity = self.profile.severity_of(rule.code);
        if severity == Severity::Off {
            return;
        }
        self.list.push(Finding {
            code: rule.code,
            rule: rule.name,
            severity,
            start_s: range.map(|r| round3(r.0)),
            end_s: range.map(|r| round3(r.1)),
            measured,
            threshold,
            unit,
            message,
            fix: rule.fix,
        });
    }
}

fn number(value: f64) -> Option<Value> {
    Some(Value::Number(value))
}

fn name(value: impl Into<String>) -> Option<Value> {
    Some(Value::Text(value.into()))
}

fn list(items: &[String]) -> String {
    items.join(", ")
}

/// Seconds covered by `frames` frames at `rate`. Exact for whole seconds.
fn frame_seconds(frames: u64, rate: Rational) -> f64 {
    frames as f64 * rate.den() as f64 / rate.num() as f64
}

fn run_seconds(run: &Run, unit_seconds: impl Fn(u64) -> f64) -> (f64, f64, f64) {
    let (start, end) = (unit_seconds(run.start), unit_seconds(run.end));
    (start, end, unit_seconds(run.len()))
}

/// Applies the profile to what was measured.
pub(crate) fn evaluate(facts: &Facts, decoded: &Decoded, profile: &Profile) -> Vec<Finding> {
    let mut out = Findings {
        profile,
        list: Vec::new(),
    };

    if let Some(reason) = &facts.unreadable {
        out.add(
            "VL0101",
            None,
            None,
            None,
            None,
            format!("not readable as a media file: {reason}"),
        );
        return out.list;
    }

    if let Some(container) = &facts.container {
        if profile.require_fast_start && container.fast_start == Some(false) {
            out.add(
                "VL0105",
                None,
                name("mdat before moov"),
                name("moov before mdat"),
                None,
                "the index (moov) is stored after the media data (mdat)".to_string(),
            );
        }
    }

    check_video(facts, profile, &mut out);
    check_decode(facts, decoded, profile, &mut out);
    check_picture(decoded, profile, &mut out);
    check_audio(facts, profile, &mut out);
    check_sound(facts, decoded, profile, &mut out);

    if let Some(av) = &facts.av {
        let diff = av.audio_minus_video_s;
        if diff.abs() > profile.av_diff_max_seconds {
            let direction = if diff < 0.0 { "shorter" } else { "longer" };
            let (from, to) = if diff < 0.0 {
                (av.audio_s, av.video_s)
            } else {
                (av.video_s, av.audio_s)
            };
            out.add(
                "VL0501",
                Some((from, to)),
                number(diff),
                number(profile.av_diff_max_seconds),
                Some("s"),
                format!(
                    "the audio is {:.3} s {direction} than the video ({:.3} s against {:.3} s, {} lengths)",
                    diff.abs(),
                    av.audio_s,
                    av.video_s,
                    av.basis
                ),
            );
        }
    }

    out.list
}

fn check_video(facts: &Facts, profile: &Profile, out: &mut Findings<'_>) {
    let Some(video) = &facts.video else {
        let audio_streams = facts.container.as_ref().map_or(0, |c| c.audio_streams);
        out.add(
            "VL0102",
            None,
            None,
            None,
            None,
            format!("the file has no video stream ({audio_streams} audio stream(s))"),
        );
        return;
    };

    if !profile.video_codecs.is_empty() && !profile.video_codecs.contains(&video.codec) {
        out.add(
            "VL0201",
            None,
            name(video.codec.as_str()),
            name(list(&profile.video_codecs)),
            None,
            format!(
                "the video codec is {}; the profile allows {}",
                video.codec,
                list(&profile.video_codecs)
            ),
        );
    }

    if !profile.pixel_formats.is_empty() {
        let found = video.pixel_format.as_deref().unwrap_or("unknown");
        if !profile.pixel_formats.iter().any(|p| p == found) {
            out.add(
                "VL0202",
                None,
                name(found),
                name(list(&profile.pixel_formats)),
                None,
                format!(
                    "the pixel format is {found}; the profile allows {}",
                    list(&profile.pixel_formats)
                ),
            );
        }
    }

    if (video.width, video.height) != (profile.width, profile.height) {
        out.add(
            "VL0203",
            None,
            name(format!("{}x{}", video.width, video.height)),
            name(format!("{}x{}", profile.width, profile.height)),
            None,
            format!(
                "the frame is {}x{}; the profile expects {}x{}",
                video.width, video.height, profile.width, profile.height
            ),
        );
    }

    if !profile.frame_rates.is_empty() {
        let allowed: Vec<String> = profile
            .frame_rates
            .iter()
            .map(Rational::to_string)
            .collect();
        let ok = video
            .frame_rate
            .is_some_and(|rate| profile.frame_rates.contains(&rate));
        if !ok {
            let found = video
                .frame_rate
                .map_or_else(|| "unknown".to_string(), |r| r.to_string());
            out.add(
                "VL0204",
                None,
                name(found.as_str()),
                name(list(&allowed)),
                Some("fps"),
                format!(
                    "the frame rate is {found}; the profile allows {}",
                    list(&allowed)
                ),
            );
        }
    }

    if let (Some(rate), Some(average)) = (video.frame_rate, video.avg_frame_rate) {
        let drift = (average.as_f64() - rate.as_f64()).abs() / rate.as_f64();
        if drift > profile.frame_rate_drift_max {
            out.add(
                "VL0205",
                None,
                number((drift * 1.0e6).round() / 1.0e6),
                number(profile.frame_rate_drift_max),
                Some("ratio"),
                format!(
                    "the average frame rate {average} differs from the nominal {rate} by {:.2}%",
                    drift * 100.0
                ),
            );
        }
    }

    if let (Some(count), Some(expected)) = (video.frame_count, video.expected_frame_count) {
        if count.abs_diff(expected) > u64::from(profile.frame_count_tolerance) {
            out.add(
                "VL0206",
                None,
                number(count as f64),
                number(expected as f64),
                Some("frames"),
                format!(
                    "the container stores {count} frames; {} at {} is {expected}",
                    video
                        .duration_s
                        .map_or_else(|| "its duration".to_string(), |d| format!("{d:.3} s")),
                    video
                        .frame_rate
                        .map_or_else(|| "the nominal rate".to_string(), |r| r.to_string()),
                ),
            );
        }
    }
}

fn check_decode(facts: &Facts, decoded: &Decoded, profile: &Profile, out: &mut Findings<'_>) {
    for (stream, errors) in [
        ("video", &decoded.picture_errors),
        ("audio", &decoded.sound_errors),
    ] {
        if let Some(first) = errors.first() {
            out.add(
                "VL0103",
                None,
                number(errors.len() as f64),
                number(0.0),
                Some("lines"),
                format!(
                    "decoding the {stream} stream gave {} error line(s); first: {first}",
                    errors.len()
                ),
            );
        }
    }

    let declared_video = facts.video.as_ref().and_then(|v| v.duration_s);
    let decoded_video = facts.picture.as_ref().map(|p| p.decoded_s);
    let declared_audio = facts.audio.as_ref().and_then(|a| a.duration_s);
    let decoded_audio = facts.sound.as_ref().map(|s| s.decoded_s);
    for (stream, declared, got) in [
        ("video", declared_video, decoded_video),
        ("audio", declared_audio, decoded_audio),
    ] {
        let (Some(declared), Some(got)) = (declared, got) else {
            continue;
        };
        let shortfall = round3(declared - got);
        if shortfall > profile.decode_shortfall_max_seconds {
            out.add(
                "VL0104",
                Some((got, declared)),
                number(shortfall),
                number(profile.decode_shortfall_max_seconds),
                Some("s"),
                format!(
                    "the {stream} stream decodes to {got:.3} s but the container declares {declared:.3} s"
                ),
            );
        }
    }
}

fn check_picture(decoded: &Decoded, profile: &Profile, out: &mut Findings<'_>) {
    let Some((summary, rate)) = &decoded.picture else {
        return;
    };
    let rate = *rate;
    let frames = |n: u64| frame_seconds(n, rate);

    for run in &summary.black_runs {
        let (start, end, length) = run_seconds(run, frames);
        if length > profile.black_max_seconds {
            out.add(
                "VL0301",
                Some((start, end)),
                number(round3(length)),
                number(profile.black_max_seconds),
                Some("s"),
                format!(
                    "the picture is black for {length:.3} s ({} frame(s))",
                    run.len()
                ),
            );
        }
    }

    for run in &summary.frozen_runs {
        let (start, end, length) = run_seconds(run, frames);
        if length > profile.frozen_max_seconds {
            out.add(
                "VL0302",
                Some((start, end)),
                number(round3(length)),
                number(profile.frozen_max_seconds),
                Some("s"),
                format!(
                    "the picture does not change for {length:.3} s ({} frames)",
                    run.len()
                ),
            );
        }
    }

    let step = summary.sample_step as u64;
    let samples = |n: u64| frame_seconds(n * step, rate);
    for run in low_activity_runs(&summary.activity, profile.low_activity_threshold) {
        let (start, end, length) = run_seconds(&run, samples);
        if length > profile.low_activity_max_seconds {
            let peak = summary
                .activity
                .get(run.start as usize..run.end as usize)
                .unwrap_or(&[])
                .iter()
                .fold(0.0f64, |a, b| a.max(*b));
            out.add(
                "VL0303",
                Some((start, end)),
                number(round3(length)),
                number(profile.low_activity_max_seconds),
                Some("s"),
                format!(
                    "the picture barely changes for {length:.3} s (activity at most {peak:.3}, below {})",
                    profile.low_activity_threshold
                ),
            );
        }
    }
}

fn check_audio(facts: &Facts, profile: &Profile, out: &mut Findings<'_>) {
    let Some(audio) = &facts.audio else {
        if profile.require_audio {
            out.add(
                "VL0401",
                None,
                None,
                None,
                None,
                "the file has no audio stream".to_string(),
            );
        }
        return;
    };

    if !profile.audio_codecs.is_empty() && !profile.audio_codecs.contains(&audio.codec) {
        out.add(
            "VL0402",
            None,
            name(audio.codec.as_str()),
            name(list(&profile.audio_codecs)),
            None,
            format!(
                "the audio codec is {}; the profile allows {}",
                audio.codec,
                list(&profile.audio_codecs)
            ),
        );
    }

    if !profile.audio_sample_rates.is_empty() {
        let ok = audio
            .sample_rate
            .is_some_and(|rate| profile.audio_sample_rates.contains(&rate));
        if !ok {
            let allowed: Vec<String> = profile
                .audio_sample_rates
                .iter()
                .map(u32::to_string)
                .collect();
            let found = audio
                .sample_rate
                .map_or_else(|| "unknown".to_string(), |r| r.to_string());
            out.add(
                "VL0403",
                None,
                name(found.as_str()),
                name(list(&allowed)),
                Some("Hz"),
                format!(
                    "the audio sample rate is {found} Hz; the profile allows {}",
                    list(&allowed)
                ),
            );
        }
    }
}

fn check_sound(facts: &Facts, decoded: &Decoded, profile: &Profile, out: &mut Findings<'_>) {
    if let Some(sound) = &facts.sound {
        let high = round2(profile.loudness_target_lufs + profile.loudness_tolerance_lu);
        let low = round2(profile.loudness_target_lufs - profile.loudness_tolerance_lu);
        let target = format!(
            "target {} within {} LU",
            profile.loudness_target_lufs, profile.loudness_tolerance_lu
        );
        // A layout the meter would weight wrongly: the reading is not used.
        let unsupported = facts.audio.as_ref().filter(|audio| {
            !loudness_layout_supported(audio.channels.unwrap_or(0), audio.channel_layout.as_deref())
        });
        match sound.integrated_lufs {
            _ if sound.decoded_s < LOUDNESS_MIN_SECONDS => out.add(
                "VL0416",
                None,
                number(sound.decoded_s),
                number(LOUDNESS_MIN_SECONDS),
                Some("s"),
                format!(
                    "the audio is {:.3} s long; integrated loudness needs at least {LOUDNESS_MIN_SECONDS} s",
                    sound.decoded_s
                ),
            ),
            _ if unsupported.is_some() => {
                let layout = unsupported
                    .and_then(|audio| audio.channel_layout.as_deref())
                    .unwrap_or("unknown");
                let channels = unsupported.and_then(|audio| audio.channels).unwrap_or(0);
                out.add(
                    "VL0416",
                    None,
                    name(layout),
                    name(LOUDNESS_LAYOUTS),
                    None,
                    format!(
                        "loudness was not judged: the channel layout is {layout} ({channels} channel(s)), and integrated loudness is only measured for {LOUDNESS_LAYOUTS}"
                    ),
                );
            }
            None => out.add(
                "VL0412",
                None,
                None,
                number(low),
                Some("LUFS"),
                format!("no part of the audio is above the -70 LUFS gate: the track is silent ({target})"),
            ),
            Some(loudness) if loudness > high => out.add(
                "VL0411",
                None,
                number(loudness),
                number(high),
                Some("LUFS"),
                format!(
                    "integrated loudness {loudness:.2} LUFS is {:.2} LU above the allowed {high:.2} LUFS ({target})",
                    loudness - high
                ),
            ),
            Some(loudness) if loudness < low => out.add(
                "VL0412",
                None,
                number(loudness),
                number(low),
                Some("LUFS"),
                format!(
                    "integrated loudness {loudness:.2} LUFS is {:.2} LU below the allowed {low:.2} LUFS ({target})",
                    low - loudness
                ),
            ),
            Some(_) => {}
        }

        if let Some(peak) = sound.true_peak_dbtp {
            if peak > profile.true_peak_max_dbtp {
                out.add(
                    "VL0413",
                    None,
                    number(peak),
                    number(profile.true_peak_max_dbtp),
                    Some("dBTP"),
                    format!(
                        "true peak {peak:.2} dBTP is {:.2} dB above the ceiling {} dBTP",
                        peak - profile.true_peak_max_dbtp,
                        profile.true_peak_max_dbtp
                    ),
                );
            }
        }
    }

    let Some((summary, sample_rate)) = &decoded.sound else {
        return;
    };
    let rate = f64::from((*sample_rate).max(1));
    let samples = |n: u64| n as f64 / rate;

    for range in &summary.clip_ranges {
        out.add(
            "VL0414",
            Some((samples(range.start), samples(range.end))),
            number(range.longest_run as f64),
            number(f64::from(profile.clip_min_samples)),
            Some("samples"),
            format!(
                "{} run(s) of full-scale samples; the longest is {} samples",
                range.runs, range.longest_run
            ),
        );
    }

    for run in &summary.silent_runs {
        let (start, end, length) = run_seconds(run, samples);
        out.add(
            "VL0415",
            Some((start, end)),
            number(round3(length)),
            number(profile.silence_max_seconds),
            Some("s"),
            format!(
                "the audio is below {} dBFS for {length:.3} s",
                profile.silence_level_dbfs
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facts::{AudioFacts, AvFacts, ContainerFacts, PictureFacts, SoundFacts, VideoFacts};
    use crate::sound::ClipRange;

    fn rate(n: u64) -> Rational {
        Rational::new(n, 1).unwrap()
    }

    /// Facts of a file that passes the `shorts` profile.
    fn good() -> Facts {
        Facts {
            size_bytes: 1_000_000,
            unreadable: None,
            container: Some(ContainerFacts {
                format: "mov,mp4,m4a,3gp,3g2,mj2".into(),
                duration_s: Some(4.0),
                bit_rate: Some(2_000_000),
                video_streams: 1,
                audio_streams: 1,
                other_streams: 0,
                fast_start: Some(true),
            }),
            video: Some(VideoFacts {
                index: 0,
                codec: "h264".into(),
                profile: Some("High".into()),
                pixel_format: Some("yuv420p".into()),
                width: 1080,
                height: 1920,
                frame_rate: Some(rate(30)),
                avg_frame_rate: Some(rate(30)),
                frame_count: Some(120),
                expected_frame_count: Some(120),
                duration_s: Some(4.0),
            }),
            audio: Some(AudioFacts {
                index: 1,
                codec: "aac".into(),
                profile: Some("LC".into()),
                sample_rate: Some(48_000),
                channels: Some(2),
                channel_layout: Some("stereo".into()),
                duration_s: Some(4.0),
            }),
            av: Some(AvFacts {
                audio_minus_video_s: 0.0,
                video_s: 4.0,
                audio_s: 4.0,
                basis: "declared",
            }),
            picture: Some(PictureFacts {
                analysis_width: 160,
                analysis_height: 284,
                analysis_frame_rate: rate(30),
                frames: 120,
                decoded_s: 4.0,
                activity_step_frames: 3,
                activity_median: Some(2.0),
                activity_p10: Some(1.0),
                mask_band: None,
            }),
            sound: Some(SoundFacts {
                decoded_s: 4.0,
                integrated_lufs: Some(-14.0),
                loudness_range_lu: Some(1.0),
                true_peak_dbtp: Some(-3.0),
                sample_peak_dbfs: Some(-3.2),
            }),
        }
    }

    fn picture(black: &[(u64, u64)], frozen: &[(u64, u64)], activity: Vec<f64>) -> Decoded {
        let runs = |r: &[(u64, u64)]| r.iter().map(|&(start, end)| Run { start, end }).collect();
        Decoded {
            picture: Some((
                PictureSummary {
                    frames: 120,
                    black_runs: runs(black),
                    frozen_runs: runs(frozen),
                    activity,
                    sample_step: 3,
                },
                rate(30),
            )),
            ..Decoded::default()
        }
    }

    fn sound(clips: Vec<ClipRange>, silent: &[(u64, u64)]) -> Decoded {
        Decoded {
            sound: Some((
                SoundSummary {
                    frames: 192_000,
                    integrated_lufs: Some(-14.0),
                    loudness_range_lu: Some(1.0),
                    true_peak_dbtp: Some(-3.0),
                    sample_peak_dbfs: Some(-3.2),
                    clip_ranges: clips,
                    silent_runs: silent
                        .iter()
                        .map(|&(start, end)| Run { start, end })
                        .collect(),
                },
                48_000,
            )),
            ..Decoded::default()
        }
    }

    fn codes(facts: &Facts, decoded: &Decoded, profile: &Profile) -> Vec<&'static str> {
        evaluate(facts, decoded, profile)
            .iter()
            .map(|f| f.code)
            .collect()
    }

    fn only(facts: &Facts, decoded: &Decoded, profile: &Profile) -> Finding {
        let mut findings = evaluate(facts, decoded, profile);
        assert_eq!(findings.len(), 1, "{findings:#?}");
        findings.remove(0)
    }

    #[test]
    fn a_good_file_has_no_findings() {
        let decoded = Decoded {
            picture: picture(&[], &[], vec![2.0; 39]).picture,
            sound: sound(Vec::new(), &[]).sound,
            ..Decoded::default()
        };
        assert!(codes(&good(), &decoded, &Profile::shorts()).is_empty());
        assert!(codes(&good(), &Decoded::default(), &Profile::shorts()).is_empty());
    }

    #[test]
    fn vl0101_unreadable_stops_every_other_rule() {
        let mut facts = good();
        facts.unreadable = Some("moov atom not found".into());
        facts.video = None;
        facts.audio = None;
        let f = only(&facts, &Decoded::default(), &Profile::shorts());
        assert_eq!((f.code, f.rule), ("VL0101", "unreadable"));
        assert_eq!(f.severity, Severity::Error);
        assert!(f.message.contains("moov atom not found"));
    }

    #[test]
    fn vl0102_no_video() {
        let mut facts = good();
        facts.video = None;
        facts.picture = None;
        facts.av = None;
        let f = only(&facts, &Decoded::default(), &Profile::shorts());
        assert_eq!(f.code, "VL0102");
        assert!(f.message.contains("1 audio stream(s)"));
    }

    #[test]
    fn vl0103_decode_errors_for_either_stream() {
        let decoded = Decoded {
            picture_errors: vec!["Invalid NAL unit size".into(), "partial file".into()],
            sound_errors: vec!["channel element 0.0 is not allocated".into()],
            ..Decoded::default()
        };
        let findings = evaluate(&good(), &decoded, &Profile::shorts());
        assert_eq!(findings.len(), 2);
        assert!(findings.iter().all(|f| f.code == "VL0103"));
        assert_eq!(findings[0].measured, number(2.0));
        assert!(findings[0]
            .message
            .contains("video stream gave 2 error line(s); first: Invalid NAL unit size"));
        assert!(findings[1]
            .message
            .contains("audio stream gave 1 error line(s)"));
    }

    #[test]
    fn vl0104_decode_short_for_either_stream() {
        let mut facts = good();
        facts.picture.as_mut().unwrap().decoded_s = 2.5;
        let f = only(&facts, &Decoded::default(), &Profile::shorts());
        assert_eq!(f.code, "VL0104");
        assert_eq!((f.start_s, f.end_s), (Some(2.5), Some(4.0)));
        assert_eq!(f.measured, number(1.5));
        assert!(f.message.starts_with("the video stream decodes to 2.500 s"));

        let mut facts = good();
        facts.sound.as_mut().unwrap().decoded_s = 3.7;
        let f = only(&facts, &Decoded::default(), &Profile::shorts());
        assert!(f.message.starts_with("the audio stream decodes to 3.700 s"));

        // A shortfall at the limit, or a stream that decodes longer, is fine.
        let mut facts = good();
        facts.picture.as_mut().unwrap().decoded_s = 3.75;
        facts.sound.as_mut().unwrap().decoded_s = 4.021;
        assert!(codes(&facts, &Decoded::default(), &Profile::shorts()).is_empty());
    }

    #[test]
    fn vl0105_index_at_end_only_when_known_and_required() {
        let mut facts = good();
        facts.container.as_mut().unwrap().fast_start = Some(false);
        let f = only(&facts, &Decoded::default(), &Profile::shorts());
        assert_eq!(f.code, "VL0105");
        assert!(f.fix.contains("+faststart"));

        let mut relaxed = Profile::shorts();
        relaxed.set("require_fast_start", "false").unwrap();
        assert!(codes(&facts, &Decoded::default(), &relaxed).is_empty());

        facts.container.as_mut().unwrap().fast_start = None;
        assert!(codes(&facts, &Decoded::default(), &Profile::shorts()).is_empty());
    }

    #[test]
    fn vl0201_video_codec() {
        let mut facts = good();
        facts.video.as_mut().unwrap().codec = "hevc".into();
        let f = only(&facts, &Decoded::default(), &Profile::shorts());
        assert_eq!(f.code, "VL0201");
        assert_eq!(f.measured, name("hevc"));
        assert_eq!(f.threshold, name("h264"));
        let mut any = Profile::shorts();
        any.set("video_codecs", "").unwrap();
        assert!(codes(&facts, &Decoded::default(), &any).is_empty());
    }

    #[test]
    fn vl0202_pixel_format() {
        let mut facts = good();
        facts.video.as_mut().unwrap().pixel_format = Some("yuv444p".into());
        let f = only(&facts, &Decoded::default(), &Profile::shorts());
        assert_eq!(f.code, "VL0202");
        assert_eq!(f.measured, name("yuv444p"));
        facts.video.as_mut().unwrap().pixel_format = None;
        let f = only(&facts, &Decoded::default(), &Profile::shorts());
        assert_eq!(f.measured, name("unknown"));
    }

    #[test]
    fn vl0203_frame_size() {
        let mut facts = good();
        let v = facts.video.as_mut().unwrap();
        (v.width, v.height) = (1920, 1080);
        let f = only(&facts, &Decoded::default(), &Profile::shorts());
        assert_eq!(f.code, "VL0203");
        assert_eq!(f.measured, name("1920x1080"));
        assert_eq!(f.threshold, name("1080x1920"));
        assert!(codes(&facts, &Decoded::default(), &Profile::wide()).is_empty());
    }

    #[test]
    fn vl0204_frame_rate_is_compared_exactly() {
        let mut facts = good();
        let ntsc = Rational::new(30000, 1001).unwrap();
        let v = facts.video.as_mut().unwrap();
        v.frame_rate = Some(ntsc);
        v.avg_frame_rate = Some(ntsc);
        v.frame_count = None;
        let f = only(&facts, &Decoded::default(), &Profile::shorts());
        assert_eq!(f.code, "VL0204");
        assert_eq!(f.measured, name("30000/1001"));
        assert_eq!(f.threshold, name("30/1, 60/1"));

        let mut allowed = Profile::shorts();
        allowed.set("frame_rates", "30000/1001").unwrap();
        assert!(codes(&facts, &Decoded::default(), &allowed).is_empty());

        facts.video.as_mut().unwrap().frame_rate = None;
        let f = only(&facts, &Decoded::default(), &Profile::shorts());
        assert_eq!(f.measured, name("unknown"));
    }

    #[test]
    fn vl0205_variable_frame_rate() {
        let mut facts = good();
        facts.video.as_mut().unwrap().avg_frame_rate = Rational::new(2990, 100);
        let f = only(&facts, &Decoded::default(), &Profile::shorts());
        assert_eq!(f.code, "VL0205");
        assert_eq!(f.measured, number(0.003333));
        assert!(f.message.contains("299/10"));
        assert!(f.message.contains("0.33%"));
        // A tiny difference, as rounding in the container can give, passes.
        facts.video.as_mut().unwrap().avg_frame_rate = Rational::new(300_001, 10_000);
        assert!(codes(&facts, &Decoded::default(), &Profile::shorts()).is_empty());
    }

    #[test]
    fn vl0206_frame_count() {
        let mut facts = good();
        facts.video.as_mut().unwrap().frame_count = Some(119);
        let f = only(&facts, &Decoded::default(), &Profile::shorts());
        assert_eq!(f.code, "VL0206");
        assert_eq!((f.measured, f.threshold), (number(119.0), number(120.0)));
        assert!(f.message.contains("4.000 s at 30/1 is 120"));
        let mut loose = Profile::shorts();
        loose.set("frame_count_tolerance", "1").unwrap();
        assert!(codes(&facts, &Decoded::default(), &loose).is_empty());
        facts.video.as_mut().unwrap().frame_count = None;
        assert!(codes(&facts, &Decoded::default(), &Profile::shorts()).is_empty());
    }

    #[test]
    fn vl0301_black_runs_become_time_ranges() {
        let decoded = picture(&[(0, 1), (45, 75)], &[], vec![2.0; 39]);
        let findings = evaluate(&good(), &decoded, &Profile::shorts());
        assert_eq!(findings.len(), 2);
        assert!(findings.iter().all(|f| f.code == "VL0301"));
        assert_eq!(
            (findings[0].start_s, findings[0].end_s),
            (Some(0.0), Some(0.033))
        );
        assert_eq!(
            (findings[1].start_s, findings[1].end_s),
            (Some(1.5), Some(2.5))
        );
        assert_eq!(findings[1].measured, number(1.0));
        assert_eq!(findings[1].threshold, number(0.0));

        let mut tolerant = Profile::shorts();
        tolerant.set("black_max_seconds", "0.1").unwrap();
        assert_eq!(codes(&good(), &decoded, &tolerant), ["VL0301"]);
    }

    #[test]
    fn vl0302_frozen_must_be_longer_than_the_limit() {
        // Exactly one second (30 frames at 30 fps) is allowed; 31 frames are not.
        let at_limit = picture(&[], &[(10, 40)], vec![2.0; 39]);
        assert!(codes(&good(), &at_limit, &Profile::shorts()).is_empty());
        let over = picture(&[], &[(10, 41), (60, 62)], vec![2.0; 39]);
        let f = only(&good(), &over, &Profile::shorts());
        assert_eq!(f.code, "VL0302");
        assert_eq!((f.start_s, f.end_s), (Some(0.333), Some(1.367)));
        assert_eq!(f.measured, number(1.033));
        assert_eq!(f.unit, Some("s"));
    }

    #[test]
    fn vl0303_low_activity_uses_the_sample_step() {
        // Samples are 3 frames (0.1 s) apart. 21 still samples from index 5:
        // 0.5 s to 2.6 s, which is 2.1 s.
        let mut activity = vec![2.0; 39];
        activity[5..26].fill(0.05);
        let f = only(
            &good(),
            &picture(&[], &[], activity.clone()),
            &Profile::shorts(),
        );
        assert_eq!(f.code, "VL0303");
        assert_eq!((f.start_s, f.end_s), (Some(0.5), Some(2.6)));
        assert_eq!(f.measured, number(2.1));
        assert!(f.message.contains("activity at most 0.050"));
        // Exactly two seconds is allowed.
        activity[25] = 2.0;
        assert!(codes(
            &good(),
            &picture(&[], &[], activity.clone()),
            &Profile::shorts()
        )
        .is_empty());
        // A stricter threshold no longer sees the stretch as still.
        let mut strict = Profile::shorts();
        strict.set("low_activity_threshold", "0.01").unwrap();
        activity[25] = 0.05;
        assert!(codes(&good(), &picture(&[], &[], activity), &strict).is_empty());
    }

    #[test]
    fn vl0401_no_audio_unless_allowed() {
        let mut facts = good();
        facts.audio = None;
        facts.sound = None;
        facts.av = None;
        let f = only(&facts, &Decoded::default(), &Profile::shorts());
        assert_eq!(f.code, "VL0401");
        let mut silent_ok = Profile::shorts();
        silent_ok.set("require_audio", "false").unwrap();
        assert!(codes(&facts, &Decoded::default(), &silent_ok).is_empty());
    }

    #[test]
    fn vl0402_and_vl0403_only_apply_when_a_list_is_given() {
        let mut facts = good();
        let a = facts.audio.as_mut().unwrap();
        a.codec = "opus".into();
        a.sample_rate = Some(44_100);
        assert!(codes(&facts, &Decoded::default(), &Profile::shorts()).is_empty());
        let mut strict = Profile::shorts();
        strict.set("audio_codecs", "aac").unwrap();
        strict.set("audio_sample_rates", "48000").unwrap();
        let findings = evaluate(&facts, &Decoded::default(), &strict);
        assert_eq!(
            findings.iter().map(|f| f.code).collect::<Vec<_>>(),
            ["VL0402", "VL0403"]
        );
        assert_eq!(findings[0].measured, name("opus"));
        assert_eq!(findings[1].measured, name("44100"));
        assert_eq!(findings[1].threshold, name("48000"));
    }

    #[test]
    fn vl0411_and_vl0412_loudness_window() {
        let with = |lufs: Option<f64>| {
            let mut facts = good();
            facts.sound.as_mut().unwrap().integrated_lufs = lufs;
            facts
        };
        let p = Profile::shorts();
        let none = Decoded::default();
        // The window is -15 to -13 LUFS, both ends included.
        for inside in [-15.0, -14.0, -13.0] {
            assert!(codes(&with(Some(inside)), &none, &p).is_empty(), "{inside}");
        }
        let loud = only(&with(Some(-8.0)), &none, &p);
        assert_eq!(loud.code, "VL0411");
        assert_eq!(
            (loud.measured, loud.threshold),
            (number(-8.0), number(-13.0))
        );
        assert!(loud
            .message
            .contains("5.00 LU above the allowed -13.00 LUFS"));
        let quiet = only(&with(Some(-24.5)), &none, &p);
        assert_eq!(quiet.code, "VL0412");
        assert_eq!(quiet.threshold, number(-15.0));
        assert!(quiet.message.contains("9.50 LU below"));
        let just_over = only(&with(Some(-12.99)), &none, &p);
        assert_eq!(just_over.code, "VL0411");
        let silent = only(&with(None), &none, &p);
        assert_eq!(silent.code, "VL0412");
        assert_eq!(silent.measured, None);
        assert!(silent.message.contains("silent"));
    }

    #[test]
    fn vl0413_true_peak() {
        let mut facts = good();
        facts.sound.as_mut().unwrap().true_peak_dbtp = Some(-1.5);
        assert!(codes(&facts, &Decoded::default(), &Profile::shorts()).is_empty());
        facts.sound.as_mut().unwrap().true_peak_dbtp = Some(0.4);
        let f = only(&facts, &Decoded::default(), &Profile::shorts());
        assert_eq!(f.code, "VL0413");
        assert_eq!((f.measured, f.threshold), (number(0.4), number(-1.5)));
        assert!(f.message.contains("1.90 dB above the ceiling -1.5 dBTP"));
    }

    #[test]
    fn vl0414_clipping_ranges() {
        let decoded = sound(
            vec![ClipRange {
                start: 24_000,
                end: 36_004,
                runs: 2,
                longest_run: 5,
            }],
            &[],
        );
        let f = only(&good(), &decoded, &Profile::shorts());
        assert_eq!(f.code, "VL0414");
        assert_eq!((f.start_s, f.end_s), (Some(0.5), Some(0.75)));
        assert_eq!((f.measured, f.threshold), (number(5.0), number(3.0)));
        assert_eq!(f.unit, Some("samples"));
        assert!(f.message.starts_with("2 run(s) of full-scale samples"));
    }

    #[test]
    fn vl0415_silence() {
        let decoded = sound(Vec::new(), &[(48_000, 168_000)]);
        let f = only(&good(), &decoded, &Profile::shorts());
        assert_eq!(f.code, "VL0415");
        assert_eq!((f.start_s, f.end_s), (Some(1.0), Some(3.5)));
        assert_eq!((f.measured, f.threshold), (number(2.5), number(2.0)));
        assert!(f.message.contains("below -50 dBFS for 2.500 s"));
    }

    #[test]
    fn vl0416_short_audio_is_a_warning_and_skips_the_loudness_rules() {
        let mut facts = good();
        let s = facts.sound.as_mut().unwrap();
        s.decoded_s = 0.2;
        s.integrated_lufs = None;
        facts.audio.as_mut().unwrap().duration_s = Some(0.2);
        facts.av = None;
        let f = only(&facts, &Decoded::default(), &Profile::shorts());
        assert_eq!(f.code, "VL0416");
        assert_eq!(f.severity, Severity::Warning);
    }

    #[test]
    fn vl0416_unsupported_channel_layout_skips_the_loudness_rules() {
        // A reading taken with the wrong channel weights must not be judged,
        // whatever it says.
        for (channels, layout) in [(8, Some("7.1")), (3, Some("2.1")), (4, None)] {
            let mut facts = good();
            let a = facts.audio.as_mut().unwrap();
            a.channels = Some(channels);
            a.channel_layout = layout.map(String::from);
            facts.sound.as_mut().unwrap().integrated_lufs = Some(-30.0);
            let f = only(&facts, &Decoded::default(), &Profile::shorts());
            assert_eq!((f.code, f.severity), ("VL0416", Severity::Warning));
            assert!(f.message.contains("channel layout"), "{}", f.message);
            assert!(
                f.message.contains(layout.unwrap_or("unknown")),
                "{}",
                f.message
            );
            // The true peak does not depend on the layout and is still judged.
            facts.sound.as_mut().unwrap().true_peak_dbtp = Some(0.0);
            assert_eq!(
                codes(&facts, &Decoded::default(), &Profile::shorts()),
                ["VL0416", "VL0413"]
            );
        }
        // Layouts whose channel order the meter knows are judged as before.
        for (channels, layout) in [
            (1, Some("mono")),
            (2, None),
            (6, Some("5.1")),
            (6, Some("5.1(side)")),
        ] {
            let mut facts = good();
            let a = facts.audio.as_mut().unwrap();
            a.channels = Some(channels);
            a.channel_layout = layout.map(String::from);
            facts.sound.as_mut().unwrap().integrated_lufs = Some(-30.0);
            assert_eq!(
                codes(&facts, &Decoded::default(), &Profile::shorts()),
                ["VL0412"],
                "{channels} {layout:?}"
            );
        }
    }

    #[test]
    fn vl0501_av_length_in_both_directions() {
        let with = |audio: f64| {
            let mut facts = good();
            facts.av = Some(AvFacts {
                audio_minus_video_s: round3(audio - 4.0),
                video_s: 4.0,
                audio_s: audio,
                basis: "declared",
            });
            facts
        };
        let p = Profile::shorts();
        let none = Decoded::default();
        assert!(codes(&with(4.046), &none, &p).is_empty());
        assert!(codes(&with(3.9), &none, &p).is_empty());
        let short = only(&with(3.0), &none, &p);
        assert_eq!(short.code, "VL0501");
        assert_eq!(short.measured, number(-1.0));
        assert_eq!((short.start_s, short.end_s), (Some(3.0), Some(4.0)));
        assert!(short.message.contains("1.000 s shorter than the video"));
        let long = only(&with(4.5), &none, &p);
        assert_eq!(long.measured, number(0.5));
        assert_eq!((long.start_s, long.end_s), (Some(4.0), Some(4.5)));
        assert!(long.message.contains("0.500 s longer than the video"));
    }

    #[test]
    fn severity_overrides_relevel_or_silence_a_rule() {
        let mut facts = good();
        facts.container.as_mut().unwrap().fast_start = Some(false);
        facts.video.as_mut().unwrap().codec = "vp9".into();
        let mut p = Profile::shorts();
        p.set("severity.VL0105", "warning").unwrap();
        p.set("severity.VL0201", "off").unwrap();
        let f = only(&facts, &Decoded::default(), &p);
        assert_eq!((f.code, f.severity), ("VL0105", Severity::Warning));
    }

    #[test]
    fn every_rule_in_the_table_can_fire() {
        // One evaluation per situation; together they must cover the table.
        let mut seen: Vec<&str> = Vec::new();
        let mut strict = Profile::shorts();
        strict.set("audio_codecs", "aac").unwrap();
        strict.set("audio_sample_rates", "48000").unwrap();

        let mut unreadable = good();
        unreadable.unreadable = Some("x".into());
        seen.extend(codes(&unreadable, &Decoded::default(), &strict));

        let mut no_streams = good();
        no_streams.video = None;
        no_streams.audio = None;
        seen.extend(codes(&no_streams, &Decoded::default(), &strict));

        let mut bad = good();
        bad.container.as_mut().unwrap().fast_start = Some(false);
        let v = bad.video.as_mut().unwrap();
        v.codec = "vp9".into();
        v.pixel_format = Some("yuv444p".into());
        v.width = 640;
        v.frame_rate = Some(rate(25));
        v.avg_frame_rate = Some(rate(24));
        v.frame_count = Some(90);
        let a = bad.audio.as_mut().unwrap();
        a.codec = "mp3".into();
        a.sample_rate = Some(22_050);
        bad.picture.as_mut().unwrap().decoded_s = 1.0;
        let s = bad.sound.as_mut().unwrap();
        s.integrated_lufs = Some(-5.0);
        s.true_peak_dbtp = Some(0.5);
        bad.av.as_mut().unwrap().audio_minus_video_s = -2.0;
        let mut activity = vec![2.0; 39];
        activity[0..30].fill(0.0);
        let decoded = Decoded {
            picture: picture(&[(0, 10)], &[(0, 90)], activity).picture,
            sound: sound(
                vec![ClipRange {
                    start: 0,
                    end: 9,
                    runs: 1,
                    longest_run: 9,
                }],
                &[(0, 100_000)],
            )
            .sound,
            picture_errors: vec!["e".into()],
            sound_errors: Vec::new(),
        };
        seen.extend(codes(&bad, &decoded, &strict));

        let mut quiet = good();
        quiet.sound.as_mut().unwrap().integrated_lufs = Some(-30.0);
        seen.extend(codes(&quiet, &Decoded::default(), &strict));

        let mut short = good();
        short.sound.as_mut().unwrap().decoded_s = 0.1;
        seen.extend(codes(&short, &Decoded::default(), &strict));

        seen.sort_unstable();
        seen.dedup();
        let table: Vec<&str> = rules::RULES.iter().map(|r| r.code).collect();
        assert_eq!(seen, table);
    }
}
