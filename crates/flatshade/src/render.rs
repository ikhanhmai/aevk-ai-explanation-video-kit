//! From a scene and a time to pixels: evaluate, build meshes, clip, project, rasterise, draw text.

use crate::geom::{self, Mesh, E_BOUNDARY, E_INTERNAL};
use crate::load::MAX_FRAME_SIDE;
use crate::raster::{paint_ids, FrameGeom, Pal, Raster, RasterOpts, STri};
use crate::scene::{rgb_u8, Evaluated, Scene, Shape, ZSpec};
use std::borrow::Cow;

/// How edges are smoothed.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Antialiasing {
    /// Supersample the whole frame. The default.
    #[default]
    Full,
    /// Experimental: supersample only the tiles a mesh edge can cross. Faster, but outlines can
    /// break where solids pass through each other.
    Adaptive,
}

/// Options for rendering one frame. Two frames rendered with equal options from the same scene and
/// time have equal bytes.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct RenderOptions {
    /// Samples per pixel along each axis, 1 to 4 (so up to 16 samples per pixel). Values outside
    /// that range are brought into it. Default 4.
    pub samples: u8,
    /// Antialiasing mode. Default [`Antialiasing::Full`].
    pub antialiasing: Antialiasing,
    /// Draw outlines. Default true.
    pub outlines: bool,
    /// Draw labels and captions. Default true.
    pub text: bool,
    /// Render at another size than the scene's own, as (width, height) in pixels, each brought into
    /// 1..=4096. Lengths the scene gives in pixels (outline width, font size, text outline, shadow)
    /// are scaled by `height / scene height`. Default `None`: the scene's own size.
    ///
    /// Outlines are drawn in whole samples: a scaled outline is at least `2 / samples` pixels wide
    /// and at most 8.5 pixels with 4 samples (14, 17 and 18 pixels with 3, 2 and 1).
    pub size: Option<(u32, u32)>,
}

impl Default for RenderOptions {
    fn default() -> Self {
        RenderOptions {
            samples: 4,
            antialiasing: Antialiasing::Full,
            outlines: true,
            text: true,
            size: None,
        }
    }
}

/// What an entity is, which decides how the layout check treats it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EntityKind {
    /// A prism, polygon or cylinder.
    Scenery,
    /// An arrow.
    Arrow,
    /// A label.
    Label,
    /// The caption block as a whole.
    Captions,
}

impl EntityKind {
    /// Lower-case name used in reports.
    pub fn name(self) -> &'static str {
        match self {
            EntityKind::Scenery => "scenery",
            EntityKind::Arrow => "arrow",
            EntityKind::Label => "label",
            EntityKind::Captions => "captions",
        }
    }
}

/// One thing that can own pixels: a scene object, or the captions.
#[derive(Clone, Debug, PartialEq)]
pub struct Entity {
    /// The object's id, or `"captions"`.
    pub id: String,
    /// What kind of thing it is.
    pub kind: EntityKind,
    /// Whether anything of it was drawn in this frame, even if hidden behind something else.
    pub drawn: bool,
    /// Bounding box `[x0, y0, x1, y1]` in pixels of what was drawn, including parts hidden behind
    /// other objects and parts outside the frame. For text: glyphs and outline, without shadow.
    pub bbox: Option<[f64; 4]>,
}

/// A rendered frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frame {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// `width * height * 4` bytes, rows top to bottom, red, green, blue, alpha. Alpha is always 255.
    pub rgba: Vec<u8>,
    /// `width * height` entity ids: 0 is the background, `n` is `entities[n - 1]`. A pixel belongs
    /// to the entity on top at the pixel's id sample; an object that is less than half opaque does
    /// not take ownership.
    pub ids: Vec<u16>,
    /// The scene's objects in file order, then the captions if the scene has any.
    pub entities: Vec<Entity>,
}

impl Frame {
    /// How many pixels each entity owns; index `n` belongs to `entities[n]`.
    pub fn pixel_counts(&self) -> Vec<u32> {
        let mut counts = vec![0u32; self.entities.len() + 1];
        // neighbours mostly belong to one entity: count runs, not pixels
        let mut rest = &self.ids[..];
        while let Some(&id) = rest.first() {
            let mut run = 0;
            while let Some(next) = rest.get(run..run + 16) {
                if next.iter().any(|&n| n != id) {
                    break;
                }
                run += 16;
            }
            run += rest[run..].iter().take_while(|&&n| n == id).count();
            if let Some(c) = counts.get_mut(id as usize) {
                *c += run as u32;
            }
            rest = &rest[run..];
        }
        counts.remove(0);
        counts
    }

    /// How many pixels the entity with this id owns, or `None` if there is no such entity.
    pub fn pixels_of(&self, id: &str) -> Option<u32> {
        let n = self.entities.iter().position(|e| e.id == id)?;
        Some(self.pixel_counts()[n])
    }
}

