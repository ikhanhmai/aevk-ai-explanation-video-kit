//! The scene: typed data, evaluated at a time `t`.
//!
//! A scene is parsed and validated once (see `load.rs`); nothing here touches JSON. `Scene::eval`
//! is a pure function of `t`: it remembers nothing about earlier frames.

use crate::fonts::FontFace;
use std::borrow::Cow;
use std::sync::Arc;

/// Red, green and blue in 0..1.
pub(crate) type Rgb = [f64; 3];

pub(crate) fn rgb_u8(c: Rgb) -> [u8; 3] {
    let q = |v: f64| (v * 255.0 + 0.5).floor().clamp(0.0, 255.0) as u8;
    [q(c[0]), q(c[1]), q(c[2])]
}

#[derive(Clone, Debug)]
pub(crate) struct Meta {
    pub width: u32,
    pub height: u32,
    pub duration: f64,
    pub fps: f64,
}

#[derive(Clone, Debug)]
pub(crate) struct Style {
    pub background: Rgb,
    pub line: Rgb,
    pub line_px: f64,
}

#[derive(Clone, Debug)]
pub(crate) struct Camera {
    pub fov: f64,
    pub position: [f64; 3],
    pub target: [f64; 3],
    pub near: f64,
    pub far: f64,
    pub tracks: Vec<Track>,
}

/// The geometry of a gradient, in the object's own plane (world x and y).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum PaintShape {
    Linear { from: [f64; 2], to: [f64; 2] },
    Radial { center: [f64; 2], radius: f64 },
}

/// A gradient fill: a shape and 2 to 6 opaque colour stops with offsets from 0 to 1.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Paint {
    pub shape: PaintShape,
    pub stops: Vec<(f64, Rgb)>,
}

impl Paint {
    /// The colour a renderer without gradients uses: the average of the ramp over offsets 0 to 1
    /// (the first stop's colour before it, the last stop's colour after it). Only additions and
    /// multiplications, so it has the same bits on every target.
    pub fn mean(&self) -> Rgb {
        let first = self.stops[0];
        let last = self.stops[self.stops.len() - 1];
        let mut sum = [0.0; 3];
        let mut add = |w: f64, c: [f64; 3]| {
            for k in 0..3 {
                sum[k] += w * c[k];
            }
        };
        add(first.0, first.1);
        add(1.0 - last.0, last.1);
        for pair in self.stops.windows(2) {
            let w = (pair[1].0 - pair[0].0) / 2.0;
            add(w, pair[0].1);
            add(w, pair[1].1);
        }
        sum
    }
}

/// An outline written on one object: its own colour and width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct OutlineStyle {
    pub color: Rgb,
    pub px: f64,
}

/// The look keys of format 0.1 that a renderer without a GPU path does not draw (it only keeps
/// them, so that the geometry export can hand them on).
#[derive(Clone, Debug, Default)]
pub(crate) struct Look {
    /// A gradient on the object's `fill`. The plain `fill` colour then holds its mean.
    pub paint: Option<Paint>,
    /// 0 to 1: how much the object feeds a bloom or glow pass.
    pub emit: f64,
    /// Edge feather in pixels at the scene's own size.
    pub soft: f64,
    /// The object's own outline, when it gives one.
    pub outline: Option<OutlineStyle>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum ZSpec {
    /// A flat polygon in the plane z.
    Flat(f64),
    /// A profile extruded between two z values.
    Range([f64; 2]),
}

#[derive(Clone, Debug)]
pub(crate) struct Prism {
    pub profile: Vec<[f64; 2]>,
    pub z: ZSpec,
    pub fill: Rgb,
    pub side_fill: Option<Rgb>,
    pub layer: i32,
    pub outline: bool,
    pub opacity: f64,
    pub look: Look,
}

#[derive(Clone, Debug)]
pub(crate) struct Cyl {
    pub base: [f64; 3],
    pub r_top: f64,
    pub r_bottom: f64,
    pub height: f64,
    pub segments: u32,
    pub fill: Rgb,
    pub outline: bool,
    pub look: Look,
}

#[derive(Clone, Debug)]
pub(crate) struct Arrow {
    pub z: f64,
    pub from: [f64; 2],
    pub to: [f64; 2],
    pub width: f64,
    pub head_width: f64,
    pub head_length: f64,
    pub fill: Rgb,
    pub grow: f64,
    pub layer: i32,
    pub outline: bool,
    pub opacity: f64,
    pub look: Look,
}

#[derive(Clone)]
#[cfg_attr(not(feature = "text"), allow(dead_code))]
pub(crate) struct FontSpec {
    pub face: Arc<FontFace>,
    pub size: f64,
}

impl std::fmt::Debug for FontSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} {} at {} px",
            self.face.family, self.face.weight, self.size
        )
    }
}

