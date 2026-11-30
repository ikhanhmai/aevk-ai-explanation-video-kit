//! Facts: what was measured, before any threshold is applied.

use serde::Serialize;

use crate::rational::Rational;

/// Everything vidlint measured about one file. Facts do not depend on the
/// profile, except that `mask_band` changes which rows the picture
/// statistics are computed on.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Facts {
    /// File size in bytes.
    pub size_bytes: u64,
    /// Why the file could not be read as media, when it could not: it is
    /// empty, ffprobe cannot read it, or it is a playlist or script that
    /// points to other files. All other fields except `size_bytes` are then
    /// `None`.
    pub unreadable: Option<String>,
    /// Container-level facts.
    pub container: Option<ContainerFacts>,
    /// The video stream that was checked.
    pub video: Option<VideoFacts>,
    /// The audio stream that was checked.
    pub audio: Option<AudioFacts>,
    /// Audio length against video length.
    pub av: Option<AvFacts>,
    /// Statistics of the decoded picture. `None` when decoding was skipped
    /// or there is no video stream.
    pub picture: Option<PictureFacts>,
    /// Loudness and peaks of the decoded audio. `None` when decoding was
    /// skipped or there is no audio stream.
    pub sound: Option<SoundFacts>,
}

/// Facts about the container.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ContainerFacts {
    /// Format name as ffprobe reports it, for example
    /// `mov,mp4,m4a,3gp,3g2,mj2`.
    pub format: String,
    /// Duration the container declares, in seconds.
    pub duration_s: Option<f64>,
    /// Overall bit rate in bits per second.
    pub bit_rate: Option<u64>,
    /// Number of video streams, not counting attached pictures.
    pub video_streams: u32,
    /// Number of audio streams.
    pub audio_streams: u32,
    /// Number of other streams (subtitles, data, attached pictures).
    pub other_streams: u32,
    /// For MP4 and MOV: whether the index (moov) is before the media data
    /// (mdat). `None` for other containers, or when neither box was found.
    pub fast_start: Option<bool>,
}

/// Facts about the video stream.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct VideoFacts {
    /// Stream index inside the file.
    pub index: u32,
    /// Codec name, for example `h264`.
    pub codec: String,
    /// Codec profile, for example `High`.
    pub profile: Option<String>,
    /// Pixel format, for example `yuv420p`.
    pub pixel_format: Option<String>,
    /// Stored frame width in pixels.
    pub width: u32,
    /// Stored frame height in pixels.
    pub height: u32,
    /// Nominal frame rate (ffprobe's `r_frame_rate`).
    pub frame_rate: Option<Rational>,
    /// Average frame rate (ffprobe's `avg_frame_rate`).
    pub avg_frame_rate: Option<Rational>,
    /// Number of frames the container stores for the stream, when it
    /// stores one.
    pub frame_count: Option<u64>,
    /// Duration times nominal frame rate, rounded to a whole frame.
    pub expected_frame_count: Option<u64>,
    /// Duration the container declares for the stream, in seconds.
    pub duration_s: Option<f64>,
}

/// Facts about the audio stream.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AudioFacts {
    /// Stream index inside the file.
    pub index: u32,
    /// Codec name, for example `aac`.
    pub codec: String,
    /// Codec profile, for example `LC`.
    pub profile: Option<String>,
    /// Sample rate in Hz.
    pub sample_rate: Option<u32>,
    /// Number of channels.
    pub channels: Option<u32>,
    /// Channel layout name, for example `stereo`.
    pub channel_layout: Option<String>,
    /// Duration the container declares for the stream, in seconds.
    pub duration_s: Option<f64>,
}

/// Audio length against video length.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AvFacts {
    /// Audio length minus video length in seconds; negative when the audio
    /// is shorter.
    pub audio_minus_video_s: f64,
    /// Video length used for the comparison, in seconds.
    pub video_s: f64,
    /// Audio length used for the comparison, in seconds.
    pub audio_s: f64,
    /// `declared` when the container's stream durations were used,
    /// `decoded` when the lengths were counted from decoded frames and
    /// samples.
    pub basis: &'static str,
}

/// Statistics of the decoded, downscaled grey picture.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PictureFacts {
    /// Width of the analysed picture in pixels.
    pub analysis_width: u32,
    /// Height of the analysed picture in pixels.
    pub analysis_height: u32,
    /// Frame rate the picture was analysed at.
    pub analysis_frame_rate: Rational,
    /// Frames decoded.
    pub frames: u64,
    /// Decoded length in seconds: frames divided by the analysis rate.
    pub decoded_s: f64,
    /// Frames between two activity samples.
    pub activity_step_frames: u32,
    /// Median of the activity samples: mean absolute difference between
    /// neighbouring samples on a 0 to 255 scale.
    pub activity_median: Option<f64>,
    /// Tenth percentile of the activity samples.
    pub activity_p10: Option<f64>,
    /// Rows ignored: top and bottom of the masked band as fractions of the
    /// frame height.
    pub mask_band: Option<[f64; 2]>,
}

/// Loudness and peaks of the decoded audio.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SoundFacts {
    /// Decoded length in seconds.
    pub decoded_s: f64,
    /// Integrated loudness in LUFS (EBU R 128). `None` when nothing is above
    /// the -70 LUFS gate, when the audio is shorter than 400 ms, and when
    /// the channel layout is not one the measurement supports (mono, stereo,
    /// 3.0, quad, 5.0 and 5.1 are).
    pub integrated_lufs: Option<f64>,
    /// Loudness range in LU (EBU Tech 3342). `None` in the same cases as
    /// `integrated_lufs`.
    pub loudness_range_lu: Option<f64>,
    /// True peak in dBTP, the largest over all channels. `None` for digital
    /// silence.
    pub true_peak_dbtp: Option<f64>,
    /// Sample peak in dBFS, the largest over all channels. `None` for
    /// digital silence.
    pub sample_peak_dbfs: Option<f64>,
}

/// Rounds to three decimals (milliseconds), so that reported numbers and the
/// decisions made from them agree.
pub(crate) fn round3(value: f64) -> f64 {
    // Adding 0.0 turns a negative zero into a positive one.
    (value * 1000.0).round() / 1000.0 + 0.0
}

/// Rounds to two decimals (hundredths of a decibel).
pub(crate) fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0 + 0.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounding_is_to_the_stated_decimals() {
        assert_eq!(round3(1.23449), 1.234);
        assert_eq!(round3(2.0006), 2.001);
        assert_eq!(round2(-13.996), -14.0);
        assert_eq!(round2(-14.004), -14.0);
        assert!(round3(-0.0004).is_sign_positive());
        assert!(round2(-0.004).is_sign_positive());
    }
}