/// Per-entity facts the layout check needs beyond what [`Entity`] exposes.
#[derive(Clone, Copy, Default)]
pub(crate) struct Extra {
    pub tri0: usize,
    pub tri1: usize,
    /// Summed screen area of the drawn triangles, clipped only by the near plane, in square pixels.
    pub area: f64,
    /// Whether the entity takes ownership of the pixels it covers (false below half opacity).
    pub owns: bool,
}

/// Renders frames and keeps its working buffers between them.
///
/// Reusing one `Renderer` for many frames avoids reallocating those buffers; it never changes the
/// pixels. Use one per thread.
pub struct Renderer {
    raster: Option<Raster>,
    pub(crate) geom: FrameGeom,
    pub(crate) extra: Vec<Extra>,
    /// The meshes and colours of the last frame's objects, and the scene they are from: an object nothing animates
    /// keeps them from frame to frame.
    built: Vec<Built>,
    built_of: Option<usize>,
    scr: Vec<Clipped>,
    /// Whether `build` also records the vertices of every triangle it hands the rasteriser.
    pub(crate) capture: bool,
    /// The recorded triangles, parallel to `geom.stris`; filled only when `capture` is set.
    pub(crate) exported: Vec<ExportTri>,
    /// The palette index of the first face of each object, in file order.
    pub(crate) face0: Vec<u32>,
    /// Per object, in file order, the screen point its rigid motion carries: filled only when
    /// `capture` is set (see `FrameGeometry::anchors`).
    pub(crate) anchors: Vec<Option<[f64; 2]>>,
    #[cfg(feature = "text")]
    texts: crate::text::TextCache,
}

/// One vertex of an exported triangle: screen x and y in pixels, NDC depth with the layer bias
/// applied, depth along the view direction, and the world x and y.
pub(crate) type ExportVertex = [f64; 6];

/// A triangle as the rasteriser got it, with the palette index of its face.
#[derive(Clone, Copy)]
pub(crate) struct ExportTri {
    pub v: [ExportVertex; 3],
    pub face: u32,
}

impl Default for Renderer {
    fn default() -> Self {
        Renderer::new()
    }
}

/// NDC depth pulled toward the camera per layer, so decals on coplanar faces win the depth test.
const BIAS: f64 = 3e-5;
/// An arrow whose larger screen dimension is below this many outline widths is not drawn.
const TINY_ARROW: f64 = 4.0;

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
/// The unit vector along `a`, or `fallback` when `a` has no direction.
fn unit_or(a: [f64; 3], fallback: [f64; 3]) -> [f64; 3] {
    let l = dot(a, a).sqrt();
    if l > 1e-12 && l.is_finite() {
        [a[0] / l, a[1] / l, a[2] / l]
    } else {
        fallback
    }
}

/// Makes entity `at` of a frame a fresh one. The frame may be the last one's: its ids are mostly the same, and writing
/// thousands of them again costs more than looking.
fn set_entity(entities: &mut Vec<Entity>, at: usize, id: &str, kind: EntityKind) {
    match entities.get_mut(at) {
        Some(e) => {
            if e.id != id {
                e.id = id.to_string();
            }
            e.kind = kind;
            e.drawn = false;
            e.bbox = None;
        }
        None => entities.push(Entity {
            id: id.to_string(),
            kind,
            drawn: false,
            bbox: None,
        }),
    }
}

/// What a frame needs of an object's shape: a pure function of it.
struct Built {
    kind: EntityKind,
    mesh: Option<Mesh>,
    colors: Vec<[u8; 3]>,
    layer: i32,
    overlay: bool,
    alpha: f64,
    outline: bool,
}

impl Built {
    fn of(shape: &Shape) -> Built {
        match shape {
            Shape::Prism(p) => Built {
                kind: EntityKind::Scenery,
                mesh: if p.opacity > 0.0 {
                    geom::prism(p)
                } else {
                    None
                },
                colors: match p.z {
                    ZSpec::Flat(_) => vec![rgb_u8(p.fill)],
                    ZSpec::Range(_) => {
                        let side = rgb_u8(p.side_fill.unwrap_or(p.fill));
                        let mut c = vec![side; p.profile.len() + 2];
                        c[0] = rgb_u8(p.fill);
                        c
                    }
                },
                layer: p.layer,
                overlay: !p.outline || p.opacity < 1.0,
                alpha: p.opacity,
                outline: p.outline,
            },
            Shape::Cyl(c) => Built {
                kind: EntityKind::Scenery,
                mesh: Some(geom::cyl(c)),
                colors: vec![rgb_u8(c.fill); 3],
                layer: 0,
                overlay: !c.outline,
                alpha: 1.0,
                outline: c.outline,
            },
            Shape::Arrow(a) => Built {
                kind: EntityKind::Arrow,
                mesh: if a.opacity > 0.0 {
                    geom::arrow(a)
                } else {
                    None
                },
                colors: vec![rgb_u8(a.fill)],
                layer: a.layer,
                overlay: !a.outline || a.opacity < 1.0,
                alpha: a.opacity,
                outline: a.outline,
            },
            Shape::Label(l) => Built {
                kind: EntityKind::Label,
                mesh: None,
                colors: vec![rgb_u8(l.fill)],
                layer: 0,
                overlay: false,
                alpha: 1.0,
                outline: true,
            },
        }
    }
}

