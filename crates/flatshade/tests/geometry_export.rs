//! The exported geometry is the geometry the CPU rasteriser draws: same triangles, same entities,
//! no state kept between frames.
#![cfg(all(feature = "text", feature = "bundled-fonts"))]

mod common;
use common::*;
use flatshade::{
    frame_geometry, render_frame, EntityKind, FrameGeometry, GeomPaintShape, GeometryExporter,
    GeometryOptions, RenderOptions, Scene, FACE_WORDS, VERTEX_FLOATS,
};

fn export(scene: &Scene, t: f64) -> FrameGeometry {
    frame_geometry(scene, t, &GeometryOptions::default())
}

#[test]
fn the_tables_fit_the_triangles() {
    for (scene, t) in [
        (fixture("small.json"), 1.2),
        (fixture("v0_1/gradients.json"), 0.9),
        (example_scene(), 1.9),
    ] {
        let g = export(&scene, t);
        assert!(g.triangle_count() > 0);
        assert_eq!(g.vertices.len(), g.triangle_count() * 3 * VERTEX_FLOATS);
        assert_eq!(g.face_words().len(), g.faces.len() * FACE_WORDS);
        assert!(g.vertices.iter().all(|v| v.is_finite()));
        let mut drawn = vec![false; g.entities.len()];
        let mut opaque_done = false;
        for &f in &g.triangle_faces {
            let face = &g.faces[f as usize];
            assert!(face.entity >= 1 && face.entity as usize <= g.entities.len());
            drawn[face.entity as usize - 1] = true;
            // opaque triangles first, then overlays
            assert!(
                !(opaque_done && !face.overlay),
                "an opaque triangle after an overlay"
            );
            opaque_done |= face.overlay;
            if let Some(p) = face.paint {
                assert!((p as usize) < g.paints.len());
            }
        }
        for (e, d) in g.entities.iter().zip(&drawn) {
            if e.kind != EntityKind::Label && e.kind != EntityKind::Captions {
                assert_eq!(e.drawn, *d, "{}", e.id);
            } else {
                assert!(
                    !e.drawn && !d,
                    "text is never part of the geometry: {}",
                    e.id
                );
            }
        }
    }
}

/// Renders the opaque triangles with a depth buffer at one sample per pixel and returns the
/// entity on top at each pixel centre, 0 for none, `u16::MAX` where an overlay triangle is.
fn naive_ids(g: &FrameGeometry) -> Vec<u16> {
    let (w, h) = (g.width as usize, g.height as usize);
    let mut ids = vec![0u16; w * h];
    let mut depth = vec![f32::INFINITY; w * h];
    let mut overlaid = vec![false; w * h];
    for (ti, &f) in g.triangle_faces.iter().enumerate() {
        let face = &g.faces[f as usize];
        let v = |k: usize| {
            let o = (ti * 3 + k) * VERTEX_FLOATS;
            &g.vertices[o..o + 3]
        };
        let (a, b, c) = (v(0), v(1), v(2));
        let area = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
        if area == 0.0 {
            continue;
        }
        let x0 = a[0].min(b[0]).min(c[0]).floor().max(0.0) as usize;
        let x1 = (a[0].max(b[0]).max(c[0]).ceil() as usize).min(w);
        let y0 = a[1].min(b[1]).min(c[1]).floor().max(0.0) as usize;
        let y1 = (a[1].max(b[1]).max(c[1]).ceil() as usize).min(h);
        for y in y0..y1 {
            for x in x0..x1 {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let l0 = ((b[0] - px) * (c[1] - py) - (c[0] - px) * (b[1] - py)) / area;
                let l1 = ((c[0] - px) * (a[1] - py) - (a[0] - px) * (c[1] - py)) / area;
                let l2 = 1.0 - l0 - l1;
                if l0 < 0.0 || l1 < 0.0 || l2 < 0.0 {
                    continue;
                }
                let z = l0 * a[2] + l1 * b[2] + l2 * c[2];
                let i = y * w + x;
                if face.overlay {
                    overlaid[i] = true;
                } else if z < depth[i] {
                    depth[i] = z;
                    ids[i] = face.entity as u16;
                }
            }
        }
    }
    for (id, over) in ids.iter_mut().zip(&overlaid) {
        if *over {
            *id = u16::MAX;
        }
    }
    ids
}

