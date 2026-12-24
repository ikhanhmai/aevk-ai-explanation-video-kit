//! Entity ids without their pictures: [`Renderer::render_ids`] and [`ids_in_order`] against whole renders with one sample
//! per pixel, the layout check on several threads, and the `ids` command.
#![cfg(all(feature = "text", feature = "bundled-fonts"))]

mod common;
use common::*;
use flatshade::{
    check, check_on_threads, ids_in_order, CheckOptions, Frame, RenderOptions, Renderer, Scene,
};
use std::collections::BTreeSet;
use std::process::Command;

const FIXTURES: [&str; 8] = [
    "faults.json",
    "layers.json",
    "small.json",
    "workout.json",
    "v0_1/gradients.json",
    "v0_1/group-hidden.json",
    "v0_1/group-nested.json",
    "v0_1/group-spin.json",
];

/// A flat scene as a look on a pixel grid draws it: no solid object, only shapes without an outline or translucent ones,
/// which lie over each other in the order of the file. Some are in groups that turn, slide and shrink to nothing.
fn flat_scene(rng: &mut Rng) -> Scene {
    let number = |rng: &mut Rng, lo: f64, hi: f64| lo + rng.unit() * (hi - lo);
    let mut objects = Vec::new();
    let mut events = Vec::new();
    let groups = rng.range(0, 3);
    for g in 0..groups {
        objects.push(format!(
            r#"{{ "id": "g{g}", "type": "group", "pivot": [0, 3, 0] }}"#
        ));
        let (prop, to) = match rng.range(0, 2) {
            0 => ("scale", "0".to_string()),
            1 => ("rotate", format!("{}", number(rng, -200.0, 200.0))),
            _ => (
                "translate",
                format!(
                    "[{}, {}, 0]",
                    number(rng, -9.0, 9.0),
                    number(rng, -9.0, 9.0)
                ),
            ),
        };
        events.push(format!(
            r#"{{ "do": "tween", "target": "g{g}", "prop": "{prop}", "to": {to}, "at": {:.3}, "dur": 0.6, "ease": "linear" }}"#,
            number(rng, 0.0, 1.0)
        ));
    }
    for i in 0..rng.range(1, 60) {
        // a star around a point: any turn, any size, sometimes larger than the frame or outside it
        let (x, y) = (number(rng, -12.0, 12.0), number(rng, -9.0, 15.0));
        let size = match rng.range(0, 40) {
            0 => 40.0,
            _ => rng.pick(&[0.05, 0.4, 1.0, 1.0, 3.0, 3.0, 8.0]),
        };
        let corners = rng.range(3, 9);
        let profile: Vec<String> = (0..corners)
            .map(|k| {
                let turn = std::f64::consts::TAU * k as f64 / corners as f64;
                let r = size * number(rng, 0.5, 1.0);
                format!("[{:.4}, {:.4}]", x + r * turn.cos(), y + r * turn.sin())
            })
            .collect();
        // at 0.5 a translucent shape stops being the owner of its pixels
        let opacity = rng.pick(&[1.0, 1.0, 1.0, 0.7, 0.5, 0.498, 0.2, 0.0]);
        let parent = if groups > 0 && rng.range(0, 1) == 0 {
            format!(r#", "parent": "g{}""#, rng.range(0, groups - 1))
        } else {
            String::new()
        };
        objects.push(format!(
            r##"{{ "id": "s{i}", "type": "polygon", "z": {}, "layer": {}, "outline": false, "opacity": {opacity}, "fill": "#{:06x}", "profile": [{}]{parent} }}"##,
            rng.range(0, 2),
            rng.range(0, 3),
            rng.next() & 0xff_ffff,
            profile.join(", ")
        ));
    }
    if rng.range(0, 2) > 0 {
        objects.push(
            r##"{ "id": "name", "type": "label", "text": "flat", "pos": [0.4, 0.4], "fill": "#ffffff", "stroke": "#000000",
                  "strokePx": 1, "font": { "family": "Poppins", "weight": 600, "size": 14 } }"##
                .to_string(),
        );
    }
    parse(&format!(
        r##"{{ "format": "flatshade/0.1", "meta": {{ "width": 128, "height": 96, "duration": 2.0, "fps": 30 }},
              "style": {{ "background": "#10142e", "outline": {{ "color": "#0b0d22", "px": 1.5 }} }},
              "camera": {{ "fov": 30, "position": [0, 3, 30], "target": [0, 3, 0], "near": 1, "far": 200 }},
              "objects": [{}], "timeline": [{}] }}"##,
        objects.join(",\n"),
        events.join(",\n")
    ))
}

