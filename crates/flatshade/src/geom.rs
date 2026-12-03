//! World-space meshes for the scene's primitives: extruded 2D profiles (ear clipping), cones and
//! cylinders, flat arrows.
//!
//! Every triangle carries a face index (for per-face ids and colours) and, per edge, whether that
//! edge is a real boundary of its face. The edge flags only steer the experimental adaptive
//! antialiasing; outlines themselves come from the id buffer.

use crate::scene::{Arrow, Cyl, Prism, ZSpec};

/// Triangulation diagonal: never a visible boundary.
pub(crate) const E_INTERNAL: i32 = -1;
/// Face boundary or crease: always a potential boundary.
/// Values `>= 0` name the triangle of the same mesh that shares a smooth edge (a boundary only on
/// the silhouette).
pub(crate) const E_BOUNDARY: i32 = -2;

#[derive(Clone, Copy)]
pub(crate) struct Tri {
    pub p: [[f64; 3]; 3],
    pub face: u16,
    /// Edge `k` joins `p[k]` and `p[(k + 1) % 3]`.
    pub edge: [i32; 3],
}

pub(crate) struct Mesh {
    pub tris: Vec<Tri>,
    pub double_sided: bool,
}

pub(crate) fn signed_area(p: &[[f64; 2]]) -> f64 {
    // Measured from the first vertex: the plain shoelace sum multiplies absolute coordinates and
    // loses the area, even its sign, of a small shape far from the origin.
    let Some(&o) = p.first() else {
        return 0.0;
    };
    let mut a = 0.0;
    for i in 0..p.len() {
        let (u, v) = (p[i], p[(i + 1) % p.len()]);
        a += (u[0] - o[0]) * (v[1] - o[1]) - (v[0] - o[0]) * (u[1] - o[1]);
    }
    a / 2.0
}

