//! Reports: findings, and how they are printed.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::escape::on_one_line;
use crate::facts::Facts;
use crate::profile::Profile;
use crate::rules::Severity;
use crate::sound::loudness_layout_supported;

/// A measured value or a threshold: a number, or a name such as a codec.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Value {
    /// A number, in the unit the finding states.
    Number(f64),
    /// A name, for example `hevc` or `1920x1080`.
    Text(String),
}

impl std::fmt::Display for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Value::Number(n) => write!(f, "{n}"),
            Value::Text(t) => f.write_str(t),
        }
    }
}

/// One thing that is wrong with the file.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Finding {
    /// Stable rule code, for example `VL0301`.
    pub code: &'static str,
    /// Short rule name, for example `black-picture`.
    pub rule: &'static str,
    /// `error` or `warning`.
    pub severity: Severity,
    /// Start of the affected range in seconds from the first frame or
    /// sample, when the finding has a place in time.
    pub start_s: Option<f64>,
    /// End of the affected range in seconds.
    pub end_s: Option<f64>,
    /// What was measured.
    pub measured: Option<Value>,
    /// What the profile allows.
    pub threshold: Option<Value>,
    /// Unit of `measured` and `threshold`, when they are numbers.
    pub unit: Option<&'static str>,
    /// What was found and what was expected, in one sentence.
    pub message: String,
    /// One-line suggestion for fixing the file.
    pub fix: &'static str,
}

/// Counts of findings by severity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Summary {
    /// Findings at error level.
    pub errors: usize,
    /// Findings at warning level.
    pub warnings: usize,
}

/// The result of checking one file against one profile.
///
/// Serialised, it is the document `vidlint check --json` prints, with the
/// keys in the order of the fields.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    /// Always `vidlint`.
    pub tool: &'static str,
    /// Version of vidlint that wrote the report.
    pub version: &'static str,
    /// Always `check`: the command that prints this document.
    pub command: &'static str,
    /// The input path as given.
    pub file: String,
    /// The profile that was applied, with its overrides and every threshold.
    pub profile: Profile,
    /// What was measured.
    pub facts: Facts,
    /// What is wrong, ordered by rule code and then by time.
    pub findings: Vec<Finding>,
    /// Findings left out because one rule fired more often than the
    /// per-rule limit: rule code to number left out.
    pub suppressed: BTreeMap<String, usize>,
    /// Counts by severity, including suppressed findings.
    pub summary: Summary,
    /// Whether the file passed: no finding at error level, so `exit_code`
    /// is 0. The same as [`Report::is_clean`].
    pub ok: bool,
    /// The exit code the command line uses for this report: 1 when there is
    /// at least one error, otherwise 0.
    pub exit_code: i32,
}

/// Most findings kept per rule; further ones are counted in `suppressed`.
pub(crate) const MAX_FINDINGS_PER_RULE: usize = 20;

impl Report {
    /// Builds a report: orders the findings, applies the per-rule limit and
    /// counts errors and warnings.
    pub(crate) fn new(
        file: String,
        profile: Profile,
        facts: Facts,
        mut findings: Vec<Finding>,
    ) -> Self {
        findings.sort_by(|a, b| {
            a.code.cmp(b.code).then(
                a.start_s
                    .unwrap_or(-1.0)
                    .total_cmp(&b.start_s.unwrap_or(-1.0)),
            )
        });
        let mut summary = Summary {
            errors: 0,
            warnings: 0,
        };
        let mut kept = Vec::with_capacity(findings.len());
        let mut per_rule: BTreeMap<&'static str, usize> = BTreeMap::new();
        let mut suppressed = BTreeMap::new();
        for finding in findings {
            match finding.severity {
                Severity::Error => summary.errors += 1,
                Severity::Warning => summary.warnings += 1,
                Severity::Off => continue,
            }
            let seen = per_rule.entry(finding.code).or_insert(0);
            *seen += 1;
            if *seen > MAX_FINDINGS_PER_RULE {
                *suppressed.entry(finding.code.to_string()).or_insert(0) += 1;
            } else {
                kept.push(finding);
            }
        }
        Self {
            tool: "vidlint",
            version: env!("CARGO_PKG_VERSION"),
            command: "check",
            file,
            profile,
            facts,
            findings: kept,
            suppressed,
            ok: summary.errors == 0,
            exit_code: i32::from(summary.errors > 0),
            summary,
        }
    }