#[derive(Clone, Copy, Debug)]
#[cfg_attr(not(feature = "text"), allow(dead_code))]
pub(crate) struct Shadow {
    pub rgb: [u8; 3],
    pub alpha: u8,
    pub blur: f64,
    pub dy: f64,
}

#[derive(Clone, Debug)]
#[cfg_attr(not(feature = "text"), allow(dead_code))]
pub(crate) struct Label {
    pub text: String,
    pub pos: [f64; 2],
    pub font: FontSpec,
    pub letter_spacing: f64,
    pub fill: Rgb,
    pub stroke: Rgb,
    pub stroke_px: f64,
    pub scale: f64,
    pub shadow: Option<Shadow>,
}

#[derive(Clone, Debug)]
pub(crate) enum Shape {
    Prism(Prism),
    Cyl(Cyl),
    Arrow(Arrow),
    Label(Label),
}

/// The kinds of object a scene file can declare.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    Prism,
    Polygon,
    Cylinder,
    Arrow,
    Label,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Prism => "prism",
            Kind::Polygon => "polygon",
            Kind::Cylinder => "cylinder",
            Kind::Arrow => "arrow",
            Kind::Label => "label",
        }
    }

    /// The properties a timeline event may animate on this kind of object.
    pub fn animatable(self) -> &'static [Prop] {
        match self {
            Kind::Prism | Kind::Polygon => &[Prop::Profile, Prop::Opacity, Prop::Fill],
            Kind::Cylinder => &[
                Prop::Base,
                Prop::Height,
                Prop::RadiusTop,
                Prop::RadiusBottom,
                Prop::Fill,
            ],
            Kind::Arrow => &[Prop::Grow, Prop::Opacity, Prop::From, Prop::To, Prop::Fill],
            Kind::Label => &[Prop::Scale, Prop::Pos],
        }
    }
}

/// An animatable property.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) enum Prop {
    Profile,
    Opacity,
    Fill,
    Grow,
    From,
    To,
    Scale,
    Pos,
    Base,
    Height,
    RadiusTop,
    RadiusBottom,
    CamPosition,
    CamTarget,
    CamFov,
}

impl Prop {
    pub fn name(self) -> &'static str {
        match self {
            Prop::Profile => "profile",
            Prop::Opacity => "opacity",
            Prop::Fill => "fill",
            Prop::Grow => "grow",
            Prop::From => "from",
            Prop::To => "to",
            Prop::Scale => "scale",
            Prop::Pos => "pos",
            Prop::Base => "base",
            Prop::Height => "height",
            Prop::RadiusTop => "radiusTop",
            Prop::RadiusBottom => "radiusBottom",
            Prop::CamPosition => "position",
            Prop::CamTarget => "target",
            Prop::CamFov => "fov",
        }
    }
}

/// The value of an animatable property.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Val {
    Num(f64),
    V2([f64; 2]),
    V3([f64; 3]),
    Profile(Vec<[f64; 2]>),
    /// A gradient fill; loading only lets two paints of one shape and stop count meet in a tween.
    Paint(Paint),
}

fn lerp_paint(a: &Paint, b: &Paint, k: f64) -> Option<Paint> {
    let mix = |x: f64, y: f64| x + (y - x) * k;
    let mix2 = |x: [f64; 2], y: [f64; 2]| [mix(x[0], y[0]), mix(x[1], y[1])];
    let shape = match (a.shape, b.shape) {
        (PaintShape::Linear { from: f0, to: t0 }, PaintShape::Linear { from: f1, to: t1 }) => {
            PaintShape::Linear {
                from: mix2(f0, f1),
                to: mix2(t0, t1),
            }
        }
        (
            PaintShape::Radial {
                center: c0,
                radius: r0,
            },
            PaintShape::Radial {
                center: c1,
                radius: r1,
            },
        ) => PaintShape::Radial {
            center: mix2(c0, c1),
            radius: mix(r0, r1),
        },
        _ => return None,
    };
    if a.stops.len() != b.stops.len() {
        return None;
    }
    let stops = a
        .stops
        .iter()
        .zip(&b.stops)
        .map(|(p, q)| {
            (
                mix(p.0, q.0),
                [
                    mix(p.1[0], q.1[0]),
                    mix(p.1[1], q.1[1]),
                    mix(p.1[2], q.1[2]),
                ],
            )
        })
        .collect();
    Some(Paint { shape, stops })
}

