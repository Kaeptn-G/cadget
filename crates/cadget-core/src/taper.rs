//! Scaling one Face of a Body: the Faces around it lean, so a prism becomes
//! a frustum, a cylinder a cone and the floor of a pocket a countersink.

use std::collections::HashSet;

use glam::{DVec2, DVec3};

use crate::import::snap;
use crate::mesh::{Face, FaceMesh, Ring, polygon_normal};
use crate::tolerance::MERGE_TOLERANCE;
use crate::triangulate::{
    point_in_polygon, point_segment_distance, project, ring_distance, segment_distance,
    signed_area2,
};

/// How far a corner may lie off the plane of its Face.
pub(crate) const FLAT: f64 = 0.1 * MERGE_TOLERANCE;

/// The centroid of a planar polygon. One that is on the 0.01 mm grid but for
/// rounding errors is put there, as for a circle drawn around a grid point.
pub fn centroid(outline: &[DVec3]) -> DVec3 {
    let origin = outline[0];
    let normal = polygon_normal(outline);
    let (mut sum, mut area) = (DVec3::ZERO, 0.0);
    for w in outline[1..].windows(2) {
        let (a, b) = (w[0] - origin, w[1] - origin);
        let double = a.cross(b).dot(normal);
        sum += (a + b) * double;
        area += double;
    }
    let c = origin + sum / (3.0 * area);
    let near = c.map(snap);
    if c.abs_diff_eq(near, 1e-9) { near } else { c }
}

impl FaceMesh {
    /// Scales the Face `face_idx` in its plane about `center` (which is moved
    /// onto that plane) by `factor`; the Faces around it follow. At 0 the
    /// Face shrinks to a tip and is gone.
    ///
    /// Fails, leaving the mesh as it was, if another Face would not stay flat
    /// or the Body would run into itself.
    pub fn scale_face(
        &mut self,
        face_idx: usize,
        center: DVec3,
        factor: f64,
    ) -> Result<(), String> {
        let face = &self.faces[face_idx];
        let normal = self.face_normal(face);
        let on_plane = self.vertices[face.outer[0] as usize];
        let center = center - normal * normal.dot(center - on_plane);
        let moved: HashSet<u32> = face.loops().flatten().copied().collect();
        let touched = |f: &Face| f.loops().flatten().any(|v| moved.contains(v));

        let mut new = self.clone();
        for &v in &moved {
            let p = &mut new.vertices[v as usize];
            *p = center + (*p - center) * factor;
        }
        // By id: a tip takes Faces away.
        let mut around: Vec<_> = self
            .faces
            .iter()
            .enumerate()
            .filter(|(i, f)| *i != face_idx && touched(f))
            .map(|(_, f)| (f.id, self.face_normal(f)))
            .collect();
        if factor == 0.0 {
            new.close_to_tip(face_idx, &moved)?;
            around.retain(|(id, _)| new.face_index(*id).is_some());
        }
        for (id, before) in &around {
            let f = &new.faces[new.face_index(*id).expect("retained")];
            new.check_shape(f, *before, FLAT)?;
        }
        let mut changed: Vec<usize> = around
            .iter()
            .filter_map(|(id, _)| new.face_index(*id))
            .collect();
        if factor != 0.0 {
            changed.push(face_idx);
            if new.has_short_edge(&changed) {
                return Err("an edge would get too short; use 0 for a tip".into());
            }
        }
        if new.runs_into_itself(&changed) {
            return Err("the body would run into itself".into());
        }
        if new.volume() <= 0.0 || new.check_manifold().is_err() {
            return Err("the body would collapse".into());
        }
        *self = new;
        Ok(())
    }

    /// Joins the corners `moved` of the Face `face_idx`, now all in one place,
    /// and drops that Face.
    fn close_to_tip(&mut self, face_idx: usize, moved: &HashSet<u32>) -> Result<(), String> {
        let face = self.faces.remove(face_idx);
        if !face.holes.is_empty() {
            return Err("a face with a hole cannot shrink to a tip".into());
        }
        let tip = face.outer[0];
        for f in &mut self.faces {
            for ring in std::iter::once(&mut f.outer).chain(&mut f.holes) {
                let joined = ring
                    .iter()
                    .map(|v| if moved.contains(v) { tip } else { *v });
                let mut joined: Vec<u32> = joined.collect();
                joined.dedup();
                while joined.len() > 1 && joined.first() == joined.last() {
                    joined.pop();
                }
                if joined.iter().filter(|v| **v == tip).count() > 1 {
                    return Err("the faces around it do not meet in one tip".into());
                }
                *ring = Ring::from_vec(joined);
            }
            // A shape drawn on this Face has vanished.
            f.holes.retain(|h| h.len() > 1);
        }
        self.compact();
        Ok(())
    }

    /// Whether `f` is a flat, simple polygon with its holes inside that still
    /// faces roughly where it did `before`. Its corners may lie `flat` off its plane.
    pub(crate) fn check_shape(&self, f: &Face, before: DVec3, flat: f64) -> Result<(), String> {
        let normal = self.face_normal(f);
        if f.outer.len() < 3 || normal.dot(before) < 1e-6 {
            return Err("a face beside it would collapse".into());
        }
        let on_plane = self.vertices[f.outer[0] as usize];
        let off = |v: &u32| normal.dot(self.vertices[*v as usize] - on_plane).abs();
        if f.loops().flatten().any(|v| off(v) > flat) {
            return Err("a face beside it would not stay flat".into());
        }
        let rings = self.flat_rings(f, normal);
        let crossing = || Err("the shape would cross the edge of the face it is on".into());
        if rings.iter().any(|r| !is_simple(r)) {
            return crossing();
        }
        for (i, hole) in rings.iter().enumerate().skip(1) {
            let inside_other = |o: &Vec<DVec2>| point_in_polygon(hole[0], o);
            if !inside_other(&rings[0])
                || rings[1..i].iter().any(inside_other)
                || rings[i + 1..].iter().any(inside_other)
                || rings[..i]
                    .iter()
                    .any(|o| ring_distance(hole, o) < MERGE_TOLERANCE && !share_point(hole, o))
            {
                return crossing();
            }
        }
        Ok(())
    }

