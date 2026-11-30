//! The bundled demo data: the scene is the renderer's example, and the word timeline says what
//! the scene's captions say.

mod common;

use std::io::Write;

use aevk::demo::{chunk_options, prepare_bundled, scene_with_captions, SCENE_JSON, WORDS_JSON};
use common::*;
use flatshade::{render_frame, FontSet, RenderOptions, Scene};
use serde_json::Value;
use wordstamp::Timeline;

/// The renderer crate's example scene, when this crate is built inside the workspace.
fn renderer_example() -> Option<String> {
    let path = crate_dir().join("../flatshade/scenes/hydraulic-press.json");
    std::fs::read_to_string(path).ok()
}

#[test]
fn the_bundled_scene_is_the_renderer_example() {
    let Some(example) = renderer_example() else {
        // Outside the workspace there is nothing to compare with.
        let note = "note: skipped the_bundled_scene_is_the_renderer_example: the flatshade crate is not beside this one\n";
        let _ = std::io::stderr().lock().write_all(note.as_bytes());
        return;
    };
    assert!(
        example == SCENE_JSON,
        "assets/hydraulic-press.json differs from crates/flatshade/scenes/hydraulic-press.json; \
         copy the renderer's example over it, then bring assets/hydraulic-press.words.json in line \
         with its captions"
    );
}

/// The caption chunks a scene file carries, as (word texts and starts, end).
fn chunks_of(scene_json: &str) -> Vec<(Vec<(String, f64)>, f64)> {
    let scene: Value = serde_json::from_str(scene_json).unwrap();
    scene["captions"]["chunks"]
        .as_array()
        .expect("the scene has caption chunks")
        .iter()
        .map(|chunk| {
            let words = chunk["words"]
                .as_array()
                .unwrap()
                .iter()
                .map(|word| {
                    (
                        word["text"].as_str().unwrap().to_string(),
                        word["start"].as_f64().unwrap(),
                    )
                })
                .collect();
            (words, chunk["end"].as_f64().unwrap())
        })
        .collect()
}

#[test]
fn the_bundled_words_give_exactly_the_captions_of_the_scene() {
    let timeline = Timeline::from_json(WORDS_JSON).expect("the bundled timeline is valid");
    assert_eq!(timeline.sentences().len(), 3);
    assert_eq!(timeline.word_count(), 12);
    let chunks = wordstamp::chunk(&timeline, &chunk_options());
    assert!(chunks.warnings().is_empty(), "{:?}", chunks.warnings());
    let from_words: Vec<(Vec<(String, f64)>, f64)> = chunks
        .chunks()
        .iter()
        .map(|chunk| {
            (
                chunk
                    .words
                    .iter()
                    .map(|word| (word.text.clone(), word.start))
                    .collect(),
                chunk.end,
            )
        })
        .collect();
    // word for word, start for start, end for end
    assert_eq!(from_words, chunks_of(SCENE_JSON));
    let texts: Vec<String> = chunks.chunks().iter().map(|c| c.text()).collect();
    assert_eq!(
        texts,
        [
            "small push",
            "long stroke",
            "same pressure",
            "wider piston",
            "bigger force",
            "short lift"
        ]
    );
    // every word is spoken inside the scene
    let scene = Scene::from_json(SCENE_JSON, &FontSet::bundled()).unwrap();
    assert!(timeline.duration() <= scene.duration());
}

#[test]
fn the_scene_that_is_rendered_carries_the_chunks_made_from_the_words() {
    let prepared = prepare_bundled().unwrap();
    assert_eq!(chunks_of(&prepared.scene_json), chunks_of(SCENE_JSON));
    // apart from the chunks nothing in the scene was touched
    let mut before: Value = serde_json::from_str(SCENE_JSON).unwrap();
    let mut after: Value = serde_json::from_str(&prepared.scene_json).unwrap();
    before["captions"]["chunks"] = Value::Null;
    after["captions"]["chunks"] = Value::Null;
    assert_eq!(before, after);
}

#[test]
fn other_words_change_the_captions_that_are_rendered() {
    // The chunks really come from the timeline: move a word and the scene follows.
    let moved = WORDS_JSON.replace(
        "{\"text\": \"Small\", \"start\": 0.20, \"end\": 0.50}",
        "{\"text\": \"Small\", \"start\": 0.10, \"end\": 0.50}",
    );
    assert_ne!(moved, WORDS_JSON);
    let timeline = Timeline::from_json(&moved).unwrap();
    let chunks = wordstamp::chunk(&timeline, &chunk_options());
    let scene_json = scene_with_captions(SCENE_JSON, &chunks).unwrap();
    assert_eq!(chunks_of(&scene_json)[0].0[0], ("small".to_string(), 0.1));
    assert_ne!(chunks_of(&scene_json), chunks_of(SCENE_JSON));
    Scene::from_json(&scene_json, &FontSet::bundled()).expect("still a valid scene");
}

#[test]
fn putting_the_captions_in_changes_no_pixel() {
    let original = Scene::from_json(SCENE_JSON, &FontSet::bundled()).unwrap();
    let prepared = prepare_bundled().unwrap();
    let options = RenderOptions {
        size: Some((135, 240)),
        ..RenderOptions::default()
    };
    // times with no caption, one word, two words, a label, and the last frame
    for time in [0.0, 0.3, 0.6, 1.1, 2.4, 3.3, 4.9, 5.5, 179.0 / 30.0] {
        let a = render_frame(&original, time, &options);
        let b = render_frame(&prepared.scene, time, &options);
        assert!(a.rgba == b.rgba, "the frame at {time} s differs");
    }
}

#[test]
fn the_frames_are_the_ones_the_renderer_has_on_record() {
    // The renderer keeps the frame hashes of its example at 135x240; the demo renders that scene.
    let golden = crate_dir().join("../flatshade/tests/golden/hydraulic-press-135x240.txt");
    let Ok(golden) = std::fs::read_to_string(golden) else {
        let note = "note: skipped the_frames_are_the_ones_the_renderer_has_on_record: the flatshade crate is not beside this one\n";
        let _ = std::io::stderr().lock().write_all(note.as_bytes());
        return;
    };
    let prepared = prepare_bundled().unwrap();
    let fps = aevk::Fps::from_whole(prepared.scene.fps()).unwrap();
    let options = RenderOptions {
        size: Some((135, 240)),
        ..RenderOptions::default()
    };
    let mut compared = 0;
    for line in golden.lines() {
        let Some((index, hash)) = line.split_once(' ') else {
            continue;
        };
        let Ok(index) = index.parse::<usize>() else {
            continue; // the digest line
        };
        if index % 45 != 0 && index != 179 {
            continue;
        }
        let frame = render_frame(&prepared.scene, fps.time_of(index), &options);
        assert_eq!(aevk::demo::sha256_hex(&frame.rgba), hash, "frame {index}");
        compared += 1;
    }
    assert_eq!(compared, 5, "frames 0, 45, 90, 135 and 179");
}

#[test]
fn the_packaged_crate_carries_the_demo_data() {
    for file in [
        "assets/hydraulic-press.json",
        "assets/hydraulic-press.words.json",
    ] {
        assert!(crate_dir().join(file).is_file(), "{file}");
    }
    assert_eq!(read("assets/hydraulic-press.json"), SCENE_JSON);
    assert_eq!(read("assets/hydraulic-press.words.json"), WORDS_JSON);
    let manifest = read("Cargo.toml");
    assert!(
        manifest.contains("\"/assets\""),
        "the assets must be in `include`"
    );
}
