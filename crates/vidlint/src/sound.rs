//! Sound analysis on interleaved float samples.
//!
//! Loudness and true peak come from the `ebur128` crate, an implementation
//! of EBU R 128 / ITU-R BS.1770. Silence and clipping are plain scans over
//! the samples. Nothing here needs ffmpeg: push samples into a
//! [`SoundAnalyser`] and read the [`SoundSummary`].

use ebur128::{EbuR128, Mode};

use crate::picture::Run;

/// Clipped runs closer together than this many seconds are reported as one
/// range.
const CLIP_MERGE_SECONDS: f64 = 1.0;

/// Settings for a [`SoundAnalyser`].
#[derive(Debug, Clone, PartialEq)]
pub struct SoundParams {
    /// Number of interleaved channels, 1 to 64.
    pub channels: u32,
    /// Sample rate in Hz.
    pub sample_rate: u32,
    /// A sample is clipped when its absolute value is at or above this
    /// fraction of full scale.
    pub clip_level: f64,
    /// Neighbouring clipped samples in one channel that make a clipped run.
    pub clip_min_samples: u32,
    /// A moment is silent when every channel is below this level in dBFS.
    pub silence_level_dbfs: f64,
    /// Only silent runs longer than this many seconds are kept.
    pub silence_max_seconds: f64,
}

/// A stretch of audio that holds clipped runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClipRange {
    /// First clipped sample frame of the stretch.
    pub start: u64,
    /// One past the last clipped sample frame of the stretch.
    pub end: u64,
    /// Clipped runs inside the stretch, counted per channel.
    pub runs: u64,
    /// Length of the longest clipped run, in samples.
    pub longest_run: u64,
}

/// What a [`SoundAnalyser`] found.
#[derive(Debug, Clone, PartialEq)]
pub struct SoundSummary {
    /// Sample frames analysed (samples per channel).
    pub frames: u64,
    /// Integrated loudness in LUFS. `None` when no 400 ms block is above
    /// the -70 LUFS gate.
    pub integrated_lufs: Option<f64>,
    /// Loudness range in LU.
    pub loudness_range_lu: Option<f64>,
    /// True peak in dBTP over all channels. `None` for digital silence.
    pub true_peak_dbtp: Option<f64>,
    /// Sample peak in dBFS over all channels. `None` for digital silence.
    pub sample_peak_dbfs: Option<f64>,
    /// Stretches that hold clipped runs, in time order.
    pub clip_ranges: Vec<ClipRange>,
    /// Silent runs longer than the limit, by sample frame.
    pub silent_runs: Vec<Run>,
}

/// Measures loudness and peaks and finds silence and clipping in a stream
/// of interleaved samples.
pub struct SoundAnalyser {
    meter: EbuR128,
    channels: usize,
    sample_rate: u32,
    clip_level: f32,
    clip_min: u64,
    silence_level: f32,
    silence_max_seconds: f64,
    frames: u64,
    clip_len: Vec<u64>,
    clip_ranges: Vec<ClipRange>,
    silent_start: Option<u64>,
    silent_runs: Vec<Run>,
    scratch: Vec<f32>,
}

impl std::fmt::Debug for SoundAnalyser {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SoundAnalyser")
            .field("channels", &self.channels)
            .field("sample_rate", &self.sample_rate)
            .field("frames", &self.frames)
            .finish_non_exhaustive()
    }
}

/// Whether the loudness meter weights the channels of this layout as
/// ITU-R BS.1770 asks.
///
/// The meter takes channels in the order left, right, centre, low-frequency,
/// left surround, right surround (and its own fixed orders for three, four
/// and five channels). ffmpeg hands over the layouts named here in exactly
/// those orders. Any other layout, such as 2.1 or 7.1, would have a
/// low-frequency channel counted or surround channels left out, so its
/// loudness reading would be wrong and is not used. `layout` is the name
/// ffprobe reports; without one, only one or two channels are accepted.
pub(crate) fn loudness_layout_supported(channels: u32, layout: Option<&str>) -> bool {
    match (channels, layout) {
        (1 | 2, None) => true,
        (1 | 2, Some(name)) => !name.to_ascii_uppercase().contains("LFE"),
        (3, Some("3.0")) => true,
        (4, Some("quad" | "quad(side)")) => true,
        (5, Some("5.0" | "5.0(side)")) => true,
        (6, Some("5.1" | "5.1(side)")) => true,
        _ => false,
    }
}