/// A vertex in camera space: right, up, and distance along the view direction.
#[derive(Clone, Copy, Default)]
struct CamV {
    x: f64,
    y: f64,
    w: f64,
}

/// A mesh triangle after near-plane clipping and projection: 0, 3 or 4 screen vertices.
#[derive(Clone, Copy)]
struct Clipped {
    n: usize,
    p: [[f64; 3]; 4],
    /// The same vertices in camera space.
    cv: [CamV; 4],
    /// `edge[k]` is the flag of the edge from `p[k]` to `p[(k + 1) % n]`.
    edge: [i32; 4],
    front: bool,
}

/// Clips a camera-space triangle against the plane `w = near`, keeping `w >= near`.
///
/// A crossing point is always computed from the vertex in front toward the vertex behind, so two
/// triangles that share a crossing edge get bit-identical points and stay watertight.
fn clip_near(c: [CamV; 3], e: [i32; 3], near: f64, out: &mut [(CamV, i32); 4]) -> usize {
    let cut = |a: CamV, b: CamV| {
        let s = (a.w - near) / (a.w - b.w);
        CamV {
            x: a.x + (b.x - a.x) * s,
            y: a.y + (b.y - a.y) * s,
            w: near,
        }
    };
    let inside = [c[0].w >= near, c[1].w >= near, c[2].w >= near];
    let mut n = 0;
    for k in 0..3 {
        let j = (k + 1) % 3;
        match (inside[k], inside[j]) {
            (true, true) => {
                out[n] = (c[k], e[k]);
                n += 1;
            }
            (true, false) => {
                out[n] = (c[k], e[k]);
                // from the crossing point the outline runs along the near plane: a new boundary
                out[n + 1] = (cut(c[k], c[j]), E_BOUNDARY);
                n += 2;
            }
            (false, true) => {
                out[n] = (cut(c[j], c[k]), e[k]);
                n += 1;
            }
            (false, false) => {}
        }
    }
    n
}

fn area2(a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])
}

impl Renderer {
    /// A renderer with empty buffers.
    pub fn new() -> Renderer {
        Renderer {
            raster: None,
            geom: FrameGeom {
                stris: Vec::new(),
                pal: Vec::new(),
                segs: Vec::new(),
                line: [0; 3],
                line_px: 2.5,
                ov_strength: 0,
            },
            extra: Vec::new(),
            built: Vec::new(),
            built_of: None,
            scr: Vec::new(),
            capture: false,
            exported: Vec::new(),
            face0: Vec::new(),
            anchors: Vec::new(),
            #[cfg(feature = "text")]
            texts: crate::text::TextCache::default(),
        }
    }

    /// The size a frame will have for these options.
    pub(crate) fn output_size(scene: &Scene, opts: &RenderOptions) -> (usize, usize) {
        let (w, h) = opts.size.unwrap_or((scene.meta.width, scene.meta.height));
        (
            w.clamp(1, MAX_FRAME_SIDE) as usize,
            h.clamp(1, MAX_FRAME_SIDE) as usize,
        )
    }

    /// Renders the frame at time `t` (seconds) into `frame`, replacing its contents.
    ///
    /// The result depends only on the scene, the time and the options. `t` is brought into
    /// `0..=duration`; a `t` that is not a number counts as 0. This never fails: everything that
    /// could go wrong was rejected when the scene was loaded.
    pub fn render(&mut self, scene: &Scene, t: f64, opts: &RenderOptions, frame: &mut Frame) {
        let (w, h) = Self::output_size(scene, opts);
        let px = h as f64 / scene.meta.height as f64;
        frame.width = w as u32;
        frame.height = h as u32;
        frame.rgba.resize(w * h * 4, 0);
        frame.ids.resize(w * h, 0);
        let t = scene.clamp_time(t);
        let ev = scene.eval(t);
        self.build(scene, &ev, w, h, px, frame);
        if !self.raster.as_ref().is_some_and(|r| r.w == w && r.h == h) {
            self.raster = Some(Raster::new(w, h));
        }
        let ro = RasterOpts {
            ss: opts.samples.clamp(1, 4) as usize,
            adaptive: opts.antialiasing == Antialiasing::Adaptive,
            outline: opts.outlines,
        };
        if let Some(raster) = self.raster.as_mut() {
            raster.render(&self.geom, &ro, &mut frame.rgba, &mut frame.ids);
        }
        #[cfg(feature = "text")]
        if opts.text {
            self.draw_overlay(scene, t, &ev, px, frame, true);
        }
    }

