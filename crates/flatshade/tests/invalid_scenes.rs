//! Every fixture under `tests/fixtures/invalid` must be rejected with exactly the listed codes.
#![cfg(all(feature = "text", feature = "bundled-fonts"))]

use flatshade::{FontSet, Scene};
use std::path::Path;

/// (fixture file without `.json`, the diagnostic codes it must produce, sorted)
const EXPECTED: &[(&str, &[&str])] = &[
    ("camera-on-its-target", &["FS0110"]),
    ("caption-chunks-overlap", &["FS0304"]),
    ("caption-ends-before-last-word", &["FS0304"]),
    ("caption-starts-after-an-hour", &["FS0103"]),
    ("caption-starts-after-the-last-frame", &["FS0304"]),
    ("caption-with-a-decomposed-accent", &["FS0302"]),
    ("caption-words-as-arrays", &["FS0005", "FS0005"]),
    ("colour-five-digits", &["FS0102"]),
    ("duplicate-ids", &["FS0105"]),
    ("duplicate-key", &["FS0002"]),
    ("event-after-the-end", &["FS0207"]),
    ("frame-height-zero", &["FS0104"]),
    ("frame-too-large", &["FS0104"]),
    ("id-with-a-space", &["FS0106"]),
    ("no-macros", &["FS0003", "FS0005", "FS0106"]),
    ("missing-format", &["FS0004"]),
    ("missing-glyph-caption", &["FS0302"]),
    ("missing-glyph-label", &["FS0302"]),
    ("misspelt-key", &["FS0003"]),
    ("morph-extra-vertex", &["FS0204"]),
    ("negative-fps", &["FS0103"]),
    ("not-json", &["FS0001"]),
    ("outline-too-thick", &["FS0103"]),
    ("overlapping-events", &["FS0205"]),
    ("prism-with-one-z", &["FS0005"]),
    ("profile-pinched-at-a-point", &["FS0109"]),
    ("profile-through-its-own-vertex", &["FS0109"]),
    ("property-not-on-this-type", &["FS0202"]),
    ("self-intersecting-profile", &["FS0109"]),
    (
        "seven-problems-at-once",
        &[
            "FS0003", "FS0102", "FS0103", "FS0201", "FS0203", "FS0301", "FS0302",
        ],
    ),
    ("time-as-a-string", &["FS0005"]),
    ("top-level-array", &["FS0005"]),
    ("trailing-comma", &["FS0001"]),
    ("transparent-fill", &["FS0111"]),
    ("two-vertex-profile", &["FS0108"]),
    ("unknown-easing", &["FS0203"]),
    ("unknown-font-family", &["FS0301"]),
    ("unknown-font-weight", &["FS0301"]),
    ("unknown-object-type", &["FS0107"]),
    ("unknown-target", &["FS0201"]),
    ("unknown-verb", &["FS0206"]),
    ("verb-on-wrong-type", &["FS0206"]),
    ("wrong-format", &["FS0101"]),
    ("v0_1-colour-tween-to-a-paint", &["FS0202"]),
    ("v0_1-emit-above-one", &["FS0103"]),
    ("v0_1-emit-on-a-label", &["FS0003"]),
    ("v0_1-group-cycle", &["FS0113", "FS0113"]),
    ("v0_1-group-nested-too-deep", &["FS0113"]),
    ("v0_1-group-own-parent", &["FS0113"]),
    ("v0_1-group-parent-is-an-object", &["FS0113"]),
    ("v0_1-group-parent-on-a-label", &["FS0114"]),
    ("v0_1-group-scale-too-large", &["FS0103"]),
    ("v0_1-group-tween-opacity", &["FS0202"]),
    ("v0_1-group-type-in-a-0_0-scene", &["FS0107"]),
    ("v0_1-group-unknown-key", &["FS0003"]),
    ("v0_1-group-unknown-parent", &["FS0113"]),
    ("v0_1-group-without-pivot", &["FS0004"]),
    ("v0_1-key-in-a-0_0-scene", &["FS0003"]),
    ("v0_1-outline-too-thick", &["FS0103"]),
    ("v0_1-outline-without-width", &["FS0004"]),
    ("v0_1-parent-key-in-a-0_0-scene", &["FS0003"]),
    ("v0_1-paint-both-shapes", &["FS0005"]),
    ("v0_1-paint-linear-from-equals-to", &["FS0112"]),
    ("v0_1-paint-no-shape", &["FS0004"]),
    ("v0_1-paint-on-a-cylinder", &["FS0102"]),
    ("v0_1-paint-one-stop", &["FS0103"]),
    ("v0_1-paint-seven-stops", &["FS0103"]),
    ("v0_1-paint-stops-out-of-order", &["FS0103"]),
    ("v0_1-paint-translucent-stop", &["FS0111"]),
    ("v0_1-paint-tween-different-shape", &["FS0202"]),
    ("v0_1-paint-tween-different-stop-count", &["FS0202"]),
    ("v0_1-paint-tween-to-a-colour", &["FS0202"]),
    ("v0_1-paint-unknown-key", &["FS0003"]),
    ("v0_1-soft-too-large", &["FS0103"]),
    ("zero-duration", &["FS0103"]),
    ("zero-length-arrow", &["FS0112"]),
];

