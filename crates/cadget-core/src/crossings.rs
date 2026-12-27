//! Where a surface passes through itself: two triangles that cross, or that
//! cover each other facing the same way.
//!
//! What only touches is no crossing: parts side by side, a part that fills a
//! cavity, and whatever reaches less than [`SHALLOW`] past a surface, which
//! rounded coordinates can cause. Triangles crossing in their middle are found
//! pair by pair. Where surfaces cross exactly along an Edge no such pair
//! exists; there the triangles around the Edge tell whether one surface goes
//! from one side of the other to the other side.

use std::collections::HashMap;

use glam::{DVec2, DVec3};
use rayon::prelude::*;

use crate::boolean::trace_loops;
use crate::cache::{Bvh, NO_PATCH};
use crate::edges::TriEdges;
use crate::import::TriMesh;
use crate::mesh::{FaceMesh, Triangle};
use crate::repair::simple;
use crate::scene::EntityId;
use crate::triangulate::{plane_basis, signed_area2};

/// Surfaces that pass through each other by less only touch. Ten times the
/// merge tolerance, and far below what a printer can make.
const SHALLOW: f64 = 1e-4;

/// The same for large meshes, by their size: files hold rounded numbers, which
/// are off by more the farther out they are.
const SHALLOW_PER_SIZE: f64 = 5e-7;

/// With more pairs per triangle than this whose bounds meet, it pays to look
/// for patches first; most meshes have about seven.
const MANY_PAIRS: usize = 30;

/// Two triangles that pass through each other, and a line where they do.
/// Several lines can belong to one pair.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Crossing {
    pub tris: [u32; 2],
    pub line: [DVec3; 2],
}

/// Edge `edge` of the triangle `tri` lies on the triangle `on`, along `line`.
struct Contact {
    tri: u32,
    edge: usize,
    on: u32,
    line: [DVec3; 2],
}

#[derive(Default)]
struct Found {
    crossings: Vec<Crossing>,
    contacts: Vec<Contact>,
}

/// Where the surface the triangles form passes through itself. `bvh` is over
/// the same triangles; those of one Face are taken to be flat.
pub(crate) fn crossings(vertices: &[DVec3], tris: &[Triangle], bvh: &Bvh) -> Vec<Crossing> {
    let Some((lo, hi)) = bvh.bounds() else {
        return Vec::new();
    };
    let size = lo.abs().max(hi.abs()).max_element();
    let mut check = Check {
        vertices,
        tris,
        normals: Vec::new(),
        slack: SHALLOW.max(size * SHALLOW_PER_SIZE),
    };
    check.normals = (0..tris.len())
        .into_par_iter()
        .map(|t| {
            let [a, b, c] = check.corners(t);
            (b - a).cross(c - a).normalize_or_zero()
        })
        .collect();
    let search = |patches: Option<&[u32]>, limit: usize| {
        bvh.near_pairs(
            vertices,
            tris,
            check.slack,
            (patches, limit),
            |a, b, out: &mut Found| check.pair(a, b, out),
            |all, mut some| {
                all.crossings.append(&mut some.crossings);
                all.contacts.append(&mut some.contacts);
            },
        )
    };
    let found = search(None, tris.len() * MANY_PAIRS + 100_000)
        .or_else(|| search(Some(&check.patches()), usize::MAX))
        .unwrap_or_default();
    let mut out = found.crossings;
    if !found.contacts.is_empty() {
        let index: Vec<[u32; 3]> = tris.iter().map(|t| t.v).collect();
        let edges = TriEdges::new(&index);
        let through = found.contacts.iter().filter(|c| check.goes_on(c, &edges));
        out.extend(through.map(|c| Crossing {
            tris: [c.tri, c.on],
            line: c.line,
        }));
    }
    out
}

impl TriMesh {
    /// See [`crossings`].
    pub(crate) fn crossings(&self) -> Vec<Crossing> {
        let tris: Vec<Triangle> = (self.triangles.iter().enumerate())
            .map(|(i, &v)| Triangle {
                face: EntityId(i as u64),
                v,
            })
            .collect();
        crossings(&self.vertices, &tris, &Bvh::build(&self.vertices, &tris))
    }
}

impl FaceMesh {
    /// Whether the surface passes through itself.
    pub(crate) fn passes_through_itself(&self) -> bool {
        let tris = self.triangles();
        let bvh = Bvh::build(&self.vertices, &tris);
        !crossings(&self.vertices, &tris, &bvh).is_empty()
    }
}

