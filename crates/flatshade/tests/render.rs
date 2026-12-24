//! Rendering: near-plane clipping, frame sizes, time handling.
#![cfg(all(feature = "text", feature = "bundled-fonts"))]

mod common;
use common::*;
use flatshade::{render_frame, Antialiasing, Frame, RenderOptions, Renderer};

fn quick() -> RenderOptions {
    RenderOptions {
        samples: 2,
        ..RenderOptions::default()
    }
}

#[test]
fn a_close_three_quarter_view_keeps_every_layer() {
    let text = fixture_text("layers.json");
    let scene = parse(&text);

    // The premise: the wide layers reach behind the near plane while their visible part is in
    // front of it, so their triangles must be clipped, not dropped.
    let (pos, target, near): ([f64; 3], [f64; 3], f64) =
        ([64.0, 30.0, 56.0], [-6.0, -6.0, -25.0], 36.0);
    assert!(text.contains(r#""position": [64, 30, 56], "target": [-6, -6, -25], "near": 36"#));
    let d = [target[0] - pos[0], target[1] - pos[1], target[2] - pos[2]];
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    let depth = |p: [f64; 3]| {
        ((p[0] - pos[0]) * d[0] + (p[1] - pos[1]) * d[1] + (p[2] - pos[2]) * d[2]) / len
    };
    assert!(
        depth([90.0, 0.0, 0.0]) < near,
        "a corner of the deck is behind the near plane"
    );
    assert!(
        depth([-90.0, 0.0, -60.0]) > near,
        "and the opposite corner is in front of it"
    );

    let frame = render_frame(&scene, 0.0, &RenderOptions::default());
    assert_well_formed(&frame, "layers");
    let counts = frame.pixel_counts();
    for (e, n) in frame.entities.iter().zip(&counts) {
        assert!(e.drawn, "{} must be drawn", e.id);
        assert!(*n > 150, "{} owns only {n} pixels", e.id);
    }

    // The same picture must come out when the layers end at x = 60 instead of 90: the part beyond
    // is far outside the frame, and without it nothing crosses the near plane.
    let trimmed = text.replace("[90,", "[60,");
    assert_ne!(trimmed, text);
    assert!(depth([60.0, 0.0, 0.0]) > near);
    let reference = render_frame(&parse(&trimmed), 0.0, &RenderOptions::default());
    for ((e, a), b) in frame
        .entities
        .iter()
        .zip(&counts)
        .zip(reference.pixel_counts())
    {
        let diff = (*a as i64 - b as i64).abs();
        assert!(
            diff <= 2 + b as i64 / 200,
            "{}: {a} pixels clipped, {b} in the reference",
            e.id
        );
    }
    let differing = frame
        .rgba
        .chunks_exact(4)
        .zip(reference.rgba.chunks_exact(4))
        .filter(|(p, q)| p != q)
        .count();
    assert!(
        differing * 500 <= frame.ids.len(),
        "{differing} pixels differ from the reference"
    );
}

#[test]
fn a_camera_inside_the_scene_still_renders() {
    // the close-up at the end of the workout scene puts geometry on both sides of the near plane
    let scene = fixture("workout.json");
    let frame = render_frame(&scene, 2.9, &quick());
    assert_well_formed(&frame, "close-up");
    let ground = frame.pixels_of("ground").unwrap();
    assert!(
        ground > 1000,
        "the ground must not vanish in the close-up ({ground} pixels)"
    );
    assert!(frame.pixels_of("block").unwrap() > 1000);
}

#[test]
fn any_frame_size_renders_including_sizes_that_are_not_multiples_of_eight() {
    let scene = fixture("workout.json");
    let mut renderer = Renderer::new();
    let mut frame = Frame::default();
    for (w, h) in [
        (1, 1),
        (1, 9),
        (9, 1),
        (7, 9),
        (8, 8),
        (33, 17),
        (100, 135),
        (161, 241),
        (255, 257),
    ] {
        for aa in [Antialiasing::Full, Antialiasing::Adaptive] {
            let opts = RenderOptions {
                size: Some((w, h)),
                antialiasing: aa,
                samples: 3,
                ..RenderOptions::default()
            };
            for t in [0.0, 0.7, 1.393, 2.9] {
                renderer.render(&scene, t, &opts, &mut frame);
                assert_eq!((frame.width, frame.height), (w, h));
                assert_well_formed(&frame, &format!("{w}x{h} {aa:?} t={t}"));
            }
        }
    }
}

#[test]
fn a_scene_declared_at_an_odd_size_renders_at_that_size() {
    // 1080x1350 is a common 4:5 format; 1350 is not a multiple of 8
    let text = fixture_text("workout.json").replace(
        "\"width\": 160, \"height\": 240",
        "\"width\": 1080, \"height\": 1350",
    );
    let scene = parse(&text);
    assert_eq!((scene.width(), scene.height()), (1080, 1350));
    let frame = render_frame(
        &scene,
        1.0,
        &RenderOptions {
            samples: 1,
            ..RenderOptions::default()
        },
    );
    assert_eq!((frame.width, frame.height), (1080, 1350));
    assert_well_formed(&frame, "1080x1350");
    // the bottom rows are drawn (ground), not left over from an earlier buffer
    let last_row = &frame.ids[1349 * 1080..];
    assert!(
        last_row.iter().all(|&id| id == 1),
        "the last row must show the ground"
    );
}

#[test]
fn the_largest_frame_size_renders_and_larger_requests_are_capped() {
    let scene = fixture("layers.json");
    let opts = RenderOptions {
        size: Some((5000, 4096)),
        samples: 1,
        outlines: false,
        ..RenderOptions::default()
    };
    let frame = render_frame(&scene, 0.0, &opts);
    assert_eq!((frame.width, frame.height), (4096, 4096));
    assert_well_formed(&frame, "4096x4096");
    let zero = render_frame(
        &scene,
        0.0,
        &RenderOptions {
            size: Some((0, 0)),
            ..opts
        },
    );
    assert_eq!((zero.width, zero.height), (1, 1));
}

#[test]
fn times_outside_the_scene_are_brought_inside() {
    let scene = fixture("workout.json");
    let at = |t: f64| sha(&render_frame(&scene, t, &quick()));
    let (first, last) = (at(0.0), at(scene.duration()));
    assert_ne!(first, last);
    assert_eq!(at(-1.0), first);
    assert_eq!(at(f64::NEG_INFINITY), first);
    assert_eq!(at(f64::NAN), first);
    assert_eq!(at(scene.duration() + 5.0), last);
    assert_eq!(at(f64::INFINITY), last);

    // An event that is still running when the scene ends stops there: a later time shows the
    // last moment of the scene, not where the event would have gone on to.
    let text = fixture_text("small.json").replace(
        r#""at": 1.0, "dur": 0.8, "ease": "inOutQuad""#,
        r#""at": 1.0, "dur": 8.0, "ease": "linear""#,
    );
    assert_ne!(text, fixture_text("small.json"));
    let cut_short = parse(&text);
    let end = cut_short.duration();
    let at = |t: f64| sha(&render_frame(&cut_short, t, &quick()));
    assert_ne!(
        at(end - 0.5),
        at(end),
        "the camera is still moving at the end"
    );
    assert_eq!(at(end + 1.0), at(end));
    assert_eq!(at(end + 100.0), at(end));
    assert_eq!(at(f64::INFINITY), at(end));
}

#[test]
fn samples_outside_one_to_four_are_brought_inside() {
    let scene = fixture("small.json");
    let with = |samples: u8| {
        sha(&render_frame(
            &scene,
            0.5,
            &RenderOptions {
                samples,
                ..RenderOptions::default()
            },
        ))
    };
    assert_eq!(with(0), with(1));
    assert_eq!(with(200), with(4));
    assert_ne!(with(1), with(4));
}

#[test]
fn the_id_buffer_names_what_is_on_top() {
    let scene = fixture("small.json");
    let frame = render_frame(&scene, 1.5, &RenderOptions::default());
    let ids: Vec<&str> = frame.entities.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(ids, ["ground", "block", "push", "term", "captions"]);
    let counts = frame.pixel_counts();
    assert!(counts.iter().all(|&n| n > 0), "{counts:?}");
    assert_eq!(
        counts.iter().sum::<u32>() + frame.ids.iter().filter(|&&id| id == 0).count() as u32,
        96 * 128
    );
    // the label sits in the upper part of the frame, the captions in the lower part
    let rows_of = |entity: u16| -> Vec<usize> {
        (0..128)
            .filter(|y| frame.ids[y * 96..(y + 1) * 96].contains(&entity))
            .collect()
    };
    assert!(rows_of(4).iter().all(|&y| y < 40), "{:?}", rows_of(4));
    assert!(rows_of(5).iter().all(|&y| y > 95), "{:?}", rows_of(5));
    // text can be switched off, and then owns nothing
    let bare = render_frame(
        &scene,
        1.5,
        &RenderOptions {
            text: false,
            ..RenderOptions::default()
        },
    );
    assert_eq!(bare.pixels_of("term"), Some(0));
    assert_eq!(bare.pixels_of("captions"), Some(0));
    assert_eq!(bare.pixels_of("nothing"), None);
}

#[test]
fn an_arrow_too_small_to_have_a_shape_is_left_out() {
    let scene = fixture("small.json");
    // the arrow starts growing at 0.2 s: a moment later it is a speck smaller than its outline
    let speck = render_frame(&scene, 0.2005, &RenderOptions::default());
    let arrow = &speck.entities[2];
    assert_eq!(arrow.id, "push");
    assert!(!arrow.drawn);
    assert_eq!(speck.pixels_of("push"), Some(0));
    let grown = render_frame(&scene, 0.6, &RenderOptions::default());
    assert!(grown.entities[2].drawn);
    assert!(grown.pixels_of("push").unwrap() > 20);
}

#[test]
fn rendering_at_another_size_scales_pixel_lengths() {
    let scene = fixture("small.json");
    let small = render_frame(&scene, 1.5, &RenderOptions::default());
    let big = render_frame(
        &scene,
        1.5,
        &RenderOptions {
            size: Some((192, 256)),
            ..RenderOptions::default()
        },
    );
    for (a, b) in small.entities.iter().zip(&big.entities) {
        let (a, b) = (a.bbox.unwrap(), b.bbox.unwrap());
        for k in 0..4 {
            assert!(
                (a[k] * 2.0 - b[k]).abs() < 1.5,
                "bbox {a:?} at 1x, {b:?} at 2x"
            );
        }
    }
    let (a, b) = (
        small.pixels_of("term").unwrap() as f64,
        big.pixels_of("term").unwrap() as f64,
    );
    assert!(
        (b / a - 4.0).abs() < 0.6,
        "label area {a} px at 1x, {b} px at 2x"
    );
}

#[test]
fn text_at_the_limits_of_what_the_format_allows_renders() {
    let base = fixture_text("small.json");
    let label = r#"{ "id": "term", "type": "label", "text": "Ab", "pos": [0.5, 0.15],
      "font": { "family": "Poppins", "weight": 800, "size": 14 },"#;
    assert!(base.contains(label));
    let cases = [
        // (font size, position, extra keys)
        (
            "2000",
            "[0.5, 0.5]",
            r#""scale": 100, "letterSpacing": 1000,"#,
        ),
        ("2000", "[-100, 100]", r#""scale": 100,"#),
        (
            "0.01",
            "[0.5, 0.5]",
            r#""scale": 0.002, "letterSpacing": -100,"#,
        ),
        (
            "300",
            "[1.2, -0.3]",
            r##""shadow": { "color": "#00000001", "blur": 200, "dy": -500 },"##,
        ),
        (
            "40",
            "[0, 1]",
            r##""shadow": { "color": "#ff000080", "blur": 0, "dy": 500 },"##,
        ),
    ];
    for (size, pos, extra) in cases {
        let text = base.replace(
            label,
            &format!(
                r#"{{ "id": "term", "type": "label", "text": "Ab\n\nA  b\n", "pos": {pos}, {extra}
      "font": {{ "family": "Poppins", "weight": 800, "size": {size} }},"#
            ),
        );
        let text = text.replace("\"strokePx\": 1.5 }", "\"strokePx\": 64 }");
        // without the pop-in event, so that the label's own scale applies
        let pop = r#"{ "do": "pop-label", "target": "term", "at": 1.0, "dur": 0.3 },"#;
        assert!(text.contains(pop));
        let scene = parse(&text.replace(pop, ""));
        for t in [0.0, 1.05, 1.15, 1.9] {
            let frame = render_frame(&scene, t, &quick());
            assert_well_formed(&frame, &format!("size {size} at {pos}, t={t}"));
        }
    }
}

/// An L with arms ten units wide that slides across the frame. The diagonal of its outer corner
/// passes exactly through its inner corner.
fn sliding_l() -> String {
    let l = [[0, 0], [20, 0], [20, 10], [10, 10], [10, 20], [0, 20]];
    let at = |dx: i32, dy: i32| -> String {
        let points: Vec<String> = l
            .iter()
            .map(|v| format!("[{}, {}]", v[0] + dx, v[1] + dy))
            .collect();
        format!("[{}]", points.join(", "))
    };
    format!(
        r##"{{ "format": "flatshade/0.0",
  "meta": {{ "width": 100, "height": 100, "duration": 10, "fps": 240 }},
  "style": {{ "background": "#ffffff", "outline": {{ "color": "#000000", "px": 1 }} }},
  "camera": {{ "fov": 30, "position": [0, 0, 150], "target": [0, 0, 0] }},
  "objects": [
    {{ "id": "l", "type": "polygon", "z": 0, "fill": "#4aa3df", "profile": {} }}
  ],
  "timeline": [
    {{ "do": "morph-profile", "target": "l", "to": {}, "at": 0, "dur": 10, "ease": "linear" }}
  ] }}"##,
        at(-30, -25),
        at(0, -8)
    )
}

#[test]
fn a_moving_l_shape_never_grows_a_triangle_across_its_notch() {
    // Rounding puts the inner corner a hair to one side of that diagonal in some frames. The
    // triangulation must not then cut an ear straight through the corner: frame 533 of this very
    // scene used to show the L with half its notch filled in.
    let scene = parse(&sliding_l());
    assert_eq!(scene.frame_count(), 2400);
    let opts = RenderOptions {
        samples: 1,
        outlines: false,
        text: false,
        ..RenderOptions::default()
    };
    // pixels per world unit for this camera: half the frame height over tan(15 degrees) * 150
    let k = 50.0 / (libm_tan_15() * 150.0);
    let mut renderer = Renderer::new();
    let mut frame = Frame::default();
    for i in 0..2400usize {
        let t = i as f64 / 240.0;
        renderer.render(&scene, t, &opts, &mut frame);
        let (ox, oy) = (-30.0 + 30.0 * t / 10.0, -25.0 + 17.0 * t / 10.0);
        let pixel = |wx: f64, wy: f64| {
            let (x, y) = ((50.0 + wx * k) as usize, (50.0 - wy * k) as usize);
            frame.ids[y * 100 + x]
        };
        // inside each arm: the L; inside the notch, in the part that wrong triangle covered: not
        assert_eq!(pixel(ox + 5.0, oy + 5.0), 1, "frame {i}: the corner");
        assert_eq!(pixel(ox + 15.0, oy + 5.0), 1, "frame {i}: the lower arm");
        assert_eq!(pixel(ox + 5.0, oy + 15.0), 1, "frame {i}: the upper arm");
        assert_eq!(pixel(ox + 15.0, oy + 12.0), 0, "frame {i}: the notch");
    }
}

/// tan(15 degrees), without a maths library.
fn libm_tan_15() -> f64 {
    2.0 - 3.0f64.sqrt()
}

/// The width in pixels of the outline along the left edge of a square seen face-on, at a given
/// scale of the frame: the darkness summed along the middle row, halved for the two edges it
/// crosses.
fn outline_width(px: f64, scale: u32, samples: u8) -> f64 {
    let text = format!(
        r##"{{ "format": "flatshade/0.0",
  "meta": {{ "width": 100, "height": 100, "duration": 1, "fps": 10 }},
  "style": {{ "background": "#ffffff", "outline": {{ "color": "#000000", "px": {px} }} }},
  "camera": {{ "fov": 30, "position": [0, 0, 18], "target": [0, 0, 0] }},
  "objects": [
    {{ "id": "p", "type": "polygon", "z": 0, "fill": "#ffffff",
       "profile": [[-3, -3], [3, -3], [3, 3], [-3, 3]] }}
  ] }}"##
    );
    let side = 100 * scale;
    let frame = render_frame(
        &parse(&text),
        0.0,
        &RenderOptions {
            size: Some((side, side)),
            samples,
            ..RenderOptions::default()
        },
    );
    let row = (side / 2 * side) as usize * 4;
    let dark: f64 = frame.rgba[row..row + side as usize * 4]
        .chunks_exact(4)
        .map(|p| (255 - p[0]) as f64 / 255.0)
        .sum();
    dark / 2.0
}