fn fixtures() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

#[test]
fn the_base_fixture_is_valid() {
    let text = std::fs::read_to_string(fixtures().join("small.json")).unwrap();
    let scene = Scene::from_json(&text, &FontSet::bundled()).expect("small.json must load");
    assert_eq!((scene.width(), scene.height()), (96, 128));
    assert_eq!(scene.frame_count(), 60);
    assert_eq!(scene.object_ids(), ["ground", "block", "push", "term"]);
}

#[test]
fn every_invalid_fixture_gives_exactly_its_codes() {
    let fonts = FontSet::bundled();
    for (name, want) in EXPECTED {
        let path = fixtures().join("invalid").join(format!("{name}.json"));
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
        let diags = match Scene::from_json(&text, &fonts) {
            Ok(_) => panic!("{name}: loaded, but must be rejected"),
            Err(d) => d,
        };
        let mut got: Vec<&str> = diags.iter().map(|d| d.code).collect();
        got.sort_unstable();
        assert_eq!(&got, want, "{name}: {diags:#?}");
        // every diagnostic says what was found and what was expected, and points into the file
        let doc: Option<serde_json::Value> = serde_json::from_str(&text).ok();
        for d in &diags {
            assert!(!d.found.is_empty() && !d.expected.is_empty(), "{name}: {d}");
            assert!(
                d.pointer.is_empty() || d.pointer.starts_with('/'),
                "{name}: {d}"
            );
            assert!(
                flatshade::diag::CODES.iter().any(|(c, _)| *c == d.code),
                "{name}: {d}"
            );
            if let Some(doc) = &doc {
                assert!(
                    doc.pointer(&d.pointer).is_some(),
                    "{name}: pointer of {d} does not resolve"
                );
            }
        }
    }
}