struct Check<'a> {
    vertices: &'a [DVec3],
    tris: &'a [Triangle],
    normals: Vec<DVec3>,
    /// What lies closer to a surface than this lies on it.
    slack: f64,
}

impl Check<'_> {
    fn corners(&self, t: usize) -> [DVec3; 3] {
        self.tris[t].v.map(|i| self.vertices[i as usize])
    }

    /// Patches of neighbouring triangles that cannot cross each other: seen
    /// from one direction all of them face the viewer, and the outline of the
    /// patch does not cross itself. Discs of many triangles that meet in one
    /// point are such patches; testing all pairs of those would take minutes.
    fn patches(&self) -> Vec<u32> {
        let index: Vec<[u32; 3]> = self.tris.iter().map(|t| t.v).collect();
        let edges = TriEdges::new(&index);
        let mut patch = vec![NO_PATCH; self.tris.len()];
        let mut seen = vec![false; self.tris.len()];
        for start in 0..self.tris.len() {
            let normal = self.normals[start];
            if seen[start] || normal == DVec3::ZERO {
                continue;
            }
            seen[start] = true;
            let mut all = vec![start];
            let mut next = 0;
            while let Some(&t) = all.get(next) {
                next += 1;
                for o in edges.of(t).filter_map(|(_, users)| users.other(t)) {
                    if !seen[o] && self.normals[o].dot(normal) > 0.2 {
                        seen[o] = true;
                        all.push(o);
                    }
                }
            }
            if all.len() > 8 && self.covers_once(&all, normal) {
                all.iter().for_each(|&t| patch[t] = start as u32);
            }
        }
        patch
    }

    /// Whether connected triangles that all face `normal` cover nothing twice
    /// seen from there: they have one outline, perhaps with holes, and no two
    /// of its Edges cross.
    fn covers_once(&self, tris: &[usize], normal: DVec3) -> bool {
        let mut outline: HashMap<(u32, u32), i32> = HashMap::new();
        for &t in tris {
            let v = self.tris[t].v;
            for k in 0..3 {
                let (a, b) = (v[k], v[(k + 1) % 3]);
                if outline.remove(&(b, a)).is_none() {
                    *outline.entry((a, b)).or_default() += 1;
                }
            }
        }
        let (u, v) = plane_basis(normal);
        let p2 = |i: u32| {
            let p = self.vertices[i as usize];
            DVec2::new(p.dot(u), p.dot(v))
        };
        if outline.values().any(|n| *n != 1) {
            return false;
        }
        let Ok(loops) = trace_loops(&outline, &p2) else {
            return false;
        };
        let area = |l: &Vec<u32>| signed_area2(&l.iter().map(|&i| p2(i)).collect::<Vec<_>>());
        let (outer, holes): (Vec<_>, Vec<_>) = loops.into_iter().partition(|l| area(l) > 0.0);
        let points =
            |l: &Vec<u32>| -> Vec<DVec3> { l.iter().map(|&i| self.vertices[i as usize]).collect() };
        let holes: Vec<Vec<DVec3>> = holes.iter().map(points).collect();
        matches!(&outer[..], [one] if simple(&points(one), &holes, normal))
    }

    /// Tests two triangles whose bounds meet.
    fn pair(&self, a: u32, b: u32, out: &mut Found) {
        let (ta, tb) = (&self.tris[a as usize], &self.tris[b as usize]);
        if ta.face == tb.face {
            return;
        }
        let shared = ta.v.iter().filter(|i| tb.v.contains(i)).count();
        let (na, nb) = (self.normals[a as usize], self.normals[b as usize]);
        if shared > 1 || na == DVec3::ZERO || nb == DVec3::ZERO {
            return;
        }
        let s = self.slack;
        let (pa, pb) = (self.corners(a as usize), self.corners(b as usize));
        // How far the corners of each are off the plane of the other.
        let da = pa.map(|p| (p - pb[0]).dot(nb));
        let above = |d: &[f64; 3]| d.iter().any(|d| *d > s);
        let below = |d: &[f64; 3]| d.iter().any(|d| *d < -s);
        let clear = |d: &[f64; 3]| d.iter().all(|d| *d > s) || d.iter().all(|d| *d < -s);
        if clear(&da) {
            return;
        }
        let db = pb.map(|p| (p - pa[0]).dot(na));
        if clear(&db) {
            return;
        }
        let (through_b, through_a) = (above(&da) && below(&da), above(&db) && below(&db));
        if through_a && through_b {
            if let Some(line) = self.cross([pa, pb], [na, nb], [da, db]) {
                let tris = [a, b];
                out.crossings.push(Crossing { tris, line });
            }
            return;
        }
        let flat = |d: &[f64; 3]| !above(d) && !below(d);
        if flat(&da) || flat(&db) {
            // Parts that touch face each other there.
            if na.dot(nb) > 0.9 {
                let lines = self.cover(pa, pb, nb);
                let tris = [a, b];
                (out.crossings).extend(lines.into_iter().map(|line| Crossing { tris, line }));
            }
            return;
        }
        if shared > 0 {
            return;
        }
        for (tri, p, d, on, q, n) in [(a, pa, da, b, pb, nb), (b, pb, db, a, pa, na)] {
            for edge in 0..3 {
                let next = (edge + 1) % 3;
                if d[edge].abs() <= s
                    && d[next].abs() <= s
                    && let Some(line) = self.along(p[edge], p[next], q, n)
                {
                    out.contacts.push(Contact {
                        tri,
                        edge,
                        on,
                        line,
                    });
                }
            }
        }
    }

    /// The line in which two triangles cross, if both reach past the other
    /// there. `d` is how far the corners of each are off the other's plane.
    fn cross(&self, p: [[DVec3; 3]; 2], n: [DVec3; 2], d: [[f64; 3]; 2]) -> Option<[DVec3; 2]> {
        let across = n[0].cross(n[1]);
        let sin = across.length();
        let dir = across.try_normalize()?;
        // Where the plane of the other passes through a triangle, along `dir`.
        let span = |p: [DVec3; 3], d: [f64; 3]| {
            let mut ends = (0..3).filter_map(|i| {
                let j = (i + 1) % 3;
                let passes = (d[i] < 0.0) != (d[j] < 0.0);
                passes.then(|| p[i] + (p[j] - p[i]) * (d[i] / (d[i] - d[j])))
            });
            let (x, y) = (ends.next()?, ends.next()?);
            Some(if x.dot(dir) < y.dot(dir) {
                [x, y]
            } else {
                [y, x]
            })
        };
        let (x, y) = (span(p[0], d[0])?, span(p[1], d[1])?);
        let later = |a: DVec3, b: DVec3| if a.dot(dir) > b.dot(dir) { a } else { b };
        let sooner = |a: DVec3, b: DVec3| if a.dot(dir) < b.dot(dir) { a } else { b };
        let line = [later(x[0], y[0]), sooner(x[1], y[1])];
        if (line[1] - line[0]).dot(dir) <= self.slack {
            return None;
        }
        // Normals of slivers are not reliable, so the distances from the
        // planes do not tell yet how far the triangles reach past each other.
        let middle = (line[0] + line[1]) / 2.0;
        let deep = (0..2).all(|k| {
            let side = n[k].cross(dir);
            [side, -side]
                .iter()
                .all(|&to| reach(p[k], n[k], middle, to) * sin > self.slack)
        });
        deep.then_some(line)
    }

    /// The outline of what two triangles in one plane both cover, if that is
    /// more than a strip as wide as rounding makes.
    fn cover(&self, a: [DVec3; 3], b: [DVec3; 3], normal: DVec3) -> Vec<[DVec3; 2]> {
        let (u, v) = plane_basis(normal);
        let flat = |p: DVec3| DVec2::new((p - b[0]).dot(u), (p - b[0]).dot(v));
        let mut area = a.map(flat).to_vec();
        let b2 = b.map(flat);
        for k in 0..3 {
            let (from, along) = (b2[k], b2[(k + 1) % 3] - b2[k]);
            let side = |p: DVec2| along.perp_dot(p - from);
            let mut rest = Vec::with_capacity(area.len() + 1);
            for (i, &p) in area.iter().enumerate() {
                let q = area[(i + 1) % area.len()];
                let (x, y) = (side(p), side(q));
                if x >= 0.0 {
                    rest.push(p);
                }
                if (x > 0.0 && y < 0.0) || (x < 0.0 && y > 0.0) {
                    rest.push(p + (q - p) * (x / (x - y)));
                }
            }
            area = rest;
            if area.len() < 3 {
                return Vec::new();
            }
        }
        let n = area.len();
        let around: f64 = (0..n).map(|i| area[i].distance(area[(i + 1) % n])).sum();
        // At a corner both share, what is left is a point, and its area only
        // the rounding of the calculation.
        if around <= 4.0 * self.slack || signed_area2(&area).abs() <= self.slack * around {
            return Vec::new();
        }
        let back = |p: DVec2| b[0] + u * p.x + v * p.y;
        (0..n)
            .map(|i| [back(area[i]), back(area[(i + 1) % n])])
            .collect()
    }

    /// The part of the line from `p` to `q` that lies on the triangle `t`,
    /// if it is long enough to tell where it goes.
    fn along(&self, p: DVec3, q: DVec3, t: [DVec3; 3], normal: DVec3) -> Option<[DVec3; 2]> {
        let (mut from, mut to) = (0.0f64, 1.0f64);
        for k in 0..3 {
            let inward = normal.cross(t[(k + 1) % 3] - t[k]).normalize_or_zero();
            let (x, y) = ((p - t[k]).dot(inward), (q - t[k]).dot(inward));
            let (x, y) = (x + self.slack, y + self.slack);
            match (x < 0.0, y < 0.0) {
                (true, true) => return None,
                (true, false) => from = from.max(x / (x - y)),
                (false, true) => to = to.min(x / (x - y)),
                (false, false) => {}
            }
        }
        let long = (to - from) * p.distance(q) > 20.0 * self.slack;
        long.then(|| [p + (q - p) * from, p + (q - p) * to])
    }

    /// Whether the surface at a contact goes on on the other side of the one
    /// it lies on.
    fn goes_on(&self, c: &Contact, edges: &TriEdges) -> bool {
        let (tri, on) = (c.tri as usize, c.on as usize);
        let [from, to] = c.line;
        let Some(dir) = (to - from).try_normalize() else {
            return false;
        };
        // Which way the triangles at Edge `k` of `t` go from it.
        let both = |t: usize, k: usize| {
            let (ends, users) = edges.of(t).nth(k)?;
            let other = users.other(t)?;
            let far = |t: usize| {
                let v = self.tris[t].v;
                let far = v.into_iter().find(|&i| i != ends.0 && i != ends.1)?;
                Some((self.vertices[far as usize] - from).reject_from_normalized(dir))
            };
            Some([far(t)?, far(other)?])
        };
        let Some(ours) = both(tri, c.edge) else {
            return false;
        };
        let corners = self.corners(on);
        let normal = self.normals[on];
        // How far inside each Edge of `on` a point lies.
        let inside = |p: DVec3, k: usize| {
            let along = corners[(k + 1) % 3] - corners[k];
            (p - corners[k]).dot(normal.cross(along).normalize_or_zero())
        };
        let near = |p: DVec3, k: usize| inside(p, k) <= 2.0 * self.slack;
        let theirs = if let Some(k) = (0..3).find(|&k| near(from, k) && near(to, k)) {
            both(on, k)
        } else if (0..3).all(|k| !near((from + to) / 2.0, k)) {
            let side = normal.cross(dir);
            Some([side, -side])
        } else {
            None
        };
        theirs.is_some_and(|theirs| self.interleave(dir, ours, theirs))
    }

    /// Whether, going around `dir`, the directions `a` and `b` take turns.
    /// Those that are the same as far as coordinates tell do not.
    fn interleave(&self, dir: DVec3, a: [DVec3; 2], b: [DVec3; 2]) -> bool {
        use std::f64::consts::TAU;
        let short = |d: &DVec3| d.length() < 20.0 * self.slack;
        if a.iter().chain(&b).any(short) {
            return false;
        }
        let u = a[0].normalize();
        let v = dir.cross(u);
        let angle = |d: DVec3| d.dot(v).atan2(d.dot(u)).rem_euclid(TAU);
        let off = |d: DVec3| 2.0 * self.slack / d.length();
        let end = angle(a[1]);
        let apart = |x: DVec3, y: DVec3| {
            let d = (angle(x) - angle(y)).rem_euclid(TAU);
            d.min(TAU - d) > off(x) + off(y)
        };
        a.iter().all(|&x| b.iter().all(|&y| apart(x, y)))
            && (angle(b[0]) < end) != (angle(b[1]) < end)
    }
}

/// How far one can go from `p` in the triangle `t` towards `to`.
fn reach(t: [DVec3; 3], normal: DVec3, p: DVec3, to: DVec3) -> f64 {
    let ways = (0..3).filter_map(|k| {
        let inward = normal.cross(t[(k + 1) % 3] - t[k]);
        let speed = inward.dot(to);
        (speed < 0.0).then(|| inward.dot(p - t[k]).max(0.0) / -speed)
    });
    ways.fold(f64::INFINITY, f64::min)
}
