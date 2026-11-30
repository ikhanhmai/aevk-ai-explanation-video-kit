//! A CPU renderer for one look: flat unlit colour, thin dark outlines and crisp text.
//!
//! Scenes are JSON data. A scene is parsed and validated once ([`Scene::from_json`]); after that
//! every frame is a pure function of the scene and a time ([`render_frame`]). A frame carries its
//! pixels and, for every pixel, the id of the entity on top, which is what the experimental layout
//! check ([`check()`]) reads.
//!
//! ```
//! # #[cfg(all(feature = "text", feature = "bundled-fonts"))] {
//! use flatshade::{render_frame, FontSet, RenderOptions, Scene};
//!
//! let text = r##"{
//!   "format": "flatshade/0.0",
//!   "meta": { "width": 64, "height": 64, "duration": 1.0, "fps": 30 },
//!   "style": { "background": "#eaf2f8", "outline": { "color": "#111111", "px": 2.5 } },
//!   "camera": { "fov": 28, "position": [0, 0, 20], "target": [0, 0, 0], "near": 1, "far": 100 },
//!   "objects": [
//!     { "id": "plate", "type": "polygon", "z": 0,
//!       "profile": [[-3, -3], [3, -3], [3, 3], [-3, 3]], "fill": "#4aa3df" }
//!   ]
//! }"##;
//! let scene = Scene::from_json(text, &FontSet::bundled()).expect("a valid scene");
//! let frame = render_frame(&scene, 0.5, &RenderOptions::default());
//! assert_eq!((frame.width, frame.height), (64, 64));
//! assert_eq!(frame.rgba.len(), 64 * 64 * 4);
//! assert!(frame.pixels_of("plate").unwrap() > 0);
//! # }
//! ```
//!
//! # Determinism
//!
//! Coverage and blending are integer arithmetic, trigonometry comes from the `libm` crate, and no
//! state is kept between frames, so the same scene, time and options give the same bytes whatever
//! the thread count or the order frames are rendered in. The tests prove this for one machine;
//! equality across operating systems and processor families is the intent but is not yet tested.
//!
//! # Features
//!
//! - `text` (default): labels and captions. Without it a scene that contains text fails to load.
//! - `bundled-fonts` (default): `FontSet::bundled`, which embeds Poppins 600 and 800.
//! - `cli` (default): the `flatshade` command. The library does not need it.
#![warn(missing_docs)]

mod check;
pub mod diag;
mod fonts;
mod geom;
mod json;
mod load;
mod raster;
mod render;
mod scene;
#[cfg(feature = "text")]
mod text;

pub use check::{check, CheckOptions, CheckReport, EntitySummary, Finding, Rule, Severity};
pub use diag::Diagnostic;
pub use fonts::{FontError, FontSet};
pub use load::{FORMAT, MAX_FACES, MAX_FRAME_SIDE};
pub use render::{render_frame, Antialiasing, Entity, EntityKind, Frame, RenderOptions, Renderer};
pub use scene::Scene;

/// Compiles and runs the Rust example of the README as a documentation test.
#[cfg(all(doctest, feature = "text", feature = "bundled-fonts"))]
#[doc = include_str!("../README.md")]
struct ReadmeExamples;
