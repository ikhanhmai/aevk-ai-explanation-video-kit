//! Screen-space text (labels and captions): filled glyphs, an outline stroke and a soft shadow.
//!
//! rustybuzz shapes the string (glyph ids and kerned advances) and exposes the glyph outlines;
//! tiny-skia strokes the outline path and rasterises paths to 8-bit coverage masks. Blending into
//! the frame, the shadow blur and the id write are integer arithmetic done here.

use crate::fonts::{FontError, FontFace};
use crate::scene::Shadow;
use rustybuzz::ttf_parser::{self, GlyphId, OutlineBuilder};
use std::sync::Arc;
use tiny_skia::{FillRule, LineCap, LineJoin, Mask, Path, PathBuilder, Stroke, Transform};

/// Everything needed to draw one run of text. All lengths are in output pixels.
pub(crate) struct TextStyle<'a> {
    pub face: &'a Arc<FontFace>,
    pub size: f64,
    pub letter_spacing: f64,
    pub fill: [u8; 3],
    pub stroke: [u8; 3],
    pub stroke_px: f64,
    pub shadow: Option<Shadow>,
}

pub(crate) fn is_font(data: &[u8]) -> bool {
    rustybuzz::Face::from_slice(data, 0).is_some()
}

/// The family and weight a font file declares for itself.
pub(crate) fn family_and_weight(data: &[u8]) -> Result<(String, u16), FontError> {
    let face = ttf_parser::Face::parse(data, 0).map_err(|_| FontError::Unreadable)?;
    let name = |id: u16| {
        face.names()
            .into_iter()
            .filter(|n| n.name_id == id && n.is_unicode())
            .find_map(|n| {
                // Unicode names are UTF-16, big endian
                let units: Vec<u16> = n
                    .name
                    .chunks_exact(2)
                    .map(|c| u16::from_be_bytes([c[0], c[1]]))
                    .collect();
                String::from_utf16(&units).ok()
            })
    };
    let family = name(ttf_parser::name_id::TYPOGRAPHIC_FAMILY)
        .or_else(|| name(ttf_parser::name_id::FAMILY))
        .filter(|s| !s.trim().is_empty())
        .ok_or(FontError::NoFamilyName)?;
    Ok((family, face.weight().to_number()))
}

/// The characters of `text` the font has no glyph for, each listed once, in order of appearance.
pub(crate) fn missing_glyphs(font: &FontFace, text: &str) -> Vec<char> {
    let mut missing = Vec::new();
    match rustybuzz::Face::from_slice(&font.data, 0) {
        Some(face) => {
            for c in text.chars() {
                let has = face.glyph_index(c).is_some_and(|g| g.0 != 0);
                if !has && !missing.contains(&c) {
                    missing.push(c);
                }
            }
        }
        None => {
            for c in text.chars() {
                if !missing.contains(&c) {
                    missing.push(c);
                }
            }
        }
    }
    missing
}

struct Sink<'a> {
    pb: &'a mut PathBuilder,
    ox: f32,
    oy: f32,
    k: f32,
}

impl OutlineBuilder for Sink<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.pb.move_to(self.ox + x * self.k, self.oy - y * self.k)
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.pb.line_to(self.ox + x * self.k, self.oy - y * self.k)
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.pb.quad_to(
            self.ox + x1 * self.k,
            self.oy - y1 * self.k,
            self.ox + x * self.k,
            self.oy - y * self.k,
        )
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.pb.cubic_to(
            self.ox + x1 * self.k,
            self.oy - y1 * self.k,
            self.ox + x2 * self.k,
            self.oy - y2 * self.k,
            self.ox + x * self.k,
            self.oy - y * self.k,
        )
    }
    fn close(&mut self) {
        self.pb.close()
    }
}

/// Advance width of one line at scale 1, in pixels.
pub(crate) fn measure(font: &FontFace, size: f64, letter_spacing: f64, text: &str) -> f64 {
    let Some(face) = rustybuzz::Face::from_slice(&font.data, 0) else {
        return 0.0;
    };
    let k = size / face.units_per_em() as f64;
    let mut buf = rustybuzz::UnicodeBuffer::new();
    buf.push_str(text);
    let gb = rustybuzz::shape(&face, &[], buf);
    gb.glyph_positions()
        .iter()
        .map(|p| p.x_advance as f64 * k + letter_spacing)
        .sum()
}

