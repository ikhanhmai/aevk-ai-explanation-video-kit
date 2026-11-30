//! Helpers shared by the integration tests.
#![allow(dead_code)]

use flatshade::{FontSet, Frame, Scene};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

pub fn crate_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

pub fn fixture_text(name: &str) -> String {
    let path = crate_dir().join("tests/fixtures").join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

pub fn parse(text: &str) -> Scene {
    #[cfg(feature = "bundled-fonts")]
    let fonts = FontSet::bundled();
    #[cfg(not(feature = "bundled-fonts"))]
    let fonts = FontSet::new();
    Scene::from_json(text, &fonts).unwrap_or_else(|d| panic!("scene must load: {d:#?}"))
}

pub fn fixture(name: &str) -> Scene {
    parse(&fixture_text(name))
}

pub fn example_scene() -> Scene {
    let path = crate_dir().join("scenes/hydraulic-press.json");
    parse(&std::fs::read_to_string(path).unwrap())
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// SHA-256 of the frame's RGBA bytes, as the `hash` command prints it.
pub fn sha(frame: &Frame) -> String {
    hex(&Sha256::digest(&frame.rgba))
}

/// A small deterministic generator (SplitMix64), so that fuzz runs are repeatable.
pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// A whole number in `lo..=hi`.
    pub fn range(&mut self, lo: u64, hi: u64) -> u64 {
        lo + self.next() % (hi - lo + 1)
    }
    /// A number in `0.0..1.0`.
    pub fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    pub fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        items[(self.next() % items.len() as u64) as usize]
    }
}

/// Checks the invariants every frame must satisfy.
pub fn assert_well_formed(frame: &Frame, what: &str) {
    let n = frame.width as usize * frame.height as usize;
    assert_eq!(frame.rgba.len(), n * 4, "{what}: rgba length");
    assert_eq!(frame.ids.len(), n, "{what}: ids length");
    assert!(
        frame.rgba.chunks_exact(4).all(|p| p[3] == 255),
        "{what}: alpha must be 255"
    );
    let max = frame.entities.len() as u16;
    assert!(
        frame.ids.iter().all(|&id| id <= max),
        "{what}: id out of range"
    );
}
