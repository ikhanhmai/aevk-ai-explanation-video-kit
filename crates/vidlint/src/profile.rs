//! Profiles: the thresholds a file is checked against.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Serialize;

use crate::error::Error;
use crate::rational::Rational;
use crate::rules::{self, Severity};

/// Names of the built-in profiles.
pub const BUILTIN_PROFILES: &[&str] = &["shorts", "wide"];

/// Every threshold key with a one-line description, in the order they are
/// printed. `severity.<CODE>` is accepted in addition to these.
pub const KEYS: &[(&str, &str)] = &[
    ("width", "Frame width in pixels."),
    ("height", "Frame height in pixels."),
    (
        "frame_rates",
        "Allowed frame rates as exact fractions. Empty allows any.",
    ),
    ("video_codecs", "Allowed video codecs. Empty allows any."),
    ("pixel_formats", "Allowed pixel formats. Empty allows any."),
    (
        "frame_count_tolerance",
        "Frames the stored frame count may differ from duration times frame rate.",
    ),
    (
        "frame_rate_drift_max",
        "Largest relative difference between average and nominal frame rate.",
    ),
    (
        "require_fast_start",
        "Whether an MP4 or MOV file must have its index before the media data.",
    ),
    (
        "decode_shortfall_max_seconds",
        "Seconds a stream may decode short of its declared duration.",
    ),
    ("require_audio", "Whether an audio stream must be present."),
    ("audio_codecs", "Allowed audio codecs. Empty allows any."),
    (
        "audio_sample_rates",
        "Allowed audio sample rates in Hz. Empty allows any.",
    ),
    (
        "loudness_target_lufs",
        "Target integrated loudness in LUFS.",
    ),
    (
        "loudness_tolerance_lu",
        "Allowed distance from the loudness target in LU, either side.",
    ),
    ("true_peak_max_dbtp", "Highest allowed true peak in dBTP."),
    (
        "clip_level",
        "Fraction of full scale at or above which a sample counts as clipped.",
    ),
    (
        "clip_min_samples",
        "Neighbouring clipped samples in one channel that make a clipped run.",
    ),
    (
        "silence_level_dbfs",
        "Level in dBFS below which every channel must be for a moment to count as silent.",
    ),
    (
        "silence_max_seconds",
        "Longest allowed silent run in seconds.",
    ),
    (
        "av_diff_max_seconds",
        "Largest allowed difference between audio and video length in seconds.",
    ),
    (
        "black_pixel_level",
        "Fraction of full-scale luma at or below which a pixel counts as black.",
    ),
    (
        "black_pixel_ratio",
        "Fraction of pixels that must be black for a frame to count as black.",
    ),
    (
        "black_max_seconds",
        "Longest allowed black run in seconds. 0 flags a single black frame.",
    ),
    (
        "frozen_tolerance",
        "Mean absolute difference (0 to 255) up to which a frame counts as unchanged.",
    ),
    (
        "frozen_max_seconds",
        "Longest allowed frozen stretch in seconds.",
    ),
    (
        "low_activity_threshold",
        "Mean absolute difference (0 to 255) between samples about 0.1 s apart below which the picture counts as still.",
    ),
    (
        "low_activity_max_seconds",
        "Longest allowed low-activity stretch in seconds.",
    ),
    (
        "mask_band",
        "Rows ignored by the picture checks, as two fractions of the height (top, bottom), or none.",
    ),
];

