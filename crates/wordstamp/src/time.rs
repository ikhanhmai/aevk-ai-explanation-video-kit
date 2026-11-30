//! Times as whole microseconds, and the timestamp notations of the export formats.
//!
//! A timeline gives times in seconds. They are rounded to the nearest microsecond when a timeline
//! is built; everything after that is integer arithmetic, so no comparison or timestamp depends on
//! how a decimal fraction happens to round in binary.

use std::time::Duration;

/// The largest time a timeline may contain, in seconds (24 hours).
pub const MAX_TIME_SECONDS: f64 = 86_400.0;

const MICROS_PER_SECOND: u64 = 1_000_000;
const MAX_MICROS: u64 = 86_400 * MICROS_PER_SECOND;

/// Seconds as microseconds, or `None` when the value is not a time a timeline may contain.
pub(crate) fn micros(seconds: f64) -> Option<u64> {
    if seconds.is_finite() && (0.0..=MAX_TIME_SECONDS).contains(&seconds) {
        // in range, so the product is below 2^37 and the cast is exact
        Some((seconds * 1e6).round() as u64)
    } else {
        None
    }
}

/// Seconds as microseconds for a value that already passed [`micros`]; out-of-range values clamp.
pub(crate) fn micros_clamped(seconds: f64) -> u64 {
    micros(seconds).unwrap_or(if seconds > 0.0 { MAX_MICROS } else { 0 })
}

/// Microseconds as seconds. For values a timeline may contain this is the nearest `f64` to the
/// decimal fraction, the same value a JSON parser gives for the text [`json_seconds`] writes.
pub(crate) fn seconds(us: u64) -> f64 {
    us as f64 / 1e6
}

/// A duration as microseconds, clamped to 24 hours.
pub(crate) fn duration_micros(d: Duration) -> u64 {
    u64::try_from(d.as_micros()).map_or(MAX_MICROS, |us| us.min(MAX_MICROS))
}

fn decimal(us: u64, keep_point: bool) -> String {
    let whole = us / MICROS_PER_SECOND;
    let fraction = us % MICROS_PER_SECOND;
    if fraction == 0 {
        return if keep_point {
            format!("{whole}.0")
        } else {
            whole.to_string()
        };
    }
    let digits = format!("{fraction:06}");
    format!("{whole}.{}", digits.trim_end_matches('0'))
}

/// Seconds as a JSON number: at most six decimals, at least one (`0.95`, `1.0`).
pub(crate) fn json_seconds(us: u64) -> String {
    decimal(us, true)
}

/// Seconds for a message: at most six decimals, none when whole (`0.95`, `1`).
pub(crate) fn plain_seconds(us: u64) -> String {
    decimal(us, false)
}

/// Microseconds rounded to a coarser unit, halves up.
pub(crate) fn round_to(us: u64, unit: u64) -> u64 {
    (us + unit / 2) / unit
}

fn clock(milliseconds: u64) -> (u64, u64, u64, u64) {
    let ms = milliseconds % 1000;
    let total_seconds = milliseconds / 1000;
    (
        total_seconds / 3600,
        total_seconds / 60 % 60,
        total_seconds % 60,
        ms,
    )
}

/// `HH:MM:SS,mmm`, the SubRip notation.
pub(crate) fn srt_stamp(milliseconds: u64) -> String {
    let (h, m, s, ms) = clock(milliseconds);
    format!("{h:02}:{m:02}:{s:02},{ms:03}")
}

/// `HH:MM:SS.mmm`, the WebVTT notation.
pub(crate) fn vtt_stamp(milliseconds: u64) -> String {
    let (h, m, s, ms) = clock(milliseconds);
    format!("{h:02}:{m:02}:{s:02}.{ms:03}")
}

/// `H:MM:SS.cc`, the ASS notation; hours are not padded.
pub(crate) fn ass_stamp(centiseconds: u64) -> String {
    let (h, m, s, ms) = clock(centiseconds * 10);
    format!("{h}:{m:02}:{s:02}.{:02}", ms / 10)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn micros_rounds_decimal_fractions_to_the_value_that_was_written() {
        assert_eq!(micros(0.1), Some(100_000));
        assert_eq!(micros(0.1005), Some(100_500));
        assert_eq!(micros(1.005), Some(1_005_000));
        assert_eq!(micros(0.0000004), Some(0));
        assert_eq!(micros(0.0000005), Some(1));
        assert_eq!(micros(86_400.0), Some(86_400_000_000));
        assert_eq!(micros(-0.0), Some(0));
    }

    #[test]
    fn micros_rejects_what_is_not_a_time() {
        for bad in [
            -0.000001,
            -1.0,
            86_400.000001,
            1e300,
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
        ] {
            assert_eq!(micros(bad), None, "{bad}");
        }
        assert_eq!(micros_clamped(f64::NAN), 0);
        assert_eq!(micros_clamped(-3.0), 0);
        assert_eq!(micros_clamped(1e300), MAX_MICROS);
    }

    #[test]
    fn every_microsecond_survives_the_trip_through_seconds() {
        // a spread of values, including the largest
        let mut us = 0u64;
        while us <= MAX_MICROS {
            assert_eq!(micros(seconds(us)), Some(us));
            let text = json_seconds(us);
            assert_eq!(text.parse::<f64>().unwrap(), seconds(us), "{text}");
            us += 999_983 * 7 + us / 13;
        }
        assert_eq!(micros(seconds(MAX_MICROS)), Some(MAX_MICROS));
    }

    #[test]
    fn seconds_are_written_without_noise() {
        assert_eq!(json_seconds(0), "0.0");
        assert_eq!(json_seconds(950_000), "0.95");
        assert_eq!(json_seconds(1_000_000), "1.0");
        assert_eq!(json_seconds(12_345_678), "12.345678");
        assert_eq!(json_seconds(1), "0.000001");
        assert_eq!(plain_seconds(1_000_000), "1");
        assert_eq!(plain_seconds(1_500_000), "1.5");
    }

    #[test]
    fn rounding_is_half_up() {
        assert_eq!(round_to(100_499, 1000), 100);
        assert_eq!(round_to(100_500, 1000), 101);
        assert_eq!(round_to(104_999, 10_000), 10);
        assert_eq!(round_to(105_000, 10_000), 11);
    }

    #[test]
    fn stamps_are_exact() {
        assert_eq!(srt_stamp(0), "00:00:00,000");
        assert_eq!(srt_stamp(3_723_004), "01:02:03,004");
        assert_eq!(srt_stamp(59_999), "00:00:59,999");
        assert_eq!(srt_stamp(60_000), "00:01:00,000");
        assert_eq!(srt_stamp(86_400_300), "24:00:00,300");
        assert_eq!(srt_stamp(360_000_000), "100:00:00,000");
        assert_eq!(vtt_stamp(3_723_004), "01:02:03.004");
        assert_eq!(ass_stamp(0), "0:00:00.00");
        assert_eq!(ass_stamp(372_304), "1:02:03.04");
        assert_eq!(ass_stamp(8_640_030), "24:00:00.30");
    }

    #[test]
    fn durations_clamp() {
        assert_eq!(duration_micros(Duration::from_millis(300)), 300_000);
        assert_eq!(duration_micros(Duration::MAX), MAX_MICROS);
    }
}
