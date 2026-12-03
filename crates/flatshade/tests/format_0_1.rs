//! Format 0.1 is the 0.0 format plus gradient fills, `emit`, `soft` and a per-object outline.
//! flatshade draws a 0.1 scene with documented degrade rules: the look keys that need a GPU are
//! ignored and a gradient becomes its mean colour. These tests pin that, and that 0.0 scenes keep
//! their bytes.
#![cfg(all(feature = "text", feature = "bundled-fonts"))]

mod common;
use common::*;
use flatshade::{check, render_frame, CheckOptions, RenderOptions};
use serde_json::{json, Value};

const FIXTURE: &str = "v0_1/gradients.json";

fn hashes_of(text: &str, times: &[f64]) -> Vec<String> {
    let scene = parse(text);
    let opts = RenderOptions::default();
    times
        .iter()
        .map(|&t| sha(&render_frame(&scene, t, &opts)))
        .collect()
}

fn doc(name: &str) -> Value {
    serde_json::from_str(&fixture_text(name)).unwrap()
}

#[test]
fn the_gradient_fixture_validates_renders_and_passes_check() {
    let scene = fixture(FIXTURE);
    assert_eq!(scene.frame_count(), 60);
    assert_eq!(
        scene.object_ids(),
        ["sky", "sun", "ground", "block", "push", "post", "term"]
    );
    for t in [0.0, 0.7, 1.9] {
        let frame = render_frame(&scene, t, &RenderOptions::default());
        assert!(frame.pixels_of("sky").unwrap() > 0, "sky at {t}");
        assert!(frame.pixels_of("block").unwrap() > 0, "block at {t}");
    }
    let report = check(&scene, &CheckOptions::default());
    assert_eq!(report.errors(), 0, "{:#?}", report.findings);
}

#[test]
fn a_0_1_scene_that_uses_no_new_key_renders_like_the_0_0_scene() {
    let old = fixture_text("small.json");
    let new = old.replacen("flatshade/0.0", "flatshade/0.1", 1);
    assert_ne!(old, new);
    let times = [0.0, 0.3, 0.7, 1.0, 1.5, 1.95];
    assert_eq!(hashes_of(&old, &times), hashes_of(&new, &times));
}

/// The colour a renderer without gradients draws for a gradient: the average over offsets 0 to 1
/// of the ramp, which is flat before the first stop and after the last.
fn mean_hex(paint: &Value) -> String {
    let stops: Vec<(f64, [f64; 3])> = paint["stops"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            let hex = s[1].as_str().unwrap();
            let c = |i: usize| u8::from_str_radix(&hex[1 + 2 * i..3 + 2 * i], 16).unwrap() as f64;
            (s[0].as_f64().unwrap(), [c(0), c(1), c(2)])
        })
        .collect();
    let mut sum = [0.0; 3];
    let mut add = |w: f64, c: [f64; 3]| (0..3).for_each(|k| sum[k] += w * c[k]);
    add(stops[0].0, stops[0].1);
    let last = stops[stops.len() - 1];
    add(1.0 - last.0, last.1);
    for pair in stops.windows(2) {
        let w = (pair[1].0 - pair[0].0) / 2.0;
        add(w, pair[0].1);
        add(w, pair[1].1);
    }
    let q = |v: f64| v.round().clamp(0.0, 255.0) as u8;
    format!("#{:02x}{:02x}{:02x}", q(sum[0]), q(sum[1]), q(sum[2]))
}

#[test]
fn a_gradient_is_drawn_as_its_mean_colour_and_the_other_new_keys_are_ignored() {
    let mut new = doc(FIXTURE);
    // gradient tweens are covered by the geometry tests; here the fills stand still
    new["timeline"]
        .as_array_mut()
        .unwrap()
        .retain(|e| !e["to"].is_object() || e["do"] == "camera-move");
    let mut old = new.clone();
    old["format"] = json!("flatshade/0.0");
    for o in old["objects"].as_array_mut().unwrap() {
        let o = o.as_object_mut().unwrap();
        for key in ["emit", "soft"] {
            o.remove(key);
        }
        if o.get("outline").is_some_and(Value::is_object) {
            o.insert("outline".into(), json!(true));
        }
        if o.get("fill").is_some_and(Value::is_object) {
            let mean = mean_hex(&o["fill"]);
            o.insert("fill".into(), json!(mean));
        }
    }
    let times = [0.0, 0.4, 0.9, 1.3, 1.95];
    assert_eq!(
        hashes_of(&new.to_string(), &times),
        hashes_of(&old.to_string(), &times)
    );
}

#[test]
fn a_gradient_tween_between_equal_gradients_is_a_pure_function_of_time() {
    let scene = fixture(FIXTURE);
    let opts = RenderOptions::default();
    let at = |t: f64| sha(&render_frame(&scene, t, &opts));
    // later first, earlier second, earlier again: no history
    let late = at(1.2);
    let early = at(0.6);
    assert_ne!(late, early, "the sky changes during the tween");
    assert_eq!(at(0.6), early);
    assert_eq!(at(1.2), late);
}

#[test]
fn the_format_check_names_both_versions() {
    let text = fixture_text("invalid/wrong-format.json");
    let diags = flatshade::Scene::from_json(&text, &flatshade::FontSet::bundled()).unwrap_err();
    assert_eq!(diags.len(), 1);
    assert!(
        diags[0].expected.contains("flatshade/0.0") && diags[0].expected.contains("flatshade/0.1"),
        "{}",
        diags[0]
    );
}