    /// Renders which entity owns each pixel of the frame at time `t`, and which were drawn: the
    /// [`ids`](Frame::ids) and [`entities`](Frame::entities) that [`Renderer::render`] gives with one sample per
    /// pixel and text. The colours are not part of it: what `frame.rgba` holds afterwards means nothing.
    pub fn render_ids(
        &mut self,
        scene: &Scene,
        t: f64,
        size: Option<(u32, u32)>,
        frame: &mut Frame,
    ) {
        let opts = RenderOptions {
            samples: 1,
            outlines: false,
            size,
            ..RenderOptions::default()
        };
        let (w, h) = Self::output_size(scene, &opts);
        let px = h as f64 / scene.meta.height as f64;
        frame.width = w as u32;
        frame.height = h as u32;
        let t = scene.clamp_time(t);
        let ev = scene.eval(t);
        self.build(scene, &ev, w, h, px, frame);
        let painted = paint_ids(&self.geom, w, h, &mut frame.ids);
        if !painted {
            self.render(scene, t, &opts, frame);
        }
        #[cfg(feature = "text")]
        if painted {
            self.draw_overlay(scene, t, &ev, px, frame, false);
        }
    }

    /// Scene state at one time to screen-space triangles, palette, boundary segments and entities.
    pub(crate) fn build(
        &mut self,
        scene: &Scene,
        ev: &Evaluated,
        wi: usize,
        hi: usize,
        px: f64,
        frame: &mut Frame,
    ) {
        let (w, h) = (wi as f64, hi as f64);
        let cam = &scene.camera;
        let fwd = unit_or(sub(ev.cam_target, ev.cam_pos), [0.0, 0.0, -1.0]);
        // looking straight up or down leaves no horizontal direction: pick one
        let right = unit_or(cross(fwd, [0.0, 1.0, 0.0]), [1.0, 0.0, 0.0]);
        let up = cross(right, fwd);
        let ft = 1.0 / libm::tan(ev.cam_fov.to_radians() / 2.0);
        let (near, far) = (cam.near, cam.far);
        let to_cam = |p: [f64; 3]| {
            let d = sub(p, ev.cam_pos);
            CamV {
                x: dot(d, right),
                y: dot(d, up),
                w: dot(d, fwd),
            }
        };
        let to_world_xy = |c: CamV| -> [f64; 2] {
            let at = |k: usize| ev.cam_pos[k] + right[k] * c.x + up[k] * c.y + fwd[k] * c.w;
            [at(0), at(1)]
        };
        let to_screen = |c: CamV| -> [f64; 3] {
            let sx = w / 2.0 * (1.0 + ft / (w / h) * c.x / c.w);
            let sy = h / 2.0 * (1.0 - ft * c.y / c.w);
            let z = (far + near) / (far - near) - 2.0 * far * near / ((far - near) * c.w);
            [sx, sy, z]
        };

        let g = &mut self.geom;
        g.stris.clear();
        g.segs.clear();
        g.pal.clear();
        // face 0 is the background, and also "no overlay"
        g.pal.push(Pal {
            rgb: rgb_u8(scene.style.background),
            alpha: 256,
            edge: 0,
            ent: 0,
        });
        g.line = rgb_u8(scene.style.line);
        g.line_px = scene.style.line_px * px;
        g.ov_strength = 0;
        self.extra.clear();
        let mut face0s = std::mem::take(&mut self.face0);
        face0s.clear();
        let capture = self.capture;
        let exported = &mut self.exported;
        exported.clear();

        let built = &mut self.built;
        let same_scene = self.built_of == Some(scene.serial);
        self.built_of = Some(scene.serial);
        if !same_scene {
            built.clear();
        }
        for (ei, (o, shape)) in scene.objects.iter().zip(&ev.shapes).enumerate() {
            // a borrowed shape is the scene's own: what was built from it still holds
            match (built.get_mut(ei), shape) {
                (Some(_), Cow::Borrowed(_)) => {}
                (Some(b), Cow::Owned(shape)) => *b = Built::of(shape),
                (None, shape) => built.push(Built::of(shape)),
            }
            let b = &built[ei];
            face0s.push(g.pal.len() as u32);
            let ent = ei as u16 + 1;
            let a = b.alpha.clamp(0.0, 1.0);
            for c in &b.colors {
                let (alpha, edge) = if b.overlay {
                    (
                        (a * 256.0 + 0.5).floor() as u16,
                        if b.outline {
                            (a * 255.0 + 0.5).floor() as u8
                        } else {
                            0
                        },
                    )
                } else {
                    (256, 255)
                };
                g.pal.push(Pal {
                    rgb: *c,
                    alpha,
                    edge,
                    ent,
                });
            }
            set_entity(&mut frame.entities, ei, &o.id, b.kind);
            self.extra.push(Extra {
                owns: !b.overlay || (a * 256.0 + 0.5).floor() >= 128.0,
                ..Extra::default()
            });
        }
        let mut entities = scene.objects.len();
        if scene.captions.is_some() {
            set_entity(
                &mut frame.entities,
                entities,
                "captions",
                EntityKind::Captions,
            );
            entities += 1;
            self.extra.push(Extra {
                owns: true,
                ..Extra::default()
            });
        }
        frame.entities.truncate(entities);

        // The anchor of each object: the screen point that moves with it when its outermost group
        // or the camera moves it, so a renderer on a coarse pixel grid can shift the whole object
        // by one whole-pixel offset. A grouped object carries its outermost group's pivot; any
        // other object the point of the world origin on its own depth (z of its first vertex).
        self.anchors.clear();
        if capture {
            for (ei, b) in built.iter().enumerate() {
                let world = scene.root_group_anchor(ei, ev).or_else(|| {
                    let tri = b.mesh.as_ref()?.tris.first()?;
                    Some([0.0, 0.0, tri.p[0][2]])
                });
                let anchor = world
                    .map(to_cam)
                    .filter(|c| c.w >= near)
                    .map(to_screen)
                    .filter(|s| s[0].is_finite() && s[1].is_finite())
                    .map(|s| [s[0], s[1]]);
                self.anchors.push(anchor);
            }
        }

        let scr = &mut self.scr;
        let mut poly = [(CamV::default(), 0i32); 4];
        // opaque objects first, then overlays (translucent objects and decals) in file order
        for pass in [false, true] {
            for (ei, b) in built.iter().enumerate() {
                let mesh = match &b.mesh {
                    Some(m) if b.overlay == pass => m,
                    _ => continue,
                };
                let extra = &mut self.extra[ei];
                extra.tri0 = g.stris.len();
                scr.clear();
                // the groups the object follows move its vertices before the camera sees them
                let xf = ev.xf.get(ei).copied().flatten();
                let place = |p: [f64; 3]| xf.map_or(p, |x| x.apply(p));
                if xf.is_some_and(|x| x.is_point()) {
                    // Every vertex lands on one point, so no triangle has an area. What is left of the object is what
                    // trying them all would leave: that point as its box, and as an edge.
                    extra.tri1 = extra.tri0;
                    let point = mesh.tris.first().map(|t| to_cam(place(t.p[0])));
                    let Some(at) = point.filter(|c| c.w >= near).map(to_screen) else {
                        continue;
                    };
                    if b.kind == EntityKind::Arrow && 0.0 < TINY_ARROW * g.line_px {
                        continue;
                    }
                    if mesh.double_sided {
                        g.segs.push([at[0], at[1], at[0], at[1]]);
                    }
                    if at[0].is_finite() && at[1].is_finite() {
                        frame.entities[ei].bbox = Some([at[0], at[1], at[0], at[1]]);
                    }
                    continue;
                }
                for t in &mesh.tris {
                    let c = [
                        to_cam(place(t.p[0])),
                        to_cam(place(t.p[1])),
                        to_cam(place(t.p[2])),
                    ];
                    let mut out = Clipped {
                        n: 0,
                        p: [[0.0; 3]; 4],
                        cv: [CamV::default(); 4],
                        edge: [E_INTERNAL; 4],
                        front: false,
                    };
                    let n = clip_near(c, t.edge, near, &mut poly);
                    if n >= 3 {
                        out.n = n;
                        for (k, (v, edge)) in poly.iter().take(n).enumerate() {
                            out.p[k] = to_screen(*v);
                            out.cv[k] = *v;
                            out.edge[k] = *edge;
                        }
                        let mut a2 = area2(out.p[0], out.p[1], out.p[2]);
                        if n == 4 {
                            a2 += area2(out.p[0], out.p[2], out.p[3]);
                        }
                        out.front = a2 < 0.0;
                    }
                    scr.push(out);
                }
                let mut bbox = [
                    f64::INFINITY,
                    f64::INFINITY,
                    f64::NEG_INFINITY,
                    f64::NEG_INFINITY,
                ];
                for cl in scr.iter() {
                    for v in &cl.p[..cl.n] {
                        bbox = [
                            bbox[0].min(v[0]),
                            bbox[1].min(v[1]),
                            bbox[2].max(v[0]),
                            bbox[3].max(v[1]),
                        ];
                    }
                }
                // An arrow that is still smaller than a few line widths (the first moment of its
                // grow-in) would be nothing but a blob of outline: leave it out until it has a shape.
                let tiny = (bbox[2] - bbox[0]).max(bbox[3] - bbox[1]) < TINY_ARROW * g.line_px;
                if frame.entities[ei].kind == EntityKind::Arrow && tiny {
                    extra.tri1 = extra.tri0;
                    continue;
                }
                for (ti, t) in mesh.tris.iter().enumerate() {
                    let cl = scr[ti];
                    if cl.n == 0 {
                        continue; // entirely behind the near plane
                    }
                    if !cl.front && !mesh.double_sided {
                        continue;
                    }
                    let id = face0s[ei] + t.face as u32;
                    // a clipped triangle can become a quad: split it along the diagonal 0-2
                    let pieces: [([usize; 3], [i32; 3]); 2] = [
                        (
                            [0, 1, 2],
                            [
                                cl.edge[0],
                                cl.edge[1],
                                if cl.n == 3 { cl.edge[2] } else { E_INTERNAL },
                            ],
                        ),
                        ([0, 2, 3], [E_INTERNAL, cl.edge[2], cl.edge[3]]),
                    ];
                    for (idx, edges) in &pieces[..cl.n - 2] {
                        let p = [cl.p[idx[0]], cl.p[idx[1]], cl.p[idx[2]]];
                        let bias = b.layer as f64 * BIAS;
                        if let Some(st) = STri::new(p, id, b.overlay, bias) {
                            g.stris.push(st);
                            extra.area += area2(p[0], p[1], p[2]).abs() / 2.0;
                            if capture {
                                let vertex = |k: usize| {
                                    let at = to_world_xy(cl.cv[idx[k]]);
                                    // gradients are measured in the object's own plane
                                    let [wx, wy] = xf.map_or(at, |x| x.unapply_xy(at));
                                    [p[k][0], p[k][1], p[k][2] - bias, cl.cv[idx[k]].w, wx, wy]
                                };
                                exported.push(ExportTri {
                                    v: [vertex(0), vertex(1), vertex(2)],
                                    face: id,
                                });
                            }
                        }
                        for k in 0..3 {
                            let e = edges[k];
                            let boundary = e == E_BOUNDARY
                                || (e >= 0
                                    && !scr.get(e as usize).is_some_and(|nb| nb.n > 0 && nb.front));
                            if boundary {
                                let (q, r) = (p[k], p[(k + 1) % 3]);
                                g.segs.push([q[0], q[1], r[0], r[1]]);
                            }
                        }
                    }
                }
                extra.tri1 = g.stris.len();
                let info = &mut frame.entities[ei];
                info.drawn = extra.tri1 > extra.tri0;
                if bbox.iter().all(|v| v.is_finite()) {
                    info.bbox = Some(bbox);
                }
                if b.overlay && info.drawn && b.outline {
                    g.ov_strength = g
                        .ov_strength
                        .max((b.alpha.clamp(0.0, 1.0) * 255.0 + 0.5).floor() as u8);
                }
            }
        }
        self.face0 = face0s;
    }

