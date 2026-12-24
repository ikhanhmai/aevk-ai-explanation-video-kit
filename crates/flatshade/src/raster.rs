//! CPU rasteriser for flat unlit triangles: a depth buffer, a face-id buffer and outlines drawn where
//! the face id changes between neighbouring samples.
//!
//! Antialiasing is ordered-grid supersampling, S x S samples per pixel. The frame is cut into 8x8
//! pixel tiles. Each active tile is rasterised at S x S samples per pixel into a small tile-local
//! depth and id buffer, resolved to colour, and searched for id discontinuities, which set bits in
//! a full-frame boundary mask of one bit per sample. Per tile, the boundary bits are then dilated by
//! a disc with word-wide shifts (64 samples per operation) and box-filtered into outline coverage.
//!
//! In the default mode every tile is active: plain full-frame supersampling. In the experimental
//! adaptive mode a tile is active only when a mesh edge may cross it; the other tiles take one
//! sample and are flood-filled. That is faster but assumes every visible boundary is a mesh edge,
//! which is false where solids pass through each other, so outlines can break there.
//!
//! Colour is deferred: a sample stores a packed id (low 16 bits: opaque face; high 16 bits: overlay
//! face, which is a translucent object or an outline-less decal painted on top), and the colour is
//! a palette lookup. Coverage and blending are integer arithmetic.
#![allow(clippy::needless_range_loop, clippy::neg_cmp_op_on_partial_ord)]

/// Tile size in output pixels.
pub(crate) const T: usize = 8;
const LMAX: usize = T * 4 + 1; // max local row length (S <= 4) incl. 1-sample apron
const NONE: u8 = 255;
const RAMP: [f32; LMAX] = {
    let mut r = [0.0f32; LMAX];
    let mut i = 0;
    while i < LMAX {
        r[i] = i as f32;
        i += 1;
    }
    r
};

#[derive(Clone, Copy, Default)]
pub(crate) struct Pal {
    pub rgb: [u8; 3],
    pub alpha: u16, // 0..=256, used when the face is on the overlay plane
    pub edge: u8,   // outline strength of an overlay face's own boundary (0 = none)
    pub ent: u16,
}

#[derive(Clone, Copy)]
pub(crate) struct STri {
    // edge functions, interior where a*x + b*y + c >= 0 (x, y in output pixels)
    pub ea: [f64; 3],
    pub eb: [f64; 3],
    pub ec: [f64; 3],
    // per edge: 0 = left bound, 1 = right bound (x_b = em*y + ek), 2 = horizontal
    pub kind: [u8; 3],
    pub em: [f64; 3],
    pub ek: [f64; 3],
    // depth plane, bias included: z = z0 + zx*x + zy*y (NDC z, smaller is nearer)
    pub z0: f64,
    pub zx: f64,
    pub zy: f64,
    pub bb: [f64; 4], // x0, y0, x1, y1
    pub id: u32,
    pub overlay: bool,
}

impl STri {
    /// Build from three screen-space points (x, y, ndc z). Returns None for zero-area triangles.
    pub fn new(p: [[f64; 3]; 3], id: u32, overlay: bool, bias: f64) -> Option<STri> {
        let area2 =
            (p[1][0] - p[0][0]) * (p[2][1] - p[0][1]) - (p[2][0] - p[0][0]) * (p[1][1] - p[0][1]);
        if area2 == 0.0 || !area2.is_finite() {
            return None;
        }
        let sign = if area2 < 0.0 { -1.0 } else { 1.0 };
        let mut t = STri {
            ea: [0.0; 3],
            eb: [0.0; 3],
            ec: [0.0; 3],
            kind: [2; 3],
            em: [0.0; 3],
            ek: [0.0; 3],
            z0: 0.0,
            zx: 0.0,
            zy: 0.0,
            bb: [0.0; 4],
            id,
            overlay,
        };
        for k in 0..3 {
            let (i, j) = (p[k], p[(k + 1) % 3]);
            // Built so that the neighbour across this edge gets exactly the negated coefficients, hence the very
            // same boundary x on every row: shared edges are watertight whatever the floating-point error.
            let a = (i[1] - j[1]) * sign;
            let b = (j[0] - i[0]) * sign;
            let c = (i[0] * j[1] - j[0] * i[1]) * sign;
            t.ea[k] = a;
            t.eb[k] = b;
            t.ec[k] = c;
            if a.abs() < 1e-12 {
                t.kind[k] = 2;
            } else {
                t.kind[k] = if a > 0.0 { 0 } else { 1 };
                t.em[k] = -b / a;
                t.ek[k] = -c / a;
            }
        }
        t.zx = ((p[1][2] - p[0][2]) * (p[2][1] - p[0][1])
            - (p[2][2] - p[0][2]) * (p[1][1] - p[0][1]))
            / area2;
        t.zy = ((p[2][2] - p[0][2]) * (p[1][0] - p[0][0])
            - (p[1][2] - p[0][2]) * (p[2][0] - p[0][0]))
            / area2;
        t.z0 = p[0][2] - t.zx * p[0][0] - t.zy * p[0][1] - bias;
        t.bb = [
            p[0][0].min(p[1][0]).min(p[2][0]),
            p[0][1].min(p[1][1]).min(p[2][1]),
            p[0][0].max(p[1][0]).max(p[2][0]),
            p[0][1].max(p[1][1]).max(p[2][1]),
        ];
        // A triangle whose numbers overflowed cannot be placed on screen; drop it rather than let a
        // non-finite value reach the sample loops.
        let finite = |v: &[f64]| v.iter().all(|x| x.is_finite());
        if !(finite(&t.ea)
            && finite(&t.eb)
            && finite(&t.ec)
            && finite(&t.em)
            && finite(&t.ek)
            && finite(&[t.z0, t.zx, t.zy])
            && finite(&t.bb))
        {
            return None;
        }
        Some(t)
    }

