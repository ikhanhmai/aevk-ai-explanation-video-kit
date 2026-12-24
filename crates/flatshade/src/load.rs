//! Strict loading: JSON text to a validated [`Scene`], or every problem that could be found.
//!
//! Nothing is rendered here, but everything a frame could later trip over is checked: unknown keys,
//! ids, timeline targets, property and easing names, colours, vertex counts of morphs, overlapping
//! events, profile shapes, fonts and glyphs, and size limits.

use crate::diag::{self, Diagnostic};
use crate::fonts::FontSet;
use crate::json::{self, describe, quote, Fields, Sink};
use crate::scene::*;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The base value of `format`: the format every release reads.
pub const FORMAT: &str = "flatshade/0.0";
/// The additive revision of the format: everything in 0.0, plus gradient fills, `emit`, `soft` and
/// an outline written per object. A renderer without those draws them in the documented degraded
/// way; the geometry export hands them on.
pub const FORMAT_0_1: &str = "flatshade/0.1";
/// Largest frame width or height, in pixels.
pub const MAX_FRAME_SIDE: u32 = 4096;
/// Largest number of faces in one scene (each prism side, cap, arrow and text block is one face).
pub const MAX_FACES: usize = 65_535;

const COORD_LIMIT: f64 = 1.0e6;
const MAX_PROFILE: usize = 256;
const EPS_TIME: f64 = 1e-9;

/// A number no other scene loaded by this program has.
fn next_serial() -> usize {
    static LAST: AtomicUsize = AtomicUsize::new(0);
    LAST.fetch_add(1, Ordering::Relaxed) + 1
}

impl Scene {
    /// Parses and validates a scene.
    ///
    /// On failure the result lists every problem found, not only the first. `fonts` is the complete
    /// set of fonts the scene may use: a font is matched by exact family and weight, and every
    /// character of every label and caption must have a glyph in its font.
    ///
    /// A byte order mark at the start of the text is ignored.
    pub fn from_json(text: &str, fonts: &FontSet) -> Result<Scene, Vec<Diagnostic>> {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let mut sink = Sink::default();
        let Some(root) = json::parse(text, &mut sink) else {
            return Err(sink.diags);
        };
        let scene = load(&root, fonts, &mut sink);
        match scene {
            Some(scene) if sink.diags.is_empty() => Ok(scene),
            _ => {
                if sink.diags.is_empty() {
                    // Unreachable by construction; never return an empty error list.
                    sink.push(
                        diag::WRONG_TYPE,
                        "",
                        "a scene that could not be assembled".to_string(),
                        "a flatshade/0.0 scene",
                    );
                }
                Err(sink.diags)
            }
        }
    }
}

/// One entry of `objects`, as far as it could be read.
struct Slot {
    id: Option<String>,
    kind: Option<Kind>,
    shape: Option<Shape>,
    /// The transform of a `group` (and then `shape` is `None`).
    group: Option<Group>,
    /// The `parent` key: the group id and the pointer of the value.
    parent: Option<(String, String)>,
    pointer: String,
}

enum Target {
    Object(usize),
    Camera,
}

struct Event {
    target: Target,
    prop: Prop,
    from: Option<Val>,
    to: Val,
    at: f64,
    dur: f64,
    ease: Ease,
    pointer: String,
}

fn load(root: &Value, fonts: &FontSet, sink: &mut Sink) -> Option<Scene> {
    let mut top = Fields::open(root, "", sink)?;
    let mut v01 = false;
    if let Some((v, p)) = top.req("format", sink) {
        v01 = v.as_str() == Some(FORMAT_0_1);
        if !v01 && v.as_str() != Some(FORMAT) {
            sink.push_hint(
                diag::FORMAT,
                &p,
                describe(v),
                "the string \"flatshade/0.0\" or \"flatshade/0.1\"",
                "this version reads flatshade/0.0 and flatshade/0.1 scenes".to_string(),
            );
        }
    }
    let meta = top
        .req("meta", sink)
        .and_then(|(v, p)| load_meta(v, &p, sink));
    let style = top
        .req("style", sink)
        .and_then(|(v, p)| load_style(v, &p, sink));
    let camera = top
        .req("camera", sink)
        .and_then(|(v, p)| load_camera(v, &p, sink));

    let mut slots: Vec<Slot> = Vec::new();
    if let Some((v, p)) = top.req("objects", sink) {
        if let Some(items) = json::array(v, &p, sink, "an array of objects") {
            for (i, o) in items.iter().enumerate() {
                slots.push(load_object(o, &json::item(&p, i), fonts, v01, sink));
            }
        }
    }
    let ids = index_ids(&slots, sink);
    let parents = resolve_parents(&slots, &ids, sink);

    let duration = meta.as_ref().map(|m| m.duration);
    let fps = meta.as_ref().map(|m| m.fps);
    let mut events: Vec<Event> = Vec::new();
    let env = EventEnv { duration, v01 };
    if let Some((v, p)) = top.opt("timeline") {
        if let Some(items) = json::array(v, &p, sink, "an array of events") {
            for (i, e) in items.iter().enumerate() {
                let pointer = json::item(&p, i);
                load_event(e, &pointer, &slots, &ids, env, sink, &mut events);
            }
        }
    }
    let captions = top
        .opt("captions")
        .and_then(|(v, p)| load_captions(v, &p, fonts, duration.zip(fps), sink));
    top.close(sink);

    let faces: usize = slots
        .iter()
        .filter_map(|s| s.shape.as_ref())
        .map(face_count)
        .sum::<usize>()
        + usize::from(captions.is_some());
    if faces > MAX_FACES {
        sink.push_hint(
            diag::TOO_MANY_FACES,
            "/objects",
            format!("{faces} faces in total"),
            &format!("at most {MAX_FACES} faces"),
            "a prism has one face per profile edge plus two caps; use fewer or simpler objects"
                .to_string(),
        );
    }

    let (mut object_tracks, camera_tracks) = build_tracks(events, &slots, camera.as_ref(), sink);

    let mut camera = camera?;
    camera.tracks = camera_tracks;
    // `parents` holds slot indices; the scene keeps groups in a list of their own
    let mut group_index = vec![None; slots.len()];
    let mut group_count = 0;
    for (i, slot) in slots.iter().enumerate() {
        if slot.kind == Some(Kind::Group) {
            group_index[i] = Some(group_count);
            group_count += 1;
        }
    }
    let parent_of = |i: usize| parents[i].and_then(|p| group_index[p]);
    let mut objects = Vec::with_capacity(slots.len() - group_count);
    let mut groups = Vec::with_capacity(group_count);
    for (i, slot) in slots.into_iter().enumerate() {
        let tracks = std::mem::take(&mut object_tracks[i]);
        match slot.group {
            Some(group) => groups.push(GroupNode {
                id: slot.id?,
                group,
                parent: parent_of(i),
                tracks,
            }),
            None => objects.push(Object {
                id: slot.id?,
                shape: slot.shape?,
                tracks,
                parent: parent_of(i),
            }),
        }
    }
    Some(Scene {
        serial: next_serial(),
        meta: meta?,
        style: style?,
        camera,
        objects,
        groups,
        captions,
    })
}

fn face_count(shape: &Shape) -> usize {
    match shape {
        Shape::Prism(p) => match p.z {
            ZSpec::Flat(_) => 1,
            ZSpec::Range(_) => p.profile.len() + 2,
        },
        Shape::Cyl(_) => 3,
        Shape::Arrow(_) | Shape::Label(_) => 1,
    }
}

// ---------------------------------------------------------------- values

/// `#rgb`, `#rrggbb` or `#rrggbbaa` as four bytes.
pub(crate) fn parse_hex(s: &str) -> Option<[u8; 4]> {
    let digits: Vec<u8> = s
        .strip_prefix('#')?
        .chars()
        .map(|c| c.to_digit(16).map(|d| d as u8))
        .collect::<Option<_>>()?;
    let pair = |i: usize| digits[i] * 16 + digits[i + 1];
    match digits.len() {
        3 => Some([digits[0] * 17, digits[1] * 17, digits[2] * 17, 255]),
        6 => Some([pair(0), pair(2), pair(4), 255]),
        8 => Some([pair(0), pair(2), pair(4), pair(6)]),
        _ => None,
    }
}

const COLOUR_FORMS: &str = "a colour written #rgb, #rrggbb or #rrggbbaa";

fn colour(v: &Value, pointer: &str, sink: &mut Sink) -> Option<[u8; 4]> {
    let Value::String(s) = v else {
        sink.push(diag::COLOUR, pointer, describe(v), COLOUR_FORMS);
        return None;
    };
    let parsed = parse_hex(s);
    if parsed.is_none() {
        let hex = s.strip_prefix('#');
        let hint = match hex {
            Some(h) if h.chars().all(|c| c.is_ascii_hexdigit()) => {
                format!("this has {} hex digits; use 3, 6 or 8", h.len())
            }
            Some(_) => "only the digits 0-9 and a-f may follow the #".to_string(),
            None => "start with # and give hex digits, for example #4aa3df".to_string(),
        };
        sink.push_hint(diag::COLOUR, pointer, quote(s), COLOUR_FORMS, hint);
    }
    parsed
}

fn to_rgb(c: [u8; 4]) -> Rgb {
    [
        c[0] as f64 / 255.0,
        c[1] as f64 / 255.0,
        c[2] as f64 / 255.0,
    ]
}