fn box_blur(buf: &mut [u8], w: usize, h: usize, r: usize) {
    if r == 0 {
        return;
    }
    let win = (2 * r + 1) as u32;
    let mut tmp = vec![0u8; w.max(h)];
    for _ in 0..3 {
        for y in 0..h {
            let row = &mut buf[y * w..(y + 1) * w];
            let mut sum: u32 = 0;
            for &v in row.iter().take(r.min(w)) {
                sum += v as u32;
            }
            for x in 0..w {
                if x + r < w {
                    sum += row[x + r] as u32;
                }
                tmp[x] = ((sum + win / 2) / win) as u8;
                if x >= r {
                    sum -= row[x - r] as u32;
                }
            }
            row.copy_from_slice(&tmp[..w]);
        }
        for x in 0..w {
            let mut sum: u32 = 0;
            for y in 0..r.min(h) {
                sum += buf[y * w + x] as u32;
            }
            for y in 0..h {
                if y + r < h {
                    sum += buf[(y + r) * w + x] as u32;
                }
                tmp[y] = ((sum + win / 2) / win) as u8;
                if y >= r {
                    sum -= buf[(y - r) * w + x] as u32;
                }
            }
            for y in 0..h {
                buf[y * w + x] = tmp[y];
            }
        }
    }
}

/// The glyph outlines of (possibly multi-line) text centred on (cx, cy) and scaled about that
/// point, plus the ink box including the outline stroke.
fn outline(text: &str, cx: f64, cy: f64, scale: f64, st: &TextStyle) -> Option<(Path, [f64; 4])> {
    if scale.is_nan() || scale <= 0.001 {
        return None;
    }
    let face = rustybuzz::Face::from_slice(&st.face.data, 0)?;
    let size = st.size;
    let k = size / face.units_per_em() as f64 * scale;
    let lines: Vec<&str> = text.split('\n').collect();
    let lh = size * 1.12;
    let y0 = -((lines.len() - 1) as f64 * lh) / 2.0 + size * 0.35;
    let mut pb = PathBuilder::new();
    for (li, line) in lines.iter().enumerate() {
        let mut buf = rustybuzz::UnicodeBuffer::new();
        buf.push_str(line);
        let gb = rustybuzz::shape(&face, &[], buf);
        let ls = st.letter_spacing * scale;
        let adv: f64 = gb
            .glyph_positions()
            .iter()
            .map(|p| p.x_advance as f64 * k + ls)
            .sum();
        let mut pen = cx - adv / 2.0;
        let base = cy + (y0 + li as f64 * lh) * scale;
        for (info, pos) in gb.glyph_infos().iter().zip(gb.glyph_positions()) {
            let mut sink = Sink {
                pb: &mut pb,
                ox: (pen + pos.x_offset as f64 * k) as f32,
                oy: (base - pos.y_offset as f64 * k) as f32,
                k: k as f32,
            };
            face.outline_glyph(GlyphId(info.glyph_id as u16), &mut sink);
            pen += pos.x_advance as f64 * k + ls;
        }
    }
    let path = pb.finish()?;
    let b = path.bounds();
    let sp = st.stroke_px * scale;
    let ink = [
        b.left() as f64 - sp,
        b.top() as f64 - sp,
        b.right() as f64 + sp,
        b.bottom() as f64 + sp,
    ];
    ink.iter().all(|v| v.is_finite()).then_some((path, ink))
}

/// The ink box a [`TextRun`] would have, without rasterising it.
pub(crate) fn ink_box(
    text: &str,
    cx: f64,
    cy: f64,
    scale: f64,
    st: &TextStyle,
) -> Option<[f64; 4]> {
    outline(text, cx, cy, scale, st).map(|(_, ink)| ink)
}

