//! A scene's labels and captions over picture frames that were drawn elsewhere, as the YUV 4:2:0 frames an encoder takes.
//!
//! The picture comes without text and may be smaller than the scene by a whole factor (a look on a pixel grid): every
//! picture pixel becomes a block. Text is drawn as [`Renderer`](crate::Renderer) draws it, once on black and once on
//! white; from the two, `picture * (white - black) / 255 + black` is the picture with that text on top, translucent
//! edges and shadows included. Then come the fades and the conversion. All of it is integer arithmetic, and it is done
//! again only for the rows whose picture, text or fade changed. That changes the cost and not the bytes: a frame is a
//! function of the scene, its index and the picture.
//!
//! The arithmetic is that of ffmpeg, so a film can change over to this without a changed byte: `blend` (difference,
//! multiply, addition), `fade`, and `scale=out_color_matrix=bt709:out_range=tv` from planar 8-bit RGB to `yuv420p` with
//! its default filter. `tests/overlay.rs` compares the two where ffmpeg is installed. Measured with ffmpeg 9.1 on Apple
//! silicon: its scaler has other code for other processors, which may round a value differently.

use crate::render::for_each_text;
use crate::scene::Scene;
use crate::sequence::FrameRate;
use crate::text::TextCache;
use std::ops::Range;

/// RGB to YUV for BT.709 in limited range: the weights of red, green and blue, in 1/32768.
const LUMA: [i32; 3] = [5983, 20127, 2032];
const BLUE_DIFF: [i32; 3] = [-3298, -11094, 14392];
const RED_DIFF: [i32; 3] = [14392, -13073, -1320];
/// Chroma rows are halved with eight taps in 1/4096. Output row `r` reads the rows `2 r - 3` to `2 r + 4`; rows past an
/// edge are the row at the edge.
const TAPS: [i32; 8] = [-58, -172, 492, 1786, 1786, 492, -172, -58];
const FIRST_TAP: isize = -3;

/// A row chroma is made from: its two planes, which row it is (with text or not, and its number), and the sum of its taps.
type TappedRow<'r> = ([&'r [i16]; 2], (bool, usize), i32);

/// All of a frame is left: the value of a fade that does nothing.
const FULL: i64 = 65535;

/// A fade of the finished frame, text included, from a colour or to one.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Fade {
    /// True for a fade to the colour, which stays; false for a fade from it.
    pub out: bool,
    /// When it starts, in seconds.
    pub start: f64,
    /// How long it takes, in seconds.
    pub duration: f64,
    /// The colour, as red, green and blue.
    pub color: [u8; 3],
}

impl Fade {
    /// How much of frame `index` is left, from 0 (only the colour) to [`FULL`]. The start and the length count in whole
    /// frames, rounded.
    fn left(&self, index: usize, rate: FrameRate) -> i64 {
        let frames = |seconds: f64| {
            let micros = (seconds * 1e6).round();
            (micros * rate.fps() / 1e6).round() as i64
        };
        let (start, length) = (frames(self.start), frames(self.duration));
        let since = index as i64 - start;
        let done = if since < 0 {
            0
        } else if since > length || length == 0 {
            FULL
        } else {
            since * FULL / length
        };
        if self.out {
            FULL - done
        } else {
            done
        }
    }

    fn apply(&self, left: i64, channel: usize, value: u8) -> u8 {
        let c = self.color[channel] as i64;
        (((c << 16) + (value as i64 - c) * left + (1 << 15)) >> 16) as u8
    }
}

/// Draws the text of a scene over picture frames. See the module's documentation.
pub struct Overlay<'a> {
    scene: &'a Scene,
    rate: FrameRate,
    fades: Vec<Fade>,
    /// Output size, picture size, and the side of the block one picture pixel becomes.
    size: (usize, usize),
    picture_size: (usize, usize),
    block: usize,

    texts: TextCache,
    /// The runs on the two plates, in drawing order, and the boxes they were drawn in.
    painted: Vec<u64>,
    boxes: Vec<[usize; 4]>,
    /// The text on black and on white, as RGBA of the output size.
    black: Vec<u8>,
    white: Vec<u8>,
    /// For every output row, the columns text can reach (an even start and end), or an empty range.
    reach: Vec<(usize, usize)>,

    /// The picture and the fades of the last frame; no frame yet when the picture is empty.
    picture: Vec<u8>,
    left: Vec<i64>,
    /// Chroma before the rows are halved, 15 bits, half as wide as the output: for every picture row without text, and
    /// for every output row with it.
    plain: Chroma,
    lettered: Chroma,
    /// The last frame.
    yuv: Vec<u8>,
}