/// The layouts [`loudness_layout_supported`] accepts, for messages.
pub(crate) const LOUDNESS_LAYOUTS: &str = "mono, stereo, 3.0, quad, 5.0 and 5.1";

fn decibels(linear: f64) -> Option<f64> {
    (linear.is_finite() && linear > 0.0).then(|| 20.0 * linear.log10())
}

impl SoundAnalyser {
    /// Creates an analyser. Fails when the channel count or sample rate is
    /// outside what the loudness meter supports.
    pub fn new(params: &SoundParams) -> Result<Self, String> {
        let meter = EbuR128::new(
            params.channels,
            params.sample_rate,
            Mode::I | Mode::LRA | Mode::TRUE_PEAK | Mode::SAMPLE_PEAK,
        )
        .map_err(|_| {
            format!(
                "cannot measure loudness for {} channel(s) at {} Hz",
                params.channels, params.sample_rate
            )
        })?;
        Ok(Self {
            meter,
            channels: params.channels as usize,
            sample_rate: params.sample_rate,
            clip_level: params.clip_level as f32,
            clip_min: u64::from(params.clip_min_samples.max(1)),
            silence_level: 10f64.powf(params.silence_level_dbfs / 20.0) as f32,
            silence_max_seconds: params.silence_max_seconds,
            frames: 0,
            clip_len: vec![0; params.channels as usize],
            clip_ranges: Vec::new(),
            silent_start: None,
            silent_runs: Vec::new(),
            scratch: Vec::new(),
        })
    }

    /// Number of interleaved channels expected by [`SoundAnalyser::push`].
    pub fn channels(&self) -> usize {
        self.channels
    }

    fn record_clip(&mut self, start: u64, end: u64) {
        let length = end - start;
        if length < self.clip_min {
            return;
        }
        let gap = (CLIP_MERGE_SECONDS * f64::from(self.sample_rate)) as u64;
        match self.clip_ranges.last_mut() {
            Some(last) if start <= last.end.saturating_add(gap) => {
                last.start = last.start.min(start);
                last.end = last.end.max(end);
                last.runs += 1;
                last.longest_run = last.longest_run.max(length);
            }
            _ => self.clip_ranges.push(ClipRange {
                start,
                end,
                runs: 1,
                longest_run: length,
            }),
        }
    }

    fn close_silence(&mut self, end: u64) {
        if let Some(start) = self.silent_start.take() {
            let seconds = (end - start) as f64 / f64::from(self.sample_rate);
            if seconds > self.silence_max_seconds {
                self.silent_runs.push(Run { start, end });
            }
        }
    }

    /// Adds interleaved samples. The slice must hold whole sample frames:
    /// its length must be a multiple of the channel count. Samples that are
    /// not finite numbers are treated as zero.
    pub fn push(&mut self, interleaved: &[f32]) -> Result<(), String> {
        if !interleaved.len().is_multiple_of(self.channels) {
            return Err(format!(
                "{} samples is not a whole number of {}-channel frames",
                interleaved.len(),
                self.channels
            ));
        }
        let mut scratch = std::mem::take(&mut self.scratch);
        scratch.clear();
        scratch.extend(
            interleaved
                .iter()
                .map(|s| if s.is_finite() { *s } else { 0.0 }),
        );
        for frame in scratch.chunks_exact(self.channels) {
            let index = self.frames;
            let mut quiet = true;
            for (channel, sample) in frame.iter().enumerate() {
                let magnitude = sample.abs();
                if magnitude >= self.silence_level {
                    quiet = false;
                }
                if magnitude >= self.clip_level {
                    self.clip_len[channel] += 1;
                } else if self.clip_len[channel] > 0 {
                    let length = std::mem::take(&mut self.clip_len[channel]);
                    self.record_clip(index - length, index);
                }
            }
            match (quiet, self.silent_start) {
                (true, None) => self.silent_start = Some(index),
                (false, Some(_)) => self.close_silence(index),
                _ => {}
            }
            self.frames += 1;
        }
        let fed = self.meter.add_frames_f32(&scratch);
        self.scratch = scratch;
        fed.map_err(|e| format!("loudness meter refused the samples: {e}"))
    }

