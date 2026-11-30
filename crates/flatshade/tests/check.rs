//! The layout check: planted faults are found, clean scenes pass, and the sweep, margin and
//! persistence options do what they say.
#![cfg(all(feature = "text", feature = "bundled-fonts"))]

mod common;
use common::*;
use flatshade::{check, CheckOptions, CheckReport, Rule, Severity};

/// (code, entity, other party) of every finding, in report order.
fn summary(report: &CheckReport) -> Vec<(&'static str, String, String)> {
    report
        .findings
        .iter()
        .map(|f| {
            (
                f.rule.code(),
                f.entity.clone(),
                f.other.clone().unwrap_or_default(),
            )
        })
        .collect()
}

fn s(code: &'static str, entity: &str, other: &str) -> (&'static str, String, String) {
    (code, entity.to_string(), other.to_string())
}

#[test]
fn planted_faults_are_all_found_and_nothing_else_is() {
    let scene = fixture("faults.json");
    let report = check(&scene, &CheckOptions::default());
    assert_eq!(
        summary(&report),
        [
            // errors
            s("FS0501", "lost", ""),        // a box sealed inside the tower
            s("FS0501", "never_drawn", ""), // an arrow whose grow stays 0
            s("FS0501", "unpopped", ""),    // a label whose scale stays 0
            s("FS0502", "buried", ""),      // an arrow three quarters inside the tower
            s("FS0503", "stray", ""),       // an arrow that runs off the right edge
            s("FS0504", "at_the_edge", ""), // a label inside the frame margin
            s("FS0505", "on_captions", "caption area"), // a label where the captions go
            s("FS0505", "twin_a", "twin_b"), // two labels on top of each other
            // warnings
            s("FS0506", "lost", ""),
            s("FS0507", "tag", "good"), // a label over an arrow
        ]
    );
    assert_eq!((report.errors(), report.warnings()), (8, 2));
    assert_eq!(report.samples, 20);
    assert_eq!(report.size, (200, 300));
    assert_eq!(report.margin, 4.0);

    let of = |entity: &str, rule: Rule| {
        report
            .findings
            .iter()
            .find(|f| f.entity == entity && f.rule == rule)
            .unwrap()
    };
    // every planted fault lasts the whole scene
    for f in &report.findings {
        assert_eq!((f.from, f.samples), (0.0, 20), "{f:?}");
        assert!((f.to - 1.9).abs() < 1e-9, "{f:?}");
    }
    assert!(
        of("buried", Rule::Hidden).detail.starts_with("73% hidden"),
        "{}",
        of("buried", Rule::Hidden).detail
    );
    assert!(of("never_drawn", Rule::NeverVisible)
        .detail
        .starts_with("never drawn"));
    assert!(of("lost", Rule::NeverVisible)
        .detail
        .starts_with("drawn in 20 of 20 samples"));
    assert_eq!(Rule::Hidden.severity(), Severity::Error);
    assert_eq!(Rule::TextOverArrow.severity(), Severity::Warning);

    // the well-placed arrow, the ground and the tower are not complained about
    let entity = |id: &str| report.entities.iter().find(|e| e.id == id).unwrap();
    for id in ["good", "ground", "tower"] {
        assert!(
            entity(id).samples_visible == 20 && entity(id).max_pixels > 100,
            "{id}"
        );
        assert!(
            !report
                .findings
                .iter()
                .any(|f| f.entity == id && f.rule.severity() == Severity::Error),
            "{id}"
        );
    }
    assert_eq!(entity("never_drawn").samples_drawn, 0);
    assert_eq!(
        (entity("lost").samples_drawn, entity("lost").samples_visible),
        (20, 0)
    );
}

#[test]
fn a_clean_scene_passes() {
    let report = check(&fixture("small.json"), &CheckOptions::default());
    assert_eq!(summary(&report), []);
    assert_eq!(report.samples, 20);
    assert!(report.entities.iter().all(|e| e.samples_visible > 0));
}

#[test]
fn the_example_scene_has_no_errors() {
    let scene = example_scene();
    let report = check(
        &scene,
        &CheckOptions {
            size: Some((270, 480)),
            ..CheckOptions::default()
        },
    );
    assert_eq!(report.errors(), 0, "{:#?}", report.findings);
    assert_eq!(report.samples, 60);
    // every object, the label and the captions are seen at some point
    assert_eq!(report.entities.len(), scene.object_ids().len() + 1);
    assert!(
        report.entities.iter().all(|e| e.samples_visible > 0),
        "{:#?}",
        report.entities
    );
}