#[test]
fn no_fixture_is_left_out_of_the_table() {
    let mut on_disk: Vec<String> = std::fs::read_dir(fixtures().join("invalid"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    on_disk.sort();
    let mut listed: Vec<String> = EXPECTED.iter().map(|(n, _)| format!("{n}.json")).collect();
    listed.sort();
    assert_eq!(on_disk, listed);
}

#[test]
fn all_problems_are_reported_together_with_pointers_and_hints() {
    let path = fixtures().join("invalid/seven-problems-at-once.json");
    let diags =
        Scene::from_json(&std::fs::read_to_string(path).unwrap(), &FontSet::bundled()).unwrap_err();
    let at = |code: &str| diags.iter().find(|d| d.code == code).unwrap();
    assert_eq!(at("FS0103").pointer, "/meta/fps");
    assert_eq!(at("FS0003").pointer, "/camera/fieldOfView");
    assert_eq!(at("FS0102").pointer, "/objects/1/fill");
    assert_eq!(at("FS0301").pointer, "/objects/3/font");
    assert_eq!(at("FS0201").pointer, "/timeline/0/target");
    assert_eq!(at("FS0203").pointer, "/timeline/4/ease");
    assert_eq!(at("FS0302").pointer, "/captions/chunks/0/words/1/text");
    assert!(at("FS0302").found.contains("U+03C5"));
    assert!(at("FS0003").expected.contains("fov"));
}

#[test]
fn a_misspelt_name_gets_a_suggestion() {
    let hint_of = |name: &str| {
        let path = fixtures().join("invalid").join(format!("{name}.json"));
        let diags = Scene::from_json(&std::fs::read_to_string(path).unwrap(), &FontSet::bundled())
            .unwrap_err();
        diags[0].hint.clone().unwrap_or_default()
    };
    assert_eq!(hint_of("misspelt-key"), "did you mean \"sideFill\"?");
    assert_eq!(hint_of("unknown-target"), "did you mean \"push\"?");
    assert_eq!(hint_of("unknown-object-type"), "did you mean \"prism\"?");
    assert_eq!(hint_of("unknown-verb"), "did you mean \"pop-label\"?");
}

/// Builds a scene with `n` prisms of 254 vertices each: 256 faces per prism.
fn scene_with_prisms(n: usize) -> String {
    let mut profile = String::new();
    for i in 0..127 {
        profile += &format!("[{i}, 0], ");
    }
    for i in (0..127).rev() {
        profile += &format!("[{i}, 1]{}", if i == 0 { "" } else { ", " });
    }
    let objects: Vec<String> = (0..n)
        .map(|i| {
            format!(r##"{{ "id": "p{i}", "type": "prism", "z": [{i}, {i}.5], "fill": "#c9ced6", "profile": [{profile}] }}"##)
        })
        .collect();
    format!(
        r##"{{ "format": "flatshade/0.0",
  "meta": {{ "width": 32, "height": 32, "duration": 1, "fps": 30 }},
  "style": {{ "background": "#eaf2f8", "outline": {{ "color": "#111111", "px": 1 }} }},
  "camera": {{ "fov": 30, "position": [0, 0, 400], "target": [60, 0, 0] }},
  "objects": [{}] }}"##,
        objects.join(",\n")
    )
}

#[test]
fn the_face_limit_is_an_error_not_a_wrap_around() {
    let fonts = FontSet::new();
    // 255 prisms of 256 faces: 65280 faces, inside the limit
    assert!(Scene::from_json(&scene_with_prisms(255), &fonts).is_ok());
    // one more prism: 65536 faces
    let diags = Scene::from_json(&scene_with_prisms(256), &fonts).unwrap_err();
    assert_eq!(diags.len(), 1, "{diags:#?}");
    assert_eq!(diags[0].code, "FS0401");
    assert!(diags[0].found.contains("65536"), "{}", diags[0]);
}

#[test]
fn colours_accept_three_six_and_eight_digits_only() {
    let scene = |fill: &str| {
        std::fs::read_to_string(fixtures().join("small.json"))
            .unwrap()
            .replace("\"fill\": \"#737b86\"", &format!("\"fill\": \"{fill}\""))
    };
    let fonts = FontSet::bundled();
    for good in [
        "#abc",
        "#ABC",
        "#a1b2c3",
        "#A1B2C3",
        "#a1b2c3ff",
        "#A1B2C3FF",
    ] {
        assert!(Scene::from_json(&scene(good), &fonts).is_ok(), "{good}");
    }
    for bad in [
        "#ab",
        "#abcd",
        "#abcde",
        "#abcdefa",
        "#abcdefabc",
        "abc",
        "#ggg",
        "#+12",
        "rgb(1,2,3)",
        "red",
        "",
    ] {
        let diags = Scene::from_json(&scene(bad), &fonts).unwrap_err();
        assert_eq!(diags.len(), 1, "{bad}: {diags:#?}");
        assert_eq!(diags[0].code, "FS0102", "{bad}");
    }
    // eight digits with transparency are a colour, but not allowed for a fill
    let diags = Scene::from_json(&scene("#a1b2c380"), &fonts).unwrap_err();
    assert_eq!(diags[0].code, "FS0111");
}

#[test]
fn a_scene_with_text_needs_its_font_loaded() {
    let text = std::fs::read_to_string(fixtures().join("small.json")).unwrap();
    let diags = Scene::from_json(&text, &FontSet::new()).unwrap_err();
    let codes: Vec<&str> = diags.iter().map(|d| d.code).collect();
    assert_eq!(codes, ["FS0301", "FS0301"], "{diags:#?}");
    assert!(diags[0].expected.contains("none is loaded"));
}

#[test]
fn a_profile_that_meets_itself_is_rejected_and_one_that_only_looks_odd_is_not() {
    let scene = |profile: &str| {
        std::fs::read_to_string(fixtures().join("small.json"))
            .unwrap()
            .replace(
                "\"profile\": [[-4, 0], [0, 0], [0, 4], [-4, 4]]",
                &format!("\"profile\": {profile}"),
            )
            // without the morph, whose target has four vertices
            .replace(
                r#"{ "do": "morph-profile", "target": "block", "to": [[-4, 0], [0, 0], [0, 6], [-4, 6]], "at": 0.5, "dur": 0.5 },"#,
                "",
            )
    };
    let fonts = FontSet::bundled();
    // These would be drawn with a part missing, turned inside out, or not at all.
    for bad in [
        // two parts pinched together at one point
        "[[-4, 0], [-2, 2], [0, 0], [0, 4], [-2, 2], [-4, 4]]",
        // crossing itself exactly at a vertex, with lobes of unequal and of equal area
        "[[-4, 0], [0, 4], [0, 0], [-2, 2], [-4, 6]]",
        "[[-4, 0], [0, 4], [0, 0], [-2, 2], [-4, 4]]",
        // going round twice
        "[[-4, 0], [0, 0], [0, 4], [-4, 4], [-4, 0], [0, 0], [0, 4], [-4, 4]]",
    ] {
        let diags = Scene::from_json(&scene(bad), &fonts).expect_err(bad);
        assert_eq!(diags.len(), 1, "{bad}: {diags:#?}");
        assert_eq!(diags[0].code, "FS0109", "{bad}");
        assert_eq!(diags[0].pointer, "/objects/1/profile", "{bad}");
        assert!(diags[0].found.contains("meets itself"), "{}", diags[0]);
    }
    // a plain crossing is named by its two edges
    let diags = Scene::from_json(&scene("[[-4, 0], [0, 4], [0, 0], [-4, 4]]"), &fonts).unwrap_err();
    assert_eq!(diags.len(), 1, "{diags:#?}");
    assert_eq!(diags[0].code, "FS0109");
    assert_eq!(diags[0].found, "edge 0-1 crosses edge 2-3");
    // These fill without trouble and must keep loading: repeated neighbours, a fold of no width,
    // a corner resting on another edge, a profile squashed flat (what a morph starts from to make
    // a part appear).
    for good in [
        "[[-4, 0], [-4, 0], [0, 0], [0, 4], [0, 4], [-4, 4]]",
        "[[-4, 0], [0, 0], [-2, 0], [-2, 3]]",
        "[[-4, 0], [0, 0], [0, 4], [-2, 0], [-4, 4]]",
        "[[-4, 0], [0, 0], [0, 0], [-4, 0]]",
    ] {
        if let Err(diags) = Scene::from_json(&scene(good), &fonts) {
            panic!("{good}: {diags:#?}");
        }
    }
    // the same rule holds for the profile a morph ends on
    let text = scene("[[-4, 0], [0, 0], [0, 4], [-2, 4], [-4, 4]]").replace(
        r#"{ "do": "tween", "target": "block", "prop": "fill","#,
        r#"{ "do": "morph-profile", "target": "block", "at": 0.5, "dur": 0.5,
             "to": [[-4, 0], [0, 4], [0, 0], [-2, 2], [-4, 6]] },
           { "do": "tween", "target": "block", "prop": "fill","#,
    );
    let diags = Scene::from_json(&text, &fonts).unwrap_err();
    assert_eq!(diags.len(), 1, "{diags:#?}");
    assert_eq!(
        (diags[0].code, diags[0].pointer.as_str()),
        ("FS0109", "/timeline/1/to")
    );
}

/// A scene of `objects` triangles `p0`, `p1`, ... and `events` events, event `i` aimed at
/// `target(i)`.
fn scene_with_events(objects: usize, events: usize, target: impl Fn(usize) -> String) -> String {
    let list: Vec<String> = (0..objects)
        .map(|i| {
            format!(
                r##"{{ "id": "p{i}", "type": "polygon", "z": {i}, "fill": "#c9ced6", "profile": [[0, 0], [1, 0], [0, 1]] }}"##
            )
        })
        .collect();
    let timeline: Vec<String> = (0..events)
        .map(|i| {
            format!(
                r#"{{ "do": "tween", "target": "{}", "prop": "opacity", "to": 0.5, "at": 0, "dur": 0.5 }}"#,
                target(i)
            )
        })
        .collect();
    format!(
        r##"{{ "format": "flatshade/0.0",
  "meta": {{ "width": 32, "height": 32, "duration": 1, "fps": 30 }},
  "style": {{ "background": "#eaf2f8", "outline": {{ "color": "#111111", "px": 1 }} }},
  "camera": {{ "fov": 30, "position": [0, 0, 400], "target": [0, 0, 0] }},
  "objects": [{}],
  "timeline": [{}] }}"##,
        list.join(",\n"),
        timeline.join(",\n")
    )
}