fn cross(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

fn dist(a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    (dx * dx + dy * dy).sqrt()
}

/// Whether `p` is inside the counter-clockwise triangle `t` or within `reach` of it.
///
/// `sides` are the lengths of the triangle's edges, so that `reach * side` is the cross product of
/// a point `reach` away from that edge.
fn in_or_near_tri(p: [f64; 2], t: [[f64; 2]; 3], sides: [f64; 3], reach: f64) -> bool {
    cross(t[0], t[1], p) >= -reach * sides[0]
        && cross(t[1], t[2], p) >= -reach * sides[1]
        && cross(t[2], t[0], p) >= -reach * sides[2]
}

fn same_point(a: [f64; 2], b: [f64; 2]) -> bool {
    (a[0] - b[0]).abs() <= 1e-9 && (a[1] - b[1]).abs() <= 1e-9
}

/// One triangle of a triangulated polygon: vertex indices plus, per edge, whether that edge lies
/// on the polygon's boundary.
pub(crate) type Ear = ([usize; 3], [bool; 3]);

/// Ear clipping of a simple counter-clockwise polygon. Returns triangles as vertex indices plus,
/// per edge, whether it lies on the polygon's boundary.
///
/// A polygon that is not simple (which a morph can pass through) yields the triangles found before
/// the search got stuck; it never loops or fails.
pub(crate) fn triangulate(p: &[[f64; 2]]) -> Vec<Ear> {
    clip_ears(p).0
}

/// Whether a profile can be filled: ear clipping covers all of it, with counter-clockwise
/// triangles only.
///
/// That is true of every simple polygon, of a polygon with repeated neighbouring vertices, and of
/// one squashed flat (no area: nothing to fill, which a morph may use to make a part vanish). It is
/// false where the outline passes through one of its own vertices, runs over the same ground
/// twice or pinches two parts together at a point: such a profile would be drawn with a part
/// missing, inside out, or not at all.
pub(crate) fn fills_cleanly(profile: &[[f64; 2]]) -> bool {
    let area = signed_area(profile);
    if area.is_nan() {
        return false;
    }
    // the same orientation rule as `prism`
    let prof: Vec<[f64; 2]> = if area < 0.0 {
        profile.iter().rev().cloned().collect()
    } else {
        profile.to_vec()
    };
    let (ears, complete) = clip_ears(&prof);
    if !complete {
        return false;
    }
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for v in &prof {
        for k in 0..2 {
            lo[k] = lo[k].min(v[k]);
            hi[k] = hi[k].max(v[k]);
        }
    }
    let size = (hi[0] - lo[0]).max(hi[1] - lo[1]);
    // a clockwise triangle is a part turned inside out; allow for rounding in a sliver
    let slack = 1e-9 * size * size;
    ears.iter()
        .all(|(t, _)| cross(prof[t[0]], prof[t[1]], prof[t[2]]) >= -slack)
}

/// Ear clipping proper: the triangles, and whether the whole polygon was consumed (`false` when
/// the search got stuck with part of the polygon left over).
fn clip_ears(p: &[[f64; 2]]) -> (Vec<Ear>, bool) {
    // ring of (vertex index, "the ring edge leaving this vertex is an original boundary edge")
    let mut ring: Vec<(usize, bool)> = Vec::new();
    for i in 0..p.len() {
        let dup = ring.last().is_some_and(|l| same_point(p[i], p[l.0]));
        if !dup {
            ring.push((i, true));
        }
    }
    while ring.len() > 1 && same_point(p[ring[0].0], p[ring[ring.len() - 1].0]) {
        ring.pop();
    }
    // A vertex counts as inside a candidate ear when it is this close to it. A vertex that lies
    // exactly on the ear's diagonal (the inner corner of an L on the diagonal of its outer corner)
    // is, once the profile has been moved by a morph, a rounding error to one side or the other;
    // without the margin the ear is sometimes cut straight through that vertex, and a triangle
    // outside the profile is drawn for a frame. The margin covers the rounding of the coordinates
    // themselves and is far below anything a profile is meant to show.
    let (mut lo, mut hi, mut far) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2], 0.0f64);
    for v in p {
        for k in 0..2 {
            lo[k] = lo[k].min(v[k]);
            hi[k] = hi[k].max(v[k]);
            far = far.max(v[k].abs());
        }
    }
    let reach = 1e-9 * (hi[0] - lo[0]).max(hi[1] - lo[1]).max(0.0) + 64.0 * f64::EPSILON * far;
    let mut out = Vec::new();
    let mut guard = 0;
    while ring.len() > 3 && guard < 100_000 {
        guard += 1;
        let m = ring.len();
        let mut done = false;
        for i in 0..m {
            let (ia, ib, ic) = ((i + m - 1) % m, i, (i + 1) % m);
            let (a, b, c) = (ring[ia].0, ring[ib].0, ring[ic].0);
            let cr = cross(p[a], p[b], p[c]);
            if cr.abs() <= 1e-12 {
                // collinear vertex: drop it; the merged edge stays a boundary if both halves were
                ring[ia].1 = ring[ia].1 && ring[ib].1;
                ring.remove(ib);
                done = true;
                break;
            }
            if cr < 0.0 {
                continue; // reflex
            }
            let tri = [p[a], p[b], p[c]];
            let sides = [
                dist(tri[0], tri[1]),
                dist(tri[1], tri[2]),
                dist(tri[2], tri[0]),
            ];
            if ring.iter().any(|&(j, _)| {
                j != a && j != b && j != c && in_or_near_tri(p[j], tri, sides, reach)
            }) {
                continue;
            }
            out.push(([a, b, c], [ring[ia].1, ring[ib].1, false]));
            ring[ia].1 = false; // a -> c is now a diagonal
            ring.remove(ib);
            done = true;
            break;
        }
        if !done {
            break;
        }
    }
    let complete = ring.len() <= 3;
    if ring.len() == 3 {
        out.push((
            [ring[0].0, ring[1].0, ring[2].0],
            [ring[0].1, ring[1].1, ring[2].1],
        ));
    }
    (out, complete)
}

fn flag(b: bool) -> i32 {
    if b {
        E_BOUNDARY
    } else {
        E_INTERNAL
    }
}