/// A colour that must be opaque.
fn opaque(v: &Value, pointer: &str, sink: &mut Sink) -> Option<Rgb> {
    let c = colour(v, pointer, sink)?;
    if c[3] != 255 {
        sink.push_hint(
            diag::ALPHA,
            pointer,
            describe(v),
            "an opaque colour (#rgb, #rrggbb, or #rrggbbaa ending in ff)",
            "transparency is set with the object's opacity; only shadow colours may carry alpha"
                .to_string(),
        );
        return None;
    }
    Some(to_rgb(c))
}

fn coord(v: &Value, pointer: &str, sink: &mut Sink) -> Option<f64> {
    json::number_in(
        v,
        pointer,
        sink,
        -COORD_LIMIT,
        COORD_LIMIT,
        "a coordinate between -1000000 and 1000000",
    )
}

fn point<const N: usize>(v: &Value, pointer: &str, sink: &mut Sink) -> Option<[f64; N]> {
    let p = json::vector::<N>(v, pointer, sink)?;
    if p.iter().all(|x| x.abs() <= COORD_LIMIT) {
        Some(p)
    } else {
        sink.push(
            diag::RANGE,
            pointer,
            describe(v),
            "coordinates between -1000000 and 1000000",
        );
        None
    }
}

fn positive(v: &Value, pointer: &str, sink: &mut Sink, max: f64, what: &str) -> Option<f64> {
    json::number_in(v, pointer, sink, f64::MIN_POSITIVE, max, what)
}

fn unit_interval(v: &Value, pointer: &str, sink: &mut Sink) -> Option<f64> {
    json::number_in(v, pointer, sink, 0.0, 1.0, "a number from 0 to 1")
}

/// Reads an optional key: the default when absent, the parsed value when present, `None` when
/// present but wrong.
fn or_default<T>(
    got: Option<(&Value, String)>,
    default: T,
    sink: &mut Sink,
    parse: impl FnOnce(&Value, &str, &mut Sink) -> Option<T>,
) -> Option<T> {
    match got {
        None => Some(default),
        Some((v, p)) => parse(v, &p, sink),
    }
}

fn orient(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// Two non-adjacent edges that properly cross, if any. Edge `i` joins vertex `i` and `i + 1`.
pub(crate) fn crossing_edges(p: &[[f64; 2]]) -> Option<(usize, usize)> {
    let n = p.len();
    for i in 0..n {
        for j in i + 2..n {
            if i == 0 && j == n - 1 {
                continue;
            }
            let (a, b, c, d) = (p[i], p[(i + 1) % n], p[j], p[(j + 1) % n]);
            let (d1, d2) = (orient(a, b, c), orient(a, b, d));
            let (d3, d4) = (orient(c, d, a), orient(c, d, b));
            if ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0))
                && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0))
            {
                return Some((i, j));
            }
        }
    }
    None
}

fn load_profile(v: &Value, pointer: &str, sink: &mut Sink) -> Option<Vec<[f64; 2]>> {
    let items = json::array(v, pointer, sink, "an array of [x, y] points")?;
    if items.len() < 3 || items.len() > MAX_PROFILE {
        sink.push(
            diag::PROFILE_SIZE,
            pointer,
            format!("a profile of {} vertices", items.len()),
            &format!("between 3 and {MAX_PROFILE} vertices"),
        );
        return None;
    }
    let mut out = Vec::with_capacity(items.len());
    let mut ok = true;
    for (i, it) in items.iter().enumerate() {
        match point::<2>(it, &json::item(pointer, i), sink) {
            Some(p) => out.push(p),
            None => ok = false,
        }
    }
    if !ok {
        return None;
    }
    if let Some((i, j)) = crossing_edges(&out) {
        let n = out.len();
        sink.push_hint(
            diag::PROFILE_CROSSES,
            pointer,
            format!("edge {i}-{} crosses edge {j}-{}", (i + 1) % n, (j + 1) % n),
            "a profile whose edges do not cross each other",
            "list the vertices in order around the outline".to_string(),
        );
        return None;
    }
    // Edges can also meet without properly crossing: the outline passes through one of its own
    // vertices, goes round twice, or pinches two parts together at a point. Such a profile cannot
    // be filled; it would be drawn with a part missing or not at all.
    if !crate::geom::fills_cleanly(&out) {
        sink.push_hint(
            diag::PROFILE_CROSSES,
            pointer,
            match touching_vertex(&out) {
                Some((k, i, j)) => {
                    format!("a profile that meets itself: vertex {k} lies on edge {i}-{j}")
                }
                None => "a profile that meets itself and cannot be filled".to_string(),
            },
            "a profile that neither crosses itself nor touches itself where that leaves it unfillable",
            "leave a small gap where two parts of the outline meet, or make them separate objects"
                .to_string(),
        );
        return None;
    }
    Some(out)
}

/// A vertex that lies on an edge it is not an end of, as (vertex, first vertex of the edge, second
/// vertex of the edge), if there is one. Vertices repeated in a row count as one. Only used to say
/// where a profile meets itself.
fn touching_vertex(p: &[[f64; 2]]) -> Option<(usize, usize, usize)> {
    // the outline without repeated neighbours, as indices into `p`
    let mut ring: Vec<usize> = Vec::new();
    for i in 0..p.len() {
        if ring.last().is_none_or(|&l| p[l] != p[i]) {
            ring.push(i);
        }
    }
    while ring.len() > 1 && p[ring[0]] == p[ring[ring.len() - 1]] {
        ring.pop();
    }
    let n = ring.len();
    for k in 0..n {
        for i in 0..n {
            let j = (i + 1) % n;
            if k == i || k == j {
                continue;
            }
            let (a, b, v) = (p[ring[i]], p[ring[j]], p[ring[k]]);
            let between =
                (v[0] - a[0]) * (v[0] - b[0]) <= 0.0 && (v[1] - a[1]) * (v[1] - b[1]) <= 0.0;
            if orient(a, b, v) == 0.0 && between {
                return Some((ring[k], ring[i], ring[j]));
            }
        }
    }
    None
}

// ---------------------------------------------------------------- top-level blocks

fn load_meta(v: &Value, pointer: &str, sink: &mut Sink) -> Option<Meta> {
    let mut f = Fields::open(v, pointer, sink)?;
    let side = MAX_FRAME_SIDE as i64;
    let width = f
        .req("width", sink)
        .and_then(|(v, p)| json::integer_in(v, &p, sink, 1, side, diag::FRAME_SIZE));
    let height = f
        .req("height", sink)
        .and_then(|(v, p)| json::integer_in(v, &p, sink, 1, side, diag::FRAME_SIZE));
    let duration = f.req("duration", sink).and_then(|(v, p)| {
        positive(
            v,
            &p,
            sink,
            3600.0,
            "a duration in seconds, greater than 0 and at most 3600",
        )
    });
    let fps = f.req("fps", sink).and_then(|(v, p)| {
        positive(
            v,
            &p,
            sink,
            240.0,
            "a frame rate greater than 0 and at most 240",
        )
    });
    f.close(sink);
    Some(Meta {
        width: width? as u32,
        height: height? as u32,
        duration: duration?,
        fps: fps?,
    })
}

fn load_style(v: &Value, pointer: &str, sink: &mut Sink) -> Option<Style> {
    let mut f = Fields::open(v, pointer, sink)?;
    let background = f
        .req("background", sink)
        .and_then(|(v, p)| opaque(v, &p, sink));
    let outline = f.req("outline", sink).and_then(|(v, p)| {
        let mut o = Fields::open(v, &p, sink)?;
        let color = o.req("color", sink).and_then(|(v, p)| opaque(v, &p, sink));
        let px = o.req("px", sink).and_then(|(v, p)| {
            json::number_in(v, &p, sink, 0.5, 8.0, "a line width from 0.5 to 8 pixels")
        });
        o.close(sink);
        Some((color?, px?))
    });
    f.close(sink);
    let (line, line_px) = outline?;
    Some(Style {
        background: background?,
        line,
        line_px,
    })
}

const FOV_RANGE: &str = "a vertical field of view from 1 to 170 degrees";

fn load_camera(v: &Value, pointer: &str, sink: &mut Sink) -> Option<Camera> {
    let mut f = Fields::open(v, pointer, sink)?;
    let fov = f
        .req("fov", sink)
        .and_then(|(v, p)| json::number_in(v, &p, sink, 1.0, 170.0, FOV_RANGE));
    let position = f
        .req("position", sink)
        .and_then(|(v, p)| point::<3>(v, &p, sink));
    let target = f
        .req("target", sink)
        .and_then(|(v, p)| point::<3>(v, &p, sink));
    let near = or_default(f.opt("near"), 1.0, sink, |v, p, sink| {
        json::number_in(
            v,
            p,
            sink,
            1e-3,
            COORD_LIMIT,
            "a near distance from 0.001 to 1000000",
        )
    });
    let far = or_default(f.opt("far"), 5000.0, sink, |v, p, sink| {
        json::number_in(
            v,
            p,
            sink,
            1e-3,
            1.0e7,
            "a far distance from 0.001 to 10000000",
        )
    });
    f.close(sink);
    let cam = Camera {
        fov: fov?,
        position: position?,
        target: target?,
        near: near?,
        far: far?,
        tracks: Vec::new(),
    };
    let mut ok = true;
    if cam.position == cam.target {
        sink.push(
            diag::CAMERA,
            pointer,
            "a position equal to the target".to_string(),
            "a camera position different from its target",
        );
        ok = false;
    }
    if cam.far <= cam.near {
        sink.push(
            diag::CAMERA,
            pointer,
            format!("near {} and far {}", cam.near, cam.far),
            "far greater than near",
        );
        ok = false;
    }
    ok.then_some(cam)
}

