//! No crash anywhere in time: a seeded fuzz over time, frame size and frame rate, at reduced
//! resolution. The scene has what makes rasterisers fall over: faces seen exactly edge-on at the
//! start and end of eased camera moves, solids that pass through each other, a close-up that puts
//! geometry on both sides of the near plane, and events that start off every frame grid.
#![cfg(all(feature = "text", feature = "bundled-fonts"))]

mod common;
use common::*;
use flatshade::{Antialiasing, Frame, RenderOptions, Renderer};

/// 24, 29.97, 30, 59.94 and 60 frames a second.
const RATES: [f64; 5] = [24.0, 30000.0 / 1001.0, 30.0, 60000.0 / 1001.0, 60.0];
/// Times at which an event of the workout scene starts or ends.
const EVENTS: [f64; 12] = [
    0.1, 0.3, 0.4, 0.493, 0.5, 1.0, 1.1, 1.393, 1.507, 2.107, 2.2, 2.8,
];
const NUDGES: [f64; 9] = [0.0, 1e-12, 1e-9, 1e-7, 1e-5, 1e-4, 1e-3, 5e-3, 0.013];

fn options(rng: &mut Rng, w: u32, h: u32) -> RenderOptions {
    RenderOptions {
        samples: rng.range(1, 4) as u8,
        antialiasing: rng.pick(&[
            Antialiasing::Full,
            Antialiasing::Full,
            Antialiasing::Adaptive,
        ]),
        outlines: rng.range(0, 7) != 0,
        text: rng.range(0, 7) != 0,
        size: Some((w, h)),
    }
}

#[test]
fn seeded_fuzz_over_time_size_and_frame_rate() {
    let scene = fixture("workout.json");
    let duration = scene.duration();
    let mut rng = Rng(0x00F1_A75A_DE00);
    let mut renderer = Renderer::new();
    let mut frame = Frame::default();
    for round in 0..400 {
        // sizes: mostly odd, sometimes tiny, never a guaranteed multiple of the tile size
        let (w, h) = match rng.range(0, 9) {
            0 => (rng.range(1, 8) as u32, rng.range(1, 8) as u32),
            1 => (rng.range(1, 3) as u32, rng.range(40, 130) as u32),
            2 => (rng.range(40, 130) as u32, rng.range(1, 3) as u32),
            _ => (rng.range(9, 110) as u32, rng.range(9, 150) as u32),
        };
        let fps = rng.pick(&RATES);
        let t = match rng.range(0, 3) {
            // on the frame grid of one of the rates
            0 => rng.range(0, scene.frame_count_at(fps) as u64 - 1) as f64 / fps,
            // anywhere, off every grid
            1 => rng.unit() * duration,
            // a hair before or after an event starts or ends
            2 => {
                let nudge = rng.pick(&NUDGES);
                rng.pick(&EVENTS) + if rng.range(0, 1) == 0 { nudge } else { -nudge }
            }
            // the ends of the scene
            _ => rng.pick(&[0.0, duration, duration - 1e-9, 1e-9]),
        };
        assert!((0.0..=duration).contains(&t));
        let opts = options(&mut rng, w, h);
        renderer.render(&scene, t, &opts, &mut frame);
        assert_eq!((frame.width, frame.height), (w, h), "round {round}");
        assert_well_formed(&frame, &format!("round {round}: {w}x{h} t={t} {opts:?}"));
    }
}

#[test]
fn every_frame_of_every_frame_rate_renders() {
    let scene = fixture("workout.json");
    let mut renderer = Renderer::new();
    let mut frame = Frame::default();
    for (k, fps) in RATES.into_iter().enumerate() {
        let n = scene.frame_count_at(fps);
        assert_eq!(n, [72, 90, 90, 180, 180][k]);
        let opts = RenderOptions {
            samples: 1 + k as u8 % 4,
            size: Some((41 + k as u32, 59)),
            ..RenderOptions::default()
        };
        for i in 0..n {
            let t = i as f64 / fps;
            assert!(t < scene.duration());
            renderer.render(&scene, t, &opts, &mut frame);
            assert_well_formed(&frame, &format!("{fps} fps, frame {i}"));
        }
    }
}

#[test]
fn the_moments_around_an_eased_camera_move_render() {
    // The camera ends its first move at 1.393 s level with the base of the cone and leaves that
    // height again at 2.2 s: just before and after, the base is a sliver of almost zero height.
    let scene = fixture("workout.json");
    let mut renderer = Renderer::new();
    let mut frame = Frame::default();
    let opts = RenderOptions {
        size: Some((61, 83)),
        ..RenderOptions::default()
    };
    for anchor in [0.493, 1.393, 1.507, 2.107, 2.2, 2.8] {
        let mut step = 1e-13;
        while step < 0.03 {
            for t in [anchor - step, anchor + step] {
                renderer.render(&scene, t, &opts, &mut frame);
                assert_well_formed(&frame, &format!("t={t}"));
            }
            step *= 2.3;
        }
    }
}

#[test]
fn a_camera_that_looks_straight_down_or_sits_on_its_target_mid_move_renders() {
    // Neither can be rejected at load without sampling every move, so the renderer must cope.
    let text = fixture_text("small.json").replace(
        r#"{ "do": "camera-move", "to": { "position": [4, 4, 28] }, "at": 1.0, "dur": 0.8, "ease": "inOutQuad" }"#,
        r#"{ "do": "camera-move", "to": { "position": [0, 40, 0], "target": [0, 0, 0] }, "at": 0.1, "dur": 0.4 },
           { "do": "camera-move", "to": { "position": [0, -40, 0] }, "at": 1.0, "dur": 0.8, "ease": "linear" }"#,
    );
    let scene = parse(&text);
    let mut renderer = Renderer::new();
    let mut frame = Frame::default();
    // 0.5 s: straight down. 1.4 s: the position passes through the target.
    for t in [0.3, 0.5, 0.9, 1.399, 1.4, 1.401, 1.9] {
        renderer.render(&scene, t, &RenderOptions::default(), &mut frame);
        assert_well_formed(&frame, &format!("t={t}"));
    }
}