pub(crate) fn lerp(a: &Val, b: &Val, k: f64) -> Val {
    let mix = |x: f64, y: f64| x + (y - x) * k;
    match (a, b) {
        (Val::Num(x), Val::Num(y)) => Val::Num(mix(*x, *y)),
        (Val::V2(x), Val::V2(y)) => Val::V2([mix(x[0], y[0]), mix(x[1], y[1])]),
        (Val::V3(x), Val::V3(y)) => Val::V3([mix(x[0], y[0]), mix(x[1], y[1]), mix(x[2], y[2])]),
        (Val::Profile(x), Val::Profile(y)) if x.len() == y.len() => Val::Profile(
            x.iter()
                .zip(y)
                .map(|(p, q)| [mix(p[0], q[0]), mix(p[1], q[1])])
                .collect(),
        ),
        (Val::Paint(x), Val::Paint(y)) if lerp_paint(x, y, 0.0).is_some() => {
            lerp_paint(x, y, k).map_or_else(|| a.clone(), Val::Paint)
        }
        // Loading guarantees matching kinds and vertex counts; stay total anyway.
        _ => {
            if k < 1.0 {
                a.clone()
            } else {
                b.clone()
            }
        }
    }
}

/// Easing curves. Only additions and multiplications, so the result has the same bits on every
/// target.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Ease {
    Linear,
    InQuad,
    OutQuad,
    InOutQuad,
    InCubic,
    OutCubic,
    InOutCubic,
    OutBack,
}

impl Ease {
    pub const NAMES: [&'static str; 8] = [
        "linear",
        "inQuad",
        "outQuad",
        "inOutQuad",
        "inCubic",
        "outCubic",
        "inOutCubic",
        "outBack",
    ];

    pub fn parse(s: &str) -> Option<Ease> {
        Some(match s {
            "linear" => Ease::Linear,
            "inQuad" => Ease::InQuad,
            "outQuad" => Ease::OutQuad,
            "inOutQuad" => Ease::InOutQuad,
            "inCubic" => Ease::InCubic,
            "outCubic" => Ease::OutCubic,
            "inOutCubic" => Ease::InOutCubic,
            "outBack" => Ease::OutBack,
            _ => return None,
        })
    }