// ---------------------------------------------------------------- objects

const KINDS: [Kind; 6] = [
    Kind::Prism,
    Kind::Polygon,
    Kind::Cylinder,
    Kind::Arrow,
    Kind::Label,
    Kind::Group,
];
const RESERVED_IDS: [&str; 2] = ["camera", "captions"];

fn valid_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
        && !RESERVED_IDS.contains(&s)
}

fn load_object(v: &Value, pointer: &str, fonts: &FontSet, v01: bool, sink: &mut Sink) -> Slot {
    let mut slot = Slot {
        id: None,
        kind: None,
        shape: None,
        group: None,
        parent: None,
        pointer: pointer.to_string(),
    };
    let Some(mut f) = Fields::open(v, pointer, sink) else {
        return slot;
    };
    if let Some((iv, ip)) = f.req("id", sink) {
        if let Some(s) = json::string(iv, &ip, sink) {
            // kept even when malformed, so that events aimed at it are not reported a second time
            slot.id = Some(s.to_string());
            if !valid_id(s) {
                sink.push(
                    diag::BAD_ID,
                    &ip,
                    quote(s),
                    "1 to 64 characters from A-Z a-z 0-9 _ . - (and not \"camera\" or \"captions\")",
                );
            }
        }
    }
    let kind = f.req("type", sink).and_then(|(tv, tp)| {
        let s = json::string(tv, &tp, sink)?;
        // `group` exists in format 0.1 only
        let known = || KINDS.into_iter().filter(|k| v01 || *k != Kind::Group);
        let kind = known().find(|k| k.name() == s);
        if kind.is_none() {
            let names: Vec<&str> = known().map(|k| k.name()).collect();
            let expected = format!("one of: {}", names.join(", "));
            match sink.nearest(s, &names) {
                Some(n) => sink.push_hint(
                    diag::UNKNOWN_TYPE,
                    &tp,
                    quote(s),
                    &expected,
                    format!("did you mean {}?", quote(n)),
                ),
                None => sink.push(diag::UNKNOWN_TYPE, &tp, quote(s), &expected),
            }
        }
        kind
    });
    // Without a known type the remaining keys cannot be judged.
    let Some(kind) = kind else {
        return slot;
    };
    slot.kind = Some(kind);
    if v01 {
        slot.parent = load_parent(&mut f, kind, sink);
    }
    if kind == Kind::Group {
        slot.group = load_group(&mut f, sink);
        f.close(sink);
        return slot;
    }
    slot.shape = match kind {
        Kind::Prism => load_prism(&mut f, false, v01, sink),
        Kind::Polygon => load_prism(&mut f, true, v01, sink),
        Kind::Cylinder => load_cylinder(&mut f, v01, sink),
        Kind::Arrow => load_arrow(&mut f, v01, sink),
        Kind::Label => load_label(&mut f, fonts, sink),
        Kind::Group => None,
    };
    f.close(sink);
    slot
}

const ROTATE_RANGE: &str = "a rotation from -36000 to 36000 degrees";
const GROUP_SCALE_RANGE: &str = "a scale from 0 to 100";

/// The `parent` key of an object or group (format 0.1). A label may not have one.
fn load_parent(f: &mut Fields, kind: Kind, sink: &mut Sink) -> Option<(String, String)> {
    let (v, p) = f.opt("parent")?;
    if kind == Kind::Label {
        sink.push_hint(
            diag::PARENT_ON_LABEL,
            &p,
            describe(v),
            "no parent on a label",
            "a label is placed in screen space and no group moves it".to_string(),
        );
        return None;
    }
    let id = json::string(v, &p, sink)?;
    Some((id.to_string(), p))
}

/// A `group`: `pivot` (required), and `translate`, `rotate` and `scale` (default: no change).
fn load_group(f: &mut Fields, sink: &mut Sink) -> Option<Group> {
    let pivot = f
        .req("pivot", sink)
        .and_then(|(v, p)| point::<3>(v, &p, sink));
    let translate = or_default(f.opt("translate"), [0.0; 3], sink, point::<3>);
    let rotate = or_default(f.opt("rotate"), 0.0, sink, |v, p, sink| {
        json::number_in(v, p, sink, -36000.0, 36000.0, ROTATE_RANGE)
    });
    let scale = or_default(f.opt("scale"), 1.0, sink, |v, p, sink| {
        json::number_in(v, p, sink, 0.0, 100.0, GROUP_SCALE_RANGE)
    });
    Some(Group {
        pivot: pivot?,
        translate: translate?,
        rotate: rotate?,
        scale: scale?,
    })
}

/// Resolves every `parent` to the slot of a group, and reports a parent that is not a group, a
/// cycle and a chain of more than [`MAX_GROUP_DEPTH`] groups. Entry `i` is the parent slot of slot
/// `i`; a parent that was reported stays `None`.
fn resolve_parents(slots: &[Slot], ids: &Ids, sink: &mut Sink) -> Vec<Option<usize>> {
    let mut parents: Vec<Option<usize>> = vec![None; slots.len()];
    for (i, slot) in slots.iter().enumerate() {
        let Some((name, pointer)) = &slot.parent else {
            continue;
        };
        match ids.first.get(name.as_str()) {
            Some(&p) if slots[p].kind == Some(Kind::Group) => parents[i] = Some(p),
            Some(&p) => {
                let what = slots[p].kind.map_or("something else", |k| k.name());
                sink.push_hint(
                    diag::PARENT,
                    pointer,
                    format!("{} is a {what}", quote(name)),
                    "the id of a group",
                    "only a group can be a parent".to_string(),
                );
            }
            None => {
                let groups: Vec<&str> = ids
                    .names
                    .iter()
                    .copied()
                    .filter(|n| {
                        ids.first
                            .get(n)
                            .is_some_and(|&g| slots[g].kind == Some(Kind::Group))
                    })
                    .collect();
                let expected = "the id of a group in this scene";
                match sink.nearest(name, &groups) {
                    Some(n) => sink.push_hint(
                        diag::PARENT,
                        pointer,
                        quote(name),
                        expected,
                        format!("did you mean {}?", quote(n)),
                    ),
                    None => sink.push(diag::PARENT, pointer, quote(name), expected),
                }
            }
        }
    }
    let resolved = parents.clone();
    for (i, slot) in slots.iter().enumerate() {
        let Some((_, pointer)) = &slot.parent else {
            continue;
        };
        let mut depth = 0;
        let mut at = i;
        let mut cycle = false;
        while let Some(p) = resolved[at] {
            depth += 1;
            if p == i {
                cycle = true;
                break;
            }
            if depth > MAX_GROUP_DEPTH {
                break;
            }
            at = p;
        }
        let too_deep = depth > MAX_GROUP_DEPTH;
        if cycle || too_deep {
            let found = if cycle {
                "a parent that leads back to this object".to_string()
            } else {
                format!("a chain of more than {MAX_GROUP_DEPTH} groups")
            };
            sink.push_hint(
                diag::PARENT,
                pointer,
                found,
                &format!("groups nested at most {MAX_GROUP_DEPTH} deep, with no cycle"),
                "flatten the groups or move the child to a group higher up".to_string(),
            );
            parents[i] = None;
        }
    }
    parents
}

fn layer(v: &Value, p: &str, sink: &mut Sink) -> Option<i32> {
    json::integer_in(v, p, sink, -16, 16, diag::RANGE).map(|x| x as i32)
}

fn load_prism(f: &mut Fields, flat: bool, v01: bool, sink: &mut Sink) -> Option<Shape> {
    let profile = f
        .req("profile", sink)
        .and_then(|(v, p)| load_profile(v, &p, sink));
    let z = f.req("z", sink).and_then(|(v, p)| {
        if flat {
            return coord(v, &p, sink).map(ZSpec::Flat);
        }
        if !v.is_array() {
            sink.push_hint(
                diag::WRONG_TYPE,
                &p,
                describe(v),
                "an array of 2 numbers: the z of the front face and of the back face",
                "a flat shape in one plane is the object type \"polygon\"".to_string(),
            );
            return None;
        }
        let r = point::<2>(v, &p, sink)?;
        if r[0] == r[1] {
            sink.push(diag::DEGENERATE, &p, describe(v), "two different z values");
            return None;
        }
        Some(ZSpec::Range(r))
    });
    let fill = f
        .req("fill", sink)
        .and_then(|(v, p)| fill_or_paint(v, &p, v01, sink));
    let side_fill = if flat {
        Some(None)
    } else {
        or_default(f.opt("sideFill"), None, sink, |v, p, sink| {
            opaque(v, p, sink).map(Some)
        })
    };
    let lay = or_default(f.opt("layer"), 0, sink, layer);
    let outline = load_outline(f, v01, sink);
    let opacity = or_default(f.opt("opacity"), 1.0, sink, unit_interval);
    let look = load_look(f, v01, sink);
    let (fill, paint) = fill?;
    let (outline, own_outline) = outline?;
    Some(Shape::Prism(Prism {
        profile: profile?,
        z: z?,
        fill,
        side_fill: side_fill?,
        layer: lay?,
        outline,
        opacity: opacity?,
        look: look?.with(paint, own_outline),
    }))
}

const SIZE_RANGE: &str = "a size greater than 0 and at most 1000000";
const RADIUS_RANGE: &str = "a radius from 0 to 1000000";

