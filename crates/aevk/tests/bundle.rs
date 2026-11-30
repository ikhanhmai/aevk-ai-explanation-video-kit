//! The bundled demo data: the scene is the renderer's example, and the word timeline says what
//! the scene's captions say.

mod common;

use std::io::Write;

use aevk::demo::{chunk_options, prepare_bundled, scene_with_captions, SCENE_JSON, WORDS_JSON};
use common::*;
use flatshade::{render_frame, FontSet, RenderOptions, Scene};
use serde_json::Value;
use wordstamp::Timeline;

#[test]
fn the_bundled_scene_is_the_renderer_example() {
    // The scene the demo renders is the constant of the renderer crate, not a copy of it ...
    assert!(SCENE_JSON == flatshade::EXAMPLE_SCENE);
    // ... and the file kept beside the word timeline, for reading, is that text byte for byte.
    assert!(
        read("assets/hydraulic-press.json") == flatshade::EXAMPLE_SCENE,
        "assets/hydraulic-press.json differs from the example scene of the flatshade crate; \
         copy crates/flatshade/scenes/hydraulic-press.json over it, then bring \
         assets/hydraulic-press.words.json in line with its captions"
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
            "wider piston",
            "short lift",
            "same pressure",
            "bigger force"
        ]
    );
    // every word is spoken inside the scene
    let scene = Scene::from_json(SCENE_JSON, &FontSet::bundled()).unwrap();
    assert!(timeline.duration() <= scene.duration());
    // and the last caption is still there in the last frame
    let last_frame = (scene.frame_count() - 1) as f64 / scene.fps();
    let last_end = chunks.chunks().last().unwrap().end;
    assert!(
        last_end > last_frame,
        "{last_end} s, last frame at {last_frame} s"
    );
}

/// Puts a chunk list into a scene the way the `wordstamp` README does it with `jq`:
/// `.captions.chunks = $c[0].chunks`.
fn spliced(scene_json: &str, chunks_json: &str) -> String {
    let mut scene: Value = serde_json::from_str(scene_json).unwrap();
    let written: Value = serde_json::from_str(chunks_json).unwrap();
    scene["captions"]["chunks"] = written["chunks"].clone();
    scene.to_string()
}

#[test]
fn what_wordstamp_writes_goes_into_a_scene_and_renders_the_example() {
    // The one contract between the two crates: the text `Chunks::to_json` writes is a chunk
    // list the renderer's strict loader takes. No code of aevk is between the two here.
    let timeline = Timeline::from_json(WORDS_JSON).unwrap();
    let chunks_json = wordstamp::chunk(&timeline, &chunk_options()).to_json();
    assert!(chunks_json.starts_with("{\"chunks\": [\n"), "{chunks_json}");
    let fonts = FontSet::bundled();
    let with_chunks = Scene::from_json(&spliced(SCENE_JSON, &chunks_json), &fonts).unwrap_or_else(
        |diagnostics| {
            let lines: Vec<String> = diagnostics.iter().map(|d| d.to_string()).collect();
            panic!(
                "the renderer refuses what wordstamp wrote:\n{}",
                lines.join("\n")
            )
        },
    );
    let example = Scene::from_json(flatshade::EXAMPLE_SCENE, &fonts).unwrap();
    let options = RenderOptions {
        size: Some((135, 240)),
        ..RenderOptions::default()
    };
    // a time in every chunk, with one word and with two, between chunks, and the last frame
    for time in [
        0.0,
        0.3,
        0.7,
        1.3,
        1.9,
        2.42,
        2.6,
        3.1,
        3.7,
        4.1,
        4.5,
        5.0,
        5.3,
        5.7,
        179.0 / 30.0,
    ] {
        let ours = render_frame(&with_chunks, time, &options);
        let theirs = render_frame(&example, time, &options);
        assert!(ours.rgba == theirs.rgba, "the frame at {time} s differs");
    }
    // the captions are in those frames: half a second in, "small" is on screen
    let with_caption = render_frame(&with_chunks, 0.3, &options);
    assert!(with_caption.pixels_of("captions").unwrap_or(0) > 0);
    // and they come from the chunk list: with another word the pixels change
    let moved = WORDS_JSON.replace("\"Small\"", "\"Smaller\"");
    let other = Timeline::from_json(&moved.replace("Small push,", "Smaller push,")).unwrap();
    let other_json = wordstamp::chunk(&other, &chunk_options()).to_json();
    let other_scene = Scene::from_json(&spliced(SCENE_JSON, &other_json), &fonts).unwrap();
    assert!(
        render_frame(&other_scene, 0.3, &options).rgba
            != render_frame(&example, 0.3, &options).rgba
    );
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
    let rate = aevk::Fps::from_whole(prepared.scene.fps())
        .unwrap()
        .frame_rate();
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
        let frame = render_frame(&prepared.scene, rate.time_of(index), &options);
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
