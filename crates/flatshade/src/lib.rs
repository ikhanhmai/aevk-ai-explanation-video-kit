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
//! To render every frame of a scene, [`render_in_order`] renders on several threads and hands the
//! frames on in frame order; [`FrameRate`] says which time each frame shows.
//!
//! # Determinism
//!
//! Coverage and blending are integer arithmetic, trigonometry comes from the `libm` crate, and no
//! state is kept between frames, so the same scene, time and options give the same bytes whatever
//! the thread count or the order frames are rendered in. The tests prove this on the machine they
//! run on. Equality across operating systems and processor families is the intent; it has been
//! compared for the example scene only.
//!
//! # Features
//!
//! - `text` (default): labels and captions. Without it a scene that contains text fails to load.
//! - `bundled-fonts` (default): `FontSet::bundled`, which embeds Poppins 600 and 800, and
//!   `BUNDLED_FONT_LICENCE`, the licence those fonts come under.
//! - `cli` (default): the `flatshade` command. The library does not need it.
//!
//! # A limit: `serde_json` with `arbitrary_precision`
//!
//! The loader does not work when the `arbitrary_precision` feature of `serde_json` is switched on
//! anywhere in the same build. Cargo builds one `serde_json` for all crates of a program, and with
//! that feature it hands numbers to the loader in a form the loader does not read: every number
//! of a scene is then reported as FS0005, "found an object". Nothing in this crate switches the
//! feature on.
#![warn(missing_docs)]

mod check;
pub mod diag;
mod escape;
mod fonts;
mod geom;
mod geometry_export;
mod json;
mod load;
#[cfg(feature = "text")]
mod overlay;
mod raster;
mod render;
mod scene;
mod sequence;
#[cfg(feature = "text")]
mod text;

pub use check::{
    check, check_on_threads, CheckOptions, CheckReport, EntitySummary, Finding, Rule, Severity,
};
pub use diag::Diagnostic;
#[cfg(feature = "bundled-fonts")]
pub use fonts::BUNDLED_FONT_LICENCE;
pub use fonts::{FontError, FontSet};
pub use geometry_export::{
    frame_geometry, FrameGeometry, GeomEntity, GeomFace, GeomPaint, GeomPaintShape,
    GeometryExporter, GeometryOptions, FACE_OVERLAY, FACE_WORDS, VERTEX_FLOATS,
};
pub use load::{FORMAT, FORMAT_0_1, MAX_FACES, MAX_FRAME_SIDE};
#[cfg(feature = "text")]
pub use overlay::{Fade, Overlay};
pub use render::{render_frame, Antialiasing, Entity, EntityKind, Frame, RenderOptions, Renderer};
pub use scene::Scene;
pub use sequence::{ids_in_order, render_in_order, render_threads, FrameRate};

/// The text of the example scene shipped with the crate, `scenes/hydraulic-press.json`: a
/// hydraulic press in six seconds at 1080x1920 and 30 frames per second, with a label and
/// captions.
///
/// It uses Poppins 600 and 800, so it loads with `FontSet::bundled` in a build with the `text`
/// and `bundled-fonts` features:
///
/// ```
/// # #[cfg(all(feature = "text", feature = "bundled-fonts"))] {
/// use flatshade::{FontSet, Scene, EXAMPLE_SCENE};
///
/// let scene = Scene::from_json(EXAMPLE_SCENE, &FontSet::bundled()).expect("a valid scene");
/// assert_eq!((scene.width(), scene.height(), scene.frame_count()), (1080, 1920, 180));
/// # }
/// ```
pub const EXAMPLE_SCENE: &str = include_str!("../scenes/hydraulic-press.json");

/// Compiles and runs the Rust example of the README as a documentation test.
#[cfg(all(doctest, feature = "text", feature = "bundled-fonts"))]
#[doc = include_str!("../README.md")]
struct ReadmeExamples;
