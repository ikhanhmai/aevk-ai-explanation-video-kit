//! Golden frame hashes for the example scene.
//!
//! `tests/golden/hydraulic-press-135x240.txt` is the exact output of
//!
//! ```text
//! flatshade hash scenes/hydraulic-press.json --scale 0.125
//! ```
//!
//! and can be regenerated with that command after an intended change to the picture. Comparing the
//! same command's output on another machine against the file shows whether that machine produces
//! the same pixels.
#![cfg(all(feature = "text", feature = "bundled-fonts"))]

mod common;
use common::*;
use flatshade::{render_frame, Frame, RenderOptions, Renderer};
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// SHA-256 of the RGBA bytes of the frame at 1.9 s, at the scene's full 1080x1920, default options.
const FULL_SIZE_AT_1_9_S: &str = "bdfef192997717071cb1f61512377f931317256a200363b377638fd0eb3adf97";

#[test]
fn reduced_resolution_frames_match_the_committed_hashes() {
    let scene = example_scene();
    assert_eq!(
        (scene.width(), scene.height(), scene.frame_count()),
        (1080, 1920, 180)
    );
    let opts = RenderOptions {
        size: Some((135, 240)),
        ..RenderOptions::default()
    };
    let n = scene.frame_count();
    let next = AtomicUsize::new(0);
    let hashes = Mutex::new(vec![[0u8; 32]; n]);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                let mut renderer = Renderer::new();
                let mut frame = Frame::default();
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    if i >= n {
                        break;
                    }
                    renderer.render(&scene, i as f64 / scene.fps(), &opts, &mut frame);
                    let h: [u8; 32] = Sha256::digest(&frame.rgba).into();
                    hashes.lock().unwrap()[i] = h;
                }
            });
        }
    });
    let hashes = hashes.into_inner().unwrap();
    let mut all = Sha256::new();
    let mut got = String::new();
    for (i, h) in hashes.iter().enumerate() {
        all.update(h);
        got += &format!("{i:06} {}\n", hex(h));
    }
    got += &format!("digest {}\n", hex(&all.finalize()));

    let path = crate_dir().join("tests/golden/hydraulic-press-135x240.txt");
    let want = std::fs::read_to_string(&path)
        .unwrap()
        .replace("\r\n", "\n");
    let differing: Vec<&str> = got
        .lines()
        .zip(want.lines())
        .filter(|(a, b)| a != b)
        .map(|(a, _)| &a[..6])
        .collect();
    assert!(
        differing.is_empty() && got.lines().count() == want.lines().count(),
        "{} of {} lines differ from {} (first: {:?})",
        differing.len(),
        want.lines().count(),
        path.display(),
        differing.first()
    );
}

#[test]
fn one_full_resolution_frame_matches_its_committed_hash() {
    let frame = render_frame(&example_scene(), 1.9, &RenderOptions::default());
    assert_eq!((frame.width, frame.height), (1080, 1920));
    assert_eq!(sha(&frame), FULL_SIZE_AT_1_9_S);
}

#[test]
fn the_example_scene_shows_what_it_says() {
    // Not a hash: a few facts a reader of the scene file would expect to hold.
    let scene = example_scene();
    let opts = RenderOptions {
        size: Some((270, 480)),
        ..RenderOptions::default()
    };
    let before = render_frame(&scene, 0.9, &opts);
    let after = render_frame(&scene, 5.9, &opts);
    let bbox = |f: &Frame, id: &str| {
        f.entities
            .iter()
            .find(|e| e.id == id)
            .unwrap()
            .bbox
            .unwrap()
    };
    // side-on at the end: the lift arrow is four times as long as the push arrow
    let (push, lift) = (bbox(&after, "push"), bbox(&after, "lift"));
    let ratio = (lift[3] - lift[1]) / (push[3] - push[1]);
    assert!(
        (ratio - 4.0).abs() < 0.02,
        "arrow lengths in the ratio {ratio}"
    );
    // the label only appears late, the captions are there early and late
    assert_eq!(before.pixels_of("term"), Some(0));
    assert!(after.pixels_of("term").unwrap() > 500);
    assert!(
        before.pixels_of("captions").unwrap() > 200 && after.pixels_of("captions").unwrap() > 200
    );
    // the small piston moves a long way, the large one a short way (screen y grows downward)
    let top = |f: &Frame, id: &str| bbox(f, id)[1];
    let start = render_frame(&scene, 1.0, &opts);
    let end = render_frame(&scene, 2.8, &opts);
    assert!(top(&end, "small_piston") > top(&start, "small_piston") + 30.0);
    assert!(top(&end, "large_piston") < top(&start, "large_piston") - 5.0);
}