    /// x-interval covered on the sample row y (both ends inclusive), or None
    #[inline(always)]
    pub(crate) fn span(&self, yc: f64) -> Option<(f64, f64)> {
        let (mut lo, mut hi) = (f64::NEG_INFINITY, f64::INFINITY);
        for k in 0..3 {
            match self.kind[k] {
                0 => {
                    let xb = self.em[k] * yc + self.ek[k];
                    if xb > lo {
                        lo = xb
                    }
                }
                1 => {
                    let xb = self.em[k] * yc + self.ek[k];
                    if xb < hi {
                        hi = xb
                    }
                }
                _ => {
                    if self.eb[k] * yc + self.ec[k] < 0.0 {
                        return None;
                    }
                }
            }
        }
        Some((lo, hi))
    }
}

pub(crate) struct FrameGeom {
    pub stris: Vec<STri>, // opaque triangles first, then overlay triangles (painter's order among overlays)
    pub pal: Vec<Pal>,    // index = face id; 0 = background
    pub segs: Vec<[f64; 4]>, // potential face boundaries in screen space
    pub line: [u8; 3],
    pub line_px: f64,
    pub ov_strength: u8, // strength of overlay-only outlines this frame
}

#[derive(Clone, Copy)]
pub(crate) struct RasterOpts {
    pub ss: usize,
    pub adaptive: bool,
    pub outline: bool,
}

pub(crate) struct Raster {
    pub w: usize,
    pub h: usize,
    tw: usize,
    th: usize,
    active: Vec<u8>,
    slot: Vec<u32>,
    row_active: Vec<Vec<u16>>,
    bins: Vec<Vec<u32>>,
    cz: Vec<f32>,
    cid: Vec<u32>,
    mask0: Vec<u64>,
    mask1: Vec<u64>,
    mw: usize,
    mask_ss: usize,
    dirty: Vec<u8>,
}

#[inline(always)]
fn shade(pal: &[Pal], packed: u32) -> [u8; 3] {
    let c = pal[(packed & 0xFFFF) as usize].rgb;
    let ov = (packed >> 16) as usize;
    if ov == 0 {
        return c;
    }
    let o = &pal[ov];
    let a = o.alpha as u32;
    let m = |x: u8, y: u8| ((x as u32 * (256 - a) + y as u32 * a + 128) >> 8) as u8;
    [m(c[0], o.rgb[0]), m(c[1], o.rgb[1]), m(c[2], o.rgb[2])]
}
#[inline(always)]
fn top_face(pal: &[Pal], packed: u32) -> u16 {
    let ov = packed >> 16;
    if ov != 0 && pal[ov as usize].alpha >= 128 {
        ov as u16
    } else {
        packed as u16
    }
}
/// OR a run of up to 64 bits into a mask row, bit 0 of `bits` landing on sample x (bits past `width` are dropped)
#[inline(always)]
fn or_bits(mask: &mut [u64], base: usize, x: usize, mut bits: u64, width: usize) {
    if x >= width {
        return;
    }
    if width - x < 64 {
        bits &= (1u64 << (width - x)) - 1;
    }
    let (w, o) = (x >> 6, x & 63);
    mask[base + w] |= bits << o;
    if o > 0 {
        mask[base + w + 1] |= bits >> (64 - o);
    }
}
/// 64 mask bits of a row starting at sample xs (which may be negative; rows carry one padding word)
#[inline(always)]
fn window(mask: &[u64], base: usize, xs: isize, mw: usize) -> u64 {
    if xs < 0 {
        return if xs <= -64 {
            0
        } else {
            mask[base] << (-xs) as u32
        };
    }
    let (w, o) = ((xs as usize) >> 6, (xs as usize) & 63);
    if w >= mw {
        return 0;
    }
    let mut v = mask[base + w] >> o;
    if o > 0 && w + 1 < mw {
        v |= mask[base + w + 1] << (64 - o);
    }
    v
}
// ceil / floor through integer conversion: baseline x86-64 has no rounding instruction, f64::ceil would be a call
#[inline(always)]
fn ceil0(x: f64) -> i32 {
    if x <= 0.0 {
        0
    } else if x >= 1.0e9 {
        // the cast below would saturate and `t + 1` overflow
        i32::MAX
    } else {
        let t = x as i32;
        if (t as f64) < x {
            t + 1
        } else {
            t
        }
    }
}
#[inline(always)]
fn floor_m1(x: f64) -> i32 {
    if x < 0.0 {
        -1
    } else {
        x as i32
    }
}