/// Asserts that `renderer`, whatever it drew before, gives the ids and entities of a whole render.
fn assert_same(renderer: &mut Renderer, scene: &Scene, t: f64, size: (u32, u32), what: &str) {
    let options = RenderOptions {
        samples: 1,
        size: Some(size),
        ..RenderOptions::default()
    };
    let (mut whole, mut ids) = (Frame::default(), Frame::default());
    Renderer::new().render(scene, t, &options, &mut whole);
    renderer.render_ids(scene, t, Some(size), &mut ids);
    assert_eq!((ids.width, ids.height), size, "{what}");
    assert!(ids.ids == whole.ids, "{what}: the ids differ");
    assert_eq!(ids.entities, whole.entities, "{what}");

    let mut counts = vec![0; whole.entities.len() + 1];
    whole.ids.iter().for_each(|&id| counts[id as usize] += 1);
    assert_eq!(ids.pixel_counts(), counts[1..], "{what}: pixel counts");
}

#[test]
fn the_ids_are_those_of_a_render_with_one_sample() {
    let mut rng = Rng(0x1D5);
    let mut renderer = Renderer::new();
    for name in FIXTURES {
        let scene = fixture(name);
        for k in 0..12 {
            let t = rng.unit() * scene.duration();
            let size = rng.pick(&[(97, 131), (64, 64), (200, 120), (3, 90)]);
            assert_same(
                &mut renderer,
                &scene,
                t,
                size,
                &format!("{name}, {k}: {t} s at {size:?}"),
            );
        }
    }
}

#[test]
fn flat_scenes_have_the_same_ids_too() {
    let mut rng = Rng(0xF1A7);
    let mut renderer = Renderer::new();
    let mut owners = BTreeSet::new();
    for round in 0..150 {
        let scene = flat_scene(&mut rng);
        for k in 0..4 {
            let t = rng.pick(&[0.0, 2.0, rng_time(round, k)]);
            let size = rng.pick(&[(128, 96), (320, 240), (61, 47), (16, 16)]);
            assert_same(
                &mut renderer,
                &scene,
                t,
                size,
                &format!("scene {round}: {t} s at {size:?}"),
            );
            let mut frame = Frame::default();
            renderer.render_ids(&scene, t, Some(size), &mut frame);
            owners.insert(frame.pixel_counts().iter().filter(|&&n| n > 0).count());
        }
    }
    assert!(
        owners.len() > 15,
        "scenes with few and with many visible shapes: {owners:?}"
    );
}

fn rng_time(round: u64, k: u64) -> f64 {
    Rng(round * 10 + k).unit() * 2.0
}

#[test]
fn many_times_come_in_order_on_any_number_of_threads() {
    let scene = fixture("workout.json");
    // not in order, and one of them twice
    let times: Vec<f64> = (0..40).map(|k| (k * 17 % 39) as f64 / 13.0).collect();
    let all = |threads: usize| {
        let mut got = Vec::new();
        let work = |i: usize, frame: &mut Frame| (i, frame.ids.clone(), frame.entities.clone());
        let done: Result<(), String> =
            ids_in_order(&scene, Some((80, 120)), &times, threads, work, |i, item| {
                assert_eq!(i, item.0);
                got.push(item);
                Ok(())
            });
        done.unwrap();
        got
    };
    let one = all(1);
    assert_eq!(
        one.iter().map(|x| x.0).collect::<Vec<_>>(),
        (0..40).collect::<Vec<_>>()
    );
    for threads in [2, 5, 16] {
        assert!(all(threads) == one, "{threads} threads");
    }
    // the sink can stop it
    let mut seen = 0;
    let stopped = ids_in_order(
        &scene,
        Some((80, 120)),
        &times,
        4,
        |i, _| i,
        |i, _| {
            seen += 1;
            if i == 6 {
                Err("enough")
            } else {
                Ok(())
            }
        },
    );
    assert_eq!((stopped, seen), (Err("enough"), 7));
}