#[test]
fn suggestions_stop_when_a_large_file_has_very_many_mistakes() {
    // 400 events aimed at ids that do not exist, among 1000 objects. Every one is reported; a
    // "did you mean" is only worked out for the first 200, after which the file has had its share
    // (each one compares the name with all 1000 ids).
    let text = scene_with_events(1000, 400, |i| format!("q{i}"));
    let diags = Scene::from_json(&text, &FontSet::new()).unwrap_err();
    assert_eq!(diags.len(), 400);
    for (i, d) in diags.iter().enumerate() {
        assert_eq!(d.code, "FS0201", "{d}");
        assert_eq!(d.pointer, format!("/timeline/{i}/target"));
        assert_eq!(d.found, format!("\"q{i}\""));
    }
    assert_eq!(
        diags[0].hint.as_deref(),
        Some("did you mean \"p0\"?"),
        "{}",
        diags[0]
    );
    assert_eq!(diags.iter().filter(|d| d.hint.is_some()).count(), 200);
    assert!(diags[199].hint.is_some() && diags[200].hint.is_none());
    // a small scene keeps its suggestions however many mistakes it has
    let text = scene_with_events(4, 400, |i| format!("p{}x", i % 4));
    let diags = Scene::from_json(&text, &FontSet::new()).unwrap_err();
    assert_eq!(diags.len(), 400);
    assert!(diags.iter().all(|d| d.hint.is_some()));
}