#[test]
fn a_frame_margin_of_zero_switches_the_margin_rule_off() {
    let scene = fixture("faults.json");
    let without = check(
        &scene,
        &CheckOptions {
            margin: Some(0.0),
            ..CheckOptions::default()
        },
    );
    assert!(!without.findings.iter().any(|f| f.rule == Rule::Margin));
    assert!(
        without.findings.iter().any(|f| f.rule == Rule::OffFrame),
        "off-frame does not depend on the margin"
    );
    // a wide margin also catches the two labels near the top
    let wide = check(
        &scene,
        &CheckOptions {
            margin: Some(20.0),
            ..CheckOptions::default()
        },
    );
    let in_margin: Vec<&str> = wide
        .findings
        .iter()
        .filter(|f| f.rule == Rule::Margin)
        .map(|f| f.entity.as_str())
        .collect();
    assert_eq!(in_margin, ["at_the_edge", "twin_a"]);
}

/// A scene in which a plate slides in front of an arrow at 0.96 s and away again at 1.04 s.
fn blink() -> String {
    fixture_text("small.json")
        .replace(
            r#"{ "id": "term","#,
            r##"{ "id": "plate", "type": "polygon", "z": 1, "fill": "#9c6b3c",
                 "profile": [[8, 0], [11, 0], [11, 8], [8, 8]] },
               { "id": "term","##,
        )
        .replace(
            r#"{ "do": "pop-label","#,
            r#"{ "do": "morph-profile", "target": "plate", "to": [[1.5, 0], [4.5, 0], [4.5, 8], [1.5, 8]], "at": 0.92, "dur": 0.04 },
               { "do": "morph-profile", "target": "plate", "to": [[8, 0], [11, 0], [11, 8], [8, 8]], "at": 1.04, "dur": 0.04 },
               { "do": "pop-label","#,
        )
}

#[test]
fn a_fault_must_persist_to_count() {
    let scene = parse(&blink());
    // at the default step of 0.1 s the arrow is covered in exactly one sample, t = 1.0
    let strict = check(
        &scene,
        &CheckOptions {
            persist: 1,
            ..CheckOptions::default()
        },
    );
    let hidden: Vec<_> = strict
        .findings
        .iter()
        .filter(|f| f.rule == Rule::Hidden)
        .collect();
    assert_eq!(hidden.len(), 1, "{:#?}", strict.findings);
    assert_eq!((hidden[0].entity.as_str(), hidden[0].samples), ("push", 1));
    assert!((hidden[0].from - 1.0).abs() < 1e-9 && (hidden[0].to - 1.0).abs() < 1e-9);
    // one sample is below the default persistence of two
    let default = check(&scene, &CheckOptions::default());
    assert_eq!(default.persist, 2);
    assert!(
        !default.findings.iter().any(|f| f.rule == Rule::Hidden),
        "{:#?}",
        default.findings
    );
    // a finer sweep sees the same fault in several consecutive samples
    let fine = check(
        &scene,
        &CheckOptions {
            step: 0.02,
            ..CheckOptions::default()
        },
    );
    let hidden: Vec<_> = fine
        .findings
        .iter()
        .filter(|f| f.rule == Rule::Hidden)
        .collect();
    assert_eq!(hidden.len(), 1, "{:#?}", fine.findings);
    assert!(hidden[0].samples >= 4, "{:?}", hidden[0]);
    assert!(hidden[0].from > 0.9 && hidden[0].to < 1.1);
}

#[test]
fn the_sweep_covers_the_whole_timeline_at_the_given_step() {
    let scene = fixture("small.json"); // 2 seconds
    let samples = |step: f64| {
        check(
            &scene,
            &CheckOptions {
                step,
                ..CheckOptions::default()
            },
        )
        .samples
    };
    assert_eq!(samples(0.1), 20);
    assert_eq!(samples(0.25), 8);
    assert_eq!(samples(1.0), 2);
    assert_eq!(samples(5.0), 1);
    // options that make no sense fall back to something that terminates
    for step in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        let report = check(
            &scene,
            &CheckOptions {
                step,
                persist: 0,
                margin: Some(f64::NAN),
                ..CheckOptions::default()
            },
        );
        assert_eq!(
            (report.samples, report.step, report.persist, report.margin),
            (20, 0.1, 1, 2.0),
            "step {step}"
        );
    }
}