/// One run of text at one place and scale, rasterised: coverage masks and what to paint through them. Painting it is
/// cheap; making it is not.
pub(crate) struct TextRun {
    /// Glyphs and outline, without the shadow; it may extend outside the frame.
    pub ink: [f64; 4],
    /// The part of the frame the masks cover: x, y, width, height. Everything the run paints lies inside.
    pub rect: [usize; 4],
    /// Which run of its cache this is. No two runs a cache made have the same number.
    pub serial: u64,
    /// The blurred silhouette, its colour, its alpha and how far down it is moved.
    shadow: Option<(Vec<u8>, [u8; 3], u32, i64)>,
    /// Outline stroke and glyph interior.
    silhouette: Vec<u8>,
    glyphs: Vec<u8>,
    stroke: [u8; 3],
    fill: [u8; 3],
}

fn blend(dst: &mut [u8], src: [u8; 3], a: u32) {
    for c in 0..3 {
        dst[c] = ((dst[c] as u32 * (255 - a) + src[c] as u32 * a + 127) / 255) as u8;
    }
}

impl TextRun {
    /// Text centred on (cx, cy) and scaled about that point, for a frame of `w` x `h` pixels. `None` when there is
    /// nothing to draw at all.
    pub fn new(
        (w, h): (usize, usize),
        text: &str,
        (cx, cy): (f64, f64),
        scale: f64,
        st: &TextStyle,
    ) -> Option<TextRun> {
        let (path, ink) = outline(text, cx, cy, scale, st)?;
        let sp = st.stroke_px * scale;
        let (sh_rgb, sh_alpha, blur_r, sh_dy) = match st.shadow {
            Some(s) => (
                s.rgb,
                s.alpha as u32,
                ((s.blur * scale / 2.0) + 0.5).floor().clamp(0.0, 512.0) as usize,
                (s.dy * scale + 0.5).floor().clamp(-4096.0, 4096.0) as i64,
            ),
            None => ([0, 0, 0], 0, 0, 0),
        };
        let mut run = TextRun {
            ink,
            rect: [0; 4],
            serial: 0,
            shadow: None,
            silhouette: Vec::new(),
            glyphs: Vec::new(),
            stroke: st.stroke,
            fill: st.fill,
        };
        let pad = sp + (3 * blur_r) as f64 + sh_dy.unsigned_abs() as f64 + 2.0;
        let rx0 = (ink[0] - pad).floor().max(0.0) as i64;
        let ry0 = (ink[1] - pad).floor().max(0.0) as i64;
        let rx1 = ((ink[2] + pad).ceil() as i64).min(w as i64);
        let ry1 = ((ink[3] + pad).ceil() as i64).min(h as i64);
        if rx1 <= rx0 || ry1 <= ry0 {
            return Some(run);
        }
        let (mw, mh) = ((rx1 - rx0) as usize, (ry1 - ry0) as usize);
        run.rect = [rx0 as usize, ry0 as usize, mw, mh];
        let tf = Transform::from_translate(-(rx0 as f32), -(ry0 as f32));
        // silhouette = outline stroke + glyph interior
        let mut sil = Mask::new(mw as u32, mh as u32)?;
        let stroke = Stroke {
            width: (2.0 * sp) as f32,
            line_join: LineJoin::Round,
            line_cap: LineCap::Round,
            ..Stroke::default()
        };
        if let Some(stroked) = path.stroke(&stroke, 1.0) {
            sil.fill_path(&stroked, FillRule::Winding, true, tf);
        }
        sil.fill_path(&path, FillRule::Winding, true, tf);
        let mut fill = Mask::new(mw as u32, mh as u32)?;
        fill.fill_path(&path, FillRule::Winding, true, tf);
        // shadow: the blurred silhouette, shifted down
        if sh_alpha > 0 {
            let mut sh = sil.data().to_vec();
            box_blur(&mut sh, mw, mh, blur_r);
            run.shadow = Some((sh, sh_rgb, sh_alpha, sh_dy));
        }
        run.silhouette = sil.take();
        run.glyphs = fill.take();
        Some(run)
    }

