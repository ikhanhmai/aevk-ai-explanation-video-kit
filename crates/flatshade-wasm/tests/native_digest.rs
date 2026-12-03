//! The native geometry of ten times of three scenes, as SHA-256 digests in `geometry-digests.txt`.
//!
//! `smoke.mjs` computes the same digests from the WebAssembly build and compares them with the
//! same file, so native and WebAssembly output are byte-identical when both tests pass.
//!
//! A digest covers, in this order: the vertices as little-endian `f32`, the face of each triangle
//! and the face table as little-endian `u32`, and the tables JSON as UTF-8. After an intended
//! change, rewrite the file with `FLATSHADE_BLESS=1 cargo test -p flatshade-wasm`.

use flatshade_wasm::SceneHandle;
use sha2::{Digest, Sha256};
use std::path::Path;

const SCENES: [(&str, &str); 3] = [
    ("hydraulic-press", flatshade::EXAMPLE_SCENE),
    (
        "gradients",
        include_str!("../../flatshade/tests/fixtures/v0_1/gradients.json"),
    ),
    (
        "group-nested",
        include_str!("../../flatshade/tests/fixtures/v0_1/group-nested.json"),
    ),
];

fn digest_lines() -> String {
    let mut out = String::new();
    for (name, text) in SCENES {
        let mut scene = SceneHandle::load_native(text).expect("the scene loads");
        for i in 0..10 {
            let t = scene.duration() * i as f64 / 10.0;
            scene.geometry(t, 0, 0);
            let g = scene.frame();
            let mut sha = Sha256::new();
            for v in &g.vertices {
                sha.update(v.to_le_bytes());
            }
            for w in g.triangle_faces.iter().chain(&g.face_words()) {
                sha.update(w.to_le_bytes());
            }
            sha.update(scene.tables_json().as_bytes());
            let hex: String = sha.finalize().iter().map(|b| format!("{b:02x}")).collect();
            out += &format!("{name} {i} {} {hex}\n", g.triangle_count());
        }
    }
    out
}

#[test]
fn native_geometry_matches_the_committed_digests() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/geometry-digests.txt");
    let got = digest_lines();
    if std::env::var_os("FLATSHADE_BLESS").is_some() {
        std::fs::write(&path, &got).unwrap();
    }
    let want = std::fs::read_to_string(&path).expect("tests/geometry-digests.txt");
    assert_eq!(got, want);
}

#[test]
fn a_scene_that_does_not_load_reports_its_diagnostics_as_json() {
    let err = SceneHandle::load_native(r#"{"format": "flatshade/0.0"}"#)
        .err()
        .expect("must not load");
    let docs: serde_json::Value = serde_json::from_str(&err).unwrap();
    let docs = docs.as_array().unwrap();
    assert!(!docs.is_empty());
    assert_eq!(docs[0]["code"], "FS0004");
}
