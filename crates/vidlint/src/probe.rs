//! Reading ffprobe's JSON description of a file.

use serde_json::Value;

use crate::facts::{round3, AudioFacts, ContainerFacts, VideoFacts};
use crate::rational::Rational;

/// What ffprobe said about a file, reduced to the facts vidlint uses.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Probe {
    pub container: ContainerFacts,
    pub video: Option<VideoFacts>,
    pub audio: Option<AudioFacts>,
}

fn text(value: &Value, key: &str) -> Option<String> {
    match value.get(key)? {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        _ => None,
    }
}

/// A number that ffprobe may have written either as a JSON number or as a
/// string such as `"4.000000"`.
fn number(value: &Value, key: &str) -> Option<f64> {
    let parsed = match value.get(key)? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }?;
    parsed.is_finite().then_some(parsed)
}

fn whole(value: &Value, key: &str) -> Option<u64> {
    let n = number(value, key)?;
    ((0.0..=9.0e15).contains(&n) && n == n.trunc()).then_some(n as u64)
}

fn small(value: &Value, key: &str) -> Option<u32> {
    whole(value, key).and_then(|n| u32::try_from(n).ok())
}

/// Parses `HH:MM:SS.fraction`, the form Matroska duration tags use.
fn clock(text: &str) -> Option<f64> {
    let mut parts = text.trim().split(':');
    let (h, m, s) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let h: f64 = h.parse().ok()?;
    let m: f64 = m.parse().ok()?;
    let s: f64 = s.parse().ok()?;
    let total = h * 3600.0 + m * 60.0 + s;
    (total.is_finite() && h >= 0.0 && m >= 0.0 && s >= 0.0).then_some(total)
}

fn stream_duration(stream: &Value) -> Option<f64> {
    number(stream, "duration")
        .or_else(|| {
            let tags = stream.get("tags")?.as_object()?;
            tags.iter()
                .find(|(key, _)| key.eq_ignore_ascii_case("DURATION"))
                .and_then(|(_, v)| v.as_str())
                .and_then(clock)
        })
        .filter(|d| *d >= 0.0)
        .map(round3)
}

fn is_attached_picture(stream: &Value) -> bool {
    stream
        .get("disposition")
        .and_then(|d| number(d, "attached_pic"))
        .is_some_and(|flag| flag != 0.0)
}