#[test]
fn the_largest_scene_the_face_limit_allows_loads_in_seconds() {
    // 65535 objects and 20000 events: looking ids up must not walk the object list once per
    // object and once per event. Loading this took minutes when it did; the limit below is far
    // above what it takes now and far below that.
    let n = flatshade::MAX_FACES;
    let text = scene_with_events(n, 20_000, |i| format!("p{}", n - 1 - i));
    let started = std::time::Instant::now();
    let scene =
        Scene::from_json(&text, &FontSet::new()).unwrap_or_else(|d| panic!("{:#?}", &d[..1]));
    let took = started.elapsed();
    assert_eq!(scene.object_ids().len(), n);
    assert!(
        took < std::time::Duration::from_secs(20),
        "loading took {took:?}"
    );
}

#[test]
fn an_id_used_twice_is_found_among_thousands_and_names_the_first_object_that_has_it() {
    let n = 3000;
    let text = scene_with_events(n, n, |i| format!("p{}", n - 1 - i));
    assert!(Scene::from_json(&text, &FontSet::new()).is_ok());
    let twice = text.replacen("\"id\": \"p2999\"", "\"id\": \"p7\"", 1);
    let diags = Scene::from_json(&twice, &FontSet::new()).unwrap_err();
    assert_eq!(diags.len(), 2, "{:#?}", &diags[..3.min(diags.len())]);
    assert_eq!(
        (diags[0].code, diags[0].pointer.as_str()),
        ("FS0105", "/objects/2999/id")
    );
    assert!(
        diags[0].found.contains("already the id of /objects/7"),
        "{}",
        diags[0]
    );
    // the only other complaint is the event that was aimed at the id that is gone
    assert_eq!(
        (diags[1].code, diags[1].found.as_str()),
        ("FS0201", "\"p2999\"")
    );
    assert_eq!(diags[1].pointer, "/timeline/0/target");
}