    /// Draws the text of the frame; without `colours`, only into its ids and entities.
    #[cfg(feature = "text")]
    fn draw_overlay(
        &mut self,
        scene: &Scene,
        t: f64,
        ev: &Evaluated,
        px: f64,
        frame: &mut Frame,
        colours: bool,
    ) {
        let (w, h) = (frame.width as usize, frame.height as usize);
        self.texts.next_frame();
        for_each_text(scene, t, ev, (w, h), px, &mut |ei, text, at, scale, st| {
            let Some(run) = self.texts.run((w, h), text, at, scale, st) else {
                return;
            };
            if colours {
                run.paint(&mut frame.rgba, w);
            }
            run.claim(&mut frame.ids, w, ei as u16 + 1);
            let e = &mut frame.entities[ei];
            e.bbox = Some(match e.kind {
                EntityKind::Captions => union(e.bbox, run.ink),
                _ => run.ink,
            });
            e.drawn = true;
        });
    }
}

/// Takes a run of text: the entity it belongs to (its index), the text, where its centre is, its scale and its style.
#[cfg(feature = "text")]
pub(crate) type DrawRun<'a> = dyn FnMut(usize, &str, (f64, f64), f64, &crate::text::TextStyle) + 'a;

/// Calls `draw` with every run of text of the frame at time `t`, in drawing order.
#[cfg(feature = "text")]
pub(crate) fn for_each_text(
    scene: &Scene,
    t: f64,
    ev: &Evaluated,
    (w, h): (usize, usize),
    px: f64,
    draw: &mut DrawRun,
) {
    use crate::text::TextStyle;
    for (ei, shape) in ev.shapes.iter().enumerate() {
        if let Shape::Label(l) = shape.as_ref() {
            let st = TextStyle {
                face: &l.font.face,
                size: l.font.size * px,
                letter_spacing: l.letter_spacing * px,
                fill: rgb_u8(l.fill),
                stroke: rgb_u8(l.stroke),
                stroke_px: l.stroke_px * px,
                shadow: l.shadow.map(|s| scale_shadow(s, px)),
            };
            let at = (l.pos[0] * w as f64, l.pos[1] * h as f64);
            draw(ei, &l.text, at, l.scale, &st);
        }
    }
    let Some(caps) = &scene.captions else { return };
    let Some(chunk) = caps
        .chunks
        .iter()
        .find(|c| t >= c.words[0].start && t < c.end)
    else {
        return;
    };
    let cs = &caps.style;
    let st = caption_style(cs, px);
    for (i, (cx, _)) in caption_slots(chunk, &st, w).into_iter().enumerate() {
        let wd = &chunk.words[i];
        let scale = if t < wd.start {
            0.0
        } else {
            match &cs.pop {
                Some(p) if p.dur > 0.0 => {
                    p.from + (1.0 - p.from) * ((t - wd.start) / p.dur).min(1.0)
                }
                _ => 1.0,
            }
        };
        let at = (cx, cs.y * h as f64);
        draw(ev.shapes.len(), &wd.text, at, scale, &st);
    }
}