/// Parses the output of
/// `ffprobe -print_format json -show_format -show_streams`.
///
/// Returns `Ok(None)` when the output lists no streams, which is what
/// ffprobe prints for a file it cannot read, and an error text when the
/// output is not a JSON object at all.
pub(crate) fn parse(json: &str) -> Result<Option<Probe>, String> {
    let root: Value = serde_json::from_str(json).map_err(|e| format!("not JSON: {e}"))?;
    if !root.is_object() {
        return Err("not a JSON object".to_string());
    }
    let streams = root
        .get("streams")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if streams.is_empty() {
        return Ok(None);
    }
    let empty = Value::Null;
    let format = root.get("format").unwrap_or(&empty);

    let mut video = None;
    let mut audio = None;
    let (mut video_streams, mut audio_streams, mut other_streams) = (0u32, 0u32, 0u32);
    for (position, stream) in streams.iter().enumerate() {
        let index = small(stream, "index").unwrap_or(position as u32);
        let kind = text(stream, "codec_type").unwrap_or_default();
        let codec = text(stream, "codec_name").unwrap_or_else(|| "unknown".to_string());
        match kind.as_str() {
            "video" if !is_attached_picture(stream) => {
                video_streams += 1;
                if video.is_some() {
                    continue;
                }
                let frame_rate = text(stream, "r_frame_rate").and_then(|t| Rational::parse(&t));
                let duration_s = stream_duration(stream);
                let expected_frame_count = match (duration_s, frame_rate) {
                    (Some(d), Some(rate)) => {
                        let frames = (d * rate.as_f64()).round();
                        (0.0..=9.0e15).contains(&frames).then_some(frames as u64)
                    }
                    _ => None,
                };
                video = Some(VideoFacts {
                    index,
                    codec,
                    profile: text(stream, "profile"),
                    pixel_format: text(stream, "pix_fmt"),
                    width: small(stream, "width").unwrap_or(0),
                    height: small(stream, "height").unwrap_or(0),
                    frame_rate,
                    avg_frame_rate: text(stream, "avg_frame_rate")
                        .and_then(|t| Rational::parse(&t)),
                    frame_count: whole(stream, "nb_frames"),
                    expected_frame_count,
                    duration_s,
                });
            }
            "audio" => {
                audio_streams += 1;
                if audio.is_some() {
                    continue;
                }
                audio = Some(AudioFacts {
                    index,
                    codec,
                    profile: text(stream, "profile"),
                    sample_rate: small(stream, "sample_rate").filter(|r| *r > 0),
                    channels: small(stream, "channels").filter(|c| *c > 0),
                    channel_layout: text(stream, "channel_layout"),
                    duration_s: stream_duration(stream),
                });
            }
            _ => other_streams += 1,
        }
    }

    Ok(Some(Probe {
        container: ContainerFacts {
            format: text(format, "format_name").unwrap_or_else(|| "unknown".to_string()),
            duration_s: number(format, "duration").filter(|d| *d >= 0.0).map(round3),
            bit_rate: whole(format, "bit_rate"),
            video_streams,
            audio_streams,
            other_streams,
            fast_start: None,
        },
        video,
        audio,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MP4: &str = r#"{
      "streams": [
        {"index": 0, "codec_name": "h264", "profile": "High", "codec_type": "video",
         "width": 1080, "height": 1920, "pix_fmt": "yuv420p",
         "r_frame_rate": "30/1", "avg_frame_rate": "30/1",
         "duration": "4.000000", "nb_frames": "120",
         "disposition": {"attached_pic": 0}},
        {"index": 1, "codec_name": "aac", "profile": "LC", "codec_type": "audio",
         "sample_rate": "48000", "channels": 2, "channel_layout": "stereo",
         "r_frame_rate": "0/0", "avg_frame_rate": "0/0", "duration": "4.021333"}
      ],
      "format": {"format_name": "mov,mp4,m4a,3gp,3g2,mj2", "duration": "4.021000",
                 "bit_rate": "1440302", "nb_streams": 2}
    }"#;

    #[test]
    fn reads_an_mp4_description() {
        let probe = parse(MP4).unwrap().unwrap();
        let v = probe.video.unwrap();
        assert_eq!((v.index, v.codec.as_str()), (0, "h264"));
        assert_eq!(v.profile.as_deref(), Some("High"));
        assert_eq!(v.pixel_format.as_deref(), Some("yuv420p"));
        assert_eq!((v.width, v.height), (1080, 1920));
        assert_eq!(v.frame_rate.unwrap().to_string(), "30/1");
        assert_eq!(v.frame_count, Some(120));
        assert_eq!(v.expected_frame_count, Some(120));
        assert_eq!(v.duration_s, Some(4.0));
        let a = probe.audio.unwrap();
        assert_eq!((a.index, a.codec.as_str()), (1, "aac"));
        assert_eq!(a.sample_rate, Some(48000));
        assert_eq!(a.channels, Some(2));
        assert_eq!(a.duration_s, Some(4.021));
        assert_eq!(probe.container.format, "mov,mp4,m4a,3gp,3g2,mj2");
        assert_eq!(probe.container.bit_rate, Some(1_440_302));
        assert_eq!(
            (
                probe.container.video_streams,
                probe.container.audio_streams,
                probe.container.other_streams
            ),
            (1, 1, 0)
        );
    }

    #[test]
    fn cover_art_is_not_a_video_stream() {
        let json = r#"{"streams": [
            {"index": 0, "codec_name": "mp3", "codec_type": "audio", "sample_rate": "44100", "channels": 2},
            {"index": 1, "codec_name": "mjpeg", "codec_type": "video", "width": 500, "height": 500,
             "disposition": {"attached_pic": 1}}
          ], "format": {"format_name": "mp3"}}"#;
        let probe = parse(json).unwrap().unwrap();
        assert!(probe.video.is_none());
        assert_eq!(probe.audio.unwrap().sample_rate, Some(44100));
        assert_eq!(probe.container.video_streams, 0);
        assert_eq!(probe.container.other_streams, 1);
    }

    #[test]
    fn matroska_duration_tags_are_used_when_the_field_is_missing() {
        let json = r#"{"streams": [
            {"index": 0, "codec_name": "vp9", "codec_type": "video", "width": 640, "height": 360,
             "r_frame_rate": "30000/1001", "avg_frame_rate": "30000/1001",
             "tags": {"DURATION": "00:01:02.500000000"}}
          ], "format": {"format_name": "matroska,webm", "duration": "62.500000"}}"#;
        let v = parse(json).unwrap().unwrap().video.unwrap();
        assert_eq!(v.duration_s, Some(62.5));
        assert_eq!(v.frame_count, None);
        assert_eq!(v.expected_frame_count, Some(1873));
        assert_eq!(v.frame_rate.unwrap().to_string(), "30000/1001");
    }

    #[test]
    fn the_first_stream_of_each_kind_is_taken_and_the_rest_counted() {
        let json = r#"{"streams": [
            {"index": 0, "codec_type": "subtitle", "codec_name": "mov_text"},
            {"index": 1, "codec_type": "video", "codec_name": "hevc", "width": 10, "height": 20},
            {"index": 2, "codec_type": "video", "codec_name": "h264", "width": 30, "height": 40},
            {"index": 3, "codec_type": "audio", "codec_name": "opus"},
            {"index": 4, "codec_type": "audio", "codec_name": "aac"}
          ]}"#;
        let probe = parse(json).unwrap().unwrap();
        assert_eq!(probe.video.as_ref().unwrap().codec, "hevc");
        assert_eq!(probe.video.unwrap().index, 1);
        assert_eq!(probe.audio.unwrap().codec, "opus");
        assert_eq!(probe.container.video_streams, 2);
        assert_eq!(probe.container.audio_streams, 2);
        assert_eq!(probe.container.other_streams, 1);
        assert_eq!(probe.container.format, "unknown");
    }

    #[test]
    fn unknown_rates_and_odd_values_become_none_instead_of_failing() {
        let json = r#"{"streams": [
            {"codec_type": "video", "width": -4, "height": "tall", "r_frame_rate": "0/0",
             "avg_frame_rate": 30, "duration": "N/A", "nb_frames": "many"},
            {"codec_type": "audio", "sample_rate": "0", "channels": 0, "duration": "-1"}
          ], "format": {"duration": "nan", "bit_rate": -5}}"#;
        let probe = parse(json).unwrap().unwrap();
        let v = probe.video.unwrap();
        assert_eq!(v.codec, "unknown");
        assert_eq!((v.width, v.height), (0, 0));
        assert!(v.frame_rate.is_none() && v.avg_frame_rate.is_none());
        assert!(v.duration_s.is_none() && v.frame_count.is_none());
        let a = probe.audio.unwrap();
        assert!(a.sample_rate.is_none() && a.channels.is_none() && a.duration_s.is_none());
        assert!(probe.container.duration_s.is_none() && probe.container.bit_rate.is_none());
    }

    #[test]
    fn output_without_streams_is_none_and_broken_output_is_an_error() {
        for none in ["{}", "{\n\n}", "{\"streams\": []}", "{\"streams\": 5}"] {
            assert_eq!(parse(none), Ok(None), "{none:?}");
        }
        for bad in ["", "[]", "not json", "5", "{\"streams\": ["] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn clock_parses_hours_minutes_seconds() {
        assert_eq!(clock("00:00:04.000000000"), Some(4.0));
        assert_eq!(clock("01:02:03.5"), Some(3723.5));
        assert_eq!(clock("4.0"), None);
        assert_eq!(clock("1:2:3:4"), None);
        assert_eq!(clock("a:b:c"), None);
    }
}