/// A profile extruded between two z values, or a flat polygon in one plane.
/// Faces: 0 = front cap (the cut face), 1 = back cap, 2 + i = side on profile edge i.
pub(crate) fn prism(d: &Prism) -> Option<Mesh> {
    let area = signed_area(&d.profile);
    if area.is_nan() || area.abs() < 1e-6 {
        return None; // degenerate profile: nothing to draw
    }
    let n = d.profile.len();
    // The orientation is taken from the current profile, so face ids are stable through a morph
    // that does not turn the profile inside out.
    let prof: Vec<[f64; 2]> = if area < 0.0 {
        d.profile.iter().rev().cloned().collect()
    } else {
        d.profile.clone()
    };
    let (z0, z1, flat) = match d.z {
        ZSpec::Flat(z) => (z, z, true),
        ZSpec::Range(r) => (r[0].max(r[1]), r[0].min(r[1]), false),
    };
    let mut tris = Vec::new();
    let v = |i: usize, z: f64| [prof[i][0], prof[i][1], z];
    let cap = triangulate(&prof);
    for (t, e) in &cap {
        tris.push(Tri {
            p: [v(t[0], z0), v(t[1], z0), v(t[2], z0)],
            face: 0,
            edge: [flag(e[0]), flag(e[1]), flag(e[2])],
        });
    }
    if !flat {
        for (t, e) in &cap {
            tris.push(Tri {
                p: [v(t[0], z1), v(t[2], z1), v(t[1], z1)],
                face: 1,
                edge: [flag(e[2]), flag(e[1]), flag(e[0])],
            });
        }
        for i in 0..n {
            let j = (i + 1) % n;
            let (dx, dy) = (prof[i][0] - prof[j][0], prof[i][1] - prof[j][1]);
            if dx * dx + dy * dy < 1e-18 {
                continue;
            }
            let (a, b, c, dd) = (v(i, z0), v(j, z0), v(j, z1), v(i, z1));
            let face = 2 + i as u16;
            tris.push(Tri {
                p: [a, c, b],
                face,
                edge: [E_INTERNAL, E_BOUNDARY, E_BOUNDARY],
            });
            tris.push(Tri {
                p: [a, dd, c],
                face,
                edge: [E_BOUNDARY, E_BOUNDARY, E_INTERNAL],
            });
        }
    }
    Some(Mesh {
        tris,
        double_sided: flat,
    })
}

/// Cone, cylinder or frustum standing on `base`. Faces: 0 = side (smooth), 1 = bottom cap,
/// 2 = top cap.
pub(crate) fn cyl(d: &Cyl) -> Mesh {
    let n = d.segments.clamp(3, 256) as usize;
    let (bx, by, bz) = (d.base[0], d.base[1], d.base[2]);
    let ring = |r: f64, y: f64, i: usize| {
        let th = core::f64::consts::TAU * (i % n) as f64 / n as f64;
        // libm, not the platform maths library: the same bits on every target
        [bx + r * libm::cos(th), y, bz + r * libm::sin(th)]
    };
    let top = by + d.height;
    let cone = d.r_top <= 0.0;
    let per = if cone { 1 } else { 2 };
    let mut tris = Vec::new();
    for i in 0..n {
        let (b0, b1) = (ring(d.r_bottom, by, i), ring(d.r_bottom, by, i + 1));
        let prev = ((i + n - 1) % n) as i32;
        let next = ((i + 1) % n) as i32;
        if cone {
            let apex = [bx, top, bz];
            tris.push(Tri {
                p: [b0, apex, b1],
                face: 0,
                edge: [prev, next, E_BOUNDARY],
            });
        } else {
            let (t0, t1) = (ring(d.r_top, top, i), ring(d.r_top, top, i + 1));
            tris.push(Tri {
                p: [b0, t0, b1],
                face: 0,
                edge: [prev * per + 1, E_INTERNAL, E_BOUNDARY],
            });
            tris.push(Tri {
                p: [b1, t0, t1],
                face: 0,
                edge: [E_INTERNAL, E_BOUNDARY, next * per],
            });
        }
    }
    for i in 0..n {
        let (b0, b1) = (ring(d.r_bottom, by, i), ring(d.r_bottom, by, i + 1));
        tris.push(Tri {
            p: [[bx, by, bz], b0, b1],
            face: 1,
            edge: [E_INTERNAL, E_BOUNDARY, E_INTERNAL],
        });
        if !cone {
            let (t0, t1) = (ring(d.r_top, top, i), ring(d.r_top, top, i + 1));
            tris.push(Tri {
                p: [[bx, top, bz], t1, t0],
                face: 2,
                edge: [E_INTERNAL, E_BOUNDARY, E_INTERNAL],
            });
        }
    }
    Mesh {
        tris,
        double_sided: false,
    }
}

