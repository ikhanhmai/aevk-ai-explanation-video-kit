//! Picture analysis on small grey frames.
//!
//! Everything here works on plain byte slices, one byte of luma per pixel,
//! so it can be used without ffmpeg: push frames into a
//! [`PictureAnalyser`] and read the [`PictureSummary`].

/// A run of items: `start` is the first index, `end` is one past the last.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Run {
    /// First index in the run.
    pub start: u64,
    /// One past the last index in the run.
    pub end: u64,
}

impl Run {
    /// Number of items in the run; 0 when `end` is not after `start`.
    pub fn len(&self) -> u64 {
        self.end.saturating_sub(self.start)
    }

    /// Whether the run holds no items.
    pub fn is_empty(&self) -> bool {
        self.end <= self.start
    }
}

/// Settings for a [`PictureAnalyser`].
#[derive(Debug, Clone, PartialEq)]
pub struct PictureParams {
    /// Frame width in pixels.
    pub width: usize,
    /// Frame height in pixels.
    pub height: usize,
    /// A pixel is black when its luma, as a fraction of full scale, is at
    /// or below this.
    pub black_pixel_level: f64,
    /// A frame is black when at least this fraction of its pixels is black.
    pub black_pixel_ratio: f64,
    /// A frame is unchanged when its mean absolute difference from the
    /// first frame of the stretch is at or below this (0 to 255 scale).
    pub frozen_tolerance: f64,
    /// Frames between two activity samples; 3 samples a 30 frames a second
    /// stream at 10 Hz.
    pub sample_step: usize,
    /// Rows to ignore: top and bottom of the band as fractions of the
    /// frame height.
    pub mask_band: Option<[f64; 2]>,
}

/// What a [`PictureAnalyser`] found.
#[derive(Debug, Clone, PartialEq)]
pub struct PictureSummary {
    /// Frames analysed.
    pub frames: u64,
    /// Runs of black frames, by frame index.
    pub black_runs: Vec<Run>,
    /// Runs of at least two unchanged frames, by frame index.
    pub frozen_runs: Vec<Run>,
    /// Mean absolute difference between neighbouring samples, one value per
    /// `sample_step` frames. Entry `i` covers frames `i * sample_step` to
    /// `(i + 1) * sample_step`.
    pub activity: Vec<f64>,
    /// Frames between two activity samples.
    pub sample_step: usize,
}

/// The number of frames between activity samples that brings a stream at
/// `fps` frames a second closest to ten samples a second.
pub fn sample_step_for(fps: f64) -> usize {
    if !fps.is_finite() || fps <= 0.0 {
        return 1;
    }
    ((fps / 10.0).round() as usize).max(1)
}

/// The size a `width` by `height` picture is analysed at: at most
/// `target_width` wide, same shape, never enlarged.
pub fn analysis_size(width: u32, height: u32, target_width: u32) -> (u32, u32) {
    let width = width.max(1);
    let height = height.max(1);
    let out_width = width.min(target_width.max(1));
    let out_height = (f64::from(height) * f64::from(out_width) / f64::from(width)).round();
    (out_width, (out_height as u32).clamp(1, 4096))
}

/// Mean absolute difference between two frames over the rows in `rows`,
/// on a 0 to 255 scale. Returns 0 when no pixel is compared.
pub fn mean_abs_diff(a: &[u8], b: &[u8], width: usize, rows: &[(usize, usize)]) -> f64 {
    let mut total: u64 = 0;
    let mut count: u64 = 0;
    for &(top, bottom) in rows {
        let (from, to) = (top.saturating_mul(width), bottom.saturating_mul(width));
        let (Some(a), Some(b)) = (a.get(from..to), b.get(from..to)) else {
            continue;
        };
        total += a
            .iter()
            .zip(b)
            .map(|(x, y)| u64::from(x.abs_diff(*y)))
            .sum::<u64>();
        count += (to - from) as u64;
    }
    if count == 0 {
        0.0
    } else {
        total as f64 / count as f64
    }
}

/// The row ranges left after removing the masked band from a frame of
/// `height` rows. Falls back to the whole frame when the band would hide
/// every row.
pub fn visible_rows(height: usize, mask_band: Option<[f64; 2]>) -> Vec<(usize, usize)> {
    let whole = vec![(0, height)];
    let Some([top, bottom]) = mask_band else {
        return whole;
    };
    if !(top.is_finite() && bottom.is_finite()) || top >= bottom {
        return whole;
    }
    let first = ((top.clamp(0.0, 1.0) * height as f64).floor() as usize).min(height);
    let last = ((bottom.clamp(0.0, 1.0) * height as f64).ceil() as usize).min(height);
    let rows: Vec<(usize, usize)> = [(0, first), (last, height)]
        .into_iter()
        .filter(|(a, b)| a < b)
        .collect();
    if rows.is_empty() {
        whole
    } else {
        rows
    }
}

