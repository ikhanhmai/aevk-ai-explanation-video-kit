//! The rule table: one entry per finding code.

use std::fmt;

use serde::Serialize;

/// How much a finding matters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    /// The file fails the profile. Any error makes the exit code 1.
    Error,
    /// Reported, but does not change the exit code.
    Warning,
    /// Only meaningful in a profile's `severity` table: the rule is not
    /// reported at all. A finding never carries this value.
    Off,
}

impl Severity {
    /// Parses `"error"`, `"warning"` or `"off"`.
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "error" => Some(Severity::Error),
            "warning" | "warn" => Some(Severity::Warning),
            "off" => Some(Severity::Off),
            _ => None,
        }
    }

    /// The lower-case name used in output and in profiles.
    pub fn as_str(&self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Off => "off",
        }
    }
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // `pad` honours a width given by the caller, so tables line up.
        f.pad(self.as_str())
    }
}

/// One rule: what a finding code means.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Rule {
    /// Stable code, for example `VL0301`.
    pub code: &'static str,
    /// Short kebab-case name, for example `black-picture`.
    pub name: &'static str,
    /// Severity used when the profile does not override it.
    pub default_severity: Severity,
    /// One line: what is wrong when this rule fires.
    pub summary: &'static str,
    /// How the rule measures, in plain words.
    pub measures: &'static str,
    /// Profile keys that tune the rule. Every rule can also be re-levelled
    /// or switched off with `severity.<CODE>`.
    pub keys: &'static [&'static str],
    /// One-line suggestion for fixing the file.
    pub fix: &'static str,
}

