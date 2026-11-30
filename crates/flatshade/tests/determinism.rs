//! Same input, same bytes: across runs, renderers, frame order and thread counts.
#![cfg(all(feature = "text", feature = "bundled-fonts"))]

mod common;
use common::*;
use flatshade::{render_frame, Antialiasing, Frame, RenderOptions, Renderer, Scene};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

fn times(scene: &Scene, n: usize) -> Vec<f64> {
    (0..n)
        .map(|i| scene.duration() * i as f64 / n as f64)
        .collect()
}

/// Renders the given times on `threads` threads, each with its own renderer, taking frames from a
/// shared counter, and returns the frame hashes in frame order.
fn hashes(scene: &Scene, times: &[f64], opts: &RenderOptions, threads: usize) -> Vec<String> {
    let next = AtomicUsize::new(0);
    let out = Mutex::new(vec![String::new(); times.len()]);
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                let mut renderer = Renderer::new();
                let mut frame = Frame::default();
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    if i >= times.len() {
                        break;
                    }
                    renderer.render(scene, times[i], opts, &mut frame);
                    let h = sha(&frame);
                    out.lock().unwrap()[i] = h;
                }
            });
        }
    });
    out.into_inner().unwrap()
}

#[test]
fn one_two_three_and_four_threads_give_identical_frames() {
    for (name, size) in [("workout.json", (80, 120)), ("layers.json", (90, 160))] {
        let scene = fixture(name);
        let opts = RenderOptions {
            size: Some(size),
            ..RenderOptions::default()
        };
        let times = times(&scene, 40);
        let one = hashes(&scene, &times, &opts, 1);
        assert!(one.iter().all(|h| h.len() == 64));
        for threads in [2, 3, 4] {
            assert_eq!(
                hashes(&scene, &times, &opts, threads),
                one,
                "{name} with {threads} threads"
            );
        }
        // and across runs
        assert_eq!(hashes(&scene, &times, &opts, 1), one, "{name}, second run");
        assert_eq!(
            hashes(&scene, &times, &opts, 4),
            one,
            "{name}, second run with 4 threads"
        );
    }
}

#[test]
fn the_example_scene_is_identical_on_one_to_four_threads() {
    let scene = example_scene();
    let opts = RenderOptions {
        size: Some((135, 240)),
        ..RenderOptions::default()
    };
    let times = times(&scene, 36);
    let one = hashes(&scene, &times, &opts, 1);
    for threads in [2, 3, 4] {
        assert_eq!(
            hashes(&scene, &times, &opts, threads),
            one,
            "{threads} threads"
        );
    }
    // the picture changes over time, so equal hashes are not an accident of a static scene
    let mut distinct = one.clone();
    distinct.sort();
    distinct.dedup();
    assert!(
        distinct.len() > 30,
        "only {} distinct frames",
        distinct.len()
    );
}

#[test]
fn a_frame_does_not_depend_on_what_was_rendered_before() {
    let scene = fixture("workout.json");
    let opts = RenderOptions {
        size: Some((80, 120)),
        ..RenderOptions::default()
    };
    let times = times(&scene, 30);
    // each frame from a fresh renderer
    let fresh: Vec<String> = times
        .iter()
        .map(|&t| sha(&render_frame(&scene, t, &opts)))
        .collect();
    // one renderer, backwards
    let mut renderer = Renderer::new();
    let mut frame = Frame::default();
    for (i, &t) in times.iter().enumerate().rev() {
        renderer.render(&scene, t, &opts, &mut frame);
        assert_eq!(sha(&frame), fresh[i], "backwards, frame {i}");
    }
    // one renderer, shuffled, switching size and options in between
    let mut rng = Rng(7);
    let other = RenderOptions {
        size: Some((33, 47)),
        samples: 2,
        antialiasing: Antialiasing::Adaptive,
        ..opts
    };
    for _ in 0..40 {
        let i = rng.range(0, times.len() as u64 - 1) as usize;
        renderer.render(&scene, rng.unit() * scene.duration(), &other, &mut frame);
        renderer.render(&scene, times[i], &opts, &mut frame);
        assert_eq!(sha(&frame), fresh[i], "shuffled, frame {i}");
    }
}

#[test]
fn a_scene_loaded_twice_renders_the_same() {
    let text = fixture_text("workout.json");
    let (a, b) = (parse(&text), parse(&text));
    let opts = RenderOptions {
        size: Some((80, 120)),
        ..RenderOptions::default()
    };
    for t in [0.0, 0.77, 1.5, 2.9] {
        let (fa, fb) = (render_frame(&a, t, &opts), render_frame(&b, t, &opts));
        assert_eq!(fa, fb, "t={t}");
    }
}

#[test]
fn adaptive_antialiasing_matches_full_where_no_solids_intersect() {
    // The adaptive mode is experimental: it is only expected to agree with full-frame
    // supersampling when every visible boundary is a mesh edge, as in this scene.
    let scene = fixture("small.json");
    for t in times(&scene, 12) {
        let full = render_frame(&scene, t, &RenderOptions::default());
        let adaptive = render_frame(
            &scene,
            t,
            &RenderOptions {
                antialiasing: Antialiasing::Adaptive,
                ..RenderOptions::default()
            },
        );
        assert_eq!(sha(&full), sha(&adaptive), "t={t}");
        assert_eq!(full.ids, adaptive.ids, "t={t}");
    }
}

#[test]
fn full_frame_supersampling_is_the_default() {
    assert_eq!(RenderOptions::default().antialiasing, Antialiasing::Full);
    assert_eq!(Antialiasing::default(), Antialiasing::Full);
    // In this scene a trunk ends inside a cone. Where solids pass through each other the
    // experimental adaptive mode draws different pixels, so the two modes can be told apart, and
    // the default must be the full one.
    let scene = fixture("workout.json");
    let with = |antialiasing: Antialiasing| {
        render_frame(
            &scene,
            0.0,
            &RenderOptions {
                antialiasing,
                ..RenderOptions::default()
            },
        )
    };
    let default = render_frame(&scene, 0.0, &RenderOptions::default());
    assert_eq!(default, with(Antialiasing::Full));
    assert_ne!(
        sha(&with(Antialiasing::Adaptive)),
        sha(&default),
        "the adaptive mode no longer differs here: pick a frame where it does"
    );
}