#[test]
fn the_triangles_cover_the_pixels_the_cpu_rasteriser_gives_to_each_entity() {
    for (name, scene, t, size) in [
        ("small", fixture("small.json"), 1.2, (96, 128)),
        ("layers", fixture("layers.json"), 0.5, (90, 160)),
        ("press", example_scene(), 1.9, (135, 240)),
    ] {
        let opts = RenderOptions {
            size: Some(size),
            ..RenderOptions::default()
        };
        let frame = render_frame(&scene, t, &opts);
        let g = frame_geometry(&scene, t, &GeometryOptions { size: Some(size) });
        assert_eq!((g.width, g.height), (frame.width, frame.height));
        let ids = naive_ids(&g);
        let (mut same, mut compared) = (0usize, 0usize);
        for (mine, cpu) in ids.iter().zip(&frame.ids) {
            let kind = match *cpu as usize {
                0 => None,
                n => Some(frame.entities[n - 1].kind),
            };
            if *mine == u16::MAX || matches!(kind, Some(EntityKind::Label | EntityKind::Captions)) {
                continue;
            }
            compared += 1;
            same += usize::from(mine == cpu);
        }
        let share = same as f64 / compared as f64;
        assert!(
            share >= 0.995,
            "{name}: {same} of {compared} pixels agree ({share:.4})"
        );
    }
}

#[test]
fn geometry_has_no_history() {
    let scene = fixture("v0_1/gradients.json");
    let alone = export(&scene, 0.6);
    let mut exporter = GeometryExporter::new();
    let mut out = FrameGeometry::default();
    exporter.export(&scene, 1.7, &GeometryOptions::default(), &mut out);
    exporter.export(&scene, 0.2, &GeometryOptions::default(), &mut out);
    exporter.export(&scene, 0.6, &GeometryOptions::default(), &mut out);
    assert_eq!(out, alone);
    // a time outside the scene is brought inside, as in the CPU renderer
    assert_eq!(export(&scene, -3.0), export(&scene, 0.0));
    assert_eq!(export(&scene, f64::NAN), export(&scene, 0.0));
    assert_eq!(export(&scene, 99.0), export(&scene, scene.duration()));
}

#[test]
fn the_look_keys_and_gradients_reach_the_tables() {
    let scene = fixture("v0_1/gradients.json");
    let g = export(&scene, 0.0);
    let entity = |id: &str| g.entities.iter().find(|e| e.id == id).unwrap();
    assert_eq!((entity("sun").emit, entity("sun").soft), (0.8, 6.0));
    assert!(!entity("sun").outline);
    assert_eq!(entity("post").emit, 0.5);
    assert_eq!(entity("ground").outline_style, None);
    assert_eq!(
        entity("block").outline_style,
        Some(([0x2b, 0x1d, 0x5a], 2.5))
    );
    assert_eq!(g.outline_px, 1.5);
    assert_eq!(g.paints.len(), 3, "sky, sun and push have a gradient");

    let sky_face = g
        .faces
        .iter()
        .find(|f| f.paint.is_some() && g.entities[f.entity as usize - 1].id == "sky")
        .unwrap();
    let paint = &g.paints[sky_face.paint.unwrap() as usize];
    assert_eq!(
        paint.shape,
        GeomPaintShape::Linear {
            from: [0.0, -12.0],
            to: [0.0, 22.0]
        }
    );
    assert_eq!(paint.stops.len(), 3);
    assert_eq!(paint.stops[1], (0.55, [0x7b, 0x43, 0x97]));

    // the gradient measures world x and y: the vertices of the sky carry them
    let mut seen_y = Vec::new();
    for (ti, &f) in g.triangle_faces.iter().enumerate() {
        if g.faces[f as usize].paint == sky_face.paint {
            for k in 0..3 {
                let o = (ti * 3 + k) * VERTEX_FLOATS;
                seen_y.push(g.vertices[o + 5]);
                assert!(g.vertices[o + 3] > 0.0, "camera depth is positive");
            }
        }
    }
    assert!(seen_y
        .iter()
        .all(|y| (y + 12.0).abs() < 1e-3 || (y - 22.0).abs() < 1e-3));

    // lengths in pixels follow the frame size, as they do in the CPU renderer
    let big = frame_geometry(
        &scene,
        0.0,
        &GeometryOptions {
            size: Some((192, 256)),
        },
    );
    assert_eq!(big.outline_px, 3.0);
    assert_eq!(big.entities[1].soft, 12.0);
    assert_eq!(big.entities[3].outline_style.map(|(_, px)| px), Some(5.0));
}

#[test]
fn a_gradient_tween_moves_the_stops_and_keeps_the_shape() {
    let scene = fixture("v0_1/gradients.json");
    let sky = |t: f64| {
        let g = export(&scene, t);
        let face = g
            .faces
            .iter()
            .find(|f| f.paint.is_some() && g.entities[f.entity as usize - 1].id == "sky")
            .unwrap();
        g.paints[face.paint.unwrap() as usize].clone()
    };
    let (start, mid, end) = (sky(0.4), sky(0.9), sky(1.4));
    assert_eq!(start.stops[0].1, [0x1d, 0x2b, 0x64]);
    assert_eq!(end.stops[0].1, [0x0f, 0x20, 0x27]);
    assert_eq!(mid.shape, start.shape);
    // halfway of a linear tween: offset 0.55 -> 0.5 is 0.525, colours halfway (within rounding)
    assert!((mid.stops[1].0 - 0.525).abs() < 1e-9);
    for k in 0..3 {
        let (a, b, m) = (
            start.stops[0].1[k] as i32,
            end.stops[0].1[k] as i32,
            mid.stops[0].1[k] as i32,
        );
        assert!((m - (a + b) / 2).abs() <= 1, "channel {k}: {a} {b} {m}");
    }
}