/// Every rule vidlint knows, in code order.
pub const RULES: &[Rule] = &[
    Rule {
        code: "VL0101",
        name: "unreadable",
        default_severity: Severity::Error,
        summary: "The file is empty, ffprobe cannot read it as media, or it is a playlist or script.",
        measures: "The file size is read, then ffprobe is asked for the container and stream description. \
                   The rule fires when the file has zero bytes, when ffprobe exits with an error, when it \
                   reports no streams, and when the file is a playlist or script that points to other \
                   files (ffmpeg's concat, hls, dash and imf formats), which is not followed. No other \
                   rule can run on such a file.",
        keys: &[],
        fix: "Render or encode the file again and check that the encoder finished.",
    },
    Rule {
        code: "VL0102",
        name: "no-video",
        default_severity: Severity::Error,
        summary: "The file has no video stream.",
        measures: "The first stream of type video that is not an attached picture (cover art) is taken as the \
                   video. The rule fires when there is none.",
        keys: &[],
        fix: "Check the mapping of the encode; the picture was not written.",
    },
    Rule {
        code: "VL0103",
        name: "decode-errors",
        default_severity: Severity::Error,
        summary: "A stream could not be decoded without errors.",
        measures: "Each stream is decoded once with ffmpeg at log level error. The rule fires when ffmpeg \
                   prints error lines or exits with a failure status, and when the audio has a channel \
                   count the loudness meter cannot take. The measured value is the number of error \
                   lines in the first 64 KiB of ffmpeg's messages; the first one is quoted.",
        keys: &[],
        fix: "Encode the file again; a damaged or cut-off file is the usual cause.",
    },
    Rule {
        code: "VL0104",
        name: "decode-short",
        default_severity: Severity::Error,
        summary: "A stream decodes to less time than the container declares.",
        measures: "The decoded length (frames divided by frame rate for video, samples divided by sample rate \
                   for audio) is compared with the duration the container declares for that stream. The rule \
                   fires when the decoded length is shorter by more than decode_shortfall_max_seconds.",
        keys: &["decode_shortfall_max_seconds"],
        fix: "Encode the file again; the media data ends before the index says it should.",
    },
    Rule {
        code: "VL0105",
        name: "index-at-end",
        default_severity: Severity::Error,
        summary: "The MP4 index (moov) is after the media data, so playback cannot start before the whole file has arrived.",
        measures: "For MP4 and MOV files the top-level boxes are read in order. The rule fires when the mdat \
                   box comes before the moov box. Other containers are not checked.",
        keys: &["require_fast_start"],
        fix: "Remux with: ffmpeg -i in.mp4 -c copy -movflags +faststart out.mp4",
    },
    Rule {
        code: "VL0201",
        name: "video-codec",
        default_severity: Severity::Error,
        summary: "The video codec is not one the profile allows.",
        measures: "The codec name ffprobe reports for the video stream is compared with video_codecs. An \
                   empty list allows any codec.",
        keys: &["video_codecs"],
        fix: "Encode the video with an allowed codec, for example -c:v libx264.",
    },
    Rule {
        code: "VL0202",
        name: "pixel-format",
        default_severity: Severity::Error,
        summary: "The pixel format is not one the profile allows.",
        measures: "The pixel format ffprobe reports for the video stream is compared with pixel_formats. An \
                   empty list allows any format.",
        keys: &["pixel_formats"],
        fix: "Encode with an allowed pixel format, for example -pix_fmt yuv420p.",
    },
    Rule {
        code: "VL0203",
        name: "frame-size",
        default_severity: Severity::Error,
        summary: "The frame size differs from the profile.",
        measures: "The stored width and height of the video stream are compared with width and height. \
                   Rotation metadata and non-square pixels are not taken into account.",
        keys: &["width", "height"],
        fix: "Render at the profile's size, or choose the profile that matches the intended size.",
    },
    Rule {
        code: "VL0204",
        name: "frame-rate",
        default_severity: Severity::Error,
        summary: "The frame rate is not one the profile allows.",
        measures: "The nominal frame rate of the video stream (ffprobe's r_frame_rate) is compared as an \
                   exact fraction with frame_rates, so 30000/1001 does not pass as 30/1. An empty list \
                   allows any rate.",
        keys: &["frame_rates"],
        fix: "Render and encode at one of the allowed rates.",
    },
    Rule {
        code: "VL0205",
        name: "variable-frame-rate",
        default_severity: Severity::Error,
        summary: "The average frame rate differs from the nominal frame rate, so frames are not evenly spaced.",
        measures: "The relative difference between ffprobe's avg_frame_rate and r_frame_rate is computed. \
                   The rule fires when it is larger than frame_rate_drift_max. Individual frame timestamps \
                   are not inspected.",
        keys: &["frame_rate_drift_max"],
        fix: "Encode at a constant frame rate, for example with the fps filter or -fps_mode cfr.",
    },
    Rule {
        code: "VL0206",
        name: "frame-count",
        default_severity: Severity::Error,
        summary: "The number of frames does not match the duration at the nominal frame rate.",
        measures: "When the container stores a frame count, it is compared with the video duration times the \
                   nominal frame rate, rounded to a whole frame. The rule fires when they differ by more \
                   than frame_count_tolerance frames.",
        keys: &["frame_count_tolerance"],
        fix: "Look for dropped or duplicated frames in the render or the encode.",
    },
    Rule {
        code: "VL0301",
        name: "black-picture",
        default_severity: Severity::Error,
        summary: "The picture is black for longer than the profile allows.",
        measures: "The video is decoded to a small grey picture. A frame is black when at least \
                   black_pixel_ratio of its pixels have a luma at or below black_pixel_level (a fraction of \
                   full scale). The rule fires for each run of black frames longer than black_max_seconds. \
                   Rows inside mask_band are ignored.",
        keys: &[
            "black_pixel_level",
            "black_pixel_ratio",
            "black_max_seconds",
            "mask_band",
        ],
        fix: "Look at the render at the reported time; a missing layer or a late first frame is the usual cause.",
    },
    Rule {
        code: "VL0302",
        name: "frozen-picture",
        default_severity: Severity::Error,
        summary: "The picture does not change for longer than the profile allows.",
        measures: "Each decoded grey frame is compared with the first frame of the current stretch. While \
                   the mean absolute difference stays at or below frozen_tolerance (on a 0 to 255 scale) the \
                   stretch continues; otherwise a new stretch starts at that frame. The rule fires for each \
                   stretch longer than frozen_max_seconds. Rows inside mask_band are ignored. A black \
                   stretch that is long enough is also frozen and is reported under both codes.",
        keys: &["frozen_tolerance", "frozen_max_seconds", "mask_band"],
        fix: "Look for a stalled render or duplicated frames at the reported time, or add motion to a long hold.",
    },
    Rule {
        code: "VL0303",
        name: "low-activity",
        default_severity: Severity::Error,
        summary: "The picture barely changes for longer than the profile allows.",
        measures: "Frames are sampled at about 10 per second. For each pair of neighbouring samples the mean \
                   absolute difference of the grey picture is computed (0 to 255 scale). The rule fires for \
                   each run of pairs below low_activity_threshold that lasts longer than \
                   low_activity_max_seconds. Rows inside mask_band are ignored, so burned-in captions need \
                   not hide a still scene.",
        keys: &[
            "low_activity_threshold",
            "low_activity_max_seconds",
            "mask_band",
        ],
        fix: "Add a visual event in the reported range, or raise the limit if stillness is intended.",
    },
    Rule {
        code: "VL0401",
        name: "no-audio",
        default_severity: Severity::Error,
        summary: "The file has no audio stream.",
        measures: "The first stream of type audio is taken as the audio. The rule fires when there is none \
                   and require_audio is true.",
        keys: &["require_audio"],
        fix: "Mux the audio track, or pass --no-audio if the file is meant to be silent.",
    },
    Rule {
        code: "VL0402",
        name: "audio-codec",
        default_severity: Severity::Error,
        summary: "The audio codec is not one the profile allows.",
        measures: "The codec name ffprobe reports for the audio stream is compared with audio_codecs. An \
                   empty list, the default, allows any codec.",
        keys: &["audio_codecs"],
        fix: "Encode the audio with an allowed codec, for example -c:a aac.",
    },
    Rule {
        code: "VL0403",
        name: "audio-sample-rate",
        default_severity: Severity::Error,
        summary: "The audio sample rate is not one the profile allows.",
        measures: "The sample rate ffprobe reports for the audio stream is compared with audio_sample_rates. \
                   An empty list, the default, allows any rate.",
        keys: &["audio_sample_rates"],
        fix: "Encode the audio at an allowed rate, for example -ar 48000.",
    },
    Rule {
        code: "VL0411",
        name: "too-loud",
        default_severity: Severity::Error,
        summary: "Integrated loudness is above the target range.",
        measures: "The audio is decoded to 48 kHz float samples with its stored channels and measured per \
                   EBU R 128 (gated integrated loudness). The rule fires when the result is above \
                   loudness_target_lufs plus loudness_tolerance_lu.",
        keys: &["loudness_target_lufs", "loudness_tolerance_lu"],
        fix: "Lower the gain by the reported difference, for example with ffmpeg's volume or loudnorm filter.",
    },
    Rule {
        code: "VL0412",
        name: "too-quiet",
        default_severity: Severity::Error,
        summary: "Integrated loudness is below the target range, or the track is silent.",
        measures: "Measured as for VL0411. The rule fires when the result is below loudness_target_lufs \
                   minus loudness_tolerance_lu, or when no part of the track is above the -70 LUFS gate.",
        keys: &["loudness_target_lufs", "loudness_tolerance_lu"],
        fix: "Raise the gain by the reported difference, for example with ffmpeg's volume or loudnorm filter.",
    },
    Rule {
        code: "VL0413",
        name: "true-peak",
        default_severity: Severity::Error,
        summary: "The true peak is above the profile's ceiling.",
        measures: "The decoded samples are oversampled four times and the largest absolute value over all \
                   channels is taken, in dBTP. The rule fires when it is above true_peak_max_dbtp.",
        keys: &["true_peak_max_dbtp"],
        fix: "Lower the gain or put a true-peak limiter on the master.",
    },
    Rule {
        code: "VL0414",
        name: "clipping",
        default_severity: Severity::Error,
        summary: "The audio has runs of full-scale samples.",
        measures: "In each channel, a run of at least clip_min_samples neighbouring samples whose absolute \
                   value is at or above clip_level (a fraction of full scale) counts as clipped. Runs less \
                   than one second apart are reported as one range. A lossy codec smooths clipped peaks, so \
                   clipping that happened before a lossy encode may only show as a high true peak.",
        keys: &["clip_level", "clip_min_samples"],
        fix: "Lower the level before the stage that clips; clipped samples cannot be repaired afterwards.",
    },
    Rule {
        code: "VL0415",
        name: "silence",
        default_severity: Severity::Error,
        summary: "The audio is silent for longer than the profile allows.",
        measures: "A moment is silent when every channel is below silence_level_dbfs. The rule fires for \
                   each silent run longer than silence_max_seconds, at the start and end of the file as well \
                   as inside it.",
        keys: &["silence_level_dbfs", "silence_max_seconds"],
        fix: "Look for a missing clip or a gap in the mix at the reported time.",
    },
    Rule {
        code: "VL0416",
        name: "loudness-unmeasured",
        default_severity: Severity::Warning,
        summary: "Integrated loudness could not be measured: the audio is too short, or its channel layout is not supported.",
        measures: "Integrated loudness needs at least one 400 ms block, and the measurement weights the \
                   channels correctly only for mono, stereo, 3.0, quad, 5.0 and 5.1. The rule fires when the \
                   decoded audio is shorter than 400 ms, and when the channel layout is another one, such \
                   as 2.1 or 7.1. The loudness rules VL0411 and VL0412 are then not applied; the peak, \
                   clipping and silence rules still are.",
        keys: &[],
        fix: "Nothing to fix if the clip is meant to be this short; for another channel layout, check loudness with a tool that supports it.",
    },
    Rule {
        code: "VL0501",
        name: "av-length",
        default_severity: Severity::Error,
        summary: "Audio and video lengths differ by more than the profile allows.",
        measures: "The durations the container declares for the audio and video streams are compared; when \
                   either is missing, the decoded lengths are used for both. The rule fires when the \
                   absolute difference is larger than av_diff_max_seconds.",
        keys: &["av_diff_max_seconds"],
        fix: "Trim or pad the audio to the video length, or encode with -shortest.",
    },
];