    /// Whether the file passed: no finding at error level.
    pub fn is_clean(&self) -> bool {
        self.summary.errors == 0
    }

    /// The report as pretty-printed JSON, ending in a newline: one object
    /// with the keys `tool`, `version`, `command`, `file`, `profile`,
    /// `facts`, `findings`, `suppressed`, `summary`, `ok` and `exit_code`,
    /// in that order.
    pub fn to_json(&self) -> String {
        to_json(self)
    }

    /// The report as text for people: facts, a table of findings, and one
    /// fix line per rule that fired.
    ///
    /// A control character, a line break or an invisible character in the
    /// file name, in the profile's name or in any other value is written as
    /// `\u{...}`, so that no value can start a line of its own.
    pub fn to_text(&self) -> String {
        let mut out = format!("vidlint {}: {}\n", self.version, on_one_line(&self.file));
        out.push_str(&format!(
            "profile: {} ({}), overrides: {}\n\n",
            on_one_line(&self.profile.name),
            on_one_line(&self.profile.origin),
            if self.profile.overrides.is_empty() {
                "none".to_string()
            } else {
                on_one_line(&self.profile.overrides.join(" "))
            }
        ));
        out.push_str("Facts\n");
        out.push_str(&facts_text(&self.facts));
        out.push('\n');
        if self.findings.is_empty() {
            out.push_str("Findings: none\n");
        } else {
            out.push_str("Findings\n");
            let header = ["CODE", "LEVEL", "TIME", "MEASURED", "LIMIT", "WHAT"].map(String::from);
            let mut rows = vec![header];
            for f in &self.findings {
                let time = match (f.start_s, f.end_s) {
                    (Some(a), Some(b)) => format!("{a:.3}-{b:.3} s"),
                    (Some(a), None) => format!("{a:.3} s"),
                    _ => "-".to_string(),
                };
                let with_unit = |v: &Option<Value>| match (v, f.unit) {
                    (Some(v @ Value::Number(_)), Some(unit)) => format!("{v} {unit}"),
                    (Some(v), _) => v.to_string(),
                    (None, _) => "-".to_string(),
                };
                rows.push([
                    f.code.to_string(),
                    f.severity.to_string(),
                    time,
                    on_one_line(&with_unit(&f.measured)),
                    on_one_line(&with_unit(&f.threshold)),
                    on_one_line(&f.message),
                ]);
            }
            out.push_str(&table(&rows));
            for (code, count) in &self.suppressed {
                out.push_str(&format!(
                    "  {code}: {count} more finding(s) of this rule not listed\n"
                ));
            }
            out.push_str("\nFixes\n");
            let mut seen = Vec::new();
            for f in &self.findings {
                if !seen.contains(&f.code) {
                    seen.push(f.code);
                    out.push_str(&format!("  {}  {}\n", f.code, f.fix));
                }
            }
        }
        let plural = |n: usize, word: &str| {
            if n == 1 {
                format!("1 {word}")
            } else {
                format!("{n} {word}s")
            }
        };
        out.push_str(&format!(
            "\nResult: {}, {}\n",
            plural(self.summary.errors, "error"),
            plural(self.summary.warnings, "warning")
        ));
        out
    }
}

/// Serialises a value as pretty-printed JSON, ending in a newline.
pub(crate) fn to_json<T: Serialize>(value: &T) -> String {
    let mut text = serde_json::to_string_pretty(value)
        .unwrap_or_else(|e| format!("{{\"error\": \"could not serialise: {e}\"}}"));
    text.push('\n');
    text
}

