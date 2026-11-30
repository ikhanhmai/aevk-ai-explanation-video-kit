//! A build without the `text` feature: scenes without text render, scenes with text are rejected.
#![cfg(not(feature = "text"))]

mod common;
use common::*;
use flatshade::{render_frame, FontError, FontSet, RenderOptions, Scene};

#[test]
fn a_scene_without_text_renders() {
    let scene = fixture("layers.json");
    let frame = render_frame(&scene, 0.0, &RenderOptions::default());
    assert_well_formed(&frame, "layers");
    assert!(frame.pixel_counts().iter().all(|&n| n > 0));
}

#[test]
fn a_scene_with_text_is_rejected_at_load() {
    let diags = Scene::from_json(&fixture_text("small.json"), &FontSet::new()).unwrap_err();
    let codes: Vec<&str> = diags.iter().map(|d| d.code).collect();
    assert!(codes.contains(&"FS0303"), "{diags:#?}");
    assert_eq!(
        codes.iter().filter(|c| **c == "FS0303").count(),
        2,
        "one for the label, one for the captions"
    );
}

#[test]
fn font_files_cannot_be_read() {
    assert_eq!(
        FontSet::new().add_file(vec![0; 16]),
        Err(FontError::NoTextSupport)
    );
}
