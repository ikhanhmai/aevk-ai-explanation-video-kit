//! The geometry of one frame, for renderers other than the CPU rasteriser.
//!
//! [`frame_geometry`] runs the same loading, timeline evaluation, meshing, near-plane clipping,
//! projection and layer depth bias as [`crate::render_frame`], and stops before rasterising. What
//! comes out is the list of screen-space triangles the CPU rasteriser would draw, with the
//! per-face and per-object facts a GPU path needs to shade them. Both paths run one code path
//! (`Renderer::build`), so they cannot drift apart.
//!
//! Text is never part of it: labels and captions are entities without triangles. A GPU path
//! composites the text layers of the CPU renderer.

use crate::render::{EntityKind, Renderer};
use crate::scene::{rgb_u8, PaintShape, Scene, Shape};
use serde_json::{json, Value};

/// Options for [`frame_geometry`].
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct GeometryOptions {
    /// The size the geometry is projected to, as (width, height) in pixels, each brought into
    /// 1..=4096. Default `None`: the scene's own size. As with [`crate::RenderOptions::size`],
    /// lengths the scene gives in pixels (outline width, `soft`) are scaled by
    /// `height / scene height`.
    pub size: Option<(u32, u32)>,
}

/// Floats per exported vertex: x, y, z, w, u, v.
pub const VERTEX_FLOATS: usize = 6;
/// Words per face in [`FrameGeometry::face_words`]: entity, colour, alpha, flags, paint.
pub const FACE_WORDS: usize = 5;
/// Bit of the flags word of a face that is set for faces drawn on the overlay plane.
pub const FACE_OVERLAY: u32 = 1;

/// One face of an object: what colours the triangles that name it.
#[derive(Clone, Debug, PartialEq)]
pub struct GeomFace {
    /// 1-based entity number of the owner (`entities[entity - 1]`); 0 is the background.
    pub entity: u32,
    /// The plain colour. For a face with a paint it is the paint's mean.
    pub rgb: [u8; 3],
    /// 0 to 1. Below 1 only on overlay faces of translucent objects.
    pub alpha: f32,
    /// Whether the face is on the overlay plane: a translucent object or an outline-less decal.
    /// Overlay triangles come after all opaque ones and are blended in file order.
    pub overlay: bool,
    /// Index into [`FrameGeometry::paints`] when the face has a gradient.
    pub paint: Option<u32>,
}

/// One scene object, or the captions, as the geometry sees it. Index `n` is entity number `n + 1`
/// of the id buffer.
#[derive(Clone, Debug, PartialEq)]
pub struct GeomEntity {
    /// The object's id, or `"captions"`.
    pub id: String,
    /// What kind of thing it is.
    pub kind: EntityKind,
    /// Whether any triangle of it is in the frame, even one hidden behind another object.
    pub drawn: bool,
    /// Whether the object has an outline.
    pub outline: bool,
    /// The object's own outline colour and width in pixels (already scaled to the frame size),
    /// when it gives one. Without it the scene's outline applies.
    pub outline_style: Option<([u8; 3], f64)>,
    /// 0 to 1: how much the object feeds a glow pass.
    pub emit: f64,
    /// Edge feather in pixels at the frame size.
    pub soft: f64,
}

/// A gradient in world x and y (the plane of the object it paints).
#[derive(Clone, Debug, PartialEq)]
pub struct GeomPaint {
    /// Linear between two points, or radial around a centre.
    pub shape: GeomPaintShape,
    /// 2 to 6 stops: offset from 0 to 1, colour. Offsets never decrease.
    pub stops: Vec<(f64, [u8; 3])>,
}

/// The geometry of a [`GeomPaint`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GeomPaintShape {
    /// Offset 0 at `from`, offset 1 at `to`, constant along the perpendicular.
    Linear {
        /// World x and y of offset 0.
        from: [f64; 2],
        /// World x and y of offset 1.
        to: [f64; 2],
    },
    /// Offset 0 at `center`, offset 1 at distance `radius`.
    Radial {
        /// World x and y of offset 0.
        center: [f64; 2],
        /// World distance of offset 1.
        radius: f64,
    },
}