    /// Closes any open run and returns what was found.
    pub fn finish(mut self) -> SoundSummary {
        let end = self.frames;
        for channel in 0..self.channels {
            let length = std::mem::take(&mut self.clip_len[channel]);
            if length > 0 {
                self.record_clip(end - length, end);
            }
        }
        self.close_silence(end);
        let channel_count = self.channels as u32;
        let peak = |read: &dyn Fn(u32) -> Option<f64>| {
            (0..channel_count).filter_map(read).fold(0.0f64, f64::max)
        };
        let true_peak = peak(&|c| self.meter.true_peak(c).ok());
        let sample_peak = peak(&|c| self.meter.sample_peak(c).ok());
        SoundSummary {
            frames: self.frames,
            integrated_lufs: self.meter.loudness_global().ok().filter(|v| v.is_finite()),
            loudness_range_lu: self.meter.loudness_range().ok().filter(|v| v.is_finite()),
            true_peak_dbtp: decibels(true_peak),
            sample_peak_dbfs: decibels(sample_peak),
            clip_ranges: self.clip_ranges,
            silent_runs: self.silent_runs,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    const RATE: u32 = 48_000;

    fn params(channels: u32) -> SoundParams {
        SoundParams {
            channels,
            sample_rate: RATE,
            clip_level: 0.999,
            clip_min_samples: 3,
            silence_level_dbfs: -50.0,
            silence_max_seconds: 2.0,
        }
    }

    fn amplitude(dbfs: f64) -> f64 {
        10f64.powf(dbfs / 20.0)
    }

    /// An interleaved sine: the same signal in every channel.
    fn sine(freq: f64, dbfs: f64, seconds: f64, channels: u32, rate: u32, phase: f64) -> Vec<f32> {
        let frames = (seconds * f64::from(rate)).round() as usize;
        let a = amplitude(dbfs);
        let mut out = Vec::with_capacity(frames * channels as usize);
        for n in 0..frames {
            let v = (a * (2.0 * PI * freq * n as f64 / f64::from(rate) + phase).sin()) as f32;
            for _ in 0..channels {
                out.push(v);
            }
        }
        out
    }

    fn analyse(params: &SoundParams, samples: &[f32]) -> SoundSummary {
        let mut analyser = SoundAnalyser::new(params).unwrap();
        // Feed in uneven chunks so that runs crossing chunk borders are tested.
        let step = 4099 * params.channels as usize;
        for chunk in samples.chunks(step) {
            analyser.push(chunk).unwrap();
        }
        analyser.finish()
    }

    #[test]
    fn stereo_sine_reads_its_level_in_lufs() {
        // EBU Tech 3341 case 1: a 1 kHz stereo sine at -23 dBFS reads -23.0 LUFS.
        let s = analyse(&params(2), &sine(1000.0, -23.0, 3.0, 2, RATE, 0.0));
        assert_eq!(s.frames, 3 * 48_000);
        let i = s.integrated_lufs.unwrap();
        assert!((i + 23.0).abs() < 0.1, "integrated {i}");
        let tp = s.true_peak_dbtp.unwrap();
        assert!((tp + 23.0).abs() < 0.1, "true peak {tp}");
        let sp = s.sample_peak_dbfs.unwrap();
        assert!((sp + 23.0).abs() < 0.1, "sample peak {sp}");
        assert!(s.loudness_range_lu.unwrap() < 0.1);
        assert!(s.clip_ranges.is_empty() && s.silent_runs.is_empty());
    }

    #[test]
    fn one_channel_reads_three_lu_below_two() {
        let mono = analyse(&params(1), &sine(1000.0, -14.0, 2.0, 1, RATE, 0.0));
        let stereo = analyse(&params(2), &sine(1000.0, -14.0, 2.0, 2, RATE, 0.0));
        let (m, s) = (
            mono.integrated_lufs.unwrap(),
            stereo.integrated_lufs.unwrap(),
        );
        assert!((s + 14.0).abs() < 0.1, "stereo {s}");
        assert!((s - m - 3.01).abs() < 0.05, "mono {m} stereo {s}");
    }

    #[test]
    fn silence_and_very_short_audio_have_no_loudness() {
        let silent = analyse(&params(2), &vec![0.0; 2 * 48_000 * 3]);
        assert_eq!(silent.integrated_lufs, None);
        assert_eq!(silent.true_peak_dbtp, None);
        assert_eq!(silent.sample_peak_dbfs, None);
        assert_eq!(
            silent.silent_runs,
            [Run {
                start: 0,
                end: 144_000
            }]
        );
        let short = analyse(&params(2), &sine(1000.0, -14.0, 0.2, 2, RATE, 0.0));
        assert_eq!(short.integrated_lufs, None);
        assert!(short.true_peak_dbtp.is_some());
        let empty = analyse(&params(2), &[]);
        assert_eq!(empty.frames, 0);
        assert_eq!(empty.integrated_lufs, None);
    }

    #[test]
    fn true_peak_sees_between_the_samples() {
        // A sine at a quarter of the sample rate, sampled 45 degrees off its
        // crests: every sample is 3 dB below the crest of the waveform.
        let s = analyse(&params(1), &sine(12_000.0, -6.0, 1.0, 1, RATE, PI / 4.0));
        let sample_peak = s.sample_peak_dbfs.unwrap();
        let true_peak = s.true_peak_dbtp.unwrap();
        assert!(
            (sample_peak + 9.01).abs() < 0.05,
            "sample peak {sample_peak}"
        );
        assert!((true_peak + 6.0).abs() < 0.3, "true peak {true_peak}");
    }

    #[test]
    fn loudness_range_follows_a_level_step() {
        // 20 s at -30 dBFS then 20 s at -20 dBFS: the range is the 10 dB step.
        // A low sample rate keeps the test quick.
        let rate = 8000;
        let p = SoundParams {
            sample_rate: rate,
            ..params(1)
        };
        let mut samples = sine(500.0, -30.0, 20.0, 1, rate, 0.0);
        samples.extend(sine(500.0, -20.0, 20.0, 1, rate, 0.0));
        let s = analyse(&p, &samples);
        let lra = s.loudness_range_lu.unwrap();
        assert!((lra - 10.0).abs() < 0.5, "loudness range {lra}");
    }

    #[test]
    fn clipped_runs_are_found_per_channel_and_merged_into_ranges() {
        let mut samples = sine(440.0, -20.0, 4.0, 2, RATE, 0.0);
        let mut set = |frame: usize, channel: usize, value: f32| {
            samples[frame * 2 + channel] = value;
        };
        // A run of 5 in the right channel at 0.5 s.
        for n in 24_000..24_005 {
            set(n, 1, 1.0);
        }
        // A run of 4 negative samples in the left channel 0.25 s later: same range.
        for n in 36_000..36_004 {
            set(n, 0, -1.0);
        }
        // Two full-scale samples are below the minimum run and are ignored.
        for n in 60_000..60_002 {
            set(n, 0, 1.0);
        }
        // A run of 3 more than a second later: a second range. It straddles a
        // chunk border of the feeding loop (frame 4099 * 40 = 163960).
        for n in 163_959..163_962 {
            set(n, 0, 0.9995);
        }
        let s = analyse(&params(2), &samples);
        assert_eq!(
            s.clip_ranges,
            [
                ClipRange {
                    start: 24_000,
                    end: 36_004,
                    runs: 2,
                    longest_run: 5
                },
                ClipRange {
                    start: 163_959,
                    end: 163_962,
                    runs: 1,
                    longest_run: 3
                }
            ]
        );
    }

    #[test]
    fn a_clipped_run_at_the_very_end_is_closed() {
        let mut samples = sine(440.0, -20.0, 0.5, 1, RATE, 0.0);
        let n = samples.len();
        samples[n - 6..].fill(1.0);
        let s = analyse(&params(1), &samples);
        assert_eq!(s.clip_ranges.len(), 1);
        assert_eq!(s.clip_ranges[0].longest_run, 6);
        assert_eq!(s.clip_ranges[0].end, n as u64);
    }

    #[test]
    fn only_long_silence_in_every_channel_is_reported() {
        let tone = |seconds: f64| sine(440.0, -20.0, seconds, 2, RATE, 0.0);
        let quiet = |seconds: f64| vec![0.0f32; (seconds * 48_000.0) as usize * 2];
        let mut samples = tone(1.0);
        samples.extend(quiet(2.5)); // reported: 1.0 s to 3.5 s
        samples.extend(tone(0.5));
        samples.extend(quiet(1.5)); // too short
        samples.extend(tone(0.5));
        // 2.5 s where only the left channel is silent: not silence.
        let mut half = tone(2.5);
        for frame in half.chunks_exact_mut(2) {
            frame[0] = 0.0;
        }
        samples.extend(half);
        samples.extend(quiet(2.1)); // reported: runs to the end
        let s = analyse(&params(2), &samples);
        assert_eq!(s.silent_runs.len(), 2, "{:?}", s.silent_runs);
        // The tone starts and ends near zero, so a few samples at the edges
        // of each tone are below the silence level too.
        let near = |a: u64, b: u64| a.abs_diff(b) < 48;
        assert!(near(s.silent_runs[0].start, 48_000));
        assert!(near(s.silent_runs[0].end, 168_000));
        assert!(near(s.silent_runs[1].start, 408_000));
        assert_eq!(s.silent_runs[1].end, s.frames);
    }

    #[test]
    fn silence_level_is_a_threshold_in_dbfs() {
        let below = analyse(&params(1), &sine(440.0, -56.0, 3.0, 1, RATE, 0.0));
        assert_eq!(below.silent_runs.len(), 1);
        let above = analyse(&params(1), &sine(440.0, -44.0, 3.0, 1, RATE, 0.0));
        assert!(above.silent_runs.is_empty());
    }

    #[test]
    fn samples_that_are_not_numbers_count_as_zero() {
        let mut samples = sine(1000.0, -14.0, 1.0, 2, RATE, 0.0);
        samples[1000] = f32::NAN;
        samples[1001] = f32::INFINITY;
        samples[1002] = f32::NEG_INFINITY;
        let s = analyse(&params(2), &samples);
        let i = s.integrated_lufs.unwrap();
        assert!((i + 14.0).abs() < 0.2, "integrated {i}");
        assert!(s.true_peak_dbtp.unwrap() < -13.0);
        assert!(s.clip_ranges.is_empty());
    }

    #[test]
    fn only_layouts_in_the_meters_channel_order_are_supported() {
        for (channels, layout) in [
            (1, Some("mono")),
            (1, None),
            (2, Some("stereo")),
            (2, Some("downmix")),
            (2, None),
            (3, Some("3.0")),
            (4, Some("quad")),
            (4, Some("quad(side)")),
            (5, Some("5.0")),
            (5, Some("5.0(side)")),
            (6, Some("5.1")),
            (6, Some("5.1(side)")),
        ] {
            assert!(
                loudness_layout_supported(channels, layout),
                "{channels} {layout:?}"
            );
        }
        for (channels, layout) in [
            (0, None),
            (2, Some("FC+LFE")),
            (3, Some("2.1")),
            (3, Some("3.0(back)")),
            (3, None),
            (4, Some("4.0")),
            (4, Some("3.1")),
            (5, Some("4.1")),
            (6, Some("6.0")),
            (6, Some("hexagonal")),
            (6, None),
            (7, Some("6.1")),
            (8, Some("7.1")),
            (8, Some("5.1")),
            (16, Some("hexadecagonal")),
        ] {
            assert!(
                !loudness_layout_supported(channels, layout),
                "{channels} {layout:?}"
            );
        }
        for name in ["mono", "stereo", "3.0", "quad", "5.0", "5.1"] {
            assert!(LOUDNESS_LAYOUTS.contains(name), "{name}");
        }
    }

    #[test]
    fn bad_shapes_are_errors_not_panics() {
        assert!(SoundAnalyser::new(&params(0)).is_err());
        assert!(SoundAnalyser::new(&params(65)).is_err());
        assert!(SoundAnalyser::new(&SoundParams {
            sample_rate: 0,
            ..params(2)
        })
        .is_err());
        let mut analyser = SoundAnalyser::new(&params(2)).unwrap();
        assert_eq!(analyser.channels(), 2);
        assert!(analyser.push(&[0.0; 3]).is_err());
        assert!(analyser.push(&[0.0; 4]).is_ok());
        assert_eq!(analyser.finish().frames, 2);
    }
}