/// The thresholds a file is checked against.
///
/// Start from [`Profile::shorts`] or [`Profile::wide`], or load a file with
/// [`Profile::load`], then adjust single keys with [`Profile::set`]. Fields
/// are public so that a calling crate can also set them directly.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Profile {
    /// Name shown in reports.
    pub name: String,
    /// Where the profile came from: `built-in`, or the file it was read from.
    pub origin: String,
    /// Overrides applied with [`Profile::set`], as `key=value`, in the order
    /// they were applied.
    pub overrides: Vec<String>,
    /// Frame width in pixels.
    pub width: u32,
    /// Frame height in pixels.
    pub height: u32,
    /// Allowed frame rates. Empty allows any.
    pub frame_rates: Vec<Rational>,
    /// Allowed video codecs, as ffprobe names them. Empty allows any.
    pub video_codecs: Vec<String>,
    /// Allowed pixel formats, as ffprobe names them. Empty allows any.
    pub pixel_formats: Vec<String>,
    /// Frames the stored frame count may differ from duration times rate.
    pub frame_count_tolerance: u32,
    /// Largest relative difference between average and nominal frame rate.
    pub frame_rate_drift_max: f64,
    /// Whether an MP4 or MOV file must have its index before the media data.
    pub require_fast_start: bool,
    /// Seconds a stream may decode short of its declared duration.
    pub decode_shortfall_max_seconds: f64,
    /// Whether an audio stream must be present.
    pub require_audio: bool,
    /// Allowed audio codecs. Empty allows any.
    pub audio_codecs: Vec<String>,
    /// Allowed audio sample rates in Hz. Empty allows any.
    pub audio_sample_rates: Vec<u32>,
    /// Target integrated loudness in LUFS.
    pub loudness_target_lufs: f64,
    /// Allowed distance from the target in LU, either side.
    pub loudness_tolerance_lu: f64,
    /// Highest allowed true peak in dBTP.
    pub true_peak_max_dbtp: f64,
    /// Fraction of full scale at or above which a sample counts as clipped.
    pub clip_level: f64,
    /// Neighbouring clipped samples in one channel that make a clipped run.
    pub clip_min_samples: u32,
    /// Level in dBFS below which a moment counts as silent.
    pub silence_level_dbfs: f64,
    /// Longest allowed silent run in seconds.
    pub silence_max_seconds: f64,
    /// Largest allowed difference between audio and video length in seconds.
    pub av_diff_max_seconds: f64,
    /// Fraction of full-scale luma at or below which a pixel is black.
    pub black_pixel_level: f64,
    /// Fraction of pixels that must be black for a frame to be black.
    pub black_pixel_ratio: f64,
    /// Longest allowed black run in seconds.
    pub black_max_seconds: f64,
    /// Mean absolute difference (0 to 255) up to which a frame is unchanged.
    pub frozen_tolerance: f64,
    /// Longest allowed frozen stretch in seconds.
    pub frozen_max_seconds: f64,
    /// Mean absolute difference (0 to 255) below which the picture is still.
    pub low_activity_threshold: f64,
    /// Longest allowed low-activity stretch in seconds.
    pub low_activity_max_seconds: f64,
    /// Rows ignored by the picture checks: top and bottom of the band as
    /// fractions of the frame height.
    pub mask_band: Option<[f64; 2]>,
    /// Per-rule severity overrides, keyed by rule code.
    pub severity: BTreeMap<String, Severity>,
}

/// A typed threshold value, used to print profiles in a stable form.
enum Val {
    Int(u64),
    Float(f64),
    Bool(bool),
    Words(Vec<String>),
    Numbers(Vec<u64>),
    Band(Option<[f64; 2]>),
}

/// A TOML basic string holding `text`, with quotes, backslashes and control
/// characters escaped.
fn toml_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn float_text(value: f64) -> String {
    if value == value.trunc() && value.abs() < 1e15 {
        format!("{value:.1}")
    } else {
        format!("{value}")
    }
}

impl Val {
    /// The value in the form `--set` accepts.
    fn to_set_text(&self) -> String {
        match self {
            Val::Int(v) => v.to_string(),
            Val::Float(v) => format!("{v}"),
            Val::Bool(v) => v.to_string(),
            Val::Words(v) => v.join(","),
            Val::Numbers(v) => v.iter().map(u64::to_string).collect::<Vec<_>>().join(","),
            Val::Band(None) => "none".to_string(),
            Val::Band(Some([a, b])) => format!("{a}:{b}"),
        }
    }

    /// The value as a TOML expression, or `None` when the key is unset.
    fn to_toml(&self) -> Option<String> {
        Some(match self {
            Val::Int(v) => v.to_string(),
            Val::Float(v) => float_text(*v),
            Val::Bool(v) => v.to_string(),
            Val::Words(v) => format!(
                "[{}]",
                v.iter()
                    .map(|w| toml_string(w))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Val::Numbers(v) => format!(
                "[{}]",
                v.iter().map(u64::to_string).collect::<Vec<_>>().join(", ")
            ),
            Val::Band(None) => return None,
            Val::Band(Some([a, b])) => format!("[{}, {}]", float_text(*a), float_text(*b)),
        })
    }
}

fn parse_float(key: &str, text: &str, min: f64, max: f64) -> Result<f64, String> {
    let value: f64 = text
        .trim()
        .parse()
        .map_err(|_| format!("{key}: expected a number, found `{text}`"))?;
    if !value.is_finite() || value < min || value > max {
        return Err(format!(
            "{key}: {text} is outside the allowed range {min} to {max}"
        ));
    }
    Ok(value)
}

fn parse_int(key: &str, text: &str, min: u32) -> Result<u32, String> {
    let value: u32 = text
        .trim()
        .parse()
        .map_err(|_| format!("{key}: expected a whole number, found `{text}`"))?;
    if value < min {
        return Err(format!("{key}: {value} is below the minimum {min}"));
    }
    Ok(value)
}

fn parse_bool(key: &str, text: &str) -> Result<bool, String> {
    match text.trim() {
        "true" => Ok(true),
        "false" => Ok(false),
        other => Err(format!("{key}: expected true or false, found `{other}`")),
    }
}

fn split_list(text: &str) -> Vec<&str> {
    text.split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .collect()
}

fn parse_words(key: &str, text: &str) -> Result<Vec<String>, String> {
    split_list(text)
        .into_iter()
        .map(|item| {
            let ok = item
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'));
            if ok {
                Ok(item.to_ascii_lowercase())
            } else {
                Err(format!(
                    "{key}: `{item}` is not a codec or format name (letters, digits, `_`, `-`, `.`)"
                ))
            }
        })
        .collect()
}

fn parse_rates(key: &str, text: &str) -> Result<Vec<Rational>, String> {
    split_list(text)
        .into_iter()
        .map(|item| {
            Rational::parse(item).ok_or_else(|| {
                format!(
                    "{key}: `{item}` is not an exact frame rate; write a whole number or a fraction such as 30000/1001"
                )
            })
        })
        .collect()
}

fn parse_band(key: &str, text: &str) -> Result<Option<[f64; 2]>, String> {
    let text = text.trim();
    if matches!(text, "none" | "off" | "") {
        return Ok(None);
    }
    let parts: Vec<&str> = text.split([':', ',']).map(str::trim).collect();
    if parts.len() != 2 {
        return Err(format!(
            "{key}: expected two fractions of the frame height such as 0.64:0.76, or none; found `{text}`"
        ));
    }
    let top = parse_float(key, parts[0], 0.0, 1.0)?;
    let bottom = parse_float(key, parts[1], 0.0, 1.0)?;
    if top >= bottom {
        return Err(format!(
            "{key}: the top of the band ({top}) must be above its bottom ({bottom})"
        ));
    }
    if top <= 0.0 && bottom >= 1.0 {
        return Err(format!(
            "{key}: the band must leave part of the frame visible"
        ));
    }
    Ok(Some([top, bottom]))
}

/// Edit distance, used only to suggest a key for a misspelt one.
fn distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut previous = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = if ca == cb { previous } else { previous + 1 };
            previous = row[j + 1];
            row[j + 1] = cost.min(row[j] + 1).min(previous + 1);
        }
    }
    row[b.len()]
}