/// The triangles and tables of one frame.
///
/// Triangles are in drawing order: every opaque triangle first, then the overlay triangles in file
/// order. A triangle is three vertices of [`VERTEX_FLOATS`] floats each, in `vertices`:
///
/// - `x`, `y`: position in pixels of the frame, `y` down, as [`crate::render_frame`] places it;
/// - `z`: NDC depth after the layer bias, smaller is nearer;
/// - `w`: distance along the view direction, for perspective-correct interpolation;
/// - `u`, `v`: world x and y of the vertex, which is where gradients are measured.
///
/// Coordinates are converted from `f64` to `f32` once, at the end.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FrameGeometry {
    /// Frame width in pixels.
    pub width: u32,
    /// Frame height in pixels.
    pub height: u32,
    /// The background colour.
    pub background: [u8; 3],
    /// The scene's outline colour.
    pub outline_color: [u8; 3],
    /// The scene's outline width in pixels at the frame size.
    pub outline_px: f64,
    /// `triangle_count * 3 * VERTEX_FLOATS` floats.
    pub vertices: Vec<f32>,
    /// The face (index into `faces`) of each triangle.
    pub triangle_faces: Vec<u32>,
    /// Faces by index; index 0 is the background.
    pub faces: Vec<GeomFace>,
    /// The scene's objects in file order, then the captions if the scene has any.
    pub entities: Vec<GeomEntity>,
    /// The gradients of this frame.
    pub paints: Vec<GeomPaint>,
    /// Per entity (parallel to `entities`), the screen point in pixels, `y` down, that the
    /// object's rigid motion carries: the pivot of its outermost group for an object that follows
    /// a group, else the world origin moved to the object's own depth (so that a camera move
    /// shifts every object at one depth alike). `None` for the captions, a label, an object
    /// without triangles, or a point behind the camera. A renderer that draws on a coarse grid
    /// rounds it to the grid and shifts the whole object by the same amount, so that rigid
    /// motion moves whole pixels. Not part of [`FrameGeometry::tables_json`].
    pub anchors: Vec<Option<[f64; 2]>>,
}

impl FrameGeometry {
    /// Number of triangles.
    pub fn triangle_count(&self) -> usize {
        self.triangle_faces.len()
    }

    /// The face table as words, [`FACE_WORDS`] per face: entity number, colour as `0xRRGGBB`,
    /// alpha in 0..=256, flags ([`FACE_OVERLAY`]) and paint index plus one (0 for none).
    pub fn face_words(&self) -> Vec<u32> {
        let mut out = Vec::with_capacity(self.faces.len() * FACE_WORDS);
        for f in &self.faces {
            out.extend([
                f.entity,
                u32::from(f.rgb[0]) << 16 | u32::from(f.rgb[1]) << 8 | u32::from(f.rgb[2]),
                (f.alpha * 256.0 + 0.5).floor() as u32,
                if f.overlay { FACE_OVERLAY } else { 0 },
                f.paint.map_or(0, |p| p + 1),
            ]);
        }
        out
    }

    /// The small tables (frame facts, entities, paints) as one JSON document with the keys
    /// `width`, `height`, `background`, `outline` (`color`, `px`), `entities` and `paints`.
    /// Colours are written `#rrggbb`. The triangles and the face table are not in it.
    pub fn tables_json(&self) -> Value {
        let hex = |c: [u8; 3]| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]);
        let entities: Vec<Value> = self
            .entities
            .iter()
            .map(|e| {
                json!({
                    "id": e.id,
                    "kind": e.kind.name(),
                    "drawn": e.drawn,
                    "outline": e.outline,
                    "outlineStyle": e.outline_style.map(|(c, px)| json!({ "color": hex(c), "px": px })),
                    "emit": e.emit,
                    "soft": e.soft,
                })
            })
            .collect();
        let paints: Vec<Value> = self
            .paints
            .iter()
            .map(|p| {
                let stops: Vec<Value> = p.stops.iter().map(|(at, c)| json!([at, hex(*c)])).collect();
                match p.shape {
                    GeomPaintShape::Linear { from, to } => {
                        json!({ "kind": "linear", "from": from, "to": to, "stops": stops })
                    }
                    GeomPaintShape::Radial { center, radius } => {
                        json!({ "kind": "radial", "center": center, "radius": radius, "stops": stops })
                    }
                }
            })
            .collect();
        json!({
            "width": self.width,
            "height": self.height,
            "background": hex(self.background),
            "outline": { "color": hex(self.outline_color), "px": self.outline_px },
            "entities": entities,
            "paints": paints,
        })
    }
}

/// Builds frame geometry and keeps its working buffers between frames, like [`Renderer`]. Use one
/// per thread.
#[derive(Default)]
pub struct GeometryExporter {
    renderer: Renderer,
    frame: crate::render::Frame,
}

impl GeometryExporter {
    /// An exporter with empty buffers.
    pub fn new() -> GeometryExporter {
        GeometryExporter::default()
    }

