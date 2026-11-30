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
fn rendering_in_order_gives_the_committed_hashes_at_any_thread_count() {
    // The library's own way to render a whole scene, with the frame times of the command: the
    // result must be the golden file, line for line, for the scene's rate and for the same rate
    // written as another fraction.
    use flatshade::{render_in_order, FrameRate};
    let scene = example_scene();
    let opts = RenderOptions {
        size: Some((135, 240)),
        ..RenderOptions::default()
    };
    let want =
        std::fs::read_to_string(crate_dir().join("tests/golden/hydraulic-press-135x240.txt"))
            .unwrap()
            .replace("\r\n", "\n");
    let rates = [
        (FrameRate::of(&scene), 3),
        (FrameRate::new(60.0, 2.0).unwrap(), 1),
    ];
    for (rate, threads) in rates {
        assert_eq!(rate.frame_count(&scene), 180);
        let mut all = Sha256::new();
        let mut got = String::new();
        let done: Result<(), String> = render_in_order(
            &scene,
            &opts,
            rate,
            threads,
            |_, frame| -> [u8; 32] { Sha256::digest(&frame.rgba).into() },
            |i, h| {
                all.update(h);
                got += &format!("{i:06} {}\n", hex(&h));
                Ok(())
            },
        );
        assert_eq!(done, Ok(()));
        got += &format!("digest {}\n", hex(&all.finalize()));
        assert!(
            got == want,
            "{threads} threads: the hashes differ from the golden file"
        );
    }
}

#[test]
fn the_example_scene_constant_is_the_scene_file() {
    let file = std::fs::read_to_string(crate_dir().join("scenes/hydraulic-press.json")).unwrap();
    assert_eq!(
        flatshade::EXAMPLE_SCENE.replace("\r\n", "\n"),
        file.replace("\r\n", "\n")
    );
    let scene = parse(flatshade::EXAMPLE_SCENE);
    assert_eq!(scene.object_ids().len(), 11);
    assert_eq!((scene.duration(), scene.fps()), (6.0, 30.0));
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
    // the very last frame of the film still has its caption
    let last = render_frame(&scene, 179.0 / 30.0, &opts);
    assert!(last.pixels_of("captions").unwrap() > 200);
    // the big arrow comes with the last caption: it is not there while "short lift" is shown
    let short_lift = render_frame(&scene, 4.0, &opts);
    assert_eq!(short_lift.pixels_of("lift"), Some(0));
    assert!(short_lift.pixels_of("captions").unwrap() > 200);
    assert!(after.pixels_of("lift").unwrap() > 200);
    // while "same pressure" is shown the fluid is lit up, and it is back to its colour at the end
    let colour_of_fluid = |f: &Frame| {
        let n = f.entities.iter().position(|e| e.id == "fluid").unwrap() as u16 + 1;
        // a pixel well inside the fluid: the middle one of those it owns
        let owned: Vec<usize> = (0..f.ids.len()).filter(|i| f.ids[*i] == n).collect();
        let i = owned[owned.len() / 2];
        [f.rgba[i * 4], f.rgba[i * 4 + 1], f.rgba[i * 4 + 2]]
    };
    assert_eq!(colour_of_fluid(&short_lift), [0x4a, 0xa3, 0xdf]);
    assert_eq!(
        colour_of_fluid(&render_frame(&scene, 4.75, &opts)),
        [0x9f, 0xd3, 0xf5]
    );
    assert_eq!(colour_of_fluid(&after), [0x4a, 0xa3, 0xdf]);
    // the small piston moves a long way, the large one a short way (screen y grows downward)
    let top = |f: &Frame, id: &str| bbox(f, id)[1];
    let start = render_frame(&scene, 1.0, &opts);
    let end = render_frame(&scene, 2.8, &opts);
    assert!(top(&end, "small_piston") > top(&start, "small_piston") + 30.0);
    assert!(top(&end, "large_piston") < top(&start, "large_piston") - 5.0);
}