fn load_cylinder(f: &mut Fields, v01: bool, sink: &mut Sink) -> Option<Shape> {
    let base = f
        .req("base", sink)
        .and_then(|(v, p)| point::<3>(v, &p, sink));
    let r_top = f
        .req("radiusTop", sink)
        .and_then(|(v, p)| json::number_in(v, &p, sink, 0.0, COORD_LIMIT, RADIUS_RANGE));
    let r_bottom = f
        .req("radiusBottom", sink)
        .and_then(|(v, p)| json::number_in(v, &p, sink, 0.0, COORD_LIMIT, RADIUS_RANGE));
    let height = f
        .req("height", sink)
        .and_then(|(v, p)| positive(v, &p, sink, COORD_LIMIT, SIZE_RANGE));
    let segments = or_default(f.opt("segments"), 32, sink, |v, p, sink| {
        json::integer_in(v, p, sink, 3, 256, diag::RANGE).map(|x| x as u32)
    });
    let fill = f.req("fill", sink).and_then(|(v, p)| opaque(v, &p, sink));
    let outline = load_outline(f, v01, sink);
    let look = load_look(f, v01, sink);
    if let (Some(a), Some(b)) = (r_top, r_bottom) {
        if a == 0.0 && b == 0.0 {
            sink.push(
                diag::DEGENERATE,
                f.pointer(),
                "radiusTop 0 and radiusBottom 0".to_string(),
                "at least one radius greater than 0",
            );
            return None;
        }
    }
    let (outline, own_outline) = outline?;
    Some(Shape::Cyl(Cyl {
        base: base?,
        r_top: r_top?,
        r_bottom: r_bottom?,
        height: height?,
        segments: segments?,
        fill: fill?,
        outline,
        look: look?.with(None, own_outline),
    }))
}

fn load_arrow(f: &mut Fields, v01: bool, sink: &mut Sink) -> Option<Shape> {
    let z = or_default(f.opt("z"), 0.0, sink, coord);
    let from = f
        .req("from", sink)
        .and_then(|(v, p)| point::<2>(v, &p, sink));
    let to = f.req("to", sink).and_then(|(v, p)| point::<2>(v, &p, sink));
    let mut size = |key: &'static str, sink: &mut Sink| {
        f.req(key, sink)
            .and_then(|(v, p)| positive(v, &p, sink, COORD_LIMIT, SIZE_RANGE))
    };
    let width = size("width", sink);
    let head_width = size("headWidth", sink);
    let head_length = size("headLength", sink);
    let fill = f
        .req("fill", sink)
        .and_then(|(v, p)| fill_or_paint(v, &p, v01, sink));
    let grow = or_default(f.opt("grow"), 1.0, sink, unit_interval);
    let lay = or_default(f.opt("layer"), 0, sink, layer);
    let outline = load_outline(f, v01, sink);
    let opacity = or_default(f.opt("opacity"), 1.0, sink, unit_interval);
    let look = load_look(f, v01, sink);
    if let (Some(a), Some(b)) = (from, to) {
        if a == b {
            sink.push(
                diag::DEGENERATE,
                f.pointer(),
                "an arrow whose from and to are the same point".to_string(),
                "two different points",
            );
            return None;
        }
    }
    let (fill, paint) = fill?;
    let (outline, own_outline) = outline?;
    Some(Shape::Arrow(Arrow {
        z: z?,
        from: from?,
        to: to?,
        width: width?,
        head_width: head_width?,
        head_length: head_length?,
        fill,
        grow: grow?,
        layer: lay?,
        outline,
        opacity: opacity?,
        look: look?.with(paint, own_outline),
    }))
}

// ---------------------------------------------------------------- format 0.1 values

const MAX_STOPS: usize = 6;
const MAX_SOFT: f64 = 64.0;

/// A `fill`: a plain colour, or in a 0.1 scene a gradient. The colour is what a renderer without
/// gradients draws, the paint's mean for a gradient.
fn fill_or_paint(
    v: &Value,
    pointer: &str,
    v01: bool,
    sink: &mut Sink,
) -> Option<(Rgb, Option<Paint>)> {
    if v01 && v.is_object() {
        let paint = load_paint(v, pointer, sink)?;
        return Some((paint.mean(), Some(paint)));
    }
    opaque(v, pointer, sink).map(|c| (c, None))
}

/// `{"linear": {"from": [x, y], "to": [x, y]}, "stops": [[0, "#rrggbb"], [1, "#rrggbb"]]}` or
/// `{"radial": {"center": [x, y], "radius": r}, "stops": [...]}`.
pub(crate) fn load_paint(v: &Value, pointer: &str, sink: &mut Sink) -> Option<Paint> {
    let mut f = Fields::open(v, pointer, sink)?;
    let linear = f.opt("linear");
    let radial = f.opt("radial");
    let stops = f
        .req("stops", sink)
        .and_then(|(v, p)| load_stops(v, &p, sink));
    let shape = match (linear, radial) {
        (Some((lv, lp)), None) => {
            let mut g = Fields::open(lv, &lp, sink);
            let from = g
                .as_mut()
                .and_then(|g| g.req("from", sink))
                .and_then(|(v, p)| point::<2>(v, &p, sink));
            let to = g
                .as_mut()
                .and_then(|g| g.req("to", sink))
                .and_then(|(v, p)| point::<2>(v, &p, sink));
            if let Some(g) = g {
                g.close(sink);
            }
            match (from, to) {
                (Some(a), Some(b)) if a == b => {
                    sink.push(
                        diag::DEGENERATE,
                        &lp,
                        "a linear gradient whose from and to are the same point".to_string(),
                        "two different points",
                    );
                    None
                }
                (Some(from), Some(to)) => Some(PaintShape::Linear { from, to }),
                _ => None,
            }
        }
        (None, Some((rv, rp))) => {
            let mut g = Fields::open(rv, &rp, sink);
            let center = g
                .as_mut()
                .and_then(|g| g.req("center", sink))
                .and_then(|(v, p)| point::<2>(v, &p, sink));
            let radius = g
                .as_mut()
                .and_then(|g| g.req("radius", sink))
                .and_then(|(v, p)| positive(v, &p, sink, COORD_LIMIT, SIZE_RANGE));
            if let Some(g) = g {
                g.close(sink);
            }
            Some(PaintShape::Radial {
                center: center?,
                radius: radius?,
            })
        }
        (Some(_), Some(_)) => {
            sink.push(
                diag::WRONG_TYPE,
                pointer,
                "both \"linear\" and \"radial\"".to_string(),
                "exactly one of \"linear\" or \"radial\"",
            );
            None
        }
        (None, None) => {
            sink.push(
                diag::MISSING_KEY,
                pointer,
                "neither \"linear\" nor \"radial\"".to_string(),
                "exactly one of \"linear\" or \"radial\"",
            );
            None
        }
    };
    f.close(sink);
    Some(Paint {
        shape: shape?,
        stops: stops?,
    })
}

/// 2 to 6 stops `[offset, colour]` with offsets from 0 to 1 that never go back.
fn load_stops(v: &Value, pointer: &str, sink: &mut Sink) -> Option<Vec<(f64, Rgb)>> {
    let items = json::array(
        v,
        pointer,
        sink,
        "an array of 2 to 6 stops [offset, colour]",
    )?;
    if items.len() < 2 || items.len() > MAX_STOPS {
        sink.push(
            diag::RANGE,
            pointer,
            format!(
                "{} {}",
                items.len(),
                if items.len() == 1 { "stop" } else { "stops" }
            ),
            "2 to 6 stops",
        );
        return None;
    }
    let mut out = Vec::with_capacity(items.len());
    let mut ok = true;
    for (i, item) in items.iter().enumerate() {
        let ip = json::item(pointer, i);
        let Some(pair) = json::array(item, &ip, sink, "a stop [offset, colour]") else {
            ok = false;
            continue;
        };
        if pair.len() != 2 {
            sink.push(
                diag::WRONG_TYPE,
                &ip,
                describe(item),
                "a stop [offset, colour]",
            );
            ok = false;
            continue;
        }
        let at = json::number_in(
            &pair[0],
            &json::item(&ip, 0),
            sink,
            0.0,
            1.0,
            "a stop offset from 0 to 1",
        );
        let rgb = opaque(&pair[1], &json::item(&ip, 1), sink);
        match (at, rgb) {
            (Some(at), Some(rgb)) => {
                if out.last().is_some_and(|&(prev, _): &(f64, Rgb)| at < prev) {
                    sink.push(
                        diag::RANGE,
                        &json::item(&ip, 0),
                        describe(&pair[0]),
                        "a stop offset that is not smaller than the one before",
                    );
                    ok = false;
                }
                out.push((at, rgb));
            }
            _ => ok = false,
        }
    }
    ok.then_some(out)
}

/// The `outline` of a prism, cylinder or arrow: on or off, or in a 0.1 scene `{"color", "px"}`,
/// which draws it in that colour and width. Returns whether the object has an outline and its own
/// style, if it gives one.
fn load_outline(
    f: &mut Fields,
    v01: bool,
    sink: &mut Sink,
) -> Option<(bool, Option<OutlineStyle>)> {
    let Some((v, p)) = f.opt("outline") else {
        return Some((true, None));
    };
    if !(v01 && v.is_object()) {
        return json::boolean(v, &p, sink).map(|b| (b, None));
    }
    let mut o = Fields::open(v, &p, sink)?;
    let color = o.req("color", sink).and_then(|(v, p)| opaque(v, &p, sink));
    let px = o.req("px", sink).and_then(|(v, p)| {
        json::number_in(v, &p, sink, 0.5, 8.0, "a line width from 0.5 to 8 pixels")
    });
    o.close(sink);
    Some((
        true,
        Some(OutlineStyle {
            color: color?,
            px: px?,
        }),
    ))
}