#[cfg(feature = "text")]
fn scale_shadow(s: crate::scene::Shadow, px: f64) -> crate::scene::Shadow {
    crate::scene::Shadow {
        blur: s.blur * px,
        dy: s.dy * px,
        ..s
    }
}

#[cfg(feature = "text")]
fn caption_style(cs: &crate::scene::CaptionStyle, px: f64) -> crate::text::TextStyle<'_> {
    crate::text::TextStyle {
        face: &cs.font.face,
        size: cs.font.size * px,
        letter_spacing: 0.0,
        fill: rgb_u8(cs.fill),
        stroke: rgb_u8(cs.stroke),
        stroke_px: cs.stroke_px * px,
        shadow: cs.shadow.map(|s| scale_shadow(s, px)),
    }
}

/// Centre x and advance width of every word of a chunk. The layout is fixed for the whole chunk,
/// so a word does not move when the next one appears.
#[cfg(feature = "text")]
fn caption_slots(
    chunk: &crate::scene::Chunk,
    st: &crate::text::TextStyle,
    w: usize,
) -> Vec<(f64, f64)> {
    use crate::text::measure;
    let sp = measure(st.face, st.size, 0.0, " ");
    let ws: Vec<f64> = chunk
        .words
        .iter()
        .map(|wd| measure(st.face, st.size, 0.0, &wd.text))
        .collect();
    let total: f64 = ws.iter().sum::<f64>() + sp * (ws.len() - 1) as f64;
    let mut x = w as f64 / 2.0 - total / 2.0;
    ws.iter()
        .map(|&width| {
            let cx = x + width / 2.0;
            x += width + sp;
            (cx, width)
        })
        .collect()
}

