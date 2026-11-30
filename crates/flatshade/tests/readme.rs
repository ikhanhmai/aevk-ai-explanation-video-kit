//! The README must stay true: its scene examples load and it lists every diagnostic code.
#![cfg(all(feature = "text", feature = "bundled-fonts"))]

mod common;
use common::*;
use flatshade::{check, render_frame, CheckOptions, FontSet, RenderOptions, Rule, Scene};

fn readme() -> String {
    std::fs::read_to_string(crate_dir().join("README.md")).unwrap()
}

/// The contents of every fenced block with the given language tag.
fn blocks(text: &str, language: &str) -> Vec<String> {
    let open = format!("```{language}");
    let mut out = Vec::new();
    let mut current: Option<String> = None;
    for line in text.lines() {
        match &mut current {
            None if line.trim() == open => current = Some(String::new()),
            None => {}
            Some(_) if line.trim() == "```" => out.extend(current.take()),
            Some(block) => {
                block.push_str(line);
                block.push('\n');
            }
        }
    }
    out
}

#[test]
fn the_scene_example_loads_and_renders() {
    let json = blocks(&readme(), "json");
    assert_eq!(json.len(), 2, "one scene and one caption block");
    let scene =
        Scene::from_json(&json[0], &FontSet::bundled()).unwrap_or_else(|d| panic!("{d:#?}"));
    let opts = RenderOptions {
        size: Some((135, 240)),
        ..RenderOptions::default()
    };
    let frame = render_frame(&scene, 1.9, &opts);
    assert!(frame.pixels_of("block").unwrap() > 0 && frame.pixels_of("push").unwrap() > 0);
    let report = check(
        &scene,
        &CheckOptions {
            size: Some((135, 240)),
            ..CheckOptions::default()
        },
    );
    assert_eq!(report.errors(), 0, "{:#?}", report.findings);

    // the caption example is a valid `captions` block of that scene
    let with_captions = format!(
        "{}, \"captions\": {} }}",
        json[0].trim_end().trim_end_matches('}'),
        json[1]
    );
    let scene =
        Scene::from_json(&with_captions, &FontSet::bundled()).unwrap_or_else(|d| panic!("{d:#?}"));
    let frame = render_frame(&scene, 0.6, &opts);
    assert!(frame.pixels_of("captions").unwrap() > 0);
}

#[test]
fn every_code_is_documented() {
    let text = readme();
    for (code, _) in flatshade::diag::CODES {
        assert!(
            text.contains(&format!("| {code} |")),
            "{code} is missing from the README"
        );
    }
    for rule in [
        Rule::NeverVisible,
        Rule::Hidden,
        Rule::OffFrame,
        Rule::Margin,
        Rule::Overlap,
        Rule::SceneryHidden,
        Rule::TextOverArrow,
    ] {
        let row = format!(
            "| {} | {} | {} |",
            rule.code(),
            rule.name(),
            rule.severity().name()
        );
        assert!(text.contains(&row), "{row} is missing from the README");
    }
    // and the table of loading codes is complete and in order
    let codes: Vec<&str> = flatshade::diag::CODES.iter().map(|(c, _)| *c).collect();
    let mut sorted = codes.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(codes, sorted);
}

#[test]
fn the_example_outputs_quoted_in_the_readme_are_current() {
    let text = readme();
    // the frame hashes quoted for `hash` are those of the committed golden file
    let golden =
        std::fs::read_to_string(crate_dir().join("tests/golden/hydraulic-press-135x240.txt"))
            .unwrap();
    let tail: Vec<&str> = golden.lines().rev().take(3).collect();
    for line in tail {
        assert!(
            text.contains(line),
            "the README quotes an outdated hash line: {line}"
        );
    }
    // the summary quoted for `validate`
    let scene = example_scene();
    let summary = format!(
        "{}x{}, {} s, {} fps, {} frames, {} objects",
        scene.width(),
        scene.height(),
        scene.duration(),
        scene.fps(),
        scene.frame_count(),
        scene.object_ids().len()
    );
    assert!(text.contains(&summary), "{summary}");
}