fn unknown_key(key: &str) -> String {
    let nearest = KEYS
        .iter()
        .map(|(name, _)| (distance(key, name), *name))
        .min()
        .filter(|(d, _)| *d <= 3);
    match nearest {
        Some((_, name)) => format!("unknown key `{key}`; did you mean `{name}`?"),
        None => format!("unknown key `{key}`; `vidlint profile` lists the keys"),
    }
}

fn json_to_text(key: &str, value: &serde_json::Value) -> Result<String, String> {
    use serde_json::Value;
    let scalar = |v: &Value| match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    };
    match value {
        Value::Null => Ok("none".to_string()),
        Value::Array(items) => items
            .iter()
            .map(|item| {
                scalar(item).ok_or_else(|| format!("{key}: list items must be strings or numbers"))
            })
            .collect::<Result<Vec<_>, _>>()
            .map(|parts| parts.join(",")),
        Value::Object(_) => Err(format!("{key}: expected a value, found a table")),
        other => scalar(other).ok_or_else(|| format!("{key}: unsupported value")),
    }
}

/// The text without a byte order mark at its start. Some editors write
/// one; it is not part of the profile.
fn without_byte_order_mark(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

impl Profile {
    /// Vertical 1080x1920 video for short-form platforms.
    pub fn shorts() -> Self {
        Self {
            name: "shorts".to_string(),
            origin: "built-in".to_string(),
            overrides: Vec::new(),
            width: 1080,
            height: 1920,
            frame_rates: [(30, 1), (60, 1)]
                .iter()
                .filter_map(|&(n, d)| Rational::new(n, d))
                .collect(),
            video_codecs: vec!["h264".to_string()],
            pixel_formats: vec!["yuv420p".to_string()],
            frame_count_tolerance: 0,
            frame_rate_drift_max: 0.001,
            require_fast_start: true,
            decode_shortfall_max_seconds: 0.25,
            require_audio: true,
            audio_codecs: Vec::new(),
            audio_sample_rates: Vec::new(),
            loudness_target_lufs: -14.0,
            loudness_tolerance_lu: 1.0,
            true_peak_max_dbtp: -1.5,
            clip_level: 0.999,
            clip_min_samples: 3,
            silence_level_dbfs: -50.0,
            silence_max_seconds: 2.0,
            av_diff_max_seconds: 0.1,
            black_pixel_level: 0.1,
            black_pixel_ratio: 0.98,
            black_max_seconds: 0.0,
            frozen_tolerance: 0.25,
            frozen_max_seconds: 1.0,
            low_activity_threshold: 0.15,
            low_activity_max_seconds: 2.0,
            mask_band: None,
            severity: BTreeMap::new(),
        }
    }

    /// Horizontal 1920x1080 video; every other threshold as in
    /// [`Profile::shorts`].
    pub fn wide() -> Self {
        Self {
            name: "wide".to_string(),
            width: 1920,
            height: 1080,
            ..Self::shorts()
        }
    }

    /// Returns the built-in profile with this name, if there is one.
    pub fn builtin(name: &str) -> Option<Self> {
        match name {
            "shorts" => Some(Self::shorts()),
            "wide" => Some(Self::wide()),
            _ => None,
        }
    }

    /// Resolves a profile argument: a built-in name, or the path of a
    /// `.toml` or `.json` profile file.
    ///
    /// # Errors
    ///
    /// [`Error::Usage`] when `spec` is neither a built-in name nor a file
    /// name that ends in `.toml` or `.json`. [`Error::Profile`] when the
    /// file cannot be read or is not a valid profile, with every problem
    /// found.
    pub fn load(spec: &str) -> Result<Self, Error> {
        if let Some(profile) = Self::builtin(spec) {
            return Ok(profile);
        }
        let path = Path::new(spec);
        let extension = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase);
        let is_json = match extension.as_deref() {
            Some("toml") => false,
            Some("json") => true,
            _ => {
                return Err(Error::Usage(format!(
                    "`{spec}` is not a built-in profile ({}) and not a .toml or .json file",
                    BUILTIN_PROFILES.join(", ")
                )))
            }
        };
        let text = std::fs::read_to_string(path)
            .map_err(|e| Error::Profile(vec![format!("cannot read profile file {spec}: {e}")]))?;
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "custom".to_string());
        let mut profile = if is_json {
            Self::from_json_str(&text)
        } else {
            Self::from_toml_str(&text)
        }
        .map_err(|e| match e {
            Error::Profile(problems) => Error::Profile(
                problems
                    .into_iter()
                    .map(|p| format!("{spec}: {p}"))
                    .collect(),
            ),
            other => other,
        })?;
        if profile.name.is_empty() {
            profile.name = stem;
        }
        profile.origin = format!("file {spec}, {}", profile.origin);
        Ok(profile)
    }

    /// Reads a profile from TOML text. Keys that are absent keep the value
    /// of the base profile, which is `shorts` unless the text sets `base`.
    /// A byte order mark at the start of the text is ignored.
    pub fn from_toml_str(text: &str) -> Result<Self, Error> {
        let text = without_byte_order_mark(text);
        let value: serde_json::Value = toml::from_str(text).map_err(|e| {
            let line = e
                .span()
                .and_then(|span| text.get(..span.start))
                .map(|head| head.matches('\n').count() + 1);
            Error::Profile(vec![match line {
                Some(line) => format!("TOML syntax, line {line}: {}", e.message()),
                None => format!("TOML syntax: {}", e.message()),
            }])
        })?;
        Self::from_value(&value)
    }

    /// Reads a profile from JSON text, with the same keys as the TOML form.
    /// A byte order mark at the start of the text is ignored.
    pub fn from_json_str(text: &str) -> Result<Self, Error> {
        let text = without_byte_order_mark(text);
        let value: serde_json::Value = serde_json::from_str(text)
            .map_err(|e| Error::Profile(vec![format!("JSON syntax: {e}")]))?;
        Self::from_value(&value)
    }

    fn from_value(value: &serde_json::Value) -> Result<Self, Error> {
        let Some(table) = value.as_object() else {
            return Err(Error::Profile(vec![
                "a profile must be a table of keys".to_string()
            ]));
        };
        let mut problems = Vec::new();
        let base = match table.get("base") {
            None => "shorts",
            Some(serde_json::Value::String(name)) => name.as_str(),
            Some(_) => {
                problems.push("base: expected the name of a built-in profile".to_string());
                "shorts"
            }
        };
        let mut profile = Self::builtin(base).unwrap_or_else(|| {
            problems.push(format!(
                "base: `{base}` is not a built-in profile ({})",
                BUILTIN_PROFILES.join(", ")
            ));
            Self::shorts()
        });
        profile.origin = format!("base {}", profile.name);
        profile.name = String::new();
        for (key, entry) in table {
            match key.as_str() {
                "base" => {}
                "name" => match entry.as_str() {
                    Some(name) if !name.trim().is_empty() => profile.name = name.trim().to_string(),
                    _ => problems.push("name: expected a non-empty string".to_string()),
                },
                "severity" => match entry.as_object() {
                    Some(levels) => {
                        for (code, level) in levels {
                            let result = json_to_text(code, level)
                                .and_then(|text| profile.assign(&format!("severity.{code}"), &text));
                            if let Err(problem) = result {
                                problems.push(problem);
                            }
                        }
                    }
                    None => problems.push(
                        "severity: expected a table of rule codes, for example VL0105 = \"warning\""
                            .to_string(),
                    ),
                },
                _ => {
                    let result =
                        json_to_text(key, entry).and_then(|text| profile.assign(key, &text));
                    if let Err(problem) = result {
                        problems.push(problem);
                    }
                }
            }
        }
        if problems.is_empty() {
            Ok(profile)
        } else {
            Err(Error::Profile(problems))
        }
    }

    /// Sets one key from its text form, as `--set key=value` does, and
    /// records the override. Lists are comma-separated; `mask_band` is
    /// `top:bottom` or `none`; a rule's level is `severity.<CODE>` with
    /// `error`, `warning` or `off`.
    pub fn set(&mut self, key: &str, value: &str) -> Result<(), String> {
        let key = key.trim();
        self.assign(key, value)?;
        let entry = match (self.value_of(key), key.split_once('.')) {
            (Some(v), _) => format!("{key}={}", v.to_set_text()),
            (None, Some((prefix, code))) => {
                let code = code.to_ascii_uppercase();
                format!("{prefix}.{code}={}", self.severity_of(&code))
            }
            (None, None) => format!("{key}={}", value.trim()),
        };
        self.overrides.push(entry);
        Ok(())
    }

    /// Applies `key=value` overrides in order and reports every invalid one
    /// together. The valid ones are applied all the same.
    ///
    /// # Errors
    ///
    /// [`Error::Profile`] with one problem for each override that is not
    /// `key=value`, names an unknown key or holds a value the key does not
    /// take.
    pub fn apply_overrides<S: AsRef<str>>(&mut self, overrides: &[S]) -> Result<(), Error> {
        let mut problems = Vec::new();
        for entry in overrides {
            let entry = entry.as_ref();
            match entry.split_once('=') {
                Some((key, value)) => {
                    if let Err(problem) = self.set(key, value) {
                        problems.push(problem);
                    }
                }
                None => problems.push(format!("`{entry}`: expected KEY=VALUE")),
            }
        }
        if problems.is_empty() {
            Ok(())
        } else {
            Err(Error::Profile(problems))
        }
    }

    fn assign(&mut self, key: &str, text: &str) -> Result<(), String> {
        const BIG: f64 = 1.0e9;
        match key {
            "width" => self.width = parse_int(key, text, 1)?,
            "height" => self.height = parse_int(key, text, 1)?,
            "frame_rates" => self.frame_rates = parse_rates(key, text)?,
            "video_codecs" => self.video_codecs = parse_words(key, text)?,
            "pixel_formats" => self.pixel_formats = parse_words(key, text)?,
            "frame_count_tolerance" => self.frame_count_tolerance = parse_int(key, text, 0)?,
            "frame_rate_drift_max" => self.frame_rate_drift_max = parse_float(key, text, 0.0, 1.0)?,
            "require_fast_start" => self.require_fast_start = parse_bool(key, text)?,
            "decode_shortfall_max_seconds" => {
                self.decode_shortfall_max_seconds = parse_float(key, text, 0.0, BIG)?
            }
            "require_audio" => self.require_audio = parse_bool(key, text)?,
            "audio_codecs" => self.audio_codecs = parse_words(key, text)?,
            "audio_sample_rates" => {
                self.audio_sample_rates = split_list(text)
                    .into_iter()
                    .map(|item| parse_int(key, item, 1))
                    .collect::<Result<_, _>>()?
            }
            "loudness_target_lufs" => {
                self.loudness_target_lufs = parse_float(key, text, -70.0, 0.0)?
            }
            "loudness_tolerance_lu" => {
                self.loudness_tolerance_lu = parse_float(key, text, 0.0, 70.0)?
            }
            "true_peak_max_dbtp" => self.true_peak_max_dbtp = parse_float(key, text, -100.0, 20.0)?,
            "clip_level" => {
                let value = parse_float(key, text, 0.0, 1.0)?;
                if value <= 0.0 {
                    return Err(format!("{key}: must be above 0"));
                }
                self.clip_level = value;
            }
            "clip_min_samples" => self.clip_min_samples = parse_int(key, text, 1)?,
            "silence_level_dbfs" => self.silence_level_dbfs = parse_float(key, text, -200.0, 0.0)?,
            "silence_max_seconds" => self.silence_max_seconds = parse_float(key, text, 0.0, BIG)?,
            "av_diff_max_seconds" => self.av_diff_max_seconds = parse_float(key, text, 0.0, BIG)?,
            "black_pixel_level" => self.black_pixel_level = parse_float(key, text, 0.0, 1.0)?,
            "black_pixel_ratio" => {
                let value = parse_float(key, text, 0.0, 1.0)?;
                if value <= 0.0 {
                    return Err(format!("{key}: must be above 0"));
                }
                self.black_pixel_ratio = value;
            }
            "black_max_seconds" => self.black_max_seconds = parse_float(key, text, 0.0, BIG)?,
            "frozen_tolerance" => self.frozen_tolerance = parse_float(key, text, 0.0, 255.0)?,
            "frozen_max_seconds" => self.frozen_max_seconds = parse_float(key, text, 0.0, BIG)?,
            "low_activity_threshold" => {
                self.low_activity_threshold = parse_float(key, text, 0.0, 255.0)?
            }
            "low_activity_max_seconds" => {
                self.low_activity_max_seconds = parse_float(key, text, 0.0, BIG)?
            }
            "mask_band" => self.mask_band = parse_band(key, text)?,
            other => {
                let Some(code) = other.strip_prefix("severity.") else {
                    return Err(unknown_key(other));
                };
                let Some(rule) = rules::rule(code) else {
                    return Err(format!(
                        "{other}: `{code}` is not a rule code; `vidlint explain` lists them"
                    ));
                };
                let Some(level) = Severity::parse(text) else {
                    return Err(format!(
                        "{other}: expected error, warning or off, found `{}`",
                        text.trim()
                    ));
                };
                self.severity.insert(rule.code.to_string(), level);
            }
        }
        Ok(())
    }

    fn value_of(&self, key: &str) -> Option<Val> {
        let words = |v: &[String]| Val::Words(v.to_vec());
        Some(match key {
            "width" => Val::Int(self.width.into()),
            "height" => Val::Int(self.height.into()),
            "frame_rates" => Val::Words(self.frame_rates.iter().map(Rational::to_string).collect()),
            "video_codecs" => words(&self.video_codecs),
            "pixel_formats" => words(&self.pixel_formats),
            "frame_count_tolerance" => Val::Int(self.frame_count_tolerance.into()),
            "frame_rate_drift_max" => Val::Float(self.frame_rate_drift_max),
            "require_fast_start" => Val::Bool(self.require_fast_start),
            "decode_shortfall_max_seconds" => Val::Float(self.decode_shortfall_max_seconds),
            "require_audio" => Val::Bool(self.require_audio),
            "audio_codecs" => words(&self.audio_codecs),
            "audio_sample_rates" => {
                Val::Numbers(self.audio_sample_rates.iter().map(|&r| r.into()).collect())
            }
            "loudness_target_lufs" => Val::Float(self.loudness_target_lufs),
            "loudness_tolerance_lu" => Val::Float(self.loudness_tolerance_lu),
            "true_peak_max_dbtp" => Val::Float(self.true_peak_max_dbtp),
            "clip_level" => Val::Float(self.clip_level),
            "clip_min_samples" => Val::Int(self.clip_min_samples.into()),
            "silence_level_dbfs" => Val::Float(self.silence_level_dbfs),
            "silence_max_seconds" => Val::Float(self.silence_max_seconds),
            "av_diff_max_seconds" => Val::Float(self.av_diff_max_seconds),
            "black_pixel_level" => Val::Float(self.black_pixel_level),
            "black_pixel_ratio" => Val::Float(self.black_pixel_ratio),
            "black_max_seconds" => Val::Float(self.black_max_seconds),
            "frozen_tolerance" => Val::Float(self.frozen_tolerance),
            "frozen_max_seconds" => Val::Float(self.frozen_max_seconds),
            "low_activity_threshold" => Val::Float(self.low_activity_threshold),
            "low_activity_max_seconds" => Val::Float(self.low_activity_max_seconds),
            "mask_band" => Val::Band(self.mask_band),
            _ => return None,
        })
    }

    /// The severity a rule is reported at under this profile:
    /// the override if there is one, otherwise the rule's default.
    pub fn severity_of(&self, code: &str) -> Severity {
        if let Some(level) = self.severity.get(code) {
            return *level;
        }
        rules::rule(code)
            .map(|r| r.default_severity)
            .unwrap_or(Severity::Error)
    }

    /// The profile as a commented TOML document that [`Profile::load`]
    /// reads back to the same thresholds.
    pub fn to_toml(&self) -> String {
        let mut out = String::new();
        // The origin goes into a comment, which ends at the first line break.
        let origin: String = self
            .origin
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        out.push_str(&format!("# vidlint profile ({origin})\n"));
        out.push_str(&format!("name = {}\n", toml_string(&self.name)));
        for (key, description) in KEYS {
            out.push_str(&format!("\n# {description}\n"));
            match self.value_of(key).and_then(|v| v.to_toml()) {
                Some(value) => out.push_str(&format!("{key} = {value}\n")),
                None => out.push_str(&format!("# {key} = [0.64, 0.76]   (not set)\n")),
            }
        }
        out.push_str("\n# Per-rule levels: \"error\", \"warning\" or \"off\".\n[severity]\n");
        for (code, level) in &self.severity {
            out.push_str(&format!("{code} = \"{level}\"\n"));
        }
        out
    }
}