#[cfg(feature = "text")]
fn union(a: Option<[f64; 4]>, b: [f64; 4]) -> [f64; 4] {
    match a {
        Some(a) => [
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ],
        None => b,
    }
}

/// The box that encloses every word of a chunk drawn at `scale`, glyphs and outline.
#[cfg(feature = "text")]
fn chunk_ink(
    chunk: &crate::scene::Chunk,
    st: &crate::text::TextStyle,
    w: usize,
    cy: f64,
    scale: f64,
) -> Option<[f64; 4]> {
    let mut ink: Option<[f64; 4]> = None;
    for (i, (cx, _)) in caption_slots(chunk, st, w).into_iter().enumerate() {
        if let Some(b) = crate::text::ink_box(&chunk.words[i].text, cx, cy, scale, st) {
            ink = Some(union(ink, b));
        }
    }
    ink
}

/// The box that encloses every caption chunk when fully shown, for a frame of the given size.
#[cfg(feature = "text")]
pub(crate) fn caption_area(scene: &Scene, w: usize, h: usize) -> Option<[f64; 4]> {
    let caps = scene.captions.as_ref()?;
    let px = h as f64 / scene.meta.height as f64;
    let st = caption_style(&caps.style, px);
    let cy = caps.style.y * h as f64;
    let mut area: Option<[f64; 4]> = None;
    for chunk in &caps.chunks {
        if let Some(b) = chunk_ink(chunk, &st, w, cy, 1.0) {
            area = Some(union(area, b));
        }
    }
    area
}

/// Without text support there are no captions, so no caption area.
#[cfg(not(feature = "text"))]
pub(crate) fn caption_area(_scene: &Scene, _w: usize, _h: usize) -> Option<[f64; 4]> {
    None
}

/// One caption chunk as the layout check measures it.
#[cfg_attr(not(feature = "text"), allow(dead_code))]
pub(crate) struct ChunkBox {
    /// The chunk's words, joined by spaces.
    pub text: String,
    /// When the first word appears, in seconds.
    pub start: f64,
    /// When the chunk goes away, in seconds; never after the end of the scene.
    pub end: f64,
    /// The box that encloses all words at full size and, when words pop in larger than that, at
    /// the size they start at. `None` when the chunk draws nothing.
    pub ink: Option<[f64; 4]>,
}