    /// Computes the geometry of the frame at time `t` (seconds) into `out`, replacing its
    /// contents.
    ///
    /// The result depends only on the scene, the time and the options: `t` is brought into
    /// `0..=duration` and a `t` that is not a number counts as 0, as in [`Renderer::render`].
    pub fn export(
        &mut self,
        scene: &Scene,
        t: f64,
        opts: &GeometryOptions,
        out: &mut FrameGeometry,
    ) {
        let render_opts = crate::render::RenderOptions {
            size: opts.size,
            ..crate::render::RenderOptions::default()
        };
        let (w, h) = Renderer::output_size(scene, &render_opts);
        let px = h as f64 / scene.meta.height as f64;
        let t = scene.clamp_time(t);
        let ev = scene.eval(t);
        self.renderer.capture = true;
        self.renderer.build(scene, &ev, w, h, px, &mut self.frame);
        let r = &self.renderer;

        out.width = w as u32;
        out.height = h as u32;
        out.background = rgb_u8(scene.style.background);
        out.outline_color = r.geom.line;
        out.outline_px = r.geom.line_px;

        out.vertices.clear();
        out.triangle_faces.clear();
        for tri in &r.exported {
            for v in &tri.v {
                out.vertices.extend(v.iter().map(|&c| c as f32));
            }
            out.triangle_faces.push(tri.face);
        }

        out.faces.clear();
        for pal in &r.geom.pal {
            out.faces.push(GeomFace {
                entity: u32::from(pal.ent),
                rgb: pal.rgb,
                alpha: pal.alpha.min(256) as f32 / 256.0,
                overlay: false,
                paint: None,
            });
        }
        for (st, tri) in r.geom.stris.iter().zip(&r.exported) {
            out.faces[tri.face as usize].overlay = st.overlay;
        }

        out.entities.clear();
        out.paints.clear();
        for (ei, e) in self.frame.entities.iter().enumerate() {
            let mut ent = GeomEntity {
                id: e.id.clone(),
                kind: e.kind,
                drawn: e.drawn,
                outline: true,
                outline_style: None,
                emit: 0.0,
                soft: 0.0,
            };
            let mut paint = None;
            let look = match ev.shapes.get(ei).map(|s| s.as_ref()) {
                Some(Shape::Prism(p)) => {
                    ent.outline = p.outline;
                    paint = p.look.paint.as_ref();
                    Some(&p.look)
                }
                Some(Shape::Cyl(c)) => {
                    ent.outline = c.outline;
                    Some(&c.look)
                }
                Some(Shape::Arrow(a)) => {
                    ent.outline = a.outline;
                    paint = a.look.paint.as_ref();
                    Some(&a.look)
                }
                _ => None,
            };
            if let Some(look) = look {
                ent.emit = look.emit;
                ent.soft = look.soft * px;
                ent.outline_style = look.outline.map(|o| (rgb_u8(o.color), o.px * px));
            }
            if let (Some(paint), Some(&face)) = (paint, r.face0.get(ei)) {
                out.faces[face as usize].paint = Some(out.paints.len() as u32);
                out.paints.push(GeomPaint {
                    shape: match paint.shape {
                        PaintShape::Linear { from, to } => GeomPaintShape::Linear { from, to },
                        PaintShape::Radial { center, radius } => {
                            GeomPaintShape::Radial { center, radius }
                        }
                    },
                    stops: paint.stops.iter().map(|&(at, c)| (at, rgb_u8(c))).collect(),
                });
            }
            out.entities.push(ent);
        }
        out.anchors.clear();
        out.anchors.extend_from_slice(&r.anchors);
        out.anchors.resize(out.entities.len(), None);
    }
}

/// The geometry of the frame at time `t`. See [`GeometryExporter`] to reuse buffers across
/// frames.
///
/// ```
/// # #[cfg(all(feature = "text", feature = "bundled-fonts"))] {
/// use flatshade::{frame_geometry, FontSet, GeometryOptions, Scene, EXAMPLE_SCENE};
///
/// let scene = Scene::from_json(EXAMPLE_SCENE, &FontSet::bundled()).expect("a valid scene");
/// let g = frame_geometry(&scene, 1.9, &GeometryOptions::default());
/// assert!(g.triangle_count() > 0);
/// assert_eq!(g.vertices.len(), g.triangle_count() * 3 * flatshade::VERTEX_FLOATS);
/// # }
/// ```
pub fn frame_geometry(scene: &Scene, t: f64, opts: &GeometryOptions) -> FrameGeometry {
    let mut out = FrameGeometry::default();
    GeometryExporter::new().export(scene, t, opts, &mut out);
    out
}