#[test]
fn the_check_reports_the_same_on_any_number_of_threads() {
    let options = CheckOptions {
        step: 1.0 / 30.0,
        ..CheckOptions::default()
    };
    let mut rng = Rng(0xC4EC);
    let mut scenes: Vec<(String, Scene)> = FIXTURES
        .map(|name| (name.to_string(), fixture(name)))
        .into();
    scenes.extend((0..6).map(|k| (format!("flat scene {k}"), flat_scene(&mut rng))));
    let mut findings = 0;
    for (name, scene) in &scenes {
        let one = check(scene, &options);
        findings += one.findings.len();
        for threads in [2, 3, 8, 100] {
            assert_eq!(
                check_on_threads(scene, &options, threads),
                one,
                "{name}, {threads} threads"
            );
        }
    }
    assert!(findings > 20, "scenes with faults: {findings} findings");
}

#[cfg(feature = "cli")]
#[test]
fn the_command_writes_a_line_of_json_and_the_buffers() {
    let path = crate_dir().join("tests/fixtures/small.json");
    let ids = |options: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_flatshade"))
            .args(["ids", path.to_str().unwrap()])
            .args(options)
            .output()
            .unwrap();
        (
            out.status.code().unwrap(),
            out.stdout,
            String::from_utf8(out.stderr).unwrap(),
        )
    };
    let scene = fixture("small.json");
    let times = [0.0, 1.2, 0.55];
    for (options, size, rows) in [
        (&["--at", "0,1.2,0.55"][..], (96, 128), 0..128),
        (
            &[
                "--at",
                "0,1.2,0.55",
                "--threads",
                "1",
                "--size",
                "48x64",
                "--rows",
                "10:33",
            ],
            (48, 64),
            10..33,
        ),
    ] {
        let (code, out, messages) = ids(options);
        assert_eq!(code, 0, "{messages}");
        let line = out.iter().position(|&b| b == b'\n').unwrap();
        let head: serde_json::Value = serde_json::from_slice(&out[..line]).unwrap();
        assert_eq!(
            (head["width"].as_u64(), head["height"].as_u64()),
            (Some(size.0), Some(size.1))
        );
        assert_eq!(head["rows"], serde_json::json!([rows.start, rows.end]));
        assert_eq!(head["times"], serde_json::json!(times));
        let mut rest = &out[line + 1..];
        for t in times {
            let mut frame = Frame::default();
            Renderer::new().render_ids(&scene, t, Some((size.0 as u32, size.1 as u32)), &mut frame);
            for (n, (e, json)) in frame
                .entities
                .iter()
                .zip(head["entities"].as_array().unwrap())
                .enumerate()
            {
                assert_eq!(
                    (json["id"].as_str(), json["value"].as_u64()),
                    (Some(&e.id[..]), Some(n as u64 + 1))
                );
            }
            let width = size.0 as usize;
            let want: Vec<u8> = (frame.entities.iter().map(|e| u8::from(e.drawn)))
                .chain(
                    frame.ids[rows.start * width..rows.end * width]
                        .iter()
                        .flat_map(|id| id.to_le_bytes()),
                )
                .collect();
            let (got, next) = rest.split_at(want.len());
            assert!(got == want, "{options:?} at {t} s");
            rest = next;
        }
        assert!(rest.is_empty(), "nothing follows the last buffer");
    }
    for (options, says) in [
        (&[][..], "--at"),
        (&["--at", "2.5"], "from 0 to 2"),
        (&["--at", "1", "--rows", "5:5"], "--rows"),
        (&["--at", "1", "--rows", "0:129"], "--rows"),
        (&["--at", "1", "--size", "0x4"], "--size"),
    ] {
        let (code, out, messages) = ids(options);
        assert!(
            code == 2 && out.is_empty() && messages.contains(says),
            "{options:?}: exit {code}, {messages}"
        );
    }
}