/// Every caption chunk of the scene with the room it takes in a frame of the given size. The
/// room a chunk takes does not depend on time, so it is measured without rendering.
#[cfg(feature = "text")]
pub(crate) fn caption_boxes(scene: &Scene, w: usize, h: usize) -> Vec<ChunkBox> {
    let Some(caps) = scene.captions.as_ref() else {
        return Vec::new();
    };
    let px = h as f64 / scene.meta.height as f64;
    let st = caption_style(&caps.style, px);
    let cy = caps.style.y * h as f64;
    let pop_from = caps.style.pop.map_or(1.0, |p| p.from);
    caps.chunks
        .iter()
        .map(|chunk| {
            let mut ink = chunk_ink(chunk, &st, w, cy, 1.0);
            if pop_from > 1.0 {
                if let Some(b) = chunk_ink(chunk, &st, w, cy, pop_from) {
                    ink = Some(union(ink, b));
                }
            }
            let words: Vec<&str> = chunk.words.iter().map(|wd| wd.text.as_str()).collect();
            ChunkBox {
                text: words.join(" "),
                start: chunk.words[0].start,
                end: chunk.end.min(scene.meta.duration),
                ink,
            }
        })
        .collect()
}

/// Without text support there are no captions to measure.
#[cfg(not(feature = "text"))]
pub(crate) fn caption_boxes(_scene: &Scene, _w: usize, _h: usize) -> Vec<ChunkBox> {
    Vec::new()
}

/// Renders one frame.
///
/// A convenience for single frames; to render many, keep a [`Renderer`] and call
/// [`Renderer::render`], which reuses its buffers. Both give the same bytes.
pub fn render_frame(scene: &Scene, t: f64, opts: &RenderOptions) -> Frame {
    let mut frame = Frame::default();
    Renderer::new().render(scene, t, opts, &mut frame);
    frame
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f64, y: f64, w: f64) -> CamV {
        CamV { x, y, w }
    }

    #[test]
    fn clipping_keeps_what_is_in_front_of_the_near_plane() {
        let mut out = [(CamV::default(), 0i32); 4];
        let e = [10, 11, 12];
        // entirely in front: unchanged
        let n = clip_near(
            [v(0.0, 0.0, 5.0), v(1.0, 0.0, 6.0), v(0.0, 1.0, 7.0)],
            e,
            1.0,
            &mut out,
        );
        assert_eq!(n, 3);
        assert_eq!([out[0].1, out[1].1, out[2].1], e);
        // entirely behind: nothing
        let n = clip_near(
            [v(0.0, 0.0, 0.5), v(1.0, 0.0, 0.1), v(0.0, 1.0, -3.0)],
            e,
            1.0,
            &mut out,
        );
        assert_eq!(n, 0);
        // one vertex behind: a quad, with a new boundary edge along the plane
        let n = clip_near(
            [v(0.0, 0.0, 3.0), v(4.0, 0.0, 3.0), v(0.0, 4.0, -1.0)],
            e,
            1.0,
            &mut out,
        );
        assert_eq!(n, 4);
        assert!(out[..4].iter().all(|(p, _)| p.w >= 1.0));
        assert_eq!(out[..4].iter().filter(|(p, _)| p.w == 1.0).count(), 2);
        assert_eq!(
            out[..4]
                .iter()
                .filter(|(_, edge)| *edge == E_BOUNDARY)
                .count(),
            1
        );
        assert_eq!([out[0].1, out[1].1, out[3].1], [10, 11, 12]);
        // two vertices behind: a triangle
        let n = clip_near(
            [v(0.0, 0.0, 3.0), v(4.0, 0.0, -1.0), v(0.0, 4.0, -1.0)],
            e,
            1.0,
            &mut out,
        );
        assert_eq!(n, 3);
        assert!(out[..3].iter().all(|(p, _)| p.w >= 1.0));
    }

    #[test]
    fn two_triangles_sharing_a_crossing_edge_are_cut_at_the_same_point() {
        let (a, b) = (v(0.37, 1.91, 7.3), v(5.21, -2.77, -4.9));
        let (c, d) = (v(-3.0, 0.4, 2.0), v(6.0, 3.3, 1.5));
        let mut one = [(CamV::default(), 0i32); 4];
        let mut two = [(CamV::default(), 0i32); 4];
        // the edge a-b is walked in opposite directions by the two triangles
        let n1 = clip_near([a, b, c], [0, 0, 0], 1.0, &mut one);
        let n2 = clip_near([b, a, d], [0, 0, 0], 1.0, &mut two);
        let on_plane = |poly: &[(CamV, i32)]| -> Vec<(u64, u64)> {
            poly.iter()
                .filter(|(p, _)| p.w == 1.0)
                .map(|(p, _)| (p.x.to_bits(), p.y.to_bits()))
                .collect()
        };
        let (p1, p2) = (on_plane(&one[..n1]), on_plane(&two[..n2]));
        assert!(
            p1.iter().any(|p| p2.contains(p)),
            "{p1:?} and {p2:?} share no point"
        );
    }

    #[test]
    fn a_scene_can_be_shared_between_threads() {
        fn shareable<T: Send + Sync>() {}
        shareable::<Scene>();
        shareable::<crate::FontSet>();
        shareable::<Frame>();
        fn movable<T: Send>() {}
        movable::<Renderer>();
    }
}