/// Looks up a rule by its code. The comparison ignores case.
pub fn rule(code: &str) -> Option<&'static Rule> {
    let code = code.trim();
    RULES.iter().find(|r| r.code.eq_ignore_ascii_case(code))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_unique_sorted_and_well_formed() {
        let mut previous = "";
        for r in RULES {
            assert!(r.code > previous, "{} out of order", r.code);
            previous = r.code;
            assert_eq!(r.code.len(), 6);
            assert!(r.code.starts_with("VL"));
            assert!(r.code[2..].bytes().all(|b| b.is_ascii_digit()));
            assert!(!r.summary.is_empty() && !r.measures.is_empty() && !r.fix.is_empty());
            assert_ne!(r.default_severity, Severity::Off);
        }
    }

    #[test]
    fn names_are_unique_kebab_case() {
        let mut names: Vec<&str> = RULES.iter().map(|r| r.name).collect();
        names.sort_unstable();
        let count = names.len();
        names.dedup();
        assert_eq!(names.len(), count);
        for name in names {
            assert!(name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b == b'-' || b.is_ascii_digit()));
        }
    }

    #[test]
    fn lookup_ignores_case() {
        assert_eq!(rule("vl0301").unwrap().name, "black-picture");
        assert!(rule("VL9999").is_none());
    }

    #[test]
    fn severity_pads_in_tables() {
        assert_eq!(format!("{:<7}|", Severity::Error), "error  |");
        assert_eq!(format!("{}|", Severity::Warning), "warning|");
    }

    #[test]
    fn severity_round_trips() {
        for s in [Severity::Error, Severity::Warning, Severity::Off] {
            assert_eq!(Severity::parse(s.as_str()), Some(s));
        }
        assert_eq!(Severity::parse("fatal"), None);
    }
}