    /// Paints the run over a frame `w` pixels wide.
    pub fn paint(&self, rgba: &mut [u8], w: usize) {
        let [rx0, ry0, mw, mh] = self.rect;
        if let Some((sh, rgb, alpha, dy)) = &self.shadow {
            for y in 0..mh as i64 {
                let sy = y - dy;
                if sy < 0 || sy >= mh as i64 {
                    continue;
                }
                for x in 0..mw {
                    let a = (sh[sy as usize * mw + x] as u32 * alpha + 127) / 255;
                    if a > 0 {
                        let o = ((ry0 + y as usize) * w + rx0 + x) * 4;
                        blend(&mut rgba[o..o + 3], *rgb, a);
                    }
                }
            }
        }
        for y in 0..mh {
            for x in 0..mw {
                let a = self.silhouette[y * mw + x] as u32;
                if a == 0 {
                    continue;
                }
                let o = ((ry0 + y) * w + rx0 + x) * 4;
                blend(&mut rgba[o..o + 3], self.stroke, a);
                let fa = self.glyphs[y * mw + x] as u32;
                if fa > 0 {
                    blend(&mut rgba[o..o + 3], self.fill, fa);
                }
            }
        }
    }

    /// Writes `entity` into a frame's ids wherever glyph or outline coverage is at least half.
    pub fn claim(&self, ids: &mut [u16], w: usize, entity: u16) {
        let [rx0, ry0, mw, mh] = self.rect;
        for y in 0..mh {
            let row = &mut ids[(ry0 + y) * w + rx0..(ry0 + y) * w + rx0 + mw];
            for (id, &a) in row.iter_mut().zip(&self.silhouette[y * mw..(y + 1) * mw]) {
                if a >= 128 {
                    *id = entity;
                }
            }
        }
    }
}

/// Everything a [`TextRun`] is made from, apart from the font. Numbers are compared by their bits.
#[derive(PartialEq)]
struct RunKey {
    text: String,
    frame: (usize, usize),
    numbers: [u64; 8],
    colours: [[u8; 3]; 3],
    shadow_alpha: Option<u8>,
}

/// The runs of the last frame, so that text that stays as it is is rasterised once.
#[derive(Default)]
pub(crate) struct TextCache {
    runs: Vec<Cached>,
    made: u64,
}

struct Cached {
    key: RunKey,
    face: Arc<FontFace>,
    run: Option<TextRun>,
    used: bool,
}

impl TextCache {
    /// Starts a frame: runs the last frame did not ask for are dropped.
    pub fn next_frame(&mut self) {
        self.runs.retain(|r| r.used);
        for r in &mut self.runs {
            r.used = false;
        }
    }

    /// The run for these arguments, as [`TextRun::new`] makes it.
    pub fn run(
        &mut self,
        frame: (usize, usize),
        text: &str,
        at: (f64, f64),
        scale: f64,
        st: &TextStyle,
    ) -> Option<&TextRun> {
        let (blur, dy) = st.shadow.map_or((0.0, 0.0), |s| (s.blur, s.dy));
        let numbers = [
            at.0,
            at.1,
            scale,
            st.size,
            st.letter_spacing,
            st.stroke_px,
            blur,
            dy,
        ];
        let key = RunKey {
            text: text.to_string(),
            frame,
            numbers: numbers.map(f64::to_bits),
            colours: [st.fill, st.stroke, st.shadow.map_or([0; 3], |s| s.rgb)],
            shadow_alpha: st.shadow.map(|s| s.alpha),
        };
        let same = |r: &Cached| r.key == key && Arc::ptr_eq(&r.face, st.face);
        let i = match self.runs.iter().position(same) {
            Some(i) => i,
            None => {
                self.made += 1;
                let run = TextRun::new(frame, text, at, scale, st);
                self.runs.push(Cached {
                    key,
                    face: Arc::clone(st.face),
                    run: run.map(|r| TextRun {
                        serial: self.made,
                        ..r
                    }),
                    used: true,
                });
                self.runs.len() - 1
            }
        };
        self.runs[i].used = true;
        self.runs[i].run.as_ref()
    }

    /// The run with this number, while the cache still has it.
    pub fn get(&self, serial: u64) -> Option<&TextRun> {
        self.runs
            .iter()
            .filter_map(|r| r.run.as_ref())
            .find(|r| r.serial == serial)
    }
}