/// `emit` and `soft`, which exist only in a 0.1 scene.
fn load_look(f: &mut Fields, v01: bool, sink: &mut Sink) -> Option<Look> {
    if !v01 {
        return Some(Look::default());
    }
    let emit = or_default(f.opt("emit"), 0.0, sink, unit_interval);
    let soft = or_default(f.opt("soft"), 0.0, sink, |v, p, sink| {
        json::number_in(v, p, sink, 0.0, MAX_SOFT, "a feather from 0 to 64 pixels")
    });
    Some(Look {
        paint: None,
        emit: emit?,
        soft: soft?,
        outline: None,
    })
}

impl Look {
    fn with(mut self, paint: Option<Paint>, outline: Option<OutlineStyle>) -> Look {
        self.paint = paint;
        self.outline = outline;
        self
    }
}

fn text_unsupported(pointer: &str, what: &str, sink: &mut Sink) {
    if cfg!(not(feature = "text")) {
        sink.push_hint(
            diag::NO_TEXT_SUPPORT,
            pointer,
            what.to_string(),
            "a scene without text, or a build that can draw text",
            "build flatshade with the `text` feature".to_string(),
        );
    }
}

fn load_font(v: &Value, pointer: &str, fonts: &FontSet, sink: &mut Sink) -> Option<FontSpec> {
    let mut f = Fields::open(v, pointer, sink)?;
    let family = f
        .req("family", sink)
        .and_then(|(v, p)| json::string(v, &p, sink));
    let weight = f
        .req("weight", sink)
        .and_then(|(v, p)| json::integer_in(v, &p, sink, 1, 1000, diag::RANGE));
    let size = f.req("size", sink).and_then(|(v, p)| {
        positive(
            v,
            &p,
            sink,
            2000.0,
            "a font size in pixels, greater than 0 and at most 2000",
        )
    });
    f.close(sink);
    let (family, weight) = (family?, weight? as u16);
    let Some(face) = fonts.find(family, weight) else {
        let loaded = fonts.list();
        let names: Vec<String> = loaded.iter().map(|(f, w)| format!("{f} {w}")).collect();
        let expected = if names.is_empty() {
            "a loaded font (none is loaded)".to_string()
        } else {
            format!("a loaded font: {}", names.join(", "))
        };
        let weights: Vec<String> = loaded
            .iter()
            .filter(|(f, _)| f == family)
            .map(|(_, w)| w.to_string())
            .collect();
        let hint = if weights.is_empty() {
            "fonts are matched by exact family name and weight; there is no fallback".to_string()
        } else {
            format!("{family} is loaded at weight {}", weights.join(" and "))
        };
        sink.push_hint(
            diag::UNKNOWN_FONT,
            pointer,
            format!("{family} {weight}"),
            &expected,
            hint,
        );
        return None;
    };
    Some(FontSpec { face, size: size? })
}

fn load_shadow(v: &Value, pointer: &str, sink: &mut Sink) -> Option<Shadow> {
    let mut f = Fields::open(v, pointer, sink)?;
    let color = f.req("color", sink).and_then(|(v, p)| colour(v, &p, sink));
    let blur = f
        .req("blur", sink)
        .and_then(|(v, p)| json::number_in(v, &p, sink, 0.0, 200.0, "a blur from 0 to 200 pixels"));
    let dy = f.req("dy", sink).and_then(|(v, p)| {
        json::number_in(
            v,
            &p,
            sink,
            -500.0,
            500.0,
            "an offset from -500 to 500 pixels",
        )
    });
    f.close(sink);
    let c = color?;
    Some(Shadow {
        rgb: [c[0], c[1], c[2]],
        alpha: c[3],
        blur: blur?,
        dy: dy?,
    })
}

/// Combining marks: the accents and dots that follow a letter in decomposed text.
#[cfg(feature = "text")]
fn is_combining_mark(c: char) -> bool {
    matches!(
        c as u32,
        0x0300..=0x036F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F
    )
}

/// Reports the characters of `text` the font has no glyph for.
fn check_glyphs(font: &FontSpec, text: &str, pointer: &str, sink: &mut Sink) {
    #[cfg(feature = "text")]
    {
        let missing = crate::text::missing_glyphs(&font.face, text);
        if missing.is_empty() {
            return;
        }
        let list: Vec<String> = missing
            .iter()
            .map(|c| {
                if is_combining_mark(*c) {
                    format!("U+{:04X} (a combining mark)", *c as u32)
                } else if crate::escape::is_escaped(*c) {
                    format!("U+{:04X}", *c as u32)
                } else {
                    format!("U+{:04X} '{c}'", *c as u32)
                }
            })
            .collect();
        let hint = if missing.iter().any(|c| is_combining_mark(*c)) {
            "the text may be decomposed (a letter followed by its accent as a character of its own), or lower-cased from a capital that carries a dot; use the precomposed letter; nothing is substituted"
        } else {
            "change the text or load a font that covers it; nothing is substituted"
        };
        sink.push_hint(
            diag::MISSING_GLYPH,
            pointer,
            format!("{} with {}", quote(text), list.join(", ")),
            &format!(
                "only characters that {} {} has a glyph for",
                font.face.family, font.face.weight
            ),
            hint.to_string(),
        );
    }
    #[cfg(not(feature = "text"))]
    let _ = (font, text, pointer, sink);
}

const STROKE_RANGE: &str = "an outline width from 0 to 64 pixels";

fn load_label(f: &mut Fields, fonts: &FontSet, sink: &mut Sink) -> Option<Shape> {
    text_unsupported(f.pointer(), "a label", sink);
    let text = f.req("text", sink).and_then(|(v, p)| {
        let s = json::string(v, &p, sink)?;
        if s.trim().is_empty() {
            sink.push(diag::WRONG_TYPE, &p, quote(s), "a string with visible text");
            return None;
        }
        Some((s, p))
    });
    let pos = f.req("pos", sink).and_then(|(v, p)| {
        let q = json::vector::<2>(v, &p, sink)?;
        if q.iter().any(|x| x.abs() > 100.0) {
            sink.push(
                diag::RANGE,
                &p,
                describe(v),
                "a position in frame fractions, [0, 0] top left to [1, 1] bottom right",
            );
            return None;
        }
        Some(q)
    });
    let font = f
        .req("font", sink)
        .and_then(|(v, p)| load_font(v, &p, fonts, sink));
    let letter_spacing = or_default(f.opt("letterSpacing"), 0.0, sink, |v, p, sink| {
        json::number_in(
            v,
            p,
            sink,
            -100.0,
            1000.0,
            "a spacing from -100 to 1000 pixels",
        )
    });
    let fill = f.req("fill", sink).and_then(|(v, p)| opaque(v, &p, sink));
    let stroke = f.req("stroke", sink).and_then(|(v, p)| opaque(v, &p, sink));
    let stroke_px = f
        .req("strokePx", sink)
        .and_then(|(v, p)| json::number_in(v, &p, sink, 0.0, 64.0, STROKE_RANGE));
    let scale = or_default(f.opt("scale"), 1.0, sink, |v, p, sink| {
        json::number_in(v, p, sink, 0.0, 100.0, "a scale from 0 to 100")
    });
    let shadow = or_default(f.opt("shadow"), None, sink, |v, p, sink| {
        load_shadow(v, p, sink).map(Some)
    });
    if let (Some(font), Some((text, p))) = (&font, &text) {
        check_glyphs(font, &text.replace('\n', ""), p, sink);
    }
    Some(Shape::Label(Label {
        text: text?.0.to_string(),
        pos: pos?,
        font: font?,
        letter_spacing: letter_spacing?,
        fill: fill?,
        stroke: stroke?,
        stroke_px: stroke_px?,
        scale: scale?,
        shadow: shadow?,
    }))
}

/// The ids of a scene's objects: where each is first used, and all of them in file order.
///
/// Built once, so that neither the search for duplicates nor the lookup of a timeline target walks
/// the whole object list again for every object or event.
struct Ids<'a> {
    first: BTreeMap<&'a str, usize>,
    names: Vec<&'a str>,
}

/// Indexes the object ids and reports every id that is used a second time.
fn index_ids<'a>(slots: &'a [Slot], sink: &mut Sink) -> Ids<'a> {
    let mut ids = Ids {
        first: BTreeMap::new(),
        names: Vec::new(),
    };
    for (i, slot) in slots.iter().enumerate() {
        let Some(id) = slot.id.as_deref() else {
            continue;
        };
        match ids.first.get(id) {
            Some(&first) => sink.push(
                diag::DUPLICATE_ID,
                &json::child(&slot.pointer, "id"),
                format!("{}, already the id of {}", quote(id), slots[first].pointer),
                "an id that no other object uses",
            ),
            None => {
                ids.first.insert(id, i);
                ids.names.push(id);
            }
        }
    }
    ids
}

// ---------------------------------------------------------------- timeline

const VERBS: [&str; 5] = [
    "tween",
    "morph-profile",
    "grow-arrow",
    "pop-label",
    "camera-move",
];