#[test]
fn the_tables_document_reads_back() {
    let scene = fixture("v0_1/gradients.json");
    let g = export(&scene, 0.0);
    let doc = g.tables_json();
    assert_eq!(doc["width"], 96);
    assert_eq!(doc["background"], "#10142e");
    assert_eq!(doc["entities"].as_array().unwrap().len(), 7);
    assert_eq!(doc["entities"][1]["id"], "sun");
    assert_eq!(doc["entities"][3]["outlineStyle"]["color"], "#2b1d5a");
    assert_eq!(doc["paints"][0]["kind"], "linear");
    assert_eq!(doc["paints"][1]["kind"], "radial");
    assert_eq!(doc["paints"][0]["stops"][1][1], "#7b4397");
}

/// A scene with a moving group of two objects, a nested group, a free object and a label, under
/// a camera that pans.
const ANCHOR_SCENE: &str = r##"{
  "format": "flatshade/0.1",
  "meta": { "width": 320, "height": 180, "duration": 2, "fps": 30 },
  "style": { "background": "#000000", "outline": { "color": "#111111", "px": 1 } },
  "camera": { "fov": 40, "position": [0, 0, 30], "target": [0, 0, 0] },
  "objects": [
    { "id": "fish", "type": "group", "pivot": [1, 1, 0] },
    { "id": "tail", "type": "group", "pivot": [-2, 0, 0], "parent": "fish" },
    { "id": "body", "type": "polygon", "z": 0, "parent": "fish",
      "profile": [[-1, -1], [2, -1], [2, 1], [-1, 1]], "fill": "#ff0000" },
    { "id": "fin", "type": "polygon", "z": 0, "parent": "tail",
      "profile": [[-3, -1], [-2, -1], [-2, 1]], "fill": "#00ff00" },
    { "id": "rock", "type": "polygon", "z": -4,
      "profile": [[-6, -6], [-4, -6], [-4, -4]], "fill": "#0000ff" },
    { "id": "name", "type": "label", "text": "fish", "pos": [0.5, 0.1],
      "font": { "family": "Poppins", "weight": 800, "size": 20 },
      "fill": "#ffffff", "stroke": "#000000", "strokePx": 2 }
  ],
  "timeline": [
    { "do": "camera-move", "at": 0, "dur": 2, "to": { "position": [3, 0, 30], "target": [3, 0, 0] } },
    { "do": "tween", "target": "fish", "prop": "translate", "to": [5, 2, 0], "at": 0, "dur": 2 },
    { "do": "tween", "target": "fish", "prop": "rotate", "to": 30, "at": 0, "dur": 2 },
    { "do": "tween", "target": "tail", "prop": "rotate", "to": 40, "at": 0, "dur": 2 }
  ]
}"##;

#[test]
fn every_object_of_a_group_carries_the_same_anchor_and_a_free_object_its_depth() {
    let scene = parse(ANCHOR_SCENE);
    for t in [0.0, 0.7, 1.3, 2.0] {
        let g = export(&scene, t);
        assert_eq!(g.anchors.len(), g.entities.len());
        let id = |name: &str| g.entities.iter().position(|e| e.id == name).unwrap();
        let (body, fin, rock, label) = (id("body"), id("fin"), id("rock"), id("name"));
        // the nested group's object follows the outermost group's pivot, like the body
        assert_eq!(g.anchors[body], g.anchors[fin], "t={t}");
        assert!(g.anchors[body].is_some());
        assert!(g.anchors[rock].is_some());
        assert_eq!(g.anchors[label], None);
    }
    // the free object's anchor moves with the camera pan, the group's with the group as well
    let (a, b) = (export(&scene, 0.0), export(&scene, 2.0));
    let rock = a.entities.iter().position(|e| e.id == "rock").unwrap();
    let body = a.entities.iter().position(|e| e.id == "body").unwrap();
    let dx = |i: usize| b.anchors[i].unwrap()[0] - a.anchors[i].unwrap()[0];
    assert!(dx(rock) < -1.0, "the pan moves the rock left: {}", dx(rock));
    assert!(
        dx(body) > 1.0,
        "the fish swims right faster than the pan: {}",
        dx(body)
    );
    // the anchors are not in the tables document, so the geometry digests keep their bytes
    assert!(a.tables_json()["entities"][0].get("anchor").is_none());
}