#[test]
fn the_report_is_deterministic_and_serialises() {
    let scene = fixture("faults.json");
    let (a, b) = (
        check(&scene, &CheckOptions::default()),
        check(&scene, &CheckOptions::default()),
    );
    assert_eq!(a, b);
    let json = a.to_json();
    assert_eq!(json["ok"], false);
    assert_eq!(json["errors"], 8);
    assert_eq!(json["warnings"], 2);
    assert_eq!(json["findings"][3]["code"], "FS0502");
    assert_eq!(json["findings"][3]["rule"], "hidden");
    assert_eq!(json["findings"][3]["severity"], "error");
    assert_eq!(json["findings"][3]["entity"], "buried");
    assert_eq!(json["findings"][6]["other"], "caption area");
    assert_eq!(json["entities"].as_array().unwrap().len(), 14);
    assert_eq!(json.to_string(), b.to_json().to_string());
}

/// The keys of a JSON object, sorted.
fn keys(v: &serde_json::Value) -> Vec<&str> {
    v.as_object().unwrap().keys().map(String::as_str).collect()
}

#[test]
fn the_report_document_has_snake_case_keys_and_rounded_numbers() {
    let report = check(&fixture("faults.json"), &CheckOptions::default());
    let json = report.to_json();
    assert_eq!(
        keys(&json),
        [
            "entities", "errors", "findings", "margin", "ok", "persist", "samples", "size", "step",
            "warnings"
        ]
    );
    for entity in json["entities"].as_array().unwrap() {
        assert_eq!(
            keys(entity),
            [
                "id",
                "kind",
                "max_pixels",
                "samples_drawn",
                "samples_visible"
            ]
        );
    }
    for finding in json["findings"].as_array().unwrap() {
        assert_eq!(
            keys(finding),
            [
                "code", "detail", "entity", "from", "other", "pointer", "rule", "samples",
                "severity", "to"
            ]
        );
        assert!(["error", "warning"].contains(&finding["severity"].as_str().unwrap()));
    }
    // the last sample is at 19 * 0.1 s, which is not exactly 1.9: the document says 1.9
    assert_ne!(report.findings[0].to, 1.9);
    assert_eq!(json["findings"][0]["to"].to_string(), "1.9");
    assert_eq!(json["step"].to_string(), "0.1");
    let text = json.to_string();
    assert!(
        !text.contains("0000000") && !text.contains("9999999"),
        "{text}"
    );
    // a step that is not a short decimal is rounded too
    let thirds = check(
        &fixture("faults.json"),
        &CheckOptions {
            step: 1.0 / 3.0,
            persist: 1,
            ..CheckOptions::default()
        },
    );
    let json = thirds.to_json();
    assert_eq!(json["step"].to_string(), "0.333333");
    assert_eq!(json["findings"][0]["to"].to_string(), "1.666667");
}

#[test]
fn a_finding_prints_as_the_line_of_the_check_command() {
    let report = check(&fixture("faults.json"), &CheckOptions::default());
    let lines: Vec<String> = report.findings.iter().map(|f| f.to_string()).collect();
    assert_eq!(
        lines[3],
        "error   FS0502 hidden          buried: 73% hidden (259 of 969 px visible) (0 s to 1.9 s, 20 samples)"
    );
    assert_eq!(
        lines[6],
        "error   FS0505 overlap         on_captions x caption area: overlaps by 46 x 13 px (0 s to 1.9 s, 20 samples)"
    );
    assert_eq!(
        lines[9],
        "warning FS0507 text-over-arrow tag x good: the text box covers 160 px of the arrow (0 s to 1.9 s, 20 samples)"
    );
    assert!(lines.iter().all(|l| !l.contains('\n')));
    // one sample is counted in the singular, and times carry no floating-point noise
    let finding = flatshade::Finding {
        rule: Rule::Margin,
        entity: "note".to_string(),
        other: None,
        pointer: None,
        from: 0.1 + 0.2,
        to: 0.1 + 0.2,
        samples: 1,
        detail: "reaches 2.0 px into the 4 px margin".to_string(),
    };
    assert_eq!(
        finding.to_string(),
        "error   FS0504 margin          note: reaches 2.0 px into the 4 px margin (0.3 s to 0.3 s, 1 sample)"
    );
}

/// `small.json` with its second caption chunk replaced.
fn with_chunk(chunk: &str) -> flatshade::Scene {
    let old = r#"{ "words": [{ "text": "lift", "start": 1.0 }], "end": 1.9 }"#;
    let text = fixture_text("small.json");
    assert!(text.contains(old));
    parse(&text.replace(old, chunk))
}