impl Default for Profile {
    fn default() -> Self {
        Self::shorts()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_defaults_match_the_documented_values() {
        let p = Profile::shorts();
        assert_eq!((p.width, p.height), (1080, 1920));
        assert_eq!(
            p.frame_rates
                .iter()
                .map(Rational::to_string)
                .collect::<Vec<_>>(),
            ["30/1", "60/1"]
        );
        assert_eq!(p.video_codecs, ["h264"]);
        assert_eq!(p.pixel_formats, ["yuv420p"]);
        assert!(p.require_audio);
        assert_eq!(p.loudness_target_lufs, -14.0);
        assert_eq!(p.loudness_tolerance_lu, 1.0);
        assert_eq!(p.true_peak_max_dbtp, -1.5);
        assert_eq!(p.black_max_seconds, 0.0);
        assert_eq!(p.frozen_max_seconds, 1.0);
        assert_eq!(p.low_activity_max_seconds, 2.0);
        assert_eq!(p.av_diff_max_seconds, 0.1);
        let w = Profile::wide();
        assert_eq!((w.width, w.height), (1920, 1080));
        assert_eq!(w.loudness_target_lufs, p.loudness_target_lufs);
    }

    #[test]
    fn every_documented_key_can_be_read_and_set() {
        let mut p = Profile::shorts();
        for (key, _) in KEYS {
            let value = p
                .value_of(key)
                .unwrap_or_else(|| panic!("{key} has no value"));
            let text = value.to_set_text();
            p.set(key, &text)
                .unwrap_or_else(|e| panic!("{key}={text}: {e}"));
        }
        let mut expected = Profile::shorts();
        expected.overrides = p.overrides.clone();
        assert_eq!(p, expected);
        assert_eq!(p.overrides.len(), KEYS.len());
    }

    #[test]
    fn set_records_overrides_in_canonical_form() {
        let mut p = Profile::shorts();
        p.set("width", " 270 ").unwrap();
        p.set("frame_rates", "24, 30000/1001").unwrap();
        p.set("mask_band", "0.64,0.76").unwrap();
        p.set("severity.vl0105", "Warn").unwrap();
        p.set("pixel_formats", "").unwrap();
        assert_eq!(
            p.overrides,
            [
                "width=270",
                "frame_rates=24/1,30000/1001",
                "mask_band=0.64:0.76",
                "severity.VL0105=warning",
                "pixel_formats="
            ]
        );
        assert_eq!(p.mask_band, Some([0.64, 0.76]));
        assert_eq!(p.severity_of("VL0105"), Severity::Warning);
        assert_eq!(p.severity_of("VL0301"), Severity::Error);
        assert_eq!(p.severity_of("VL0416"), Severity::Warning);
        assert!(p.pixel_formats.is_empty());
    }

    #[test]
    fn bad_values_are_rejected_with_the_key_named() {
        let mut p = Profile::shorts();
        let cases = [
            ("width", "0"),
            ("width", "wide"),
            ("frame_rates", "29.97"),
            ("loudness_target_lufs", "5"),
            ("loudness_target_lufs", "nan"),
            ("black_pixel_ratio", "0"),
            ("clip_level", "1.5"),
            ("mask_band", "0.8:0.2"),
            ("mask_band", "0:1"),
            ("mask_band", "0.5"),
            ("require_audio", "maybe"),
            ("video_codecs", "h264;rm"),
            ("severity.VL9999", "off"),
            ("severity.VL0301", "loud"),
            ("audio_sample_rates", "48k"),
        ];
        for (key, value) in cases {
            let err = p.set(key, value).unwrap_err();
            assert!(
                err.starts_with(key),
                "{key}={value}: message should name the key: {err}"
            );
        }
        assert_eq!(p, Profile::shorts(), "failed sets must not change anything");
    }

    #[test]
    fn unknown_keys_get_a_suggestion() {
        let mut p = Profile::shorts();
        assert_eq!(
            p.set("widht", "1").unwrap_err(),
            "unknown key `widht`; did you mean `width`?"
        );
        assert!(p
            .set("zzzzzzzzzzzz", "1")
            .unwrap_err()
            .contains("lists the keys"));
    }

    #[test]
    fn overrides_report_every_problem_together() {
        let mut p = Profile::shorts();
        let err = p
            .apply_overrides(&["width=270", "height", "bogus=1", "clip_level=2"])
            .unwrap_err();
        match err {
            Error::Profile(problems) => {
                assert_eq!(problems.len(), 3, "{problems:?}");
                assert!(problems[0].contains("expected KEY=VALUE"));
            }
            other => panic!("unexpected {other:?}"),
        }
        assert_eq!(
            p.width, 270,
            "valid overrides before the bad ones still apply"
        );
    }

    #[test]
    fn toml_file_overrides_a_base() {
        let p = Profile::from_toml_str(
            r#"
            base = "wide"
            name = "square"
            width = 1080
            frame_rates = [24, "30000/1001"]
            mask_band = [0.7, 0.8]
            audio_codecs = ["aac"]
            [severity]
            VL0105 = "warning"
            VL0303 = "off"
            "#,
        )
        .unwrap();
        assert_eq!(p.name, "square");
        assert_eq!(p.origin, "base wide");
        assert_eq!((p.width, p.height), (1080, 1080));
        assert_eq!(p.frame_rates[1].to_string(), "30000/1001");
        assert_eq!(p.mask_band, Some([0.7, 0.8]));
        assert_eq!(p.audio_codecs, ["aac"]);
        assert_eq!(p.severity_of("VL0303"), Severity::Off);
        assert!(p.overrides.is_empty());
    }

    #[test]
    fn json_file_uses_the_same_keys() {
        let p = Profile::from_json_str(
            r#"{"width": 720, "height": 1280, "require_audio": false,
                "mask_band": null, "severity": {"VL0105": "off"}}"#,
        )
        .unwrap();
        assert_eq!((p.width, p.height), (720, 1280));
        assert!(!p.require_audio);
        assert_eq!(p.mask_band, None);
        assert_eq!(p.origin, "base shorts");
    }