/// Writes which entity owns each pixel of a `w` x `h` frame, as [`Raster::render`] finds it at one sample per pixel,
/// when every triangle is on the overlay plane. There is then no depth to test against: a pixel is the last triangle's
/// over its centre, or nobody's when that one is less than half opaque. False, and nothing of use in `ids`, for a frame
/// with opaque triangles, or with one whose depth does not fit the renderer's 32 bits.
pub(crate) fn paint_ids(f: &FrameGeom, w: usize, h: usize, ids: &mut Vec<u16>) -> bool {
    let plain = |t: &STri| t.overlay && t.z0.abs().max(t.zx.abs()).max(t.zy.abs()) < 1.0e30;
    if !f.stris.iter().all(plain) {
        return false;
    }
    let nobody = f.pal[0].ent;
    ids.clear();
    ids.resize(w * h, nobody);
    for t in &f.stris {
        let face = &f.pal[t.id as usize];
        let owner = if face.alpha >= 128 { face.ent } else { nobody };
        let last_row = floor_m1(t.bb[3] - 0.5).min(h as i32 - 1);
        for y in ceil0(t.bb[1] - 0.5)..=last_row {
            let Some((lo, hi)) = t.span(y as f64 + 0.5) else {
                continue;
            };
            let a = ceil0(lo - 0.5);
            let b = floor_m1(hi - 0.5).min(w as i32 - 1);
            if a <= b {
                let row = y as usize * w;
                ids[row + a as usize..=row + b as usize].fill(owner);
            }
        }
    }
    true
}

impl Raster {
    pub fn new(w: usize, h: usize) -> Raster {
        let (tw, th) = (w.div_ceil(T), h.div_ceil(T));
        Raster {
            w,
            h,
            tw,
            th,
            active: vec![0; tw * th],
            slot: vec![0; tw * th],
            row_active: vec![Vec::new(); th],
            bins: Vec::new(),
            cz: vec![0.0; tw * th],
            cid: vec![0; tw * th],
            mask0: Vec::new(),
            mask1: Vec::new(),
            mw: 0,
            mask_ss: 0,
            dirty: vec![0; tw * th],
        }
    }

    fn mark_segment(&mut self, s: &[f64; 4]) {
        let e = 1.0; // pixels of slack around the segment
        let tf = T as f64;
        let (x0, y0, x1, y1) = (s[0], s[1], s[2], s[3]);
        if !(x0.is_finite() && y0.is_finite() && x1.is_finite() && y1.is_finite()) {
            return;
        }
        let (ya, yb) = if y0 <= y1 { (y0, y1) } else { (y1, y0) };
        let ty0 = ((ya - e) / tf).floor().max(0.0) as usize;
        let ty1 = ((yb + e) / tf).floor().min(self.th as f64 - 1.0);
        if ty1 < 0.0 {
            return;
        }
        for ty in ty0..=(ty1 as usize) {
            let (b0, b1) = (ty as f64 * tf - e, (ty + 1) as f64 * tf + e);
            let (xa, xb) = if (y1 - y0).abs() < 1e-9 {
                (x0.min(x1), x0.max(x1))
            } else {
                let u0 = ((b0 - y0) / (y1 - y0)).clamp(0.0, 1.0);
                let u1 = ((b1 - y0) / (y1 - y0)).clamp(0.0, 1.0);
                let (p, q) = (x0 + (x1 - x0) * u0, x0 + (x1 - x0) * u1);
                (p.min(q), p.max(q))
            };
            let tx0 = ((xa - e) / tf).floor().max(0.0) as usize;
            let tx1 = ((xb + e) / tf).floor().min(self.tw as f64 - 1.0);
            if tx1 < 0.0 {
                continue;
            }
            for tx in tx0..=(tx1 as usize) {
                self.active[ty * self.tw + tx] = 1;
            }
        }
    }

    /// Renders the 3D part of a frame into `rgba` (opaque) and `ids` (the entity on top of each pixel).
    pub fn render(&mut self, f: &FrameGeom, o: &RasterOpts, rgba: &mut [u8], ids: &mut [u16]) {
        // one specialised copy per supersampling factor: every tile loop bound becomes a compile-time constant
        match o.ss.clamp(1, 4) {
            1 => self.render_s::<1>(f, o, rgba, ids),
            2 => self.render_s::<2>(f, o, rgba, ids),
            3 => self.render_s::<3>(f, o, rgba, ids),
            _ => self.render_s::<4>(f, o, rgba, ids),
        }
    }