#[test]
fn a_caption_too_wide_for_the_frame_is_reported_however_briefly_it_is_shown() {
    // on screen from 1.01 s to 1.09 s: between the samples at 1.0 s and 1.1 s
    let blink = with_chunk(
        r#"{ "words": [{ "text": "pneumonoultramicroscopic", "start": 1.01 }], "end": 1.09 }"#,
    );
    let report = check(&blink, &CheckOptions::default());
    assert_eq!(summary(&report), [s("FS0503", "captions", "")]);
    let finding = &report.findings[0];
    assert_eq!(finding.pointer.as_deref(), Some("/captions/chunks/1"));
    assert_eq!((finding.from, finding.to, finding.samples), (1.01, 1.09, 0));
    assert_eq!(
        finding.to_string(),
        "error   FS0503 off-frame       captions: \"pneumonoultramicroscopic\" at /captions/chunks/1 reaches 39 px beyond the frame edge (1.01 s to 1.09 s, 0 samples)"
    );
    assert_eq!(
        report.to_json()["findings"][0]["pointer"],
        "/captions/chunks/1"
    );
    // the caption is never seen by the sweep, and still reported once, not twice
    let captions = report.entities.iter().find(|e| e.id == "captions").unwrap();
    assert_eq!(captions.kind, flatshade::EntityKind::Captions);

    // one sample falls into its time: below the persistence of two, and reported all the same
    let brief = with_chunk(
        r#"{ "words": [{ "text": "pneumonoultramicroscopic", "start": 1.01 }], "end": 1.19 }"#,
    );
    let report = check(&brief, &CheckOptions::default());
    assert_eq!(summary(&report), [s("FS0503", "captions", "")]);
    assert_eq!(report.findings[0].samples, 1);

    // shown for most of a second it is one finding, for the chunk, with the time it is on screen
    let long = with_chunk(
        r#"{ "words": [{ "text": "pneumono", "start": 1.0 }, { "text": "ultramicroscopic", "start": 1.2 }], "end": 2.5 }"#,
    );
    let report = check(&long, &CheckOptions::default());
    assert_eq!(summary(&report), [s("FS0503", "captions", "")]);
    let finding = &report.findings[0];
    assert!(
        finding
            .detail
            .starts_with("\"pneumono ultramicroscopic\" at /captions/chunks/1 reaches "),
        "{}",
        finding.detail
    );
    // the chunk ends after the scene does: its time on screen ends with the scene
    assert_eq!((finding.from, finding.to, finding.samples), (1.0, 2.0, 10));

    // the other chunk and the scene as it is are not complained about
    assert_eq!(
        summary(&check(&fixture("small.json"), &CheckOptions::default())),
        []
    );
}

#[test]
fn a_caption_inside_the_frame_margin_is_reported_per_chunk() {
    // this word is about 91 px wide in the 96 px frame: inside the frame, not inside a 5 px margin
    let scene =
        with_chunk(r#"{ "words": [{ "text": "hydraulicallyy", "start": 1.01 }], "end": 1.09 }"#);
    assert_eq!(summary(&check(&scene, &CheckOptions::default())), []);
    let report = check(
        &scene,
        &CheckOptions {
            margin: Some(5.0),
            ..CheckOptions::default()
        },
    );
    let captions: Vec<_> = report
        .findings
        .iter()
        .filter(|f| f.entity == "captions")
        .collect();
    assert_eq!(captions.len(), 1, "{:#?}", report.findings);
    assert_eq!(captions[0].rule, Rule::Margin);
    assert_eq!(captions[0].pointer.as_deref(), Some("/captions/chunks/1"));
    assert!(
        captions[0].detail.contains("into the 5 px margin"),
        "{}",
        captions[0].detail
    );
    // words that pop in larger than full size are measured at that size
    let popping = fixture_text("small.json").replace(
        r#""strokePx": 1, "y": 0.88"#,
        r#""strokePx": 1, "y": 0.88, "pop": { "from": 2.5, "dur": 0.2 }"#,
    );
    let report = check(&parse(&popping), &CheckOptions::default());
    assert_eq!(
        summary(&report),
        [s("FS0503", "captions", "")],
        "{:#?}",
        report.findings
    );
    assert_eq!(
        report.findings[0].pointer.as_deref(),
        Some("/captions/chunks/0")
    );
}

#[test]
fn checking_at_a_reduced_size_finds_the_same_faults() {
    let scene = fixture("faults.json");
    let full = check(&scene, &CheckOptions::default());
    let half = check(
        &scene,
        &CheckOptions {
            size: Some((100, 150)),
            ..CheckOptions::default()
        },
    );
    assert_eq!(half.size, (100, 150));
    assert_eq!(half.margin, 2.0);
    assert_eq!(summary(&half), summary(&full));
}