    pub fn at(self, k: f64) -> f64 {
        match self {
            Ease::Linear => k,
            Ease::InQuad => k * k,
            Ease::OutQuad => 1.0 - (1.0 - k) * (1.0 - k),
            Ease::InOutQuad => {
                if k < 0.5 {
                    2.0 * k * k
                } else {
                    let u = -2.0 * k + 2.0;
                    1.0 - u * u / 2.0
                }
            }
            Ease::InCubic => k * k * k,
            Ease::OutCubic => {
                let u = 1.0 - k;
                1.0 - u * u * u
            }
            Ease::InOutCubic => {
                if k < 0.5 {
                    4.0 * k * k * k
                } else {
                    let u = -2.0 * k + 2.0;
                    1.0 - u * u * u / 2.0
                }
            }
            Ease::OutBack => {
                let c1 = 1.70158;
                let c3 = c1 + 1.0;
                let u = k - 1.0;
                1.0 + c3 * u * u * u + c1 * u * u
            }
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Tween {
    pub at: f64,
    pub dur: f64,
    pub from: Val,
    pub to: Val,
    pub ease: Ease,
}

/// All events on one property of one object, in time order and not overlapping.
#[derive(Clone, Debug)]
pub(crate) struct Track {
    pub prop: Prop,
    /// The value before the first event, when that event gives an explicit `from`.
    pub initial: Option<Val>,
    pub tweens: Vec<Tween>,
}

impl Track {
    /// The property's value at `t`, or `None` while the object's own value still applies.
    pub fn sample(&self, t: f64) -> Option<Val> {
        let n = self.tweens.partition_point(|tw| tw.at <= t);
        if n == 0 {
            return self.initial.clone();
        }
        let tw = &self.tweens[n - 1];
        let k = if tw.dur > 0.0 {
            ((t - tw.at) / tw.dur).min(1.0)
        } else {
            1.0
        };
        Some(lerp(&tw.from, &tw.to, tw.ease.at(k)))
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Object {
    pub id: String,
    pub shape: Shape,
    pub tracks: Vec<Track>,
}

#[derive(Clone, Copy, Debug)]
#[cfg_attr(not(feature = "text"), allow(dead_code))]
pub(crate) struct Pop {
    pub from: f64,
    pub dur: f64,
}

#[derive(Clone, Debug)]
#[cfg_attr(not(feature = "text"), allow(dead_code))]
pub(crate) struct CaptionStyle {
    pub font: FontSpec,
    pub fill: Rgb,
    pub stroke: Rgb,
    pub stroke_px: f64,
    pub y: f64,
    pub shadow: Option<Shadow>,
    pub pop: Option<Pop>,
}

#[derive(Clone, Debug)]
#[cfg_attr(not(feature = "text"), allow(dead_code))]
pub(crate) struct Word {
    pub text: String,
    pub start: f64,
}

#[derive(Clone, Debug)]
#[cfg_attr(not(feature = "text"), allow(dead_code))]
pub(crate) struct Chunk {
    pub words: Vec<Word>,
    pub end: f64,
}

#[derive(Clone, Debug)]
#[cfg_attr(not(feature = "text"), allow(dead_code))]
pub(crate) struct Captions {
    pub style: CaptionStyle,
    pub chunks: Vec<Chunk>,
}

/// A validated scene.
///
/// Build one with [`Scene::from_json`]. A `Scene` is immutable and can be shared between threads;
/// every frame is a pure function of the scene and a time.
#[derive(Clone, Debug)]
pub struct Scene {
    pub(crate) meta: Meta,
    pub(crate) style: Style,
    pub(crate) camera: Camera,
    pub(crate) objects: Vec<Object>,
    pub(crate) captions: Option<Captions>,
}

/// The scene's state at one time.
pub(crate) struct Evaluated<'a> {
    pub shapes: Vec<Cow<'a, Shape>>,
    pub cam_pos: [f64; 3],
    pub cam_target: [f64; 3],
    pub cam_fov: f64,
}

fn set_prop(shape: &mut Shape, prop: Prop, v: Val) {
    match (shape, prop, v) {
        (Shape::Prism(p), Prop::Profile, Val::Profile(x)) => p.profile = x,
        (Shape::Prism(p), Prop::Opacity, Val::Num(x)) => p.opacity = x,
        (Shape::Prism(p), Prop::Fill, Val::V3(x)) => p.fill = x,
        (Shape::Prism(p), Prop::Fill, Val::Paint(x)) => {
            p.fill = x.mean();
            p.look.paint = Some(x);
        }
        (Shape::Cyl(c), Prop::Base, Val::V3(x)) => c.base = x,
        (Shape::Cyl(c), Prop::Height, Val::Num(x)) => c.height = x,
        (Shape::Cyl(c), Prop::RadiusTop, Val::Num(x)) => c.r_top = x,
        (Shape::Cyl(c), Prop::RadiusBottom, Val::Num(x)) => c.r_bottom = x,
        (Shape::Cyl(c), Prop::Fill, Val::V3(x)) => c.fill = x,
        (Shape::Arrow(a), Prop::Grow, Val::Num(x)) => a.grow = x,
        (Shape::Arrow(a), Prop::Opacity, Val::Num(x)) => a.opacity = x,
        (Shape::Arrow(a), Prop::From, Val::V2(x)) => a.from = x,
        (Shape::Arrow(a), Prop::To, Val::V2(x)) => a.to = x,
        (Shape::Arrow(a), Prop::Fill, Val::V3(x)) => a.fill = x,
        (Shape::Arrow(a), Prop::Fill, Val::Paint(x)) => {
            a.fill = x.mean();
            a.look.paint = Some(x);
        }
        (Shape::Label(l), Prop::Scale, Val::Num(x)) => l.scale = x,
        (Shape::Label(l), Prop::Pos, Val::V2(x)) => l.pos = x,
        // Loading only builds tracks whose property and value kind fit the object.
        _ => {}
    }
}

/// The object's own value of a property (what applies before any event).
pub(crate) fn base_prop(shape: &Shape, prop: Prop) -> Option<Val> {
    Some(match (shape, prop) {
        (Shape::Prism(p), Prop::Profile) => Val::Profile(p.profile.clone()),
        (Shape::Prism(p), Prop::Opacity) => Val::Num(p.opacity),
        (Shape::Prism(p), Prop::Fill) => match &p.look.paint {
            Some(paint) => Val::Paint(paint.clone()),
            None => Val::V3(p.fill),
        },
        (Shape::Cyl(c), Prop::Base) => Val::V3(c.base),
        (Shape::Cyl(c), Prop::Height) => Val::Num(c.height),
        (Shape::Cyl(c), Prop::RadiusTop) => Val::Num(c.r_top),
        (Shape::Cyl(c), Prop::RadiusBottom) => Val::Num(c.r_bottom),
        (Shape::Cyl(c), Prop::Fill) => Val::V3(c.fill),
        (Shape::Arrow(a), Prop::Grow) => Val::Num(a.grow),
        (Shape::Arrow(a), Prop::Opacity) => Val::Num(a.opacity),
        (Shape::Arrow(a), Prop::From) => Val::V2(a.from),
        (Shape::Arrow(a), Prop::To) => Val::V2(a.to),
        (Shape::Arrow(a), Prop::Fill) => match &a.look.paint {
            Some(paint) => Val::Paint(paint.clone()),
            None => Val::V3(a.fill),
        },
        (Shape::Label(l), Prop::Scale) => Val::Num(l.scale),
        (Shape::Label(l), Prop::Pos) => Val::V2(l.pos),
        _ => return None,
    })
}

impl Scene {
    /// Frame width in pixels.
    pub fn width(&self) -> u32 {
        self.meta.width
    }

    /// Frame height in pixels.
    pub fn height(&self) -> u32 {
        self.meta.height
    }

    /// Length of the scene in seconds. Always positive.
    pub fn duration(&self) -> f64 {
        self.meta.duration
    }

    /// The scene's own frame rate in frames per second. Always positive.
    pub fn fps(&self) -> f64 {
        self.meta.fps
    }

    /// Number of frames at the scene's own frame rate.
    pub fn frame_count(&self) -> usize {
        self.frame_count_at(self.meta.fps)
    }

    /// Number of frames at another frame rate: `duration * fps`, rounded, and at least 1.
    ///
    /// Frame `i` shows the time `i / fps`, which is always inside the scene.
    pub fn frame_count_at(&self, fps: f64) -> usize {
        let n = (self.meta.duration * fps).round();
        if n.is_finite() && n >= 1.0 {
            n as usize
        } else {
            1
        }
    }

    /// The ids of the scene's objects, in file order.
    pub fn object_ids(&self) -> Vec<&str> {
        self.objects.iter().map(|o| o.id.as_str()).collect()
    }

    /// Brings any time into `0..=duration`; a time that is not a number becomes 0.
    pub(crate) fn clamp_time(&self, t: f64) -> f64 {
        if t.is_nan() {
            0.0
        } else {
            t.clamp(0.0, self.meta.duration)
        }
    }

    pub(crate) fn eval(&self, t: f64) -> Evaluated<'_> {
        let shapes = self
            .objects
            .iter()
            .map(|o| {
                if o.tracks.is_empty() {
                    return Cow::Borrowed(&o.shape);
                }
                let mut shape = o.shape.clone();
                for tr in &o.tracks {
                    if let Some(v) = tr.sample(t) {
                        set_prop(&mut shape, tr.prop, v);
                    }
                }
                Cow::Owned(shape)
            })
            .collect();
        let c = &self.camera;
        let (mut cam_pos, mut cam_target, mut cam_fov) = (c.position, c.target, c.fov);
        for tr in &c.tracks {
            match (tr.prop, tr.sample(t)) {
                (Prop::CamPosition, Some(Val::V3(x))) => cam_pos = x,
                (Prop::CamTarget, Some(Val::V3(x))) => cam_target = x,
                (Prop::CamFov, Some(Val::Num(x))) => cam_fov = x,
                _ => {}
            }
        }
        Evaluated {
            shapes,
            cam_pos,
            cam_target,
            // an overshooting easing must not push the field of view out of range
            cam_fov: cam_fov.clamp(1.0, 170.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn easings_start_at_zero_and_end_at_one() {
        for name in Ease::NAMES {
            let e = Ease::parse(name).unwrap();
            assert!(e.at(0.0).abs() < 1e-12, "{name}");
            assert_eq!(e.at(1.0), 1.0, "{name}");
        }
        assert_eq!(Ease::parse("easeInOut"), None);
    }

    #[test]
    fn a_track_holds_its_last_value_and_honours_an_explicit_from() {
        let tr = Track {
            prop: Prop::Opacity,
            initial: Some(Val::Num(0.25)),
            tweens: vec![
                Tween {
                    at: 1.0,
                    dur: 1.0,
                    from: Val::Num(0.25),
                    to: Val::Num(0.75),
                    ease: Ease::Linear,
                },
                Tween {
                    at: 3.0,
                    dur: 0.0,
                    from: Val::Num(0.75),
                    to: Val::Num(0.0),
                    ease: Ease::Linear,
                },
            ],
        };
        assert_eq!(tr.sample(0.0), Some(Val::Num(0.25)));
        assert_eq!(tr.sample(1.5), Some(Val::Num(0.5)));
        assert_eq!(tr.sample(2.5), Some(Val::Num(0.75)));
        assert_eq!(tr.sample(3.0), Some(Val::Num(0.0)));
        assert_eq!(tr.sample(99.0), Some(Val::Num(0.0)));
    }
}