/// `small.json` (2 s at 30 frames per second) with its second caption chunk replaced.
fn with_chunk(chunk: &str) -> String {
    let old = r#"{ "words": [{ "text": "lift", "start": 1.0 }], "end": 1.9 }"#;
    let text = std::fs::read_to_string(fixtures().join("small.json")).unwrap();
    assert!(text.contains(old));
    text.replace(old, chunk)
}

fn one_word(start: &str, end: &str) -> String {
    with_chunk(&format!(
        r#"{{ "words": [{{ "text": "lift", "start": {start} }}], "end": {end} }}"#
    ))
}

#[test]
fn a_caption_may_end_after_the_scene_and_is_shown_until_the_scene_ends() {
    let fonts = FontSet::bundled();
    let opts = flatshade::RenderOptions {
        size: Some((48, 64)),
        ..flatshade::RenderOptions::default()
    };
    // beyond the end of the scene, far beyond it, and beyond the longest scene there can be
    for end in ["2.0", "2.3", "6.6", "3600.3", "86400", "1e12"] {
        let scene = Scene::from_json(&one_word("1.0", end), &fonts)
            .unwrap_or_else(|d| panic!("end {end}: {d:#?}"));
        let last = (scene.frame_count() - 1) as f64 / scene.fps();
        let frame = flatshade::render_frame(&scene, last, &opts);
        assert!(frame.pixels_of("captions").unwrap() > 0, "end {end}");
    }
    // the case a word that ends with a one-hour scene gives: the chunk is held a little longer
    let hour = one_word("3599.9", "3600.3").replace("\"duration\": 2.0", "\"duration\": 3600");
    let scene = Scene::from_json(&hour, &fonts).unwrap_or_else(|d| panic!("{d:#?}"));
    assert_eq!(scene.duration(), 3600.0);
    // an end is still a time, and still after the chunk's last word
    let diags = Scene::from_json(&one_word("1.0", "-1"), &fonts).unwrap_err();
    assert_eq!(diags.len(), 1, "{diags:#?}");
    assert_eq!(
        (diags[0].code, diags[0].pointer.as_str()),
        ("FS0103", "/captions/chunks/1/end")
    );
    assert_eq!(diags[0].expected, "an end time of 0 seconds or more");
    let diags = Scene::from_json(&one_word("1.0", "1.0"), &fonts).unwrap_err();
    assert_eq!(diags[0].code, "FS0304", "{diags:#?}");
}