/// Looks up an event's target. `Err(())` means "reported" or "the object itself is broken".
fn find_target(
    got: Option<(&Value, String)>,
    slots: &[Slot],
    ids: &Ids,
    sink: &mut Sink,
) -> Result<(usize, Kind), ()> {
    let (v, p) = got.ok_or(())?;
    let name = json::string(v, &p, sink).ok_or(())?;
    match ids.first.get(name) {
        Some(&i) => slots[i].kind.map(|k| (i, k)).ok_or(()),
        None => {
            let expected = "the id of an object in this scene";
            match sink.nearest(name, &ids.names) {
                Some(n) => sink.push_hint(
                    diag::UNKNOWN_TARGET,
                    &p,
                    quote(name),
                    expected,
                    format!("did you mean {}?", quote(n)),
                ),
                None => sink.push(diag::UNKNOWN_TARGET, &p, quote(name), expected),
            }
            Err(())
        }
    }
}

/// Reads a value for `prop`, applying the same rules as for the object's own value.
fn load_value(
    prop: Prop,
    v: &Value,
    pointer: &str,
    base: Option<&Shape>,
    v01: bool,
    sink: &mut Sink,
) -> Option<Val> {
    match prop {
        Prop::Profile => {
            let profile = load_profile(v, pointer, sink)?;
            if let Some(Shape::Prism(b)) = base {
                if profile.len() != b.profile.len() {
                    sink.push_hint(
                        diag::MORPH_COUNT,
                        pointer,
                        format!(
                            "a profile of {} vertices for an object whose profile has {}",
                            profile.len(),
                            b.profile.len()
                        ),
                        &format!(
                            "{} vertices, one for each vertex of the object's profile",
                            b.profile.len()
                        ),
                        "repeat a vertex in the shorter profile so that both have the same count"
                            .to_string(),
                    );
                    return None;
                }
            }
            Some(Val::Profile(profile))
        }
        Prop::Opacity | Prop::Grow => unit_interval(v, pointer, sink).map(Val::Num),
        Prop::Fill => load_fill_value(v, pointer, base, v01, sink),
        Prop::From | Prop::To => point::<2>(v, pointer, sink).map(Val::V2),
        Prop::Pos => {
            let q = json::vector::<2>(v, pointer, sink)?;
            if q.iter().any(|x| x.abs() > 100.0) {
                sink.push(
                    diag::RANGE,
                    pointer,
                    describe(v),
                    "a position in frame fractions, [0, 0] top left to [1, 1] bottom right",
                );
                return None;
            }
            Some(Val::V2(q))
        }
        Prop::Scale => {
            json::number_in(v, pointer, sink, 0.0, 100.0, "a scale from 0 to 100").map(Val::Num)
        }
        Prop::Translate => point::<3>(v, pointer, sink).map(Val::V3),
        Prop::Rotate => {
            json::number_in(v, pointer, sink, -36000.0, 36000.0, ROTATE_RANGE).map(Val::Num)
        }
        Prop::Base | Prop::CamPosition | Prop::CamTarget => {
            point::<3>(v, pointer, sink).map(Val::V3)
        }
        Prop::Height => positive(v, pointer, sink, COORD_LIMIT, SIZE_RANGE).map(Val::Num),
        Prop::RadiusTop | Prop::RadiusBottom => {
            json::number_in(v, pointer, sink, 0.0, COORD_LIMIT, RADIUS_RANGE).map(Val::Num)
        }
        Prop::CamFov => json::number_in(v, pointer, sink, 1.0, 170.0, FOV_RANGE).map(Val::Num),
    }
}

/// The value of a `fill` event. A gradient is animated only toward a gradient of the same shape
/// and stop count, so that every frame between them is one gradient.
fn load_fill_value(
    v: &Value,
    pointer: &str,
    base: Option<&Shape>,
    v01: bool,
    sink: &mut Sink,
) -> Option<Val> {
    let base_paint = match base {
        Some(Shape::Prism(p)) => p.look.paint.as_ref(),
        Some(Shape::Arrow(a)) => a.look.paint.as_ref(),
        _ => None,
    };
    match (base_paint, v01 && v.is_object()) {
        (None, false) => opaque(v, pointer, sink).map(Val::V3),
        (None, true) => {
            sink.push_hint(
                diag::UNKNOWN_PROPERTY,
                pointer,
                "a gradient for an object whose fill is a plain colour".to_string(),
                "a plain colour: a fill is animated between two colours or between two gradients",
                "give the object a gradient fill, or animate to a plain colour".to_string(),
            );
            None
        }
        (Some(_), false) => {
            sink.push_hint(
                diag::UNKNOWN_PROPERTY,
                pointer,
                describe(v),
                "a gradient with the same shape and stop count as the object's fill",
                "a fill is animated between two colours or between two gradients".to_string(),
            );
            None
        }
        (Some(base), true) => {
            let paint = load_paint(v, pointer, sink)?;
            let same_shape = matches!(
                (base.shape, paint.shape),
                (PaintShape::Linear { .. }, PaintShape::Linear { .. })
                    | (PaintShape::Radial { .. }, PaintShape::Radial { .. })
            );
            if !same_shape || base.stops.len() != paint.stops.len() {
                sink.push_hint(
                    diag::UNKNOWN_PROPERTY,
                    pointer,
                    format!(
                        "a gradient that differs from the object's in shape or in stop count ({} stops)",
                        paint.stops.len()
                    ),
                    &format!(
                        "a {} gradient with {} stops, like the object's fill",
                        match base.shape {
                            PaintShape::Linear { .. } => "linear",
                            PaintShape::Radial { .. } => "radial",
                        },
                        base.stops.len()
                    ),
                    "only gradients of one shape and stop count can be animated into each other"
                        .to_string(),
                );
                return None;
            }
            Some(Val::Paint(paint))
        }
    }
}

/// What reading an event needs to know about the scene around it.
#[derive(Clone, Copy)]
struct EventEnv {
    /// The scene's length, when `meta` could be read.
    duration: Option<f64>,
    /// Whether the scene is format 0.1.
    v01: bool,
}

fn load_event(
    v: &Value,
    pointer: &str,
    slots: &[Slot],
    ids: &Ids,
    env: EventEnv,
    sink: &mut Sink,
    out: &mut Vec<Event>,
) {
    let EventEnv { duration, v01 } = env;
    let Some(mut f) = Fields::open(v, pointer, sink) else {
        return;
    };
    let verb = f
        .req("do", sink)
        .and_then(|(v, p)| json::string(v, &p, sink).map(|s| (s, p)));
    let Some((verb, verb_pointer)) = verb else {
        return;
    };
    if !VERBS.contains(&verb) {
        let expected = format!("one of: {}", VERBS.join(", "));
        match sink.nearest(verb, &VERBS) {
            Some(n) => sink.push_hint(
                diag::UNKNOWN_VERB,
                &verb_pointer,
                quote(verb),
                &expected,
                format!("did you mean {}?", quote(n)),
            ),
            None => sink.push(diag::UNKNOWN_VERB, &verb_pointer, quote(verb), &expected),
        }
        return;
    }
    let at = f.req("at", sink).and_then(|(v, p)| {
        let at = json::number_in(
            v,
            &p,
            sink,
            0.0,
            3600.0,
            "a start time from 0 to 3600 seconds",
        )?;
        match duration {
            Some(d) if at >= d => {
                sink.push(
                    diag::EVENT_LATE,
                    &p,
                    format!("a start at {at} s in a scene that lasts {d} s"),
                    "a start time before the end of the scene",
                );
                None
            }
            _ => Some(at),
        }
    });
    let dur = f.req("dur", sink).and_then(|(v, p)| {
        json::number_in(v, &p, sink, 0.0, 3600.0, "a length from 0 to 3600 seconds")
    });
    let ease = f.opt("ease").map(|(v, p)| {
        let s = json::string(v, &p, sink)?;
        let ease = Ease::parse(s);
        if ease.is_none() {
            let expected = format!("one of: {}", Ease::NAMES.join(", "));
            match sink.nearest(s, &Ease::NAMES) {
                Some(n) => sink.push_hint(
                    diag::UNKNOWN_EASING,
                    &p,
                    quote(s),
                    &expected,
                    format!("did you mean {}?", quote(n)),
                ),
                None => sink.push(diag::UNKNOWN_EASING, &p, quote(s), &expected),
            }
        }
        ease
    });
    // `None`: wrong name, already reported. Otherwise the given easing or the verb's default.
    let ease_or = |default: Ease| match ease {
        None => Some(default),
        Some(given) => given,
    };

    // (target, property, from, to, default easing) for each property this event animates
    let mut parts: Vec<(Target, Prop, Option<Val>, Val)> = Vec::new();
    let mut ok = true;
    let default_ease;
    match verb {
        "camera-move" => {
            default_ease = Ease::InOutCubic;
            match f.req("to", sink) {
                None => ok = false,
                Some((tv, tp)) => match Fields::open(tv, &tp, sink) {
                    None => ok = false,
                    Some(mut to) => {
                        for prop in [Prop::CamPosition, Prop::CamTarget, Prop::CamFov] {
                            if let Some((pv, pp)) = to.opt(prop.name()) {
                                match load_value(prop, pv, &pp, None, v01, sink) {
                                    Some(val) => parts.push((Target::Camera, prop, None, val)),
                                    None => ok = false,
                                }
                            }
                        }
                        to.close(sink);
                        if ok && parts.is_empty() {
                            sink.push(
                                diag::MISSING_KEY,
                                &tp,
                                "an empty object".to_string(),
                                "at least one of: position, target, fov",
                            );
                            ok = false;
                        }
                    }
                },
            }
        }
        "tween" => {
            default_ease = Ease::InOutCubic;
            let target = find_target(f.req("target", sink), slots, ids, sink);
            let prop_name = f
                .req("prop", sink)
                .and_then(|(v, p)| json::string(v, &p, sink).map(|s| (s, p)));
            let from = f.opt("from");
            let to = f.req("to", sink);
            match (target, prop_name) {
                (Ok((i, kind)), Some((name, name_pointer))) => {
                    let allowed = kind.animatable();
                    match allowed.iter().find(|p| p.name() == name) {
                        None => {
                            let names: Vec<&str> = allowed.iter().map(|p| p.name()).collect();
                            let expected = format!(
                                "a property that can be animated on a {}: {}",
                                kind.name(),
                                names.join(", ")
                            );
                            match sink.nearest(name, &names) {
                                Some(n) => sink.push_hint(
                                    diag::UNKNOWN_PROPERTY,
                                    &name_pointer,
                                    quote(name),
                                    &expected,
                                    format!("did you mean {}?", quote(n)),
                                ),
                                None => sink.push(
                                    diag::UNKNOWN_PROPERTY,
                                    &name_pointer,
                                    quote(name),
                                    &expected,
                                ),
                            }
                            ok = false;
                        }
                        Some(&prop) => {
                            let base = slots[i].shape.as_ref();
                            let from_val = match from {
                                None => Some(None),
                                Some((v, p)) => load_value(prop, v, &p, base, v01, sink).map(Some),
                            };
                            let to_val =
                                to.and_then(|(v, p)| load_value(prop, v, &p, base, v01, sink));
                            match (from_val, to_val) {
                                (Some(a), Some(b)) => parts.push((Target::Object(i), prop, a, b)),
                                _ => ok = false,
                            }
                        }
                    }
                }
                _ => ok = false,
            }
        }
        _ => {
            // the three verbs that are shorthand for one tween on one kind of object
            let (prop, wanted, fixed): (Prop, &[Kind], bool) = match verb {
                "morph-profile" => (Prop::Profile, &[Kind::Prism, Kind::Polygon], false),
                "grow-arrow" => (Prop::Grow, &[Kind::Arrow], true),
                _ => (Prop::Scale, &[Kind::Label], true),
            };
            default_ease = match verb {
                "morph-profile" => Ease::InOutCubic,
                "grow-arrow" => Ease::OutCubic,
                _ => Ease::OutBack,
            };
            let target_key = f.req("target", sink);
            let target_pointer = target_key.as_ref().map(|(_, p)| p.clone());
            let target = find_target(target_key, slots, ids, sink);
            let to = if fixed { None } else { f.req("to", sink) };
            match target {
                Ok((i, kind)) if wanted.contains(&kind) => {
                    if fixed {
                        parts.push((Target::Object(i), prop, Some(Val::Num(0.0)), Val::Num(1.0)));
                    } else {
                        let base = slots[i].shape.as_ref();
                        match to.and_then(|(v, p)| load_value(prop, v, &p, base, v01, sink)) {
                            Some(val) => parts.push((Target::Object(i), prop, None, val)),
                            None => ok = false,
                        }
                    }
                }
                Ok((_, kind)) => {
                    let names: Vec<&str> = wanted.iter().map(|k| k.name()).collect();
                    sink.push(
                        diag::UNKNOWN_VERB,
                        &target_pointer.unwrap_or_else(|| pointer.to_string()),
                        format!("{} aimed at a {}", quote(verb), kind.name()),
                        &format!("a target of type {}", names.join(" or ")),
                    );
                    ok = false;
                }
                Err(()) => ok = false,
            }
        }
    }
    f.close(sink);
    let (Some(at), Some(dur), Some(ease), true) = (at, dur, ease_or(default_ease), ok) else {
        return;
    };
    for (target, prop, from, to) in parts {
        out.push(Event {
            target,
            prop,
            from,
            to,
            at,
            dur,
            ease,
            pointer: pointer.to_string(),
        });
    }
}