    #[test]
    fn file_problems_are_all_listed() {
        let err = Profile::from_toml_str(
            "base = \"tall\"\nwidth = -3\nhieght = 5\nframe_rates = [[1]]\n[severity]\nVL0000 = \"off\"\n",
        )
        .unwrap_err();
        let Error::Profile(problems) = err else {
            panic!("expected a profile error")
        };
        assert_eq!(problems.len(), 5, "{problems:?}");
        let syntax = Profile::from_toml_str("height = 4\nwidth = = 3").unwrap_err();
        assert!(
            syntax.to_string().contains("TOML syntax, line 2"),
            "{syntax}"
        );
        let syntax = Profile::from_json_str("[1, 2]").unwrap_err();
        assert!(syntax.to_string().contains("table of keys"));
    }

    #[test]
    fn printed_toml_reads_back_to_the_same_thresholds() {
        let mut original = Profile::wide();
        original.set("mask_band", "0.64:0.76").unwrap();
        original.set("severity.VL0105", "warning").unwrap();
        original.set("audio_sample_rates", "44100,48000").unwrap();
        original.set("loudness_target_lufs", "-16").unwrap();
        let text = original.to_toml();
        let mut back = Profile::from_toml_str(&text).unwrap();
        back.origin = original.origin.clone();
        back.overrides = original.overrides.clone();
        assert_eq!(back, original);
        assert_eq!(text, original.to_toml(), "printing is stable");
    }