    fn flat_rings(&self, f: &Face, normal: DVec3) -> Vec<Vec<DVec2>> {
        f.loops()
            .map(|l| project(&self.loop_points(l), normal))
            .collect()
    }

    pub(crate) fn has_short_edge(&self, faces: &[usize]) -> bool {
        let p = |v: u32| self.vertices[v as usize];
        faces.iter().flat_map(|&i| self.faces[i].loops()).any(|l| {
            (0..l.len()).any(|k| p(l[k]).distance(p(l[(k + 1) % l.len()])) < MERGE_TOLERANCE)
        })
    }

    /// Whether one of the Faces `changed` and any other Face cut through or
    /// touch each other. Flat Faces do only if an Edge of one meets the
    /// inside of the other. Faces in one plane are left out.
    pub(crate) fn runs_into_itself(&self, changed: &[usize]) -> bool {
        let is_changed: HashSet<usize> = changed.iter().copied().collect();
        let targets: Vec<Target> = self.faces.iter().map(|f| Target::new(self, f)).collect();
        let edges = |i: usize| {
            self.faces[i]
                .loops()
                .flat_map(|l| (0..l.len()).map(|k| (l[k], l[(k + 1) % l.len()])))
        };
        let hits = |(a, b): (u32, u32), t: &Target| {
            !t.corners.contains(&a)
                && !t.corners.contains(&b)
                && t.is_hit(self.vertices[a as usize], self.vertices[b as usize])
        };
        let (mut lo, mut hi) = (DVec3::INFINITY, DVec3::NEG_INFINITY);
        for &c in changed {
            lo = lo.min(targets[c].lo);
            hi = hi.max(targets[c].hi);
        }
        changed
            .iter()
            .any(|&c| edges(c).any(|e| targets.iter().any(|t| hits(e, t))))
            || (0..self.faces.len())
                .filter(|i| !is_changed.contains(i) && targets[*i].overlaps(lo, hi))
                .any(|i| edges(i).any(|e| changed.iter().any(|&c| hits(e, &targets[c]))))
    }
}

/// A Face that Edges may run into.
struct Target {
    corners: HashSet<u32>,
    normal: DVec3,
    on_plane: DVec3,
    rings: Vec<Vec<DVec2>>,
    lo: DVec3,
    hi: DVec3,
}

impl Target {
    fn new(mesh: &FaceMesh, f: &Face) -> Self {
        let normal = mesh.face_normal(f);
        let points = mesh.face_points(f);
        let min = points.iter().fold(DVec3::INFINITY, |m, p| m.min(*p));
        let max = points.iter().fold(DVec3::NEG_INFINITY, |m, p| m.max(*p));
        Target {
            corners: f.loops().flatten().copied().collect(),
            normal,
            on_plane: points[0],
            rings: mesh.flat_rings(f, normal),
            lo: min - DVec3::splat(MERGE_TOLERANCE),
            hi: max + DVec3::splat(MERGE_TOLERANCE),
        }
    }

    fn overlaps(&self, lo: DVec3, hi: DVec3) -> bool {
        self.lo.cmple(hi).all() && self.hi.cmpge(lo).all()
    }

    /// Whether the Edge `a`–`b` meets this Face.
    fn is_hit(&self, a: DVec3, b: DVec3) -> bool {
        if !self.overlaps(a.min(b), a.max(b)) {
            return false;
        }
        let height = |p: DVec3| {
            let h = self.normal.dot(p - self.on_plane);
            if h.abs() < MERGE_TOLERANCE { 0.0 } else { h }
        };
        let (ha, hb) = (height(a), height(b));
        if ha * hb > 0.0 || (ha == 0.0 && hb == 0.0) {
            return false;
        }
        let p = project(&[a + (b - a) * (ha / (ha - hb))], self.normal)[0];
        let on_edge = self.rings.iter().any(|r| {
            (0..r.len())
                .any(|i| point_segment_distance(p, r[i], r[(i + 1) % r.len()]) < MERGE_TOLERANCE)
        });
        on_edge
            || (point_in_polygon(p, &self.rings[0])
                && !self.rings[1..].iter().any(|h| point_in_polygon(p, h)))
    }
}

fn share_point(p: &[DVec2], q: &[DVec2]) -> bool {
    p.iter().any(|a| q.contains(a))
}

/// Whether no two edges of the closed polygon `ring` meet, but for
/// neighbours in their common corner.
fn is_simple(ring: &[DVec2]) -> bool {
    let n = ring.len();
    signed_area2(ring).abs() > MERGE_TOLERANCE * MERGE_TOLERANCE
        && (0..n).all(|i| {
            (i + 2..n).filter(|j| (j + 1) % n != i).all(|j| {
                let (a, b) = (ring[i], ring[(i + 1) % n]);
                let (c, d) = (ring[j], ring[(j + 1) % n]);
                a == c
                    || a == d
                    || b == c
                    || b == d
                    || segment_distance(a, b, c, d) > 0.1 * MERGE_TOLERANCE
            })
        })
}