/// Flat arrow in the plane z, drawn from its tail up to `grow` (0..1) of its full length.
pub(crate) fn arrow(d: &Arrow) -> Option<Mesh> {
    if d.grow.is_nan() || d.grow <= 1e-4 {
        return None;
    }
    let (fx, fy) = (d.from[0], d.from[1]);
    let (mut dx, mut dy) = (d.to[0] - fx, d.to[1] - fy);
    let full = (dx * dx + dy * dy).sqrt();
    if full.is_nan() || full < 1e-9 {
        return None;
    }
    dx /= full;
    dy /= full;
    let len = full * d.grow;
    // an arrow shorter than its head becomes a uniform miniature
    let s = (len * 0.75 / d.head_length).min(1.0);
    let (hl, hw, w) = (d.head_length * s, d.head_width / 2.0 * s, d.width / 2.0 * s);
    let (nx, ny) = (-dy, dx);
    let sl = len - hl;
    let pt = |a: f64, s: f64| [fx + dx * a + nx * s, fy + dy * a + ny * s];
    let mut prof = vec![
        pt(0.0, -w),
        pt(sl, -w),
        pt(sl, -hw),
        pt(len, 0.0),
        pt(sl, hw),
        pt(sl, w),
        pt(0.0, w),
    ];
    let area = signed_area(&prof);
    if area.is_nan() || area.abs() < 1e-9 {
        return None;
    }
    if area < 0.0 {
        prof.reverse();
    }
    let at = |i: usize| [prof[i][0], prof[i][1], d.z];
    let tris = triangulate(&prof)
        .iter()
        .map(|(t, e)| Tri {
            p: [at(t[0]), at(t[1]), at(t[2])],
            face: 0,
            edge: [flag(e[0]), flag(e[1]), flag(e[2])],
        })
        .collect();
    Some(Mesh {
        tris,
        double_sided: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area_of(p: &[[f64; 2]], tris: &[Ear]) -> f64 {
        tris.iter()
            .map(|(t, _)| cross(p[t[0]], p[t[1]], p[t[2]]) / 2.0)
            .sum()
    }

    #[test]
    fn ear_clipping_covers_a_concave_polygon_exactly() {
        // a U shape, counter-clockwise
        let p = [
            [0.0, 0.0],
            [6.0, 0.0],
            [6.0, 5.0],
            [4.0, 5.0],
            [4.0, 2.0],
            [2.0, 2.0],
            [2.0, 5.0],
            [0.0, 5.0],
        ];
        let tris = triangulate(&p);
        assert_eq!(tris.len(), p.len() - 2);
        assert!((area_of(&p, &tris) - signed_area(&p)).abs() < 1e-12);
        let boundary_edges: usize = tris
            .iter()
            .map(|(_, e)| e.iter().filter(|b| **b).count())
            .sum();
        assert_eq!(boundary_edges, p.len());
    }

    #[test]
    fn degenerate_input_gives_no_triangles_and_does_not_hang() {
        assert!(triangulate(&[[1.0, 1.0], [1.0, 1.0], [1.0, 1.0]]).is_empty());
        // collinear points leave at most a triangle without area, which the rasteriser drops
        let line = [[0.0, 0.0], [1.0, 0.0], [2.0, 0.0], [3.0, 0.0]];
        assert_eq!(area_of(&line, &triangulate(&line)), 0.0);
        // a bow tie: not simple, must still terminate
        let _ = triangulate(&[[0.0, 0.0], [2.0, 2.0], [2.0, 0.0], [0.0, 2.0]]);
    }

    #[test]
    fn profiles_that_cannot_be_filled_are_told_from_those_that_can() {
        // simple, concave, either orientation
        let u = [
            [0.0, 0.0],
            [6.0, 0.0],
            [6.0, 5.0],
            [4.0, 5.0],
            [4.0, 2.0],
            [2.0, 2.0],
            [2.0, 5.0],
            [0.0, 5.0],
        ];
        assert!(fills_cleanly(&u));
        let mut clockwise = u;
        clockwise.reverse();
        assert!(fills_cleanly(&clockwise));
        // what a morph legitimately uses: repeated neighbours, a part collapsed to a line, a
        // profile squashed flat or to a point
        let repeated = [[5.0, 0.0], [5.0, 0.0], [5.0, 30.0], [0.0, 30.0]];
        assert!(fills_cleanly(&repeated));
        let stem_gone = [
            [0.0, 0.0],
            [4.0, 0.0],
            [4.0, 1.0],
            [2.0, 1.0],
            [2.0, 3.0],
            [2.0, 3.0],
            [2.0, 1.0],
            [0.0, 1.0],
        ];
        assert!(fills_cleanly(&stem_gone));
        let flat = [[0.0, 0.0], [1.0, 0.0], [2.0, 0.0], [3.0, 0.0]];
        assert!(fills_cleanly(&flat));
        let bent_line = [
            [0.0, 0.0],
            [4.0, 0.0],
            [4.0, 0.0],
            [0.0, 0.0],
            [0.0, 3.0],
            [0.0, 3.0],
        ];
        assert!(fills_cleanly(&bent_line));
        assert!(fills_cleanly(&[[1.0, 1.0], [1.0, 1.0], [1.0, 1.0]]));
        // a corner resting on another edge still fills
        let resting = [[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [2.0, 0.0], [0.0, 4.0]];
        assert!(fills_cleanly(&resting));

        // two parts pinched together at one point: the triangulation finds no ear at all
        let pinched = [
            [0.0, 0.0],
            [1.0, 1.0],
            [2.0, 0.0],
            [2.0, 2.0],
            [1.0, 1.0],
            [0.0, 2.0],
        ];
        assert!(triangulate(&pinched).is_empty());
        assert!(!fills_cleanly(&pinched));
        // the outline crosses itself exactly at one of its vertices: one lobe comes out clockwise
        let through_a_vertex = [[0.0, 0.0], [4.0, 4.0], [4.0, 0.0], [2.0, 2.0], [0.0, 6.0]];
        assert!(!fills_cleanly(&through_a_vertex));
        // the same, with lobes of equal area that cancel
        let cancelling = [[0.0, 0.0], [2.0, 2.0], [2.0, 0.0], [1.0, 1.0], [0.0, 2.0]];
        assert!(!fills_cleanly(&cancelling));
        // the outline goes round twice
        let twice = [
            [0.0, 0.0],
            [6.0, 0.0],
            [6.0, 4.0],
            [0.0, 4.0],
            [0.0, 0.0],
            [6.0, 0.0],
            [6.0, 4.0],
            [0.0, 4.0],
        ];
        assert!(!fills_cleanly(&twice));
        // a plain bow tie
        assert!(!fills_cleanly(&[
            [0.0, 0.0],
            [2.0, 2.0],
            [2.0, 0.0],
            [0.0, 2.0]
        ]));
    }

    /// A small deterministic generator (SplitMix64).
    fn next(state: &mut u64) -> f64 {
        *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = *state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }

    #[test]
    fn every_simple_polygon_fills_cleanly_at_any_scale_and_offset() {
        // None of these may be rejected, whatever its size, its place in the coordinate range,
        // its orientation or its number of vertices.
        let mut state = 0x5EED_F1A7_u64;
        for round in 0..3000 {
            let size = [1e-3, 0.1, 1.0, 10.0, 1e3, 1e5][(next(&mut state) * 6.0) as usize];
            let offset = [0.0, 1.0, 1e3, 9e5][(next(&mut state) * 4.0) as usize];
            let (cx, cy) = (
                offset * (next(&mut state) - 0.5),
                offset * (next(&mut state) - 0.5),
            );
            let mut p: Vec<[f64; 2]> = if round % 2 == 0 {
                // star-shaped around (cx, cy): simple by construction
                let n = 3 + (next(&mut state) * 60.0) as usize;
                let phase = next(&mut state) * core::f64::consts::TAU;
                (0..n)
                    .map(|i| {
                        let th = phase + core::f64::consts::TAU * i as f64 / n as f64;
                        let r = size * (0.3 + 0.7 * next(&mut state));
                        [cx + r * libm::cos(th), cy + r * libm::sin(th)]
                    })
                    .collect()
            } else {
                // a skyline on a grid: axis-aligned edges, collinear and repeated vertices
                let columns = 1 + (next(&mut state) * 40.0) as usize;
                let unit = size / 8.0;
                let mut p = vec![[cx, cy], [cx + columns as f64 * unit, cy]];
                for i in (0..columns).rev() {
                    let h = (1.0 + (next(&mut state) * 5.0).floor()) * unit;
                    p.push([cx + (i + 1) as f64 * unit, cy + h]);
                    p.push([cx + i as f64 * unit, cy + h]);
                }
                p
            };
            if next(&mut state) < 0.5 {
                p.reverse();
            }
            if next(&mut state) < 0.3 {
                let k = (next(&mut state) * p.len() as f64) as usize;
                p.insert(k, p[k]); // a repeated neighbour
            }
            assert!(fills_cleanly(&p), "round {round}: {p:?}");
            assert_eq!(crate::load::crossing_edges(&p), None, "round {round}");
        }
    }

    #[test]
    fn a_vertex_on_the_diagonal_of_an_ear_never_lets_that_ear_through() {
        // An L with square arms: the diagonal of its outer corner passes exactly through its inner
        // corner. Moved about, as a morph does, rounding puts that corner a hair to either side of
        // the diagonal; the triangulation must stay the L, not grow a triangle across the notch.
        let l = [
            [0.0, 0.0],
            [2.0, 0.0],
            [2.0, 1.0],
            [1.0, 1.0],
            [1.0, 2.0],
            [0.0, 2.0],
        ];
        for scale in [1.0, 10.0, 30.0, 100.0, 1000.0] {
            for k in 0..4000 {
                let t = k as f64 * 0.000_617 + 0.1;
                let (dx, dy) = (3.0 * t * scale, 1.7 * t * scale);
                let p: Vec<[f64; 2]> = l
                    .iter()
                    .map(|v| [v[0] * scale + dx, v[1] * scale + dy])
                    .collect();
                let tris = triangulate(&p);
                let drawn: f64 = tris
                    .iter()
                    .map(|(t, _)| (cross(p[t[0]], p[t[1]], p[t[2]]) / 2.0).abs())
                    .sum();
                let want = 3.0 * scale * scale;
                assert!(
                    (drawn - want).abs() <= 1e-9 * want,
                    "scale {scale}, moved by ({dx}, {dy}): triangles cover {drawn}, the L is {want}"
                );
                assert!(fills_cleanly(&p), "scale {scale}, moved by ({dx}, {dy})");
            }
        }
    }

    #[test]
    fn the_area_of_a_small_shape_far_from_the_origin_keeps_its_sign() {
        let near = [[0.0, 0.0], [1e-3, 0.0], [1e-3, 1e-3], [0.0, 1e-3]];
        let far: Vec<[f64; 2]> = near.iter().map(|v| [v[0] - 2e5, v[1] + 4e5]).collect();
        assert!((signed_area(&near) - 1e-6).abs() < 1e-12);
        assert!(
            (signed_area(&far) - 1e-6).abs() < 1e-9,
            "{:e}",
            signed_area(&far)
        );
        assert_eq!(signed_area(&[]), 0.0);
    }

    #[test]
    fn an_arrow_shorter_than_its_head_is_a_miniature_not_a_crash() {
        let a = Arrow {
            z: 0.0,
            from: [0.0, 0.0],
            to: [0.0, 10.0],
            width: 1.0,
            head_width: 3.0,
            head_length: 4.0,
            fill: [0.0; 3],
            grow: 0.01,
            layer: 0,
            outline: true,
            opacity: 1.0,
            look: Default::default(),
        };
        assert!(arrow(&a).is_some());
        assert!(arrow(&Arrow {
            grow: 0.0,
            ..a.clone()
        })
        .is_none());
        assert!(arrow(&Arrow {
            grow: f64::NAN,
            ..a.clone()
        })
        .is_none());
        assert!(arrow(&Arrow {
            to: [0.0, 0.0],
            ..a
        })
        .is_none());
    }
}