#[test]
fn outlines_have_the_width_the_scene_gives_up_to_the_limit_the_readme_states() {
    // at the default 16 samples per pixel: exact to a quarter pixel, from 0.5 to 8.5 pixels
    for px in [0.5, 1.0, 2.5, 4.0, 8.0] {
        let got = outline_width(px, 1, 4);
        assert!((got - px).abs() < 0.01, "{px} px drawn {got} px wide");
    }
    // rendering larger scales the line with the frame
    assert!((outline_width(2.5, 2, 4) - 5.0).abs() < 0.01);
    assert!((outline_width(2.0, 4, 4) - 8.0).abs() < 0.01);
    // until the widest line the renderer draws: 8.5 pixels at 4 samples, 18 at 1
    assert!((outline_width(2.5, 4, 4) - 8.5).abs() < 0.01);
    assert!((outline_width(8.0, 4, 4) - 8.5).abs() < 0.01);
    assert!((outline_width(8.0, 4, 1) - 18.0).abs() < 0.01);
    // and never thinner than one pair of samples: 2 pixels at 1 sample per pixel
    assert!((outline_width(0.5, 1, 1) - 2.0).abs() < 0.01);
}

#[test]
fn a_shape_under_another_leaves_no_trace() {
    // the renderer does not draw a shape where a later one hides it: the frame must not show that
    let polygon = |id: &str, layer: u32, fill: &str, profile: String| {
        format!(
            r##"{{ "id": "{id}", "type": "polygon", "z": 0, "layer": {layer}, "outline": false, "fill": "{fill}", "profile": [{profile}] }}"##
        )
    };
    let scene = |shapes: &[String]| {
        parse(&format!(
            r##"{{ "format": "flatshade/0.0", "meta": {{ "width": 150, "height": 110, "duration": 1.0, "fps": 30 }},
                  "style": {{ "background": "#10142e", "outline": {{ "color": "#0b0d22", "px": 1.5 }} }},
                  "camera": {{ "fov": 30, "position": [0, 0, 30], "target": [0, 0, 0], "near": 1, "far": 200 }},
                  "objects": [{}] }}"##,
            shapes.join(", ")
        ))
    };
    let mut rng = Rng(0x000C_0FE4);
    for round in 0..30 {
        let hidden: Vec<String> = (0..12)
            .map(|i| {
                let mut at = || rng.unit() * 20.0 - 10.0;
                let corners = format!(
                    "[{}, {}], [{}, {}], [{}, {}]",
                    at(),
                    at(),
                    at(),
                    at(),
                    at(),
                    at()
                );
                polygon(&format!("s{i}"), 1, "#ffd166", corners)
            })
            .collect();
        // over all of the frame, and over the part right of a slanting line
        for (left, slant) in [(-40.0, 0.0), (-3.0, 2.0)] {
            let cover = polygon(
                "cover",
                2,
                "#2ec4b6",
                format!("[{left}, -20], [40, -20], [40, 20], [{}, 20]", left + slant),
            );
            let on_top = polygon("top", 3, "#ffffff", "[1, 1], [6, 2], [2, 7]".to_string());
            let few = scene(&[cover.clone(), on_top.clone()]);
            let many = scene(&[&hidden[..], &[cover, on_top]].concat());
            for samples in [1, 3] {
                let options = RenderOptions {
                    samples,
                    ..RenderOptions::default()
                };
                let (few, many) = (
                    render_frame(&few, 0.0, &options),
                    render_frame(&many, 0.0, &options),
                );
                // the line is left of the middle of the frame, with its slant
                let from = if left < -10.0 { 0 } else { 75 };
                for (a, b) in few
                    .rgba
                    .chunks_exact(150 * 4)
                    .zip(many.rgba.chunks_exact(150 * 4))
                {
                    assert!(
                        a[from * 4..] == b[from * 4..],
                        "round {round}, {samples} samples, cover from {left}"
                    );
                }
                assert_eq!(few.pixels_of("top"), many.pixels_of("top"));
            }
        }
    }
}