/// Sorts events into one track per (target, property), rejects overlaps and resolves the value each
/// event starts from.
fn build_tracks(
    mut events: Vec<Event>,
    slots: &[Slot],
    camera: Option<&Camera>,
    sink: &mut Sink,
) -> (Vec<Vec<Track>>, Vec<Track>) {
    let key = |e: &Event| match e.target {
        Target::Object(i) => (0usize, i, e.prop),
        Target::Camera => (1, 0, e.prop),
    };
    // stable: events with equal times keep their file order
    events.sort_by(|a, b| key(a).cmp(&key(b)).then(a.at.total_cmp(&b.at)));
    let mut object_tracks: Vec<Vec<Track>> = slots.iter().map(|_| Vec::new()).collect();
    let mut camera_tracks: Vec<Track> = Vec::new();
    let mut start = 0;
    while start < events.len() {
        let mut end = start + 1;
        while end < events.len() && key(&events[end]) == key(&events[start]) {
            end += 1;
        }
        let group = &events[start..end];
        start = end;
        let prop = group[0].prop;
        let (owner, base) = match group[0].target {
            Target::Object(i) => (
                format!(
                    "{} of {}",
                    quote(prop.name()),
                    quote(slots[i].id.as_deref().unwrap_or("?"))
                ),
                match (&slots[i].group, &slots[i].shape) {
                    (Some(g), _) => base_group_prop(g, prop),
                    (None, Some(s)) => base_prop(s, prop),
                    (None, None) => None,
                },
            ),
            Target::Camera => (
                format!("{} of the camera", quote(prop.name())),
                camera.map(|c| match prop {
                    Prop::CamPosition => Val::V3(c.position),
                    Prop::CamTarget => Val::V3(c.target),
                    _ => Val::Num(c.fov),
                }),
            ),
        };
        let mut clash = false;
        for pair in group.windows(2) {
            let (a, b) = (&pair[0], &pair[1]);
            if b.at < a.at + a.dur - EPS_TIME || (b.at - a.at).abs() <= EPS_TIME {
                sink.push_hint(
                    diag::EVENT_OVERLAP,
                    &b.pointer,
                    format!(
                        "{owner} animated from {} s to {} s by {} and again from {} s by this event",
                        a.at,
                        a.at + a.dur,
                        a.pointer,
                        b.at
                    ),
                    "events on one property of one object that do not overlap in time",
                    "start this event when the earlier one has ended, or merge the two".to_string(),
                );
                clash = true;
            }
        }
        let Some(base) = base else { continue };
        if clash {
            continue;
        }
        let mut running = group[0].from.clone().unwrap_or(base);
        let mut tweens = Vec::with_capacity(group.len());
        for e in group {
            let from = e.from.clone().unwrap_or(running);
            running = lerp(&from, &e.to, e.ease.at(1.0));
            tweens.push(Tween {
                at: e.at,
                dur: e.dur,
                from,
                to: e.to.clone(),
                ease: e.ease,
            });
        }
        let track = Track {
            prop,
            initial: group[0].from.clone(),
            tweens,
        };
        match group[0].target {
            Target::Object(i) => object_tracks[i].push(track),
            Target::Camera => camera_tracks.push(track),
        }
    }
    (object_tracks, camera_tracks)
}

// ---------------------------------------------------------------- captions

fn load_caption_style(
    v: &Value,
    pointer: &str,
    fonts: &FontSet,
    sink: &mut Sink,
) -> Option<CaptionStyle> {
    let mut f = Fields::open(v, pointer, sink)?;
    let font = f
        .req("font", sink)
        .and_then(|(v, p)| load_font(v, &p, fonts, sink));
    let fill = f.req("fill", sink).and_then(|(v, p)| opaque(v, &p, sink));
    let stroke = f.req("stroke", sink).and_then(|(v, p)| opaque(v, &p, sink));
    let stroke_px = f
        .req("strokePx", sink)
        .and_then(|(v, p)| json::number_in(v, &p, sink, 0.0, 64.0, STROKE_RANGE));
    let y = f.req("y", sink).and_then(|(v, p)| {
        json::number_in(
            v,
            &p,
            sink,
            0.0,
            1.0,
            "a height in frame fractions, 0 at the top to 1 at the bottom",
        )
    });
    let shadow = or_default(f.opt("shadow"), None, sink, |v, p, sink| {
        load_shadow(v, p, sink).map(Some)
    });
    let pop = or_default(f.opt("pop"), None, sink, |v, p, sink| {
        let mut o = Fields::open(v, p, sink)?;
        let from = o.req("from", sink).and_then(|(v, p)| {
            json::number_in(v, &p, sink, 0.0, 4.0, "a starting scale from 0 to 4")
        });
        let dur = o.req("dur", sink).and_then(|(v, p)| {
            json::number_in(v, &p, sink, 0.0, 10.0, "a length from 0 to 10 seconds")
        });
        o.close(sink);
        Some(Some(Pop {
            from: from?,
            dur: dur?,
        }))
    });
    f.close(sink);
    Some(CaptionStyle {
        font: font?,
        fill: fill?,
        stroke: stroke?,
        stroke_px: stroke_px?,
        y: y?,
        shadow: shadow?,
        pop: pop?,
    })
}

/// The longest scene, in seconds; caption words cannot start later.
const MAX_DURATION: f64 = 3600.0;