#[test]
fn a_caption_time_beyond_an_hour_says_how_long_a_scene_can_be() {
    let fonts = FontSet::bundled();
    for start in ["3600.5", "7200", "1e9"] {
        let diags = Scene::from_json(&one_word(start, "1e10"), &fonts).unwrap_err();
        assert_eq!(diags.len(), 1, "{start}: {diags:#?}");
        let d = &diags[0];
        assert_eq!(
            (d.code, d.pointer.as_str()),
            ("FS0103", "/captions/chunks/1/words/0/start")
        );
        assert_eq!(d.expected, "a start time from 0 to 3600 seconds");
        assert_eq!(
            d.hint.as_deref(),
            Some("a scene lasts at most 3600 s; cut the timeline or split the film"),
            "{d}"
        );
    }
    // a start before 0 is out of range too, and the length of a scene has nothing to do with it
    let diags = Scene::from_json(&one_word("-0.5", "1.9"), &fonts).unwrap_err();
    assert_eq!(diags.len(), 1, "{diags:#?}");
    assert_eq!((diags[0].code, diags[0].hint.as_deref()), ("FS0103", None));
    // 3600 itself is in range; in this 2 s scene it is then too late for another reason
    let diags = Scene::from_json(&one_word("3600", "3601"), &fonts).unwrap_err();
    assert_eq!(diags[0].code, "FS0304", "{diags:#?}");
}

#[test]
fn a_caption_must_start_before_the_last_frame() {
    let fonts = FontSet::bundled();
    // 60 frames: the last one shows 59/30 s
    let last = 59.0 / 30.0;
    for good in ["1.0", "1.9", "1.96", "1.9666"] {
        assert!(
            Scene::from_json(&one_word(good, "2.5"), &fonts).is_ok(),
            "{good}"
        );
    }
    for bad in ["1.9667", "1.98", "1.999999"] {
        let diags = Scene::from_json(&one_word(bad, "2.5"), &fonts).unwrap_err();
        assert_eq!(diags.len(), 1, "{bad}: {diags:#?}");
        let d = &diags[0];
        assert_eq!(
            (d.code, d.pointer.as_str()),
            ("FS0304", "/captions/chunks/1")
        );
        assert_eq!(
            d.found,
            format!("a chunk that starts at {bad} s in a scene whose last frame is at {last} s")
        );
        assert_eq!(
            d.expected,
            "chunks that start before the last frame of the scene"
        );
        assert_eq!(
            d.hint.as_deref(),
            Some(
                format!("frame 59, the last of 60 at 30 fps, shows {last} s; start the chunk earlier or make the scene longer")
                    .as_str()
            )
        );
    }
    // at or after the end of the scene, the message names the length of the scene
    for bad in ["2.0", "2.5"] {
        let diags = Scene::from_json(&one_word(bad, "9"), &fonts).unwrap_err();
        assert_eq!(diags.len(), 1, "{bad}: {diags:#?}");
        assert_eq!(diags[0].code, "FS0304");
        assert!(
            diags[0].found.ends_with("in a scene that lasts 2 s"),
            "{}",
            diags[0]
        );
    }
    // The last frame depends on the frame rate of the scene. At 2 frames a second it shows
    // 1.5 s, and a chunk that starts exactly then is too late as well.
    let slow = |start: &str| one_word(start, "2.5").replace("\"fps\": 30", "\"fps\": 2");
    assert!(Scene::from_json(&slow("1.4"), &fonts).is_ok());
    let diags = Scene::from_json(&slow("1.5"), &fonts).unwrap_err();
    assert!(
        diags[0].found.ends_with("whose last frame is at 1.5 s"),
        "{}",
        diags[0]
    );
    // the hint reads the same at any rate, also at one frame a second
    let one_a_second = one_word("1.0", "2.5").replace("\"fps\": 30", "\"fps\": 1");
    let diags = Scene::from_json(&one_a_second, &fonts).unwrap_err();
    assert_eq!(
        diags[0].hint.as_deref(),
        Some("frame 1, the last of 2 at 1 fps, shows 1 s; start the chunk earlier or make the scene longer")
    );
    // a scene of one frame: its captions can only start with that frame
    let still = |start: f64| {
        let text = std::fs::read_to_string(fixtures().join("small.json")).unwrap();
        let mut doc: serde_json::Value = serde_json::from_str(&text).unwrap();
        doc["meta"]["duration"] = 0.04.into();
        doc["meta"]["fps"] = 25.into();
        doc["captions"]["chunks"] =
            serde_json::json!([{ "words": [{ "text": "lift", "start": start }], "end": 1 }]);
        // the fixture's events start after 0.04 s
        doc.as_object_mut().unwrap().remove("timeline");
        doc.to_string()
    };
    let scene = Scene::from_json(&still(0.0), &fonts).unwrap_or_else(|d| panic!("{d:#?}"));
    assert_eq!(scene.frame_count(), 1);
    let diags = Scene::from_json(&still(0.01), &fonts).unwrap_err();
    assert_eq!(diags.len(), 1, "{diags:#?}");
    assert!(
        diags[0].found.ends_with("whose last frame is at 0 s"),
        "{}",
        diags[0]
    );
}

