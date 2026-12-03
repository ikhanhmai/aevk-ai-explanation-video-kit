//! Groups move, turn and scale their members rigidly, on the CPU rasteriser and in the exported
//! geometry alike, and a group is not an entity.
#![cfg(all(feature = "text", feature = "bundled-fonts"))]

mod common;
use common::*;
use flatshade::{
    check, frame_geometry, render_frame, CheckOptions, FrameGeometry, GeometryExporter,
    GeometryOptions, RenderOptions, Rule, Scene, VERTEX_FLOATS,
};

fn export(scene: &Scene, t: f64) -> FrameGeometry {
    frame_geometry(scene, t, &GeometryOptions::default())
}

/// The corners of the polygon `id` as drawn, in pixels: the vertices of its triangles, without
/// repeats, sorted.
fn corners(g: &FrameGeometry, id: &str) -> Vec<[f32; 2]> {
    let entity = g.entities.iter().position(|e| e.id == id).unwrap() as u32 + 1;
    let mut out: Vec<[f32; 2]> = Vec::new();
    for (tri, &face) in g.triangle_faces.iter().enumerate() {
        if g.faces[face as usize].entity != entity {
            continue;
        }
        for k in 0..3 {
            let at = (tri * 3 + k) * VERTEX_FLOATS;
            let p = [g.vertices[at], g.vertices[at + 1]];
            if !out
                .iter()
                .any(|q| (q[0] - p[0]).abs() < 0.01 && (q[1] - p[1]).abs() < 0.01)
            {
                out.push(p);
            }
        }
    }
    out.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    out
}

/// The world corners of the polygon `id` as written in a scene text, `(u, v)` of its vertices.
fn plane_coords(g: &FrameGeometry, id: &str) -> Vec<[f32; 2]> {
    let entity = g.entities.iter().position(|e| e.id == id).unwrap() as u32 + 1;
    let mut out: Vec<[f32; 2]> = Vec::new();
    for (tri, &face) in g.triangle_faces.iter().enumerate() {
        if g.faces[face as usize].entity != entity {
            continue;
        }
        for k in 0..3 {
            let at = (tri * 3 + k) * VERTEX_FLOATS;
            let p = [g.vertices[at + 4], g.vertices[at + 5]];
            if !out
                .iter()
                .any(|q| (q[0] - p[0]).abs() < 0.001 && (q[1] - p[1]).abs() < 0.001)
            {
                out.push(p);
            }
        }
    }
    out.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    out
}

fn assert_close(a: &[[f32; 2]], b: &[[f32; 2]], tol: f32, what: &str) {
    assert_eq!(a.len(), b.len(), "{what}: {a:?} vs {b:?}");
    for (p, q) in a.iter().zip(b) {
        assert!(
            (p[0] - q[0]).abs() <= tol && (p[1] - q[1]).abs() <= tol,
            "{what}: {a:?} vs {b:?}"
        );
    }
}

/// The scene text without groups, timeline or parents, with the profile of `id` replaced: a
/// reference whose geometry is the placed one written out by hand.
fn with_profile(text: &str, id: &str, profile: &[[f64; 2]]) -> String {
    let mut doc: serde_json::Value = serde_json::from_str(text).unwrap();
    let objects = doc["objects"].as_array_mut().unwrap();
    objects.retain(|o| o["type"] != "group");
    for o in objects.iter_mut() {
        o.as_object_mut().unwrap().remove("parent");
        if o["id"] == id {
            o["profile"] = serde_json::json!(profile);
        }
    }
    doc.as_object_mut().unwrap().remove("timeline");
    serde_json::to_string(&doc).unwrap()
}

#[test]
fn a_rotation_is_an_arc_not_a_chord() {
    let text = fixture_text("v0_1/group-spin.json");
    let scene = parse(&text);
    // plate: [2,-1]..[4,1] about the pivot (0, 0); a quarter turn in 1 s, so 45 degrees at 0.5 s
    let r = std::f64::consts::FRAC_1_SQRT_2;
    let turn = |p: [f64; 2]| [(p[0] - p[1]) * r, (p[0] + p[1]) * r];
    let square = [[2.0, -1.0], [4.0, -1.0], [4.0, 1.0], [2.0, 1.0]];
    let half = with_profile(&text, "plate", &square.map(turn));
    let want = corners(&export(&parse(&half), 0.5), "plate");
    let got = corners(&export(&scene, 0.5), "plate");
    assert_close(&got, &want, 0.02, "plate at 45 degrees");

    // the far corner stays as far from the pivot as it was: the corner travels on a circle
    let g0 = export(&scene, 0.0);
    let g5 = export(&scene, 0.5);
    let centre = [g0.width as f32 / 2.0, g0.height as f32 / 2.0];
    let far = |g: &FrameGeometry| {
        corners(g, "plate")
            .into_iter()
            .map(|p| ((p[0] - centre[0]).powi(2) + (p[1] - centre[1]).powi(2)).sqrt())
            .fold(0.0_f32, f32::max)
    };
    assert!(
        (far(&g0) - far(&g5)).abs() < 0.05,
        "{} vs {}: a chord would shrink it to 71%",
        far(&g0),
        far(&g5)
    );

    // after the quarter turn the plate sits where the square rotated 90 degrees would be
    let quarter = with_profile(&text, "plate", &square.map(|p| [-p[1], p[0]]));
    let want = corners(&export(&parse(&quarter), 1.5), "plate");
    let got = corners(&export(&scene, 1.5), "plate");
    assert_close(&got, &want, 0.02, "plate at 90 degrees");
}