    fn render_s<const S: usize>(
        &mut self,
        f: &FrameGeom,
        o: &RasterOpts,
        rgba: &mut [u8],
        ids: &mut [u16],
    ) {
        let bg_face = 0u32;
        let (w, h, tw, th) = (self.w, self.h, self.tw, self.th);
        let s = S;
        let ts = T * s;
        let l = ts + 1;
        let sf = s as f64;
        let inv_s = 1.0 / sf;
        let tf = T as f64;
        let pal = &f.pal[..];

        // ---- 1. which tiles need supersampling
        if o.adaptive {
            self.active.iter_mut().for_each(|a| *a = 0);
            for i in 0..f.segs.len() {
                self.mark_segment(&f.segs[i]);
            }
        } else {
            self.active.iter_mut().for_each(|a| *a = 1);
        }

        // ---- 2. coarse pass: one sample per tile (at the tile centre)
        self.cz.iter_mut().for_each(|z| *z = f32::INFINITY);
        self.cid.iter_mut().for_each(|i| *i = bg_face);
        for t in &f.stris {
            let ty0 = ((t.bb[1] - tf / 2.0) / tf).ceil().max(0.0);
            let ty1 = ((t.bb[3] - tf / 2.0) / tf).floor().min(th as f64 - 1.0);
            if ty1 < ty0 {
                continue;
            }
            for ty in (ty0 as usize)..=(ty1 as usize) {
                let yc = ty as f64 * tf + tf / 2.0;
                let (lo, hi) = match t.span(yc) {
                    Some(v) => v,
                    None => continue,
                };
                let a = ((lo - tf / 2.0) / tf).ceil().max(0.0);
                let b = ((hi - tf / 2.0) / tf).floor().min(tw as f64 - 1.0);
                if !(a <= b) {
                    continue;
                }
                for tx in (a as usize)..=(b as usize) {
                    let z = (t.z0 + t.zy * yc + t.zx * (tx as f64 * tf + tf / 2.0)) as f32;
                    let i = ty * tw + tx;
                    if !t.overlay {
                        if z < self.cz[i] {
                            self.cz[i] = z;
                            self.cid[i] = t.id;
                        }
                    } else if z <= self.cz[i] {
                        self.cid[i] = (self.cid[i] & 0xFFFF) | (t.id << 16);
                    }
                }
            }
        }
        if o.adaptive {
            // safety net for boundaries that are not face edges (interpenetrating faces): neighbouring tile samples
            // differ although neither tile was marked
            for ty in 0..th {
                for tx in 0..tw {
                    let i = ty * tw + tx;
                    for (dx, dy) in [(1i32, 0i32), (0, 1), (1, 1), (-1, 1)] {
                        let (nx, ny) = (tx as i32 + dx, ty as i32 + dy);
                        if nx < 0 || nx >= tw as i32 || ny >= th as i32 {
                            continue;
                        }
                        let j = ny as usize * tw + nx as usize;
                        if self.cid[i] != self.cid[j] && self.active[i] == 0 && self.active[j] == 0
                        {
                            for (cx, cy) in [(tx as i32, ty as i32), (nx, ny)] {
                                for yy in (cy - 1).max(0)..=(cy + 1).min(th as i32 - 1) {
                                    for xx in (cx - 1).max(0)..=(cx + 1).min(tw as i32 - 1) {
                                        self.active[yy as usize * tw + xx as usize] = 2;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        // ---- 3. bin triangles into active tiles
        let mut n_active = 0;
        for ty in 0..th {
            self.row_active[ty].clear();
            for tx in 0..tw {
                if self.active[ty * tw + tx] != 0 {
                    self.slot[ty * tw + tx] = n_active as u32;
                    self.row_active[ty].push(tx as u16);
                    n_active += 1;
                }
            }
        }
        if self.bins.len() < n_active {
            self.bins.resize(n_active, Vec::new());
        }
        for b in self.bins[..n_active].iter_mut() {
            b.clear();
        }
        let ext = tf + inv_s; // a tile's samples (incl. apron) lie within [x0, x0 + ext]
        for (ti, t) in f.stris.iter().enumerate() {
            let ty0 = ((t.bb[1] - inv_s) / tf).floor().max(0.0);
            let ty1 = (t.bb[3] / tf).floor().min(th as f64 - 1.0);
            let tx0 = ((t.bb[0] - inv_s) / tf).floor().max(0.0);
            let tx1 = (t.bb[2] / tf).floor().min(tw as f64 - 1.0);
            if ty1 < ty0 || tx1 < tx0 {
                continue;
            }
            let (tx0, tx1) = (tx0 as u16, tx1 as u16);
            for ty in (ty0 as usize)..=(ty1 as usize) {
                let ra = &self.row_active[ty];
                let start = ra.partition_point(|&x| x < tx0);
                let y0 = ty as f64 * tf;
                for &tx in &ra[start..] {
                    if tx > tx1 {
                        break;
                    }
                    let x0 = tx as f64 * tf;
                    let (mut reject, mut accept) = (false, true);
                    for k in 0..3 {
                        let (a, b, c) = (t.ea[k], t.eb[k], t.ec[k]);
                        let emax = a * (if a > 0.0 { x0 + ext } else { x0 })
                            + b * (if b > 0.0 { y0 + ext } else { y0 })
                            + c;
                        let emin = a * (if a > 0.0 { x0 } else { x0 + ext })
                            + b * (if b > 0.0 { y0 } else { y0 + ext })
                            + c;
                        let tol = 1e-6 * (a.abs() + b.abs());
                        if emax < -tol {
                            reject = true;
                            break;
                        }
                        if !(emin > tol) || t.kind[k] == 2 {
                            accept = false;
                        }
                    }
                    if !reject {
                        self.bins[self.slot[ty * tw + tx as usize] as usize]
                            .push(ti as u32 | if accept { 1 << 31 } else { 0 });
                    }
                }
            }
        }

        // ---- boundary mask: 1 bit per sample, set on both samples of every adjacent pair whose ids differ
        let (mwid, mh) = (w * s, h * s);
        let mw = mwid.div_ceil(64) + 1;
        if self.mask_ss != s {
            self.mask0 = vec![0; mw * mh];
            self.mask1 = vec![0; mw * mh];
            self.mw = mw;
            self.mask_ss = s;
        } else {
            self.mask0.iter_mut().for_each(|x| *x = 0);
            if f.ov_strength > 0 {
                self.mask1.iter_mut().for_each(|x| *x = 0);
            }
        }
        self.dirty.iter_mut().for_each(|d| *d = 0);
        // The line is the boundary pair dilated by a disc of radius r - 0.5 samples (line width = line_px pixels).
        // kd[d] = half-width in samples of that disc on the row d samples away from its centre.
        let margin = (64 - ts) / 2;
        let rr = (f.line_px * sf / 2.0 - 0.5)
            .max(0.0)
            .min(margin as f64)
            .min(ts as f64);
        let rc = rr.floor() as usize;
        let mut kd = [0usize; 33];
        for d in 0..=rc {
            kd[d] = (rr * rr - (d * d) as f64).max(0.0).sqrt().floor() as usize;
        }

        // ---- 4. active tiles: supersampled depth+id, colour resolve, id-discontinuity search
        let mut lz = [f32::INFINITY; LMAX * LMAX];
        let mut lid = [0u32; LMAX * LMAX];
        let n2 = (s * s) as u32;
        let half = 0.5 * inv_s;
        for ty in 0..th {
            for ai in 0..self.row_active[ty].len() {
                let tx = self.row_active[ty][ai] as usize;
                let (ox, oy) = (tx as f64 * tf, ty as f64 * tf);
                let bin = &self.bins[self.slot[ty * tw + tx] as usize];
                // An opaque triangle that covers the whole tile hides every triangle that lies entirely behind it:
                // find the nearest such cover (by its farthest depth over the tile). It initialises the tile's
                // depth and id directly (no clear, no compare) and everything behind it is skipped.
                let (sx1, sy1) = (
                    ox + half + (l - 1) as f64 * inv_s,
                    oy + half + (l - 1) as f64 * inv_s,
                );
                let mut zcover = f64::INFINITY;
                let mut cover = usize::MAX;
                for (bi, &e) in bin.iter().enumerate() {
                    if e >> 31 != 0 {
                        let t = &f.stris[(e & 0x7FFF_FFFF) as usize];
                        if !t.overlay {
                            let zmax = t.z0
                                + t.zx * (if t.zx > 0.0 { sx1 } else { ox + half })
                                + t.zy * (if t.zy > 0.0 { sy1 } else { oy + half });
                            if zmax < zcover {
                                zcover = zmax;
                                cover = bi;
                            }
                        }
                    }
                }
                if cover != usize::MAX {
                    let t = &f.stris[(bin[cover] & 0x7FFF_FFFF) as usize];
                    let zx_s = (t.zx * inv_s) as f32;
                    let zbase = t.z0 + t.zx * (ox + half);
                    for j in 0..l {
                        let zrow = (zbase + t.zy * (oy + (j as f64 + 0.5) * inv_s)) as f32;
                        for (zd, &x) in lz[j * l..j * l + l].iter_mut().zip(&RAMP[..l]) {
                            *zd = zrow + zx_s * x;
                        }
                    }
                    lid[..l * l].iter_mut().for_each(|i| *i = t.id);
                } else {
                    lz[..l * l].iter_mut().for_each(|z| *z = f32::INFINITY);
                    lid[..l * l].iter_mut().for_each(|i| *i = bg_face);
                }
                // Overlays come last in the bin and each takes the samples it passes from those before it. So once
                // the opaque triangles are in, the last overlay that takes the whole tile hides every earlier one.
                let overlays =
                    bin.partition_point(|&e| !f.stris[(e & 0x7FFF_FFFF) as usize].overlay);
                let mut from = overlays;
                for (bi, &e) in bin.iter().enumerate() {
                    if bi == cover || (overlays..from).contains(&bi) {
                        continue;
                    }
                    if bi == overlays {
                        for (k, &e) in bin.iter().enumerate().skip(overlays + 1).rev() {
                            if e >> 31 == 0 {
                                continue;
                            }
                            let t = &f.stris[(e & 0x7FFF_FFFF) as usize];
                            let zx_s = (t.zx * inv_s) as f32;
                            let zbase = t.z0 + t.zx * (ox + half);
                            let takes_all = (0..l).all(|j| {
                                let yc = oy + (j as f64 + 0.5) * inv_s;
                                let zrow = (zbase + t.zy * yc) as f32;
                                lz[j * l..j * l + l]
                                    .iter()
                                    .zip(&RAMP[..l])
                                    .fold(true, |all, (zd, &x)| all & (zrow + zx_s * x <= *zd))
                            });
                            if takes_all {
                                from = k;
                                break;
                            }
                        }
                        if from > overlays {
                            continue;
                        }
                    }
                    let t = &f.stris[(e & 0x7FFF_FFFF) as usize];
                    let full = e >> 31 != 0;
                    if zcover < f64::INFINITY {
                        let zmin = t.z0
                            + t.zx * (if t.zx > 0.0 { ox + half } else { sx1 })
                            + t.zy * (if t.zy > 0.0 { oy + half } else { sy1 });
                        if zmin > zcover + 1e-5 {
                            continue;
                        }
                    }
                    let zx_s = (t.zx * inv_s) as f32;
                    let zbase = t.z0 + t.zx * (ox + half);
                    let ov = t.id << 16;
                    for j in 0..l {
                        let yc = oy + (j as f64 + 0.5) * inv_s;
                        let (i0, i1) = if full {
                            (0usize, l - 1)
                        } else {
                            match t.span(yc) {
                                None => continue,
                                Some((lo, hi)) => {
                                    let a = ceil0((lo - ox) * sf - 0.5);
                                    let b = floor_m1((hi - ox) * sf - 0.5).min(l as i32 - 1);
                                    if a > b {
                                        continue;
                                    }
                                    (a as usize, b as usize)
                                }
                            }
                        };
                        let zrow = (zbase + t.zy * yc) as f32;
                        let zr = &mut lz[j * l + i0..=j * l + i1];
                        let ir = &mut lid[j * l + i0..=j * l + i1];
                        let ramp = &RAMP[i0..=i1];
                        // Branch-free selects with unconditional stores and a float ramp instead of an
                        // int-to-float conversion: this is what lets the compiler turn the loop into SIMD.
                        if !t.overlay {
                            let id = t.id;
                            for ((zd, idd), &x) in zr.iter_mut().zip(ir.iter_mut()).zip(ramp) {
                                let z = zrow + zx_s * x;
                                let m = z < *zd;
                                *zd = if m { z } else { *zd };
                                *idd = if m { id } else { *idd };
                            }
                        } else {
                            for ((zd, idd), &x) in zr.iter().zip(ir.iter_mut()).zip(ramp) {
                                let z = zrow + zx_s * x;
                                *idd = if z <= *zd { (*idd & 0xFFFF) | ov } else { *idd };
                            }
                        }
                    }
                }
                // resolve colour (box filter over the S x S samples) and the 1x id
                let (pw, ph) = (T.min(w - tx * T), T.min(h - ty * T));
                let mut last = (u32::MAX, [0u8; 3]);
                if lid[1..l * l].iter().all(|id| *id == lid[0]) {
                    // one id in the whole tile, so no boundary either: a flat colour
                    let [r, g, b] = shade(pal, lid[0]);
                    let ent = pal[top_face(pal, lid[0]) as usize].ent;
                    for py in 0..ph {
                        let row = (ty * T + py) * w + tx * T;
                        for p in rgba[row * 4..(row + pw) * 4].chunks_exact_mut(4) {
                            p.copy_from_slice(&[r, g, b, 255]);
                        }
                        ids[row..row + pw].fill(ent);
                    }
                    continue;
                }
                for py in 0..ph {
                    let out = ((ty * T + py) * w + tx * T) * 4;
                    let iout = (ty * T + py) * w + tx * T;
                    for px in 0..pw {
                        let b = py * s * l + px * s;
                        let first = lid[b];
                        let mut same = true;
                        for k in 0..s {
                            for i in 0..s {
                                same &= lid[b + k * l + i] == first;
                            }
                        }
                        let rgb = if same {
                            if last.0 != first {
                                last = (first, shade(pal, first));
                            }
                            last.1
                        } else {
                            let mut acc = [0u32; 3];
                            for k in 0..s {
                                for i in 0..s {
                                    let id = lid[b + k * l + i];
                                    if last.0 != id {
                                        last = (id, shade(pal, id));
                                    }
                                    acc[0] += last.1[0] as u32;
                                    acc[1] += last.1[1] as u32;
                                    acc[2] += last.1[2] as u32;
                                }
                            }
                            [
                                ((acc[0] + n2 / 2) / n2) as u8,
                                ((acc[1] + n2 / 2) / n2) as u8,
                                ((acc[2] + n2 / 2) / n2) as u8,
                            ]
                        };
                        rgba[out + px * 4..out + px * 4 + 4]
                            .copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
                        ids[iout + px] =
                            pal[top_face(pal, lid[b + (s / 2) * l + s / 2]) as usize].ent;
                    }
                }
                // id discontinuities -> boundary bits
                if o.outline {
                    let (gx, gy) = (tx * ts, ty * ts);
                    let has_overlay = bin
                        .last()
                        .is_some_and(|&e| f.stris[(e & 0x7FFF_FFFF) as usize].overlay);
                    let mut any = false;
                    // a tile on the bottom edge of a frame whose height is not a multiple of the tile size
                    // has sample rows below the frame: they are rasterised but have no mask row
                    for j in 0..ts.min(mh - gy) {
                        let row = j * l;
                        // common case first: the row equals itself shifted by one sample and the row below
                        if lid[row..row + ts] == lid[row + 1..row + 1 + ts]
                            && lid[row..row + ts] == lid[row + l..row + l + ts]
                        {
                            continue;
                        }
                        let (mut hm, mut vm, mut hm1, mut vm1) = (0u64, 0u64, 0u64, 0u64);
                        if !has_overlay {
                            for i in 0..ts {
                                let a = lid[row + i];
                                hm |= ((a != lid[row + i + 1]) as u64) << i;
                                vm |= ((a != lid[row + l + i]) as u64) << i;
                            }
                        } else {
                            for i in 0..ts {
                                let a = lid[row + i];
                                for (n, right) in
                                    [(lid[row + i + 1], true), (lid[row + l + i], false)]
                                {
                                    if n == a {
                                        continue;
                                    }
                                    let plane = if (a ^ n) & 0xFFFF != 0 {
                                        0
                                    } else if pal[(a >> 16) as usize]
                                        .edge
                                        .max(pal[(n >> 16) as usize].edge)
                                        > 0
                                    {
                                        1
                                    } else {
                                        NONE
                                    };
                                    match (plane, right) {
                                        (0, true) => hm |= 1 << i,
                                        (0, false) => vm |= 1 << i,
                                        (1, true) => hm1 |= 1 << i,
                                        (1, false) => vm1 |= 1 << i,
                                        _ => {}
                                    }
                                }
                            }
                        }
                        if hm | vm != 0 {
                            any = true;
                            or_bits(
                                &mut self.mask0,
                                (gy + j) * mw,
                                gx,
                                hm | (hm << 1) | vm,
                                mwid,
                            );
                            if gy + j + 1 < mh {
                                or_bits(&mut self.mask0, (gy + j + 1) * mw, gx, vm, mwid);
                            }
                        }
                        if hm1 | vm1 != 0 {
                            any = true;
                            or_bits(
                                &mut self.mask1,
                                (gy + j) * mw,
                                gx,
                                hm1 | (hm1 << 1) | vm1,
                                mwid,
                            );
                            if gy + j + 1 < mh {
                                or_bits(&mut self.mask1, (gy + j + 1) * mw, gx, vm1, mwid);
                            }
                        }
                    }
                    if any {
                        // the dilated line can reach the neighbouring tiles
                        for yy in ty.saturating_sub(1)..=(ty + 1).min(th - 1) {
                            for xx in tx.saturating_sub(1)..=(tx + 1).min(tw - 1) {
                                self.dirty[yy * tw + xx] = 1;
                            }
                        }
                    }
                }
            }
        }

        // ---- 5. inactive tiles: constant face, flood fill (runs of equal tiles are filled row by row in one go)
        for ty in 0..th {
            let ph = T.min(h - ty * T);
            let mut tx = 0;
            while tx < tw {
                if self.active[ty * tw + tx] != 0 {
                    tx += 1;
                    continue;
                }
                let packed = self.cid[ty * tw + tx];
                let mut end = tx + 1;
                while end < tw
                    && self.active[ty * tw + end] == 0
                    && self.cid[ty * tw + end] == packed
                {
                    end += 1;
                }
                let rgb = shade(pal, packed);
                let px4 = [rgb[0], rgb[1], rgb[2], 255];
                let face = pal[top_face(pal, packed) as usize].ent;
                let (x0, x1) = (tx * T, (end * T).min(w));
                for py in 0..ph {
                    let row = (ty * T + py) * w;
                    for c in rgba[(row + x0) * 4..(row + x1) * 4].chunks_exact_mut(4) {
                        c.copy_from_slice(&px4);
                    }
                    ids[row + x0..row + x1].fill(face);
                }
                tx = end;
            }
        }

        // ---- 6. outlines: dilate the boundary bits by a disc, per tile, in a 64-sample-wide window
        //         (tile in the middle, margins >= disc radius), then coverage = share of a pixel's samples in the line
        if o.outline {
            let line = [f.line[0] as u32, f.line[1] as u32, f.line[2] as u32];
            let ovs = f.ov_strength as u32;
            let nrows = ts + 2 * rc;
            let kmax = kd[0];
            let smask = (1u64 << s) - 1;
            let mut lv = [[0u64; 64 + 2]; 33]; // lv[k][row] = boundary row dilated horizontally by k samples
            let mut cov = [[0u32; T]; T];
            let mut cov1 = [[0u32; T]; T];
            for ty in 0..th {
                for tx in 0..tw {
                    if self.dirty[ty * tw + tx] == 0 {
                        continue;
                    }
                    let (pw, ph) = (T.min(w - tx * T), T.min(h - ty * T));
                    let xs = (tx * ts) as isize - margin as isize;
                    let mut found = [false, false];
                    for plane in 0..2 {
                        if plane == 1 && ovs == 0 {
                            continue;
                        }
                        let mask = if plane == 0 { &self.mask0 } else { &self.mask1 };
                        let mut any = 0u64;
                        for r in 0..nrows {
                            let y = (ty * ts + r) as isize - rc as isize;
                            let v = if y < 0 || y >= mh as isize {
                                0
                            } else {
                                window(mask, y as usize * mw, xs, mw)
                            };
                            lv[0][r] = v;
                            any |= v;
                        }
                        if any == 0 {
                            continue;
                        }
                        found[plane] = true;
                        for k in 1..=kmax {
                            for r in 0..nrows {
                                let v = lv[k - 1][r];
                                lv[k][r] = v | (v << 1) | (v >> 1);
                            }
                        }
                        let c = if plane == 0 { &mut cov } else { &mut cov1 };
                        for py in 0..ph {
                            for px in 0..pw {
                                c[py][px] = 0;
                            }
                            for k in 0..s {
                                let r = rc + py * s + k;
                                let mut acc = lv[kd[0]][r];
                                for d in 1..=rc {
                                    acc |= lv[kd[d]][r - d] | lv[kd[d]][r + d];
                                }
                                if acc == 0 {
                                    continue;
                                }
                                let bits = acc >> margin;
                                for px in 0..pw {
                                    c[py][px] += ((bits >> (px * s)) & smask).count_ones();
                                }
                            }
                        }
                    }
                    if !found[0] && !found[1] {
                        continue;
                    }
                    for py in 0..ph {
                        let y = ty * T + py;
                        for px in 0..pw {
                            let c0 = if found[0] { cov[py][px] } else { 0 };
                            let c1 = if found[1] { cov1[py][px] } else { 0 };
                            if c0 + c1 == 0 {
                                continue;
                            }
                            let x = tx * T + px;
                            let a0 = (c0 * 255 + n2 / 2) / n2;
                            let a1 = (c1 * ovs + n2 / 2) / n2;
                            let a = a0 + ((255 - a0) * a1 + 127) / 255;
                            let p = &mut rgba[(y * w + x) * 4..(y * w + x) * 4 + 3];
                            for ch in 0..3 {
                                p[ch] =
                                    ((p[ch] as u32 * (255 - a) + line[ch] * a + 127) / 255) as u8;
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounding_helpers_never_overflow() {
        assert_eq!(ceil0(-5.5), 0);
        assert_eq!(ceil0(0.0), 0);
        assert_eq!(ceil0(0.2), 1);
        assert_eq!(ceil0(3.0), 3);
        assert_eq!(ceil0(2_147_483_646.5), i32::MAX);
        assert_eq!(ceil0(1.0e300), i32::MAX);
        assert_eq!(ceil0(f64::INFINITY), i32::MAX);
        assert_eq!(ceil0(f64::NAN), 0);
        assert_eq!(floor_m1(-0.1), -1);
        assert_eq!(floor_m1(f64::NEG_INFINITY), -1);
        assert_eq!(floor_m1(7.9), 7);
        assert_eq!(floor_m1(1.0e300), i32::MAX);
    }

    #[test]
    fn a_triangle_whose_numbers_overflow_is_dropped() {
        let ok = [[0.0, 0.0, 0.5], [10.0, 0.0, 0.5], [0.0, 10.0, 0.5]];
        assert!(STri::new(ok, 1, false, 0.0).is_some());
        let flat = [[0.0, 0.0, 0.5], [5.0, 0.0, 0.5], [10.0, 0.0, 0.5]];
        assert!(STri::new(flat, 1, false, 0.0).is_none());
        let huge = [[0.0, 0.0, 0.5], [1.0e200, 0.0, 0.5], [0.0, 1.0e200, 0.5]];
        assert!(STri::new(huge, 1, false, 0.0).is_none());
        let nan = [[0.0, 0.0, 0.5], [f64::NAN, 0.0, 0.5], [0.0, 10.0, 0.5]];
        assert!(STri::new(nan, 1, false, 0.0).is_none());
    }

    #[test]
    fn neighbouring_triangles_agree_on_their_shared_edge() {
        // two triangles of one quad: on every sample row the right bound of one is exactly the
        // left bound of the other, whatever the rounding
        let (a, b, c, d) = (
            [0.3, 0.1, 0.5],
            [9.7, 1.3, 0.5],
            [8.9, 11.1, 0.5],
            [1.1, 9.4, 0.5],
        );
        let one = STri::new([a, b, c], 1, false, 0.0).unwrap();
        let two = STri::new([a, c, d], 2, false, 0.0).unwrap();
        for step in 0..100 {
            let y = 0.2 + step as f64 * 0.107;
            if let (Some((_, hi)), Some((lo, _))) = (two.span(y), one.span(y)) {
                if y > 0.1 && y < 11.1 {
                    assert_eq!(hi.to_bits(), lo.to_bits(), "row {y}");
                }
            }
        }
    }

    #[test]
    fn mask_rows_take_bits_at_any_offset_and_drop_what_lies_past_the_frame() {
        let width = 100; // samples; two words plus the padding word
        let mut mask = vec![0u64; 3];
        or_bits(&mut mask, 0, 60, 0b1111_1111, width);
        assert_eq!(window(&mask, 0, 60, 3) & 0xFF, 0xFF);
        assert_eq!(window(&mask, 0, 56, 3) & 0xFFFF, 0xFF0);
        or_bits(&mut mask, 0, 96, u64::MAX, width);
        assert_eq!(
            window(&mask, 0, 96, 3),
            0b1111,
            "bits past the width are dropped"
        );
        or_bits(&mut mask, 0, 100, u64::MAX, width);
        assert_eq!(window(&mask, 0, 96, 3), 0b1111);
        assert_eq!(window(&mask, 0, -4, 3) & 0xF, 0);
        assert_eq!(window(&mask, 0, -64, 3), 0);
        assert_eq!(window(&mask, 0, 500, 3), 0);
    }
}
