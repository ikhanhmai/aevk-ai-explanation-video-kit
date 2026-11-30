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