/// Reads the `captions` block. `timing` is the scene's duration and frame rate, when `meta` gave
/// them.
fn load_captions(
    v: &Value,
    pointer: &str,
    fonts: &FontSet,
    timing: Option<(f64, f64)>,
    sink: &mut Sink,
) -> Option<Captions> {
    let mut f = Fields::open(v, pointer, sink)?;
    text_unsupported(pointer, "captions", sink);
    let style = f
        .req("style", sink)
        .and_then(|(v, p)| load_caption_style(v, &p, fonts, sink));
    let mut chunks: Vec<Chunk> = Vec::new();
    let mut ok = true;
    let list = f
        .req("chunks", sink)
        .and_then(|(v, p)| json::array(v, &p, sink, "an array of caption chunks").map(|a| (a, p)));
    f.close(sink);
    let (items, list_pointer) = list?;
    let mut previous_end: Option<f64> = None;
    for (ci, cv) in items.iter().enumerate() {
        let cp = json::item(&list_pointer, ci);
        let Some(mut c) = Fields::open(cv, &cp, sink) else {
            ok = false;
            continue;
        };
        // An end after the end of the scene is fine: the chunk is shown until the scene ends.
        let end = c.req("end", sink).and_then(|(v, p)| {
            json::number_in(
                v,
                &p,
                sink,
                0.0,
                f64::MAX,
                "an end time of 0 seconds or more",
            )
        });
        let words_key = c.req("words", sink).and_then(|(v, p)| {
            json::array(v, &p, sink, "an array of {\"text\", \"start\"} words").map(|a| (a, p))
        });
        c.close(sink);
        let Some((word_items, words_pointer)) = words_key else {
            ok = false;
            continue;
        };
        if word_items.is_empty() {
            sink.push(
                diag::CAPTION_TIMING,
                &words_pointer,
                "a chunk without words".to_string(),
                "at least one word",
            );
            ok = false;
            continue;
        }
        let mut words: Vec<Word> = Vec::new();
        let mut chunk_ok = true;
        for (wi, wv) in word_items.iter().enumerate() {
            let wp = json::item(&words_pointer, wi);
            let Some(mut w) = Fields::open(wv, &wp, sink) else {
                chunk_ok = false;
                continue;
            };
            let text = w.req("text", sink).and_then(|(v, p)| {
                let s = json::string(v, &p, sink)?;
                if s.trim().is_empty() {
                    sink.push(diag::WRONG_TYPE, &p, quote(s), "a string with visible text");
                    return None;
                }
                if let Some(style) = &style {
                    check_glyphs(&style.font, s, &p, sink);
                }
                Some(s)
            });
            let start = w.req("start", sink).and_then(|(v, p)| {
                let t = json::number(v, &p, sink)?;
                let expected = "a start time from 0 to 3600 seconds";
                if t > MAX_DURATION {
                    sink.push_hint(
                        diag::RANGE,
                        &p,
                        describe(v),
                        expected,
                        "a scene lasts at most 3600 s; cut the timeline or split the film"
                            .to_string(),
                    );
                    return None;
                }
                if t < 0.0 {
                    sink.push(diag::RANGE, &p, describe(v), expected);
                    return None;
                }
                let floor = words.last().map(|w: &Word| w.start).or(previous_end);
                match floor {
                    Some(lo) if t < lo - EPS_TIME => {
                        sink.push(
                            diag::CAPTION_TIMING,
                            &p,
                            format!("a start at {t} s after a word or chunk that runs to {lo} s"),
                            "words in time order, each chunk starting when the one before has ended",
                        );
                        None
                    }
                    _ => Some(t),
                }
            });
            w.close(sink);
            match (text, start) {
                (Some(text), Some(start)) => words.push(Word {
                    text: text.to_string(),
                    start,
                }),
                _ => chunk_ok = false,
            }
        }
        let (Some(end), true) = (end, chunk_ok) else {
            ok = false;
            continue;
        };
        let (first, last) = (words[0].start, words[words.len() - 1].start);
        if end <= last {
            sink.push(
                diag::CAPTION_TIMING,
                &json::child(&cp, "end"),
                format!("an end at {end} s for a chunk whose last word starts at {last} s"),
                "an end after the start of the chunk's last word",
            );
            ok = false;
            continue;
        }
        if let Some((duration, fps)) = timing {
            // A chunk must be on screen before the film's last frame; in a scene of one frame it
            // can only start with that frame.
            let frames = (duration * fps).round().max(1.0);
            let last_frame = (frames - 1.0) / fps;
            if first >= duration {
                sink.push(
                    diag::CAPTION_TIMING,
                    &cp,
                    format!("a chunk that starts at {first} s in a scene that lasts {duration} s"),
                    "chunks that start before the last frame of the scene",
                );
                ok = false;
                continue;
            }
            if first >= last_frame && first > 0.0 {
                sink.push_hint(
                    diag::CAPTION_TIMING,
                    &cp,
                    format!(
                        "a chunk that starts at {first} s in a scene whose last frame is at {last_frame} s"
                    ),
                    "chunks that start before the last frame of the scene",
                    format!(
                        "frame {}, the last of {frames} at {fps} fps, shows {last_frame} s; start the chunk earlier or make the scene longer",
                        frames - 1.0
                    ),
                );
                ok = false;
                continue;
            }
        }
        previous_end = Some(end);
        chunks.push(Chunk { words, end });
    }
    let style = style?;
    // a caption block without chunks draws nothing: the scene then simply has no captions
    (ok && !chunks.is_empty()).then_some(Captions { style, chunks })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_colours_come_in_three_six_and_eight_digits() {
        assert_eq!(parse_hex("#abc"), Some([0xaa, 0xbb, 0xcc, 0xff]));
        assert_eq!(parse_hex("#A1b2C3"), Some([0xa1, 0xb2, 0xc3, 0xff]));
        assert_eq!(parse_hex("#a1b2c380"), Some([0xa1, 0xb2, 0xc3, 0x80]));
        for bad in [
            "",
            "#",
            "#ab",
            "#abcd",
            "#abcde",
            "#abcdefa",
            "#abcdefabc",
            "abc",
            "#ggg",
            "#+1+2+3",
            "# abc",
        ] {
            assert_eq!(parse_hex(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn crossing_profiles_are_told_from_simple_and_degenerate_ones() {
        let square = [[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0]];
        assert_eq!(crossing_edges(&square), None);
        let bow_tie = [[0.0, 0.0], [2.0, 2.0], [2.0, 0.0], [0.0, 2.0]];
        assert_eq!(crossing_edges(&bow_tie), Some((0, 2)));
        // a concave profile, a profile with a repeated vertex and one squashed flat do not cross
        let concave = [[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [2.0, 1.0], [0.0, 4.0]];
        assert_eq!(crossing_edges(&concave), None);
        let repeated = [[5.0, 0.0], [5.0, 0.0], [5.0, 30.0]];
        assert_eq!(crossing_edges(&repeated), None);
        let flat = [[0.0, 0.0], [1.0, 0.0], [2.0, 0.0], [3.0, 0.0]];
        assert_eq!(crossing_edges(&flat), None);
    }

    #[test]
    fn events_chain_from_the_value_the_previous_one_ended_on() {
        let text = r##"{
          "format": "flatshade/0.0",
          "meta": { "width": 16, "height": 16, "duration": 4, "fps": 10 },
          "style": { "background": "#ffffff", "outline": { "color": "#000000", "px": 1 } },
          "camera": { "fov": 30, "position": [0, 0, 10], "target": [0, 0, 0] },
          "objects": [
            { "id": "a", "type": "polygon", "z": 0, "fill": "#ff0000", "opacity": 0.5,
              "profile": [[0, 0], [1, 0], [0, 1]] }
          ],
          "timeline": [
            { "do": "tween", "target": "a", "prop": "opacity", "to": 0, "at": 2, "dur": 1, "ease": "linear" },
            { "do": "tween", "target": "a", "prop": "opacity", "from": 0.25, "to": 1, "at": 0.5, "dur": 1, "ease": "linear" }
          ]
        }"##;
        let scene = Scene::from_json(text, &FontSet::new()).unwrap();
        let opacity = |t: f64| match scene.eval(t).shapes[0].as_ref() {
            Shape::Prism(p) => p.opacity,
            _ => unreachable!(),
        };
        // before the first event: its explicit `from`, not the object's own 0.5
        assert_eq!(opacity(0.0), 0.25);
        assert_eq!(opacity(1.0), 0.625);
        assert_eq!(opacity(1.7), 1.0);
        // the later event has no `from`: it starts from where the earlier one ended
        assert_eq!(opacity(2.5), 0.5);
        assert_eq!(opacity(3.5), 0.0);
    }

    #[test]
    fn events_that_only_touch_do_not_overlap() {
        let scene = |second_at: &str| {
            format!(
                r##"{{
          "format": "flatshade/0.0",
          "meta": {{ "width": 16, "height": 16, "duration": 4, "fps": 10 }},
          "style": {{ "background": "#ffffff", "outline": {{ "color": "#000000", "px": 1 }} }},
          "camera": {{ "fov": 30, "position": [0, 0, 10], "target": [0, 0, 0] }},
          "objects": [],
          "timeline": [
            {{ "do": "camera-move", "to": {{ "fov": 40 }}, "at": 0.1, "dur": 0.2 }},
            {{ "do": "camera-move", "to": {{ "fov": 30 }}, "at": {second_at}, "dur": 0.2 }},
            {{ "do": "camera-move", "to": {{ "position": [0, 1, 10] }}, "at": 0.15, "dur": 0.2 }}
          ]
        }}"##
            )
        };
        // 0.1 + 0.2 is not exactly 0.3 in binary; touching must still be allowed
        assert!(Scene::from_json(&scene("0.3"), &FontSet::new()).is_ok());
        let codes = |text: String| -> Vec<&'static str> {
            Scene::from_json(&text, &FontSet::new())
                .unwrap_err()
                .iter()
                .map(|d| d.code)
                .collect()
        };
        assert_eq!(codes(scene("0.29")), ["FS0205"]);
        assert_eq!(codes(scene("0.1")), ["FS0205"]);
    }
}