#[test]
fn a_byte_order_mark_at_the_start_is_ignored() {
    let fonts = FontSet::bundled();
    let text = std::fs::read_to_string(fixtures().join("small.json")).unwrap();
    let marked = format!("\u{feff}{text}");
    let scene = Scene::from_json(&marked, &fonts).unwrap_or_else(|d| panic!("{d:#?}"));
    assert_eq!(scene.object_ids(), ["ground", "block", "push", "term"]);
    // only one, and only at the very start
    for bad in [
        format!("\u{feff}\u{feff}{text}"),
        format!(" \u{feff}{text}"),
        format!("{text}\u{feff}"),
    ] {
        let diags = Scene::from_json(&bad, &fonts).unwrap_err();
        assert_eq!(diags[0].code, "FS0001");
    }
    // problems of a marked file are reported as for any other
    let diags = Scene::from_json(&marked.replace("#737b86", "steel"), &fonts).unwrap_err();
    assert_eq!(
        (diags[0].code, diags[0].pointer.as_str()),
        ("FS0102", "/objects/0/fill")
    );
}

#[test]
fn a_missing_combining_mark_says_that_the_text_may_be_decomposed() {
    let fonts = FontSet::bundled();
    let path = fixtures().join("invalid/caption-with-a-decomposed-accent.json");
    let diags = Scene::from_json(&std::fs::read_to_string(path).unwrap(), &fonts).unwrap_err();
    assert_eq!(diags.len(), 1, "{diags:#?}");
    let d = &diags[0];
    assert_eq!(d.code, "FS0302");
    assert_eq!(d.found, "\"e\u{301}tude\" with U+0301 (a combining mark)");
    let hint = d.hint.as_deref().unwrap();
    assert!(
        hint.contains("may be decomposed") && hint.contains("use the precomposed letter"),
        "{hint}"
    );
    // the precomposed letter is in the font
    let text = with_chunk(r#"{ "words": [{ "text": "\u00e9tude", "start": 1.0 }], "end": 1.9 }"#);
    assert!(Scene::from_json(&text, &fonts).is_ok());
    // lower-casing a capital I with a dot gives i and a combining dot
    let text =
        with_chunk(r#"{ "words": [{ "text": "i\u0307stanbul", "start": 1.0 }], "end": 1.9 }"#);
    let diags = Scene::from_json(&text, &fonts).unwrap_err();
    assert!(
        diags[0].found.ends_with("with U+0307 (a combining mark)"),
        "{}",
        diags[0]
    );
    assert!(diags[0].hint.as_deref().unwrap().contains("lower-cased"));
    // any other character without a glyph keeps the plain hint
    let path = fixtures().join("invalid/missing-glyph-caption.json");
    let diags = Scene::from_json(&std::fs::read_to_string(path).unwrap(), &fonts).unwrap_err();
    assert_eq!(
        diags[0].hint.as_deref(),
        Some("change the text or load a font that covers it; nothing is substituted")
    );
}