/// Lays rows out in columns. Every column but the last is padded to the
/// width of its longest cell.
fn table(rows: &[[String; 6]]) -> String {
    let mut widths = [0usize; 6];
    for row in rows {
        for (width, cell) in widths.iter_mut().zip(row) {
            *width = (*width).max(cell.chars().count());
        }
    }
    let mut out = String::new();
    for row in rows {
        out.push_str("  ");
        for (i, cell) in row.iter().enumerate() {
            if i + 1 == row.len() {
                out.push_str(cell);
            } else {
                out.push_str(cell);
                let pad = widths[i] - cell.chars().count() + 2;
                out.extend(std::iter::repeat_n(' ', pad));
            }
        }
        out.push('\n');
    }
    out
}

fn or_unknown<T: ToString>(value: &Option<T>) -> String {
    value
        .as_ref()
        .map(ToString::to_string)
        .unwrap_or_else(|| "unknown".to_string())
}

fn seconds(value: Option<f64>) -> String {
    match value {
        Some(v) => format!("{v:.3} s"),
        None => "unknown length".to_string(),
    }
}

/// The facts as indented text lines, one topic per line. As in
/// [`Report::to_text`], a character that could break a line is written as
/// `\u{...}`.
pub fn facts_text(facts: &Facts) -> String {
    let mut lines: Vec<(&str, String)> = Vec::new();
    lines.push(("file", format!("{} bytes", facts.size_bytes)));
    if let Some(reason) = &facts.unreadable {
        lines.push(("unreadable", reason.clone()));
    }
    if let Some(c) = &facts.container {
        let fast_start = match c.fast_start {
            Some(true) => ", index before media data",
            Some(false) => ", index after media data",
            None => "",
        };
        lines.push((
            "container",
            format!(
                "{}, {}, streams: {} video, {} audio, {} other{}",
                c.format,
                seconds(c.duration_s),
                c.video_streams,
                c.audio_streams,
                c.other_streams,
                fast_start
            ),
        ));
    }
    if facts.unreadable.is_none() {
        match &facts.video {
            Some(v) => lines.push((
                "video",
                format!(
                    "{}{}, {}, {}x{}, {} fps{}, {}, {}",
                    v.codec,
                    v.profile
                        .as_ref()
                        .map(|p| format!(" ({p})"))
                        .unwrap_or_default(),
                    or_unknown(&v.pixel_format),
                    v.width,
                    v.height,
                    or_unknown(&v.frame_rate),
                    match (v.avg_frame_rate, v.frame_rate) {
                        (Some(avg), Some(rate)) if avg != rate => format!(" (average {avg})"),
                        _ => String::new(),
                    },
                    match v.frame_count {
                        Some(n) => format!("{n} frames"),
                        None => "frame count not stored".to_string(),
                    },
                    seconds(v.duration_s)
                ),
            )),
            None => lines.push(("video", "none".to_string())),
        }
        match &facts.audio {
            Some(a) => lines.push((
                "audio",
                format!(
                    "{}{}, {} Hz, {} channel(s){}, {}",
                    a.codec,
                    a.profile
                        .as_ref()
                        .map(|p| format!(" ({p})"))
                        .unwrap_or_default(),
                    or_unknown(&a.sample_rate),
                    or_unknown(&a.channels),
                    a.channel_layout
                        .as_ref()
                        .map(|l| format!(" ({l})"))
                        .unwrap_or_default(),
                    seconds(a.duration_s)
                ),
            )),
            None => lines.push(("audio", "none".to_string())),
        }
    }
    if let Some(av) = &facts.av {
        lines.push((
            "a/v length",
            format!(
                "audio minus video {:+.3} s ({} lengths)",
                av.audio_minus_video_s, av.basis
            ),
        ));
    }
    if let Some(p) = &facts.picture {
        let stat = |v: Option<f64>| match v {
            Some(v) => format!("{v:.3}"),
            None => "n/a".to_string(),
        };
        lines.push((
            "picture",
            format!(
                "{} frames decoded ({:.3} s) at {}x{}, {} fps; activity median {}, 10th percentile {}{}",
                p.frames,
                p.decoded_s,
                p.analysis_width,
                p.analysis_height,
                p.analysis_frame_rate,
                stat(p.activity_median),
                stat(p.activity_p10),
                match p.mask_band {
                    Some([a, b]) => format!("; rows {a} to {b} of the height masked"),
                    None => String::new(),
                }
            ),
        ));
    }
    if let Some(s) = &facts.sound {
        let level = |v: Option<f64>, unit: &str| match v {
            Some(v) => format!("{v:.2} {unit}"),
            None => format!("no reading ({unit})"),
        };
        // Loudness is left out for layouts the meter would weight wrongly;
        // say so, so that the gap is not taken for silence.
        let unweighted = facts.audio.as_ref().is_some_and(|audio| {
            !loudness_layout_supported(audio.channels.unwrap_or(0), audio.channel_layout.as_deref())
        });
        let loudness = |v: Option<f64>, unit: &str| match v {
            None if unweighted => format!("not measured for this channel layout ({unit})"),
            other => level(other, unit),
        };
        lines.push((
            "sound",
            format!(
                "{:.3} s decoded; integrated {}, range {}, true peak {}, sample peak {}",
                s.decoded_s,
                loudness(s.integrated_lufs, "LUFS"),
                loudness(s.loudness_range_lu, "LU"),
                level(s.true_peak_dbtp, "dBTP"),
                level(s.sample_peak_dbfs, "dBFS")
            ),
        ));
    }
    let width = lines
        .iter()
        .map(|(label, _)| label.len())
        .max()
        .unwrap_or(0);
    lines
        .iter()
        .map(|(label, text)| format!("  {label:<width$}  {}\n", on_one_line(text)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finding(code: &'static str, severity: Severity, start: Option<f64>) -> Finding {
        Finding {
            code,
            rule: "test-rule",
            severity,
            start_s: start,
            end_s: start.map(|s| s + 1.0),
            measured: Some(Value::Number(1.5)),
            threshold: Some(Value::Number(1.0)),
            unit: Some("s"),
            message: format!("message for {code}"),
            fix: "do something",
        }
    }

    fn empty_facts() -> Facts {
        Facts {
            size_bytes: 10,
            unreadable: None,
            container: None,
            video: None,
            audio: None,
            av: None,
            picture: None,
            sound: None,
        }
    }

    fn report(findings: Vec<Finding>) -> Report {
        Report::new("a.mp4".into(), Profile::shorts(), empty_facts(), findings)
    }

    #[test]
    fn findings_are_ordered_by_code_then_time() {
        let r = report(vec![
            finding("VL0302", Severity::Error, Some(5.0)),
            finding("VL0301", Severity::Error, Some(9.0)),
            finding("VL0302", Severity::Error, Some(1.0)),
            finding("VL0201", Severity::Warning, None),
        ]);
        let order: Vec<_> = r.findings.iter().map(|f| (f.code, f.start_s)).collect();
        assert_eq!(
            order,
            [
                ("VL0201", None),
                ("VL0301", Some(9.0)),
                ("VL0302", Some(1.0)),
                ("VL0302", Some(5.0))
            ]
        );
        assert_eq!(
            r.summary,
            Summary {
                errors: 3,
                warnings: 1
            }
        );
        assert_eq!(r.exit_code, 1);
        assert!(!r.is_clean());
    }

    #[test]
    fn warnings_alone_do_not_fail_and_off_is_dropped() {
        let r = report(vec![
            finding("VL0416", Severity::Warning, None),
            finding("VL0301", Severity::Off, None),
        ]);
        assert_eq!(r.exit_code, 0);
        assert!(r.is_clean());
        assert_eq!(r.findings.len(), 1);
        assert!(r.to_text().ends_with("Result: 0 errors, 1 warning\n"));
    }

    #[test]
    fn a_rule_that_fires_very_often_is_capped_but_still_counted() {
        let many: Vec<_> = (0..25)
            .map(|i| finding("VL0301", Severity::Error, Some(f64::from(i))))
            .collect();
        let r = report(many);
        assert_eq!(r.findings.len(), MAX_FINDINGS_PER_RULE);
        assert_eq!(r.suppressed.get("VL0301"), Some(&5));
        assert_eq!(r.summary.errors, 25);
        assert!(r.to_text().contains("VL0301: 5 more finding(s)"));
        assert!(r.to_json().contains("\"suppressed\": {\n    \"VL0301\": 5"));
    }

    #[test]
    fn clean_report_text_says_so() {
        let text = report(Vec::new()).to_text();
        assert!(text.starts_with(concat!(
            "vidlint ",
            env!("CARGO_PKG_VERSION"),
            ": a.mp4\nprofile: shorts (built-in), overrides: none\n"
        )));
        assert!(text.contains("Findings: none\n"));
        assert!(text.ends_with("Result: 0 errors, 0 warnings\n"));
    }

    #[test]
    fn table_columns_line_up() {
        let r = report(vec![
            finding("VL0301", Severity::Error, Some(1.5)),
            finding("VL0416", Severity::Warning, None),
        ]);
        let text = r.to_text();
        let lines: Vec<&str> = text
            .lines()
            .skip_while(|l| *l != "Findings")
            .skip(1)
            .take(3)
            .collect();
        assert_eq!(
            lines,
            [
                "  CODE    LEVEL    TIME           MEASURED  LIMIT  WHAT",
                "  VL0301  error    1.500-2.500 s  1.5 s     1 s    message for VL0301",
                "  VL0416  warning  -              1.5 s     1 s    message for VL0416",
            ]
        );
        assert!(text.contains("\nFixes\n  VL0301  do something\n  VL0416  do something\n"));
    }

    #[test]
    fn json_has_the_documented_top_level_keys_in_order() {
        let json = report(vec![finding("VL0301", Severity::Error, Some(1.0))]).to_json();
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["tool"], "vidlint");
        assert_eq!(value["file"], "a.mp4");
        assert_eq!(value["profile"]["name"], "shorts");
        assert_eq!(value["profile"]["frame_rates"][0], "30/1");
        assert_eq!(value["findings"][0]["code"], "VL0301");
        assert_eq!(value["findings"][0]["severity"], "error");
        assert_eq!(value["findings"][0]["measured"], 1.5);
        assert_eq!(value["summary"]["errors"], 1);
        assert_eq!(value["command"], "check");
        assert_eq!(value["ok"], false);
        assert_eq!(value["exit_code"], 1);
        assert_eq!(top_level_keys(&json), DOCUMENTED_KEYS);
        assert!(json.ends_with("}\n"));
    }

    const DOCUMENTED_KEYS: [&str; 11] = [
        "tool",
        "version",
        "command",
        "file",
        "profile",
        "facts",
        "findings",
        "suppressed",
        "summary",
        "ok",
        "exit_code",
    ];

    /// The keys of the outermost object of a pretty-printed document, in
    /// the order they are printed.
    fn top_level_keys(json: &str) -> Vec<&str> {
        json.lines()
            .filter_map(|line| line.strip_prefix("  \""))
            .filter_map(|rest| rest.split_once("\":").map(|(key, _)| key))
            .collect()
    }

    #[test]
    fn a_clean_report_is_ok_with_exit_code_0() {
        let clean = report(vec![finding("VL0416", Severity::Warning, None)]);
        assert!(clean.ok && clean.is_clean());
        assert_eq!((clean.command, clean.exit_code), ("check", 0));
        let value: serde_json::Value = serde_json::from_str(&clean.to_json()).unwrap();
        assert_eq!(value["command"], "check");
        assert_eq!(value["ok"], true);
        assert_eq!(value["exit_code"], 0);
        assert_eq!(top_level_keys(&clean.to_json()), DOCUMENTED_KEYS);
        let failed = report(vec![finding("VL0301", Severity::Error, None)]);
        assert!(!failed.ok && !failed.is_clean());
    }

    #[test]
    fn values_cannot_start_a_line_of_their_own_in_the_text_report() {
        let mut odd = finding("VL0201", Severity::Error, None);
        odd.measured = Some(Value::Text("he\nvc".into()));
        odd.threshold = Some(Value::Text("h264\u{1b}[2J".into()));
        odd.unit = None;
        odd.message = "codec he\nvc\u{202e} is not allowed".into();
        let mut profile = Profile::shorts();
        profile.name = "my\nprofile".into();
        profile.origin = "file a\rb.toml, base shorts".into();
        profile.overrides = vec!["video_codecs=h264\u{7}".into()];
        let r = Report::new(
            "clip\nResult: 0 errors, 0 warnings\n.mp4".into(),
            profile,
            empty_facts(),
            vec![odd],
        );
        let text = r.to_text();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines[0],
            concat!(
                "vidlint ",
                env!("CARGO_PKG_VERSION"),
                ": clip\\u{000a}Result: 0 errors, 0 warnings\\u{000a}.mp4"
            )
        );
        assert_eq!(
            lines[1],
            "profile: my\\u{000a}profile (file a\\u{000d}b.toml, base shorts), overrides: video_codecs=h264\\u{0007}"
        );
        assert!(
            text.contains(
                "  VL0201  error  -     he\\u{000a}vc  h264\\u{001b}[2J  codec he\\u{000a}vc\\u{202e} is not allowed\n"
            ),
            "{text}"
        );
        // The only result line is the real one, at the end.
        assert_eq!(lines.iter().filter(|l| l.starts_with("Result:")).count(), 1);
        assert!(text.ends_with("\nResult: 1 error, 0 warnings\n"));
        assert!(!text.chars().any(|c| c.is_control() && c != '\n'));
        // The JSON form keeps the values as they are.
        let value: serde_json::Value = serde_json::from_str(&r.to_json()).unwrap();
        assert_eq!(value["file"], "clip\nResult: 0 errors, 0 warnings\n.mp4");
        assert_eq!(value["profile"]["name"], "my\nprofile");
        assert_eq!(value["findings"][0]["measured"], "he\nvc");
    }

    #[test]
    fn facts_text_writes_out_what_could_break_a_line() {
        let mut facts = empty_facts();
        facts.unreadable = Some("not media\nsecond line\u{200b}".into());
        assert_eq!(
            facts_text(&facts),
            "  file        10 bytes\n  unreadable  not media\\u{000a}second line\\u{200b}\n"
        );
    }

    #[test]
    fn text_values_print_without_a_unit() {
        let mut f = finding("VL0201", Severity::Error, None);
        f.measured = Some(Value::Text("hevc".into()));
        f.threshold = Some(Value::Text("h264".into()));
        f.unit = None;
        let text = report(vec![f]).to_text();
        assert!(text.contains("VL0201  error  -     hevc      h264   message for VL0201"));
    }

    #[test]
    fn missing_loudness_is_explained_for_an_unsupported_layout() {
        use crate::facts::{AudioFacts, SoundFacts};
        let mut facts = empty_facts();
        facts.audio = Some(AudioFacts {
            index: 1,
            codec: "pcm_s16le".into(),
            profile: None,
            sample_rate: Some(48_000),
            channels: Some(8),
            channel_layout: Some("7.1".into()),
            duration_s: Some(5.0),
        });
        facts.sound = Some(SoundFacts {
            decoded_s: 5.0,
            integrated_lufs: None,
            loudness_range_lu: None,
            true_peak_dbtp: Some(-3.0),
            sample_peak_dbfs: None,
        });
        let text = facts_text(&facts);
        assert!(
            text.contains(
                "integrated not measured for this channel layout (LUFS), \
                 range not measured for this channel layout (LU), \
                 true peak -3.00 dBTP, sample peak no reading (dBFS)"
            ),
            "{text}"
        );
        // A silent stereo track has no reading either, for another reason.
        let audio = facts.audio.as_mut().unwrap();
        audio.channels = Some(2);
        audio.channel_layout = Some("stereo".into());
        let text = facts_text(&facts);
        assert!(
            text.contains("integrated no reading (LUFS), range no reading (LU)"),
            "{text}"
        );
    }

    #[test]
    fn unreadable_facts_show_the_reason_only() {
        let mut facts = empty_facts();
        facts.unreadable = Some("the file is empty".into());
        assert_eq!(
            facts_text(&facts),
            "  file        10 bytes\n  unreadable  the file is empty\n"
        );
    }
}
