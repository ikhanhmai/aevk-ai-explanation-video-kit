//! flatshade for WebAssembly: load a scene, then ask for the geometry of any frame.
//!
//! The functions here are the whole interface a GPU page needs. [`load`] parses and validates a
//! scene with the same strict loader as the `flatshade` command, and [`SceneHandle::geometry`]
//! computes the projected, clipped, depth-biased triangles of one frame at one time with the same
//! code that [`flatshade::render_frame`] draws from. The page shades the triangles; it never
//! interprets the scene. Text is not part of the geometry.
//!
//! Every method is a pure function of the scene and its arguments: asking for time 2 and then
//! time 1 gives the same bytes for time 1 as asking for it first.
//!
//! The data, per frame:
//!
//! - [`SceneHandle::vertices`]: `f32`, six per vertex, three vertices per triangle
//!   (`x y z w u v`, see [`flatshade::FrameGeometry`]);
//! - [`SceneHandle::triangle_faces`]: `u32`, the face of each triangle;
//! - [`SceneHandle::face_words`]: `u32`, five per face (entity, `0xRRGGBB`, alpha 0 to 256,
//!   flags, paint plus one), indexed by face;
//! - [`SceneHandle::tables_json`]: the frame facts, entities and paints as JSON;
//! - [`SceneHandle::anchors`]: `f32`, two per entity, the screen point its rigid motion carries.
#![warn(missing_docs)]

use flatshade::{
    FontSet, FrameGeometry, GeometryExporter, GeometryOptions, Scene, BUNDLED_FONT_LICENCE,
};
use wasm_bindgen::prelude::*;

/// A loaded scene and the buffers its frames are computed into.
#[wasm_bindgen]
pub struct SceneHandle {
    scene: Scene,
    exporter: GeometryExporter,
    geometry: FrameGeometry,
}

/// Parses and validates a scene (format flatshade/0.0 or 0.1, with the bundled fonts).
///
/// On failure the error thrown is a JSON array of the diagnostics, as text: every problem found,
/// each with `code`, `severity`, `pointer`, `found`, `expected` and `hint`.
#[wasm_bindgen]
pub fn load(json: &str) -> Result<SceneHandle, JsError> {
    SceneHandle::load_native(json).map_err(|e| JsError::new(&e))
}

/// The licence text of the fonts built into this module (SIL Open Font License 1.1).
#[wasm_bindgen]
pub fn bundled_font_licence() -> String {
    BUNDLED_FONT_LICENCE.to_string()
}

impl SceneHandle {
    /// [`load`] without the JavaScript error type, for native callers and tests. The error is
    /// the JSON array of diagnostics.
    pub fn load_native(json: &str) -> Result<SceneHandle, String> {
        match Scene::from_json(json, &FontSet::bundled()) {
            Ok(scene) => Ok(SceneHandle {
                scene,
                exporter: GeometryExporter::new(),
                geometry: FrameGeometry::default(),
            }),
            Err(diags) => {
                let docs: Vec<_> = diags.iter().map(|d| d.to_json()).collect();
                Err(serde_json::Value::Array(docs).to_string())
            }
        }
    }

    /// The geometry computed by the last [`SceneHandle::geometry`] call.
    pub fn frame(&self) -> &FrameGeometry {
        &self.geometry
    }
}

#[wasm_bindgen]
impl SceneHandle {
    /// Frame width in pixels.
    pub fn width(&self) -> u32 {
        self.scene.width()
    }

    /// Frame height in pixels.
    pub fn height(&self) -> u32 {
        self.scene.height()
    }

    /// Length of the scene in seconds.
    pub fn duration(&self) -> f64 {
        self.scene.duration()
    }

    /// The scene's own frame rate.
    pub fn fps(&self) -> f64 {
        self.scene.fps()
    }

    /// Number of frames at the scene's own frame rate; frame `i` shows time `i / fps`.
    pub fn frame_count(&self) -> u32 {
        self.scene.frame_count().min(u32::MAX as usize) as u32
    }

    /// The ids of the scene's objects, as a JSON array, in file order. Entity `n` of the id buffer
    /// is element `n - 1`; the captions, when there are any, come last as `"captions"` in
    /// [`SceneHandle::tables_json`].
    pub fn object_ids_json(&self) -> String {
        serde_json::json!(self.scene.object_ids()).to_string()
    }

    /// Computes the geometry of the frame at `t` seconds, projected to `width` x `height` pixels
    /// (0 for the scene's own size). Returns the number of triangles.
    pub fn geometry(&mut self, t: f64, width: u32, height: u32) -> u32 {
        let size = (width > 0 && height > 0).then_some((width, height));
        self.exporter.export(
            &self.scene,
            t,
            &GeometryOptions { size },
            &mut self.geometry,
        );
        self.geometry.triangle_count().min(u32::MAX as usize) as u32
    }

    /// The vertices of the last frame: `x y z w u v` per vertex, three vertices per triangle.
    pub fn vertices(&self) -> Vec<f32> {
        self.geometry.vertices.clone()
    }

    /// The face of each triangle of the last frame.
    pub fn triangle_faces(&self) -> Vec<u32> {
        self.geometry.triangle_faces.clone()
    }

    /// The face table of the last frame, five words per face.
    pub fn face_words(&self) -> Vec<u32> {
        self.geometry.face_words()
    }

    /// The frame facts, entities and paints of the last frame, as JSON text.
    pub fn tables_json(&self) -> String {
        self.geometry.tables_json().to_string()
    }

    /// The anchor of each entity of the last frame, `x y` in pixels per entity (see
    /// [`flatshade::FrameGeometry::anchors`]); both are NaN for an entity without one.
    pub fn anchors(&self) -> Vec<f32> {
        self.geometry
            .anchors
            .iter()
            .flat_map(|a| a.map_or([f32::NAN; 2], |[x, y]| [x as f32, y as f32]))
            .collect()
    }
}