/// Rows of the two chroma planes.
struct Chroma {
    width: usize,
    blue: Vec<i16>,
    red: Vec<i16>,
}

impl Chroma {
    fn new(width: usize, rows: usize) -> Chroma {
        Chroma {
            width,
            blue: vec![0; width * rows],
            red: vec![0; width * rows],
        }
    }

    fn row(&self, y: usize) -> [&[i16]; 2] {
        let at = y * self.width..(y + 1) * self.width;
        [&self.blue[at.clone()], &self.red[at]]
    }

    fn copy_row(&mut self, y: usize, other: &Chroma, from: usize) {
        let at = y * self.width..(y + 1) * self.width;
        let [blue, red] = other.row(from);
        self.blue[at.clone()].copy_from_slice(blue);
        self.red[at].copy_from_slice(red);
    }
}

/// One row of pixels, as planes.
struct Row {
    rgb: [Vec<u8>; 3],
}

impl Row {
    fn new(width: usize) -> Row {
        Row {
            rgb: [vec![0; width], vec![0; width], vec![0; width]],
        }
    }

    fn copy_from(&mut self, other: &Row) {
        for (to, from) in self.rgb.iter_mut().zip(&other.rgb) {
            to.copy_from_slice(from);
        }
    }

    fn fade(&mut self, columns: Range<usize>, fades: &[Fade], left: &[i64]) {
        for (fade, &left) in fades.iter().zip(left).filter(|(_, &left)| left != FULL) {
            for (channel, plane) in self.rgb.iter_mut().enumerate() {
                for v in &mut plane[columns.clone()] {
                    *v = fade.apply(left, channel, *v);
                }
            }
        }
    }

    /// The luma of the columns, written over `out` (a whole row).
    fn luma(&self, columns: Range<usize>, out: &mut [u8]) {
        let [r, g, b] = self.rgb.each_ref().map(|p| &p[columns.clone()]);
        for (((y, &r), &g), &b) in out[columns.clone()].iter_mut().zip(r).zip(g).zip(b) {
            let sum = LUMA[0] * r as i32 + LUMA[1] * g as i32 + LUMA[2] * b as i32;
            let bits15 = ((sum + (0x801 << 8)) >> 9) * 2;
            *y = ((bits15 + 64) >> 7) as u8;
        }
    }

    /// The chroma of the pairs in the columns (which start and end even), written over row `y` of `out`.
    fn chroma(&self, columns: Range<usize>, out: &mut Chroma, y: usize) {
        let [r, g, b] = self.rgb.each_ref().map(|p| &p[columns.clone()]);
        let at = y * out.width + columns.start / 2..y * out.width + columns.end / 2;
        for (plane, weights) in [(&mut out.blue, BLUE_DIFF), (&mut out.red, RED_DIFF)] {
            let pairs = (r.chunks_exact(2))
                .zip(g.chunks_exact(2))
                .zip(b.chunks_exact(2));
            for (c, ((r, g), b)) in plane[at.clone()].iter_mut().zip(pairs) {
                let pair = |p: &[u8]| p[0] as i32 + p[1] as i32;
                let sum = weights[0] * pair(r) + weights[1] * pair(g) + weights[2] * pair(b);
                *c = (((sum + (256 << 15) + (1 << 9)) >> 10) * 2) as i16;
            }
        }
    }
}