/// Runs of neighbouring activity samples that are below `threshold`, as
/// index ranges into `activity`.
pub fn low_activity_runs(activity: &[f64], threshold: f64) -> Vec<Run> {
    let mut runs = Vec::new();
    let mut start: Option<u64> = None;
    for (i, value) in activity.iter().enumerate() {
        let low = *value < threshold;
        match (low, start) {
            (true, None) => start = Some(i as u64),
            (false, Some(s)) => {
                runs.push(Run {
                    start: s,
                    end: i as u64,
                });
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        runs.push(Run {
            start: s,
            end: activity.len() as u64,
        });
    }
    runs
}

/// The value at quantile `q` (0 to 1) of `values`, by nearest rank.
/// Returns `None` for an empty slice.
pub fn quantile(values: &[f64], q: f64) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let rank = (q.clamp(0.0, 1.0) * (sorted.len() - 1) as f64).round() as usize;
    sorted.get(rank).copied()
}

/// Finds black runs, frozen runs and the activity curve in a stream of
/// grey frames.
#[derive(Debug)]
pub struct PictureAnalyser {
    width: usize,
    frame_len: usize,
    rows: Vec<(usize, usize)>,
    visible_pixels: u64,
    black_level: u8,
    black_ratio: f64,
    frozen_tolerance: f64,
    sample_step: usize,
    frames: u64,
    black_start: Option<u64>,
    black_runs: Vec<Run>,
    anchor: Vec<u8>,
    anchor_index: u64,
    frozen_runs: Vec<Run>,
    last_sample: Vec<u8>,
    activity: Vec<f64>,
}

impl PictureAnalyser {
    /// Creates an analyser for frames of `params.width` by `params.height`
    /// bytes.
    pub fn new(params: &PictureParams) -> Self {
        let rows = visible_rows(params.height, params.mask_band);
        let visible_pixels = rows.iter().fold(0u64, |total, (a, b)| {
            total.saturating_add(((b - a) as u64).saturating_mul(params.width as u64))
        });
        Self {
            width: params.width,
            // A size too large to exist saturates; no frame can then match it.
            frame_len: params.width.saturating_mul(params.height),
            rows,
            visible_pixels,
            black_level: (params.black_pixel_level.clamp(0.0, 1.0) * 255.0).floor() as u8,
            black_ratio: params.black_pixel_ratio,
            frozen_tolerance: params.frozen_tolerance,
            sample_step: params.sample_step.max(1),
            frames: 0,
            black_start: None,
            black_runs: Vec::new(),
            anchor: Vec::new(),
            anchor_index: 0,
            frozen_runs: Vec::new(),
            last_sample: Vec::new(),
            activity: Vec::new(),
        }
    }

    /// Bytes in one frame: width times height.
    pub fn frame_len(&self) -> usize {
        self.frame_len
    }

    fn is_black(&self, frame: &[u8]) -> bool {
        if self.visible_pixels == 0 {
            return false;
        }
        let mut black: u64 = 0;
        for &(top, bottom) in &self.rows {
            let (from, to) = (
                top.saturating_mul(self.width),
                bottom.saturating_mul(self.width),
            );
            if let Some(pixels) = frame.get(from..to) {
                black += pixels.iter().filter(|p| **p <= self.black_level).count() as u64;
            }
        }
        black as f64 >= self.black_ratio * self.visible_pixels as f64
    }

    fn close_frozen(&mut self, end: u64) {
        if end - self.anchor_index >= 2 {
            self.frozen_runs.push(Run {
                start: self.anchor_index,
                end,
            });
        }
    }

    /// Adds the next frame. A slice of the wrong length is ignored and
    /// `false` is returned.
    pub fn push_frame(&mut self, frame: &[u8]) -> bool {
        if frame.len() != self.frame_len || self.frame_len == 0 {
            return false;
        }
        let index = self.frames;

        // Black runs.
        match (self.is_black(frame), self.black_start) {
            (true, None) => self.black_start = Some(index),
            (false, Some(start)) => {
                self.black_runs.push(Run { start, end: index });
                self.black_start = None;
            }
            _ => {}
        }

        // Frozen runs: compare with the first frame of the current stretch.
        if index == 0 {
            self.anchor = frame.to_vec();
            self.anchor_index = 0;
        } else if mean_abs_diff(frame, &self.anchor, self.width, &self.rows) > self.frozen_tolerance
        {
            self.close_frozen(index);
            self.anchor.copy_from_slice(frame);
            self.anchor_index = index;
        }

        // Activity: one sample every `sample_step` frames.
        if index.is_multiple_of(self.sample_step as u64) {
            if index > 0 {
                self.activity.push(mean_abs_diff(
                    frame,
                    &self.last_sample,
                    self.width,
                    &self.rows,
                ));
                self.last_sample.copy_from_slice(frame);
            } else {
                self.last_sample = frame.to_vec();
            }
        }

        self.frames += 1;
        true
    }

    /// Closes any open run and returns what was found.
    pub fn finish(mut self) -> PictureSummary {
        if let Some(start) = self.black_start.take() {
            self.black_runs.push(Run {
                start,
                end: self.frames,
            });
        }
        if self.frames > 0 {
            self.close_frozen(self.frames);
        }
        PictureSummary {
            frames: self.frames,
            black_runs: self.black_runs,
            frozen_runs: self.frozen_runs,
            activity: self.activity,
            sample_step: self.sample_step,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: usize = 16;
    const H: usize = 20;

    fn params() -> PictureParams {
        PictureParams {
            width: W,
            height: H,
            black_pixel_level: 0.1,
            black_pixel_ratio: 0.98,
            frozen_tolerance: 0.25,
            sample_step: 3,
            mask_band: None,
        }
    }

    fn flat(value: u8) -> Vec<u8> {
        vec![value; W * H]
    }

    /// A frame whose content depends on `seed`, so that any two different
    /// seeds differ by far more than the frozen tolerance.
    fn busy(seed: u64) -> Vec<u8> {
        (0..W * H)
            .map(|i| 60 + ((i as u64 * 7 + seed * 13) % 120) as u8)
            .collect()
    }

    fn analyse(params: &PictureParams, frames: &[Vec<u8>]) -> PictureSummary {
        let mut analyser = PictureAnalyser::new(params);
        for frame in frames {
            assert!(analyser.push_frame(frame));
        }
        analyser.finish()
    }

    #[test]
    fn moving_picture_has_no_runs() {
        let frames: Vec<_> = (0..30).map(busy).collect();
        let summary = analyse(&params(), &frames);
        assert_eq!(summary.frames, 30);
        assert!(summary.black_runs.is_empty());
        assert!(summary.frozen_runs.is_empty());
        assert_eq!(summary.activity.len(), 9);
        assert!(summary.activity.iter().all(|a| *a > 1.0));
    }

    #[test]
    fn black_run_is_located_by_frame_index() {
        let mut frames: Vec<_> = (0..10).map(busy).collect();
        frames.extend((0..5).map(|_| flat(0)));
        frames.extend((10..20).map(busy));
        let summary = analyse(&params(), &frames);
        assert_eq!(summary.black_runs, [Run { start: 10, end: 15 }]);
        // Identical black frames are also a frozen run.
        assert_eq!(summary.frozen_runs, [Run { start: 10, end: 15 }]);
    }

    #[test]
    fn black_at_the_start_and_end_is_closed() {
        let mut frames = vec![flat(3)];
        frames.extend((0..5).map(busy));
        frames.extend([flat(0), flat(10)]);
        let summary = analyse(&params(), &frames);
        assert_eq!(
            summary.black_runs,
            [Run { start: 0, end: 1 }, Run { start: 6, end: 8 }]
        );
    }

    #[test]
    fn black_needs_the_stated_share_of_dark_pixels() {
        // 0.1 of full scale is 25.5: luma 25 is black, 26 is not.
        assert_eq!(analyse(&params(), &[flat(25)]).black_runs.len(), 1);
        assert!(analyse(&params(), &[flat(26)]).black_runs.is_empty());
        // 320 pixels: 6 bright ones leave 98.1% black, 7 leave 97.8%.
        let mut frame = flat(0);
        frame[..6].fill(255);
        assert_eq!(analyse(&params(), &[frame.clone()]).black_runs.len(), 1);
        frame[6] = 255;
        assert!(analyse(&params(), &[frame]).black_runs.is_empty());
    }

    #[test]
    fn frozen_run_is_measured_from_its_first_frame() {
        let mut frames: Vec<_> = (0..6).map(busy).collect();
        frames.extend((0..40).map(|_| busy(6)));
        frames.extend((7..12).map(busy));
        let summary = analyse(&params(), &frames);
        assert_eq!(summary.frozen_runs, [Run { start: 6, end: 46 }]);
        assert_eq!(summary.frozen_runs[0].len(), 40);
        assert!(summary.black_runs.is_empty());
    }

    #[test]
    fn small_noise_stays_frozen_but_slow_drift_does_not() {
        // One pixel in 320 flickers by 40 levels: mean difference 0.125.
        let noisy: Vec<_> = (0..20)
            .map(|i| {
                let mut f = busy(1);
                f[5] = f[5].wrapping_add(if i % 2 == 0 { 0 } else { 40 });
                f
            })
            .collect();
        assert_eq!(
            analyse(&params(), &noisy).frozen_runs,
            [Run { start: 0, end: 20 }]
        );
        // On every frame another tenth of the pixels gets one level brighter.
        // Two neighbouring frames differ by only 0.1, which is inside the
        // tolerance, but against the first frame of the stretch the
        // difference passes 0.25 on the third step. A slow drift therefore
        // gives many short runs and never one long one.
        let drift: Vec<_> = (0..40usize)
            .map(|i| {
                let mut f = flat(100 + (i / 10) as u8);
                f[..(i % 10) * (W * H / 10)].fill(101 + (i / 10) as u8);
                f
            })
            .collect();
        let runs = analyse(&params(), &drift).frozen_runs;
        assert_eq!(runs.len(), 13);
        assert!(runs.iter().all(|r| r.len() == 3));
    }

    #[test]
    fn two_equal_frames_are_the_shortest_frozen_run() {
        let frames = vec![busy(1), busy(2), busy(2), busy(3), busy(4)];
        assert_eq!(
            analyse(&params(), &frames).frozen_runs,
            [Run { start: 1, end: 3 }]
        );
    }

    #[test]
    fn frozen_run_reaching_the_last_frame_is_closed() {
        let mut frames: Vec<_> = (0..4).map(busy).collect();
        frames.extend((0..10).map(|_| busy(99)));
        let summary = analyse(&params(), &frames);
        assert_eq!(summary.frozen_runs, [Run { start: 4, end: 14 }]);
    }

    #[test]
    fn activity_is_sampled_every_step_frames() {
        // Brightness rises by 2 per frame: samples three frames apart differ by 6.
        let frames: Vec<_> = (0..10).map(|i| flat(50 + 2 * i as u8)).collect();
        let summary = analyse(&params(), &frames);
        assert_eq!(summary.sample_step, 3);
        assert_eq!(summary.activity, [6.0, 6.0, 6.0]);
        let one = analyse(&params(), &[flat(1)]);
        assert!(one.activity.is_empty());
        assert!(one.frozen_runs.is_empty());
    }

    #[test]
    fn low_activity_runs_are_index_ranges() {
        let activity = [2.0, 0.1, 0.05, 0.0, 3.0, 0.14, 0.15, 0.01, 0.02];
        assert_eq!(
            low_activity_runs(&activity, 0.15),
            [
                Run { start: 1, end: 4 },
                Run { start: 5, end: 6 },
                Run { start: 7, end: 9 }
            ]
        );
        assert!(low_activity_runs(&[], 0.15).is_empty());
        assert!(low_activity_runs(&[1.0, 2.0], 0.15).is_empty());
    }

    #[test]
    fn masked_band_hides_changes_from_every_check() {
        // Rows 12 to 15 (0.6 to 0.8 of 20 rows) change on every frame, as
        // captions would; the rest of the picture is still.
        let frames: Vec<_> = (0..12)
            .map(|i| {
                let mut f = busy(5);
                for row in 12..16 {
                    f[row * W..(row + 1) * W].fill((i * 20) as u8);
                }
                f
            })
            .collect();
        let unmasked = analyse(&params(), &frames);
        assert!(unmasked.frozen_runs.is_empty());
        assert!(unmasked.activity.iter().all(|a| *a > 1.0));
        let masked = analyse(
            &PictureParams {
                mask_band: Some([0.6, 0.8]),
                ..params()
            },
            &frames,
        );
        assert_eq!(masked.frozen_runs, [Run { start: 0, end: 12 }]);
        assert!(masked.activity.iter().all(|a| *a == 0.0));
    }

    #[test]
    fn mask_also_applies_to_the_black_check() {
        let mut frame = flat(0);
        for row in 12..16 {
            frame[row * W..(row + 1) * W].fill(255);
        }
        assert!(analyse(&params(), &[frame.clone()]).black_runs.is_empty());
        let masked = PictureParams {
            mask_band: Some([0.6, 0.8]),
            ..params()
        };
        assert_eq!(analyse(&masked, &[frame]).black_runs.len(), 1);
    }

    #[test]
    fn visible_rows_cover_everything_outside_the_band() {
        assert_eq!(visible_rows(20, None), [(0, 20)]);
        assert_eq!(visible_rows(20, Some([0.6, 0.8])), [(0, 12), (16, 20)]);
        assert_eq!(visible_rows(20, Some([0.0, 0.5])), [(10, 20)]);
        assert_eq!(visible_rows(20, Some([0.5, 1.0])), [(0, 10)]);
        // Partial rows are masked whole.
        assert_eq!(visible_rows(10, Some([0.25, 0.75])), [(0, 2), (8, 10)]);
        // A band that would hide every row, or an invalid one, is ignored.
        assert_eq!(visible_rows(1, Some([0.2, 0.8])), [(0, 1)]);
        assert_eq!(visible_rows(20, Some([0.8, 0.2])), [(0, 20)]);
        assert_eq!(visible_rows(20, Some([f64::NAN, 0.5])), [(0, 20)]);
    }

    #[test]
    fn wrong_sized_frames_are_refused() {
        let mut analyser = PictureAnalyser::new(&params());
        assert_eq!(analyser.frame_len(), W * H);
        assert!(!analyser.push_frame(&[0u8; 5]));
        assert!(analyser.push_frame(&flat(9)));
        assert_eq!(analyser.finish().frames, 1);
        let mut empty = PictureAnalyser::new(&PictureParams {
            width: 0,
            height: 0,
            ..params()
        });
        assert!(!empty.push_frame(&[]));
        assert_eq!(empty.finish().frames, 0);
    }

    #[test]
    fn absurd_sizes_are_refused_without_overflow() {
        let mut analyser = PictureAnalyser::new(&PictureParams {
            width: usize::MAX,
            height: 3,
            mask_band: Some([0.4, 0.6]),
            ..params()
        });
        assert_eq!(analyser.frame_len(), usize::MAX);
        assert!(!analyser.push_frame(&[0u8; 12]));
        assert_eq!(analyser.finish().frames, 0);
        assert_eq!(mean_abs_diff(&[1], &[2], usize::MAX, &[(2, 3)]), 0.0);
        let backwards = Run { start: 5, end: 2 };
        assert!(backwards.is_empty());
        assert_eq!(backwards.len(), 0);
    }

    #[test]
    fn sample_step_aims_at_ten_per_second() {
        assert_eq!(sample_step_for(30.0), 3);
        assert_eq!(sample_step_for(60.0), 6);
        assert_eq!(sample_step_for(29.97), 3);
        assert_eq!(sample_step_for(24.0), 2);
        assert_eq!(sample_step_for(10.0), 1);
        assert_eq!(sample_step_for(1.0), 1);
        assert_eq!(sample_step_for(0.0), 1);
        assert_eq!(sample_step_for(f64::NAN), 1);
    }

    #[test]
    fn analysis_size_keeps_the_shape_and_never_enlarges() {
        assert_eq!(analysis_size(1080, 1920, 160), (160, 284));
        assert_eq!(analysis_size(1920, 1080, 160), (160, 90));
        assert_eq!(analysis_size(100, 50, 160), (100, 50));
        assert_eq!(analysis_size(0, 0, 160), (1, 1));
        assert_eq!(analysis_size(16000, 2, 160), (160, 1));
        assert_eq!(analysis_size(2, 16000, 160), (2, 4096));
    }

    #[test]
    fn quantile_uses_nearest_rank() {
        let values = [5.0, 1.0, 3.0, 2.0, 4.0];
        assert_eq!(quantile(&values, 0.5), Some(3.0));
        assert_eq!(quantile(&values, 0.0), Some(1.0));
        assert_eq!(quantile(&values, 1.0), Some(5.0));
        assert_eq!(quantile(&values, 0.1), Some(1.0));
        assert_eq!(quantile(&[], 0.5), None);
    }

    #[test]
    fn mean_abs_diff_is_exact_on_small_inputs() {
        let a = [0u8, 10, 20, 30];
        let b = [5u8, 10, 10, 40];
        assert_eq!(mean_abs_diff(&a, &b, 2, &[(0, 2)]), 6.25);
        assert_eq!(mean_abs_diff(&a, &b, 2, &[(1, 2)]), 10.0);
        assert_eq!(mean_abs_diff(&a, &b, 2, &[]), 0.0);
        assert_eq!(mean_abs_diff(&a, &b, 2, &[(0, 9)]), 0.0);
    }
}