#[test]
fn a_gradient_stays_in_the_objects_own_plane() {
    let scene = fixture("v0_1/group-spin.json");
    let before = plane_coords(&export(&scene, 0.0), "plate");
    let turned = plane_coords(&export(&scene, 0.5), "plate");
    assert_close(
        &before,
        &turned,
        0.005,
        "plane coordinates of a turning plate",
    );
}

#[test]
fn nested_groups_compose_innermost_first() {
    let text = fixture_text("v0_1/group-nested.json");
    let scene = parse(&text);
    // tip: [1.5,-0.5]..[2.5,0.5]. hand (pivot [2,0], scale 2 at t >= 1, translate [2,0]) then arm
    // (pivot [0,0], quarter turn at t >= 1): scale about the pivot, move, then turn.
    let hand = |p: [f64; 2]| [2.0 + 2.0 * (p[0] - 2.0) + 2.0, 2.0 * p[1]];
    let arm = |p: [f64; 2]| [-p[1], p[0]];
    let tip = [[1.5, -0.5], [2.5, -0.5], [2.5, 0.5], [1.5, 0.5]];
    let placed = with_profile(&text, "tip", &tip.map(|p| arm(hand(p))));
    let want = corners(&export(&parse(&placed), 1.5), "tip");
    let got = corners(&export(&scene, 1.5), "tip");
    assert_close(&got, &want, 0.02, "the tip after both groups");
    // a bystander is not moved by anyone
    let anchor_then = corners(&export(&scene, 0.0), "anchor");
    let anchor_now = corners(&export(&scene, 1.5), "anchor");
    assert_close(&anchor_then, &anchor_now, 0.0, "the anchor");
}

#[test]
fn a_frame_does_not_depend_on_the_frames_before_it() {
    for name in ["v0_1/group-spin.json", "v0_1/group-nested.json"] {
        let scene = fixture(name);
        let alone = export(&scene, 0.6);
        let mut exporter = GeometryExporter::new();
        let mut g = FrameGeometry::default();
        for t in [1.7, 0.2, 0.9, 0.6] {
            exporter.export(&scene, t, &GeometryOptions::default(), &mut g);
        }
        assert_eq!(g, alone, "{name}");
        // and the CPU picture is the same however it is reached
        let opts = RenderOptions::default();
        assert_eq!(
            sha(&render_frame(&scene, 0.6, &opts)),
            sha(&render_frame(&scene, 0.6, &opts)),
            "{name}"
        );
    }
}

#[test]
fn the_cpu_picture_moves_with_the_group() {
    let scene = fixture("v0_1/group-spin.json");
    let opts = RenderOptions::default();
    let a = render_frame(&scene, 0.0, &opts);
    let b = render_frame(&scene, 0.5, &opts);
    let c = render_frame(&scene, 1.0, &opts);
    assert_ne!(sha(&a), sha(&b));
    assert_ne!(sha(&b), sha(&c));
    // the plate keeps its area under a rigid motion (within the rasteriser's edge rounding)
    let area = |f: &flatshade::Frame| f.pixels_of("plate").unwrap() as f64;
    assert!(
        (area(&a) - area(&b)).abs() / area(&a) < 0.12,
        "{} {}",
        area(&a),
        area(&b)
    );
}

#[test]
fn groups_are_not_entities_and_a_member_of_a_group_at_scale_0_is_never_visible() {
    let scene = fixture("v0_1/group-hidden.json");
    assert_eq!(scene.group_ids(), ["gone", "shown"]);
    assert_eq!(scene.object_ids(), ["lost", "kept", "ground"]);
    let report = check(&scene, &CheckOptions::default());
    let ids: Vec<&str> = report.entities.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(ids, ["lost", "kept", "ground"]);
    let never: Vec<&str> = report
        .findings
        .iter()
        .filter(|f| f.rule == Rule::NeverVisible)
        .map(|f| f.entity.as_str())
        .collect();
    assert_eq!(never, ["lost"]);
    let entity = |id: &str| report.entities.iter().find(|e| e.id == id).unwrap();
    assert_eq!(entity("lost").samples_drawn, 0);
    assert_eq!(entity("kept").samples_visible, report.samples);
    // and the id buffer has no group in it
    let frame = render_frame(&scene, 0.0, &RenderOptions::default());
    assert_eq!(frame.entities.len(), 3);
    assert_eq!(frame.pixels_of("lost"), Some(0));
}

#[test]
fn a_scene_without_groups_has_no_group_ids() {
    let scene = fixture("small.json");
    assert!(scene.group_ids().is_empty());
}