    #[test]
    fn printed_toml_stays_valid_for_odd_names() {
        // A name can come from a file name or a profile file, so it may hold
        // quotes, backslashes and control characters.
        let mut original = Profile::wide();
        original.name = "a\\b \"c\"\nd\te\u{7f}".to_string();
        original.origin = "file odd\nname.toml, base wide".to_string();
        let text = original.to_toml();
        let mut lines = text.lines();
        assert_eq!(
            lines.next(),
            Some("# vidlint profile (file odd name.toml, base wide)")
        );
        assert!(lines.next().unwrap().starts_with("name = \""));
        assert_eq!(lines.next(), Some(""));
        let back = Profile::from_toml_str(&text).unwrap();
        assert_eq!(back.name, original.name);
        assert_eq!(back.width, original.width);
    }

    #[test]
    fn load_rejects_unknown_names_and_missing_files() {
        for spec in ["tall", "profile.yaml", "no/such/file.toml"] {
            let err = Profile::load(spec).unwrap_err();
            assert_eq!(err.exit_code(), 2, "{spec}");
        }
        assert_eq!(Profile::load("wide").unwrap(), Profile::wide());
    }

    #[test]
    fn a_wrong_name_is_a_usage_error_and_a_bad_file_an_input_error() {
        // Not a name and not a profile file name: the argument is wrong.
        for spec in ["tall", "profile.yaml", ""] {
            let err = Profile::load(spec).unwrap_err();
            assert!(matches!(err, Error::Usage(_)), "{spec}: {err:?}");
            assert_eq!(err.kind(), "usage");
            assert!(err.to_string().contains("is not a built-in profile"));
        }
        // A profile file that cannot be read: the file is wrong.
        for spec in ["no/such/file.toml", "no/such/file.JSON"] {
            let err = Profile::load(spec).unwrap_err();
            assert!(matches!(err, Error::Profile(_)), "{spec}: {err:?}");
            assert_eq!(err.kind(), "input");
            assert!(err.to_string().contains("cannot read profile file"));
        }
    }

    #[test]
    fn a_byte_order_mark_at_the_start_is_ignored() {
        let toml = Profile::from_toml_str("\u{feff}width = 720\nname = \"marked\"\n").unwrap();
        assert_eq!((toml.width, toml.name.as_str()), (720, "marked"));
        let json = Profile::from_json_str("\u{feff}{\"width\": 720}").unwrap();
        assert_eq!(json.width, 720);
        assert_eq!(json, Profile::from_json_str("{\"width\": 720}").unwrap());
        // Only at the very start: elsewhere it is a character like any other.
        assert!(Profile::from_json_str("{\u{feff}\"width\": 720}").is_err());
        // The line number of a syntax error does not move.
        let syntax = Profile::from_toml_str("\u{feff}height = 4\nwidth = = 3").unwrap_err();
        assert!(
            syntax.to_string().contains("TOML syntax, line 2"),
            "{syntax}"
        );
    }
}