impl<'a> Overlay<'a> {
    /// An overlay for frames of `picture` pixels (width, height), at the scene's own size and at `rate`. The scene's
    /// size must be even and a whole multiple of the picture's, the same multiple both ways; the message says what is
    /// wrong otherwise.
    pub fn new(
        scene: &'a Scene,
        picture: (u32, u32),
        rate: FrameRate,
        fades: &[Fade],
    ) -> Result<Overlay<'a>, String> {
        let (w, h) = (scene.width() as usize, scene.height() as usize);
        let (pw, ph) = (picture.0 as usize, picture.1 as usize);
        if w % 2 != 0 || h % 2 != 0 {
            return Err(format!(
                "the scene is {w}x{h}: YUV 4:2:0 needs an even width and height"
            ));
        }
        if pw == 0 || ph == 0 || w % pw != 0 || h % ph != 0 || w / pw != h / ph {
            return Err(format!(
                "a picture of {pw}x{ph} does not enlarge to the scene's {w}x{h} by one whole factor"
            ));
        }
        Ok(Overlay {
            scene,
            rate,
            fades: fades.to_vec(),
            size: (w, h),
            picture_size: (pw, ph),
            block: w / pw,
            texts: TextCache::default(),
            painted: Vec::new(),
            boxes: Vec::new(),
            black: [0, 0, 0, 255].repeat(w * h),
            white: vec![255; w * h * 4],
            reach: vec![(0, 0); h],
            picture: Vec::new(),
            left: Vec::new(),
            plain: Chroma::new(w / 2, ph),
            lettered: Chroma::new(w / 2, h),
            yuv: vec![0; w * h * 3 / 2],
        })
    }

    /// The bytes of one picture frame: RGBA rows, top to bottom.
    pub fn picture_bytes(&self) -> usize {
        self.picture_size.0 * self.picture_size.1 * 4
    }

    /// Frame `index` with `picture` ([`Overlay::picture_bytes`] bytes; its alpha is not read) under the text: the luma
    /// plane, then the two chroma planes, as ffmpeg's `yuv420p` has them.
    ///
    /// # Panics
    ///
    /// When `picture` has another length.
    pub fn frame(&mut self, index: usize, picture: &[u8]) -> &[u8] {
        assert_eq!(picture.len(), self.picture_bytes(), "a picture frame");
        let ((w, h), (pw, ph), n) = (self.size, self.picture_size, self.block);
        let mut changed = vec![false; h];
        self.draw_text(index, &mut changed);

        let left: Vec<i64> = (self.fades.iter())
            .map(|f| f.left(index, self.rate))
            .collect();
        let all = self.picture.is_empty() || left != self.left;
        self.left = left;
        self.picture.resize(picture.len(), 0);

        // the picture's row, enlarged; the same with the fades; and an output row of it with its text
        let (mut bare, mut plain, mut lettered) = (Row::new(w), Row::new(w), Row::new(w));
        let mut plain_luma = vec![0u8; w];
        for py in 0..ph {
            let at = py * pw * 4..(py + 1) * pw * 4;
            let new_picture = all || self.picture[at.clone()] != picture[at.clone()];
            if new_picture {
                self.picture[at.clone()].copy_from_slice(&picture[at.clone()]);
                changed[py * n..(py + 1) * n].fill(true);
            } else if !changed[py * n..(py + 1) * n].contains(&true) {
                continue;
            }
            for (x, p) in picture[at].chunks_exact(4).enumerate() {
                for (plane, &v) in bare.rgb.iter_mut().zip(p) {
                    plane[x * n..(x + 1) * n].fill(v);
                }
            }
            plain.copy_from(&bare);
            plain.fade(0..w, &self.fades, &self.left);
            plain.luma(0..w, &mut plain_luma);
            if new_picture {
                plain.chroma(0..w, &mut self.plain, py);
            }
            for y in (py * n..(py + 1) * n).filter(|&y| changed[y]) {
                let luma = &mut self.yuv[y * w..(y + 1) * w];
                luma.copy_from_slice(&plain_luma);
                let (x0, x1) = self.reach[y];
                if x0 == x1 {
                    continue;
                }
                let plates = (y * w + x0) * 4..(y * w + x1) * 4;
                let black = self.black[plates.clone()].chunks_exact(4);
                let white = self.white[plates].chunks_exact(4);
                for (x, (black, white)) in (x0..x1).zip(black.zip(white)) {
                    for c in 0..3 {
                        let (p, k) = (bare.rgb[c][x] as u32, black[c] as u32);
                        let hole = white[c].abs_diff(black[c]) as u32;
                        lettered.rgb[c][x] = (p * hole / 255 + k).min(255) as u8;
                    }
                }
                lettered.fade(x0..x1, &self.fades, &self.left);
                lettered.luma(x0..x1, luma);
                self.lettered.copy_row(y, &self.plain, py);
                lettered.chroma(x0..x1, &mut self.lettered, y);
            }
        }
        self.halve_chroma(&changed);
        &self.yuv
    }

    /// Puts the text of frame `index` on the plates when it is not what they hold, and marks the rows it was on and is on.
    fn draw_text(&mut self, index: usize, changed: &mut [bool]) {
        let (w, h) = self.size;
        let t = self.scene.clamp_time(self.rate.time_of(index));
        let ev = self.scene.eval(t);
        self.texts.next_frame();
        let mut runs = Vec::new();
        for_each_text(
            self.scene,
            t,
            &ev,
            (w, h),
            1.0,
            &mut |_, text, at, scale, st| {
                if let Some(run) = self.texts.run((w, h), text, at, scale, st) {
                    runs.push(run.serial);
                }
            },
        );
        if runs == self.painted {
            return;
        }
        for [x, y, bw, bh] in std::mem::take(&mut self.boxes) {
            for row in y..y + bh {
                let at = (row * w + x) * 4..(row * w + x + bw) * 4;
                for p in self.black[at.clone()].chunks_exact_mut(4) {
                    p.copy_from_slice(&[0, 0, 0, 255]);
                }
                self.white[at].fill(255);
                self.reach[row] = (0, 0);
                changed[row] = true;
            }
        }
        for &serial in &runs {
            let Some(run) = self.texts.get(serial) else {
                continue;
            };
            run.paint(&mut self.black, w);
            run.paint(&mut self.white, w);
            self.boxes.push(run.rect);
            let [x, y, bw, bh] = run.rect;
            // chroma is taken from pairs of columns: a pair belongs to the text as a whole
            let (x0, x1) = (x & !1, (x + bw).next_multiple_of(2));
            for row in y..y + bh {
                let reach = &mut self.reach[row];
                *reach = match *reach {
                    (0, 0) => (x0, x1),
                    (a, b) => (a.min(x0), b.max(x1)),
                };
                changed[row] = true;
            }
        }
        self.painted = runs;
    }

    /// The chroma planes of the output, where a row they are made from changed.
    fn halve_chroma(&mut self, changed: &[bool]) {
        let ((w, h), n) = (self.size, self.block);
        let (luma, planes) = (w * h, w / 2 * (h / 2));
        let mut sums = vec![0i32; w / 2];
        for r in 0..h / 2 {
            let rows = std::array::from_fn::<usize, 8, _>(|k| {
                (2 * r as isize + FIRST_TAP + k as isize).clamp(0, h as isize - 1) as usize
            });
            if !rows.iter().any(|&y| changed[y]) {
                continue;
            }
            // rows of one block are the same row: add up their taps and read it once
            let mut sources: Vec<TappedRow> = Vec::with_capacity(8);
            for (y, tap) in rows.into_iter().zip(TAPS) {
                let (x0, x1) = self.reach[y];
                let source = if x0 == x1 { (false, y / n) } else { (true, y) };
                match sources.last_mut() {
                    Some(last) if last.1 == source => last.2 += tap,
                    _ => {
                        let chroma = if source.0 {
                            &self.lettered
                        } else {
                            &self.plain
                        };
                        sources.push((chroma.row(source.1), source, tap));
                    }
                }
            }
            for plane in 0..2 {
                sums.fill(64 << 12);
                for (row, _, tap) in &sources {
                    for (sum, &v) in sums.iter_mut().zip(row[plane]) {
                        *sum += v as i32 * tap;
                    }
                }
                let at = luma + plane * planes + r * w / 2;
                for (out, &sum) in self.yuv[at..at + w / 2].iter_mut().zip(&sums) {
                    *out = (sum >> 19).clamp(0, 255) as u8;
                }
            }
        }
    }
}
