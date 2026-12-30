//! Polygon-face mesh: the geometry of an Editable Body.

use std::collections::HashMap;

use glam::DVec3;
use serde::{Deserialize, Serialize};
use smallvec::SmallVec;

use crate::boolean::{BooleanOp, boolean};
use crate::color::Color;
use crate::edges;
use crate::scene::EntityId;
use crate::tolerance::is_negligible;
use crate::triangulate::triangulate_with_holes;

/// Vertex indices around a loop. Triangles and quads, most Faces of a large
/// mesh, are kept inline: no allocation, so such meshes copy fast.
pub type Ring = SmallVec<[u32; 4]>;

/// A planar polygon of a Body, possibly with holes. `outer` lists vertex
/// indices counter-clockwise seen from outside the Body, each hole clockwise.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Face {
    pub id: EntityId,
    pub outer: Ring,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<Ring>,
    /// `None` for that of the Body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
}

impl Face {
    pub fn new(id: EntityId, outer: impl Into<Ring>) -> Self {
        Face {
            id,
            outer: outer.into(),
            holes: Vec::new(),
            color: None,
        }
    }

    pub fn with_color(self, color: Option<Color>) -> Self {
        Face { color, ..self }
    }

    /// The outer ring followed by every hole.
    pub fn loops(&self) -> impl Iterator<Item = &Ring> {
        std::iter::once(&self.outer).chain(&self.holes)
    }
}

/// Where a mesh is not Manifold.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ManifoldReport {
    /// Edges bordering only one Face (holes).
    pub open_edges: usize,
    /// Edges shared by more than two Faces.
    pub overshared_edges: usize,
    /// Edges whose two Faces run them the same way (a Face turned inside out).
    pub flipped_edges: usize,
    pub degenerate_faces: usize,
    /// Places where the surface passes through itself. Known only to
    /// [`Cached::report`](crate::cache::Cached::report), which looks at more
    /// than the Edges.
    pub crossings: usize,
}

/// What [`FaceMesh::edge_analysis`] finds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EdgeAnalysis {
    pub report: ManifoldReport,
    /// Edges between Faces meeting at more than the given angle.
    pub sharp: Vec<[u32; 2]>,
    /// Edges where the mesh is not Manifold.
    pub problems: Vec<[u32; 2]>,
}

impl ManifoldReport {
    /// Whether nothing was found.
    pub fn is_manifold(&self) -> bool {
        *self == ManifoldReport::default()
    }

    /// "4 open edges, 1 face turned inside out", or `None` if Manifold.
    pub fn describe(&self) -> Option<String> {
        let parts: Vec<String> = [
            (self.open_edges, "open edge", "open edges"),
            (
                self.overshared_edges,
                "edge shared by more than two faces",
                "edges shared by more than two faces",
            ),
            (
                self.flipped_edges,
                "edge between faces facing opposite ways",
                "edges between faces facing opposite ways",
            ),
            (self.degenerate_faces, "degenerate face", "degenerate faces"),
            (
                self.crossings,
                "place where the surface passes through itself",
                "places where the surface passes through itself",
            ),
        ]
        .into_iter()
        .filter(|(n, ..)| *n > 0)
        .map(|(n, one, many)| match n {
            1 => format!("1 {one}"),
            _ => format!("{n} {many}"),
        })
        .collect();
        (!parts.is_empty()).then(|| parts.join(", "))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FaceMesh {
    pub vertices: Vec<DVec3>,
    pub faces: Vec<Face>,
}

/// A render/export triangle, tagged with the Face it belongs to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Triangle {
    pub face: EntityId,
    pub v: [u32; 3],
}

/// Newell's method: robust normal of a (possibly slightly non-planar) polygon.
pub fn polygon_normal(pts: &[DVec3]) -> DVec3 {
    newell(pts.len(), |i| pts[i])
}

/// Newell's normal of the polygon whose `n` corners `at` gives.
fn newell(n: usize, at: impl Fn(usize) -> DVec3) -> DVec3 {
    let mut sum = DVec3::ZERO;
    for i in 0..n {
        let (a, b) = (at(i), at((i + 1) % n));
        sum += DVec3::new(
            (a.y - b.y) * (a.z + b.z),
            (a.z - b.z) * (a.x + b.x),
            (a.x - b.x) * (a.y + b.y),
        );
    }
    sum.normalize_or_zero()
}

/// The bounds of each connected run of `lines`, the one with the most lines
/// first. Lines that end within two thousandths of a millimetre of each other
/// can count as connected: where surfaces cross, the ends are calculated.
pub(crate) fn places_of(lines: impl Iterator<Item = [DVec3; 2]> + Clone) -> Vec<[DVec3; 2]> {
    const CELL: f64 = 2e-3;
    const NEAR: f64 = 2e-4;
    let mut ends: Vec<DVec3> = lines.clone().flatten().collect();
    let order = |a: &DVec3, b: &DVec3| {
        (a.x.total_cmp(&b.x))
            .then(a.y.total_cmp(&b.y))
            .then(a.z.total_cmp(&b.z))
    };
    ends.sort_unstable_by(order);
    ends.dedup();
    let at = |p: DVec3| ends.binary_search_by(|q| order(q, &p)).unwrap_or(0);
    let mut parent: Vec<usize> = (0..ends.len()).collect();
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    fn join(parent: &mut [usize], a: usize, b: usize) {
        let (a, b) = (root(parent, a), root(parent, b));
        parent[a.max(b)] = a.min(b);
    }
    // Every end is in each cell it is near to, mostly a single one.
    let mut cells: HashMap<[i64; 3], usize> = HashMap::with_capacity(ends.len());
    for (i, p) in ends.iter().enumerate() {
        let cell = |by: f64| ((*p + by) / CELL).floor().to_array().map(|c| c as i64);
        let (lo, hi) = (cell(-NEAR), cell(NEAR));
        for x in lo[0]..=hi[0] {
            for y in lo[1]..=hi[1] {
                for z in lo[2]..=hi[2] {
                    let first = *cells.entry([x, y, z]).or_insert(i);
                    join(&mut parent, first, i);
                }
            }
        }
    }
    for [a, b] in lines.clone() {
        join(&mut parent, at(a), at(b));
    }
    let mut places: Vec<(usize, usize, [DVec3; 2])> = Vec::new();
    let mut place = vec![usize::MAX; ends.len()];
    for [a, b] in lines {
        let r = root(&mut parent, at(a));
        if place[r] == usize::MAX {
            place[r] = places.len();
            places.push((0, r, [DVec3::INFINITY, DVec3::NEG_INFINITY]));
        }
        let (count, _, [lo, hi]) = &mut places[place[r]];
        *count += 1;
        *lo = lo.min(a).min(b);
        *hi = hi.max(a).max(b);
    }
    places.sort_by_key(|(count, r, _)| (std::cmp::Reverse(*count), *r));
    places.into_iter().map(|(.., bounds)| bounds).collect()
}

/// How far a push/pull cutter reaches past the Faces it would otherwise only touch.
const OVERSHOOT: f64 = 100.0 * crate::tolerance::MERGE_TOLERANCE;

impl FaceMesh {
    /// A sphere of flat Faces: `segments` around the equator and
    /// `bands` from pole to pole, triangles at the poles and planar quads
    /// between. Every vertex lies on the sphere, the poles exactly above and
    /// below `center`. Faces face outward.
    pub fn sphere(
        center: DVec3,
        radius: f64,
        segments: u32,
        bands: u32,
        mut next_id: impl FnMut() -> EntityId,
    ) -> FaceMesh {
        let (n, b) = (segments, bands);
        let mut vertices = vec![center + DVec3::Z * radius];
        for k in 1..b {
            let (s, c) = (std::f64::consts::PI * k as f64 / b as f64).sin_cos();
            for j in 0..n {
                let (sj, cj) = (std::f64::consts::TAU * j as f64 / n as f64).sin_cos();
                vertices.push(center + DVec3::new(s * cj, s * sj, c) * radius);
            }
        }
        let south = vertices.len() as u32;
        vertices.push(center - DVec3::Z * radius);
        // Vertex j of latitude ring k (1..b).
        let at = |k: u32, j: u32| 1 + (k - 1) * n + j % n;
        let mut faces = Vec::with_capacity((n * b) as usize);
        for j in 0..n {
            faces.push(Face::new(next_id(), vec![0, at(1, j), at(1, j + 1)]));
        }
        for k in 1..b - 1 {
            for j in 0..n {
                let ring = vec![at(k, j), at(k + 1, j), at(k + 1, j + 1), at(k, j + 1)];
                faces.push(Face::new(next_id(), ring));
            }
        }
        for j in 0..n {
            faces.push(Face::new(
                next_id(),
                vec![south, at(b - 1, j + 1), at(b - 1, j)],
            ));
        }
        FaceMesh { vertices, faces }
    }

    /// Builds the closed prism swept by `outline` (CCW around `normal`) along `normal * distance`.
    /// Face ids: base, cap, then one side per outline edge.
    pub fn prism(
        outline: &[DVec3],
        normal: DVec3,
        distance: f64,
        next_id: impl FnMut() -> EntityId,
    ) -> FaceMesh {
        Self::prism_with_holes(outline, &[], normal, distance, next_id)
    }

    /// Like [`prism`](Self::prism), for a profile with clockwise `holes`.
    /// Face ids: base, cap, then the sides of the outer ring and of each hole.
    pub fn prism_with_holes(
        outer: &[DVec3],
        holes: &[Vec<DVec3>],
        normal: DVec3,
        distance: f64,
        mut next_id: impl FnMut() -> EntityId,
    ) -> FaceMesh {
        let offset = normal * distance;
        let mut vertices = Vec::new();
        // (start index of the bottom ring, ring length) per loop; top ring follows the bottom one.
        let mut rings = Vec::new();
        for ring in std::iter::once(outer).chain(holes.iter().map(Vec::as_slice)) {
            let start = vertices.len() as u32;
            vertices.extend_from_slice(ring);
            vertices.extend(ring.iter().map(|p| *p + offset));
            rings.push((start, ring.len() as u32));
        }
        let bottom = |&(s, n): &(u32, u32)| (s..s + n).collect::<Vec<u32>>();
        let top = |&(s, n): &(u32, u32)| (s + n..s + 2 * n).collect::<Vec<u32>>();
        let up = distance > 0.0;
        let orient = |mut l: Vec<u32>, flip: bool| {
            if flip {
                l.reverse();
            }
            l
        };
        // Base keeps the profile; it faces against the sweep direction.
        let base = Face {
            id: next_id(),
            outer: orient(bottom(&rings[0]), up).into(),
            holes: rings[1..]
                .iter()
                .map(|r| orient(bottom(r), up).into())
                .collect(),
            color: None,
        };
        let cap = Face {
            id: next_id(),
            outer: orient(top(&rings[0]), !up).into(),
            holes: rings[1..]
                .iter()
                .map(|r| orient(top(r), !up).into())
                .collect(),
            color: None,
        };
        let mut faces = vec![base, cap];
        for &(s, n) in &rings {
            for i in 0..n {
                let j = (i + 1) % n;
                let (bi, bj, ti, tj) = (s + i, s + j, s + n + i, s + n + j);
                let quad = if up {
                    vec![bi, bj, tj, ti]
                } else {
                    vec![bj, bi, ti, tj]
                };
                faces.push(Face::new(next_id(), quad));
            }
        }
        FaceMesh { vertices, faces }
    }

    /// Whether a Face has a color of its own.
    pub fn has_face_colors(&self) -> bool {
        self.faces.iter().any(|f| f.color.is_some())
    }

    pub(crate) fn set_face_colors(&mut self, color: Option<Color>) {
        self.faces.iter_mut().for_each(|f| f.color = color);
    }

    pub fn face_index(&self, id: EntityId) -> Option<usize> {
        self.faces.iter().position(|f| f.id == id)
    }

    pub fn loop_points(&self, ring: &[u32]) -> Vec<DVec3> {
        ring.iter().map(|&i| self.vertices[i as usize]).collect()
    }

    /// Points of the outer ring.
    pub fn face_points(&self, face: &Face) -> Vec<DVec3> {
        self.loop_points(&face.outer)
    }

    pub fn face_normal(&self, face: &Face) -> DVec3 {
        let ring = &face.outer;
        newell(ring.len(), |i| self.vertices[ring[i] as usize])
    }

    pub fn face_triangles(&self, f: &Face) -> Vec<Triangle> {
        if f.outer.len() == 3 && f.holes.is_empty() {
            return vec![Triangle {
                face: f.id,
                v: [f.outer[0], f.outer[1], f.outer[2]],
            }];
        }
        let outer = self.face_points(f);
        let holes: Vec<Vec<DVec3>> = f.holes.iter().map(|h| self.loop_points(h)).collect();
        let index: Vec<u32> = f.loops().flatten().copied().collect();
        triangulate_with_holes(&outer, &holes, polygon_normal(&outer))
            .into_iter()
            .map(|t| Triangle {
                face: f.id,
                v: t.map(|k| index[k]),
            })
            .collect()
    }

    pub fn triangles(&self) -> Vec<Triangle> {
        let mut out = Vec::with_capacity(self.faces.len());
        for f in &self.faces {
            match f.outer.as_slice() {
                // Most Faces of a Mesh Body: no allocation, no triangulation.
                &[a, b, c] if f.holes.is_empty() => out.push(Triangle {
                    face: f.id,
                    v: [a, b, c],
                }),
                _ => out.extend(self.face_triangles(f)),
            }
        }
        out
    }

    /// Every directed Edge of every loop: Edge key, Face index, and whether
    /// it runs from the lower vertex index to the higher.
    fn directed_edges(&self) -> Vec<(u64, (u32, bool))> {
        let mut out = Vec::with_capacity(self.faces.len() * 3);
        for (fi, f) in self.faces.iter().enumerate() {
            for ring in f.loops() {
                for k in 0..ring.len() {
                    let (a, b) = (ring[k], ring[(k + 1) % ring.len()]);
                    out.push((edges::key(a, b), (fi as u32, a < b)));
                }
            }
        }
        out
    }

    /// Signed volume in mm³ (positive for a correctly oriented closed Body).
    pub fn volume(&self) -> f64 {
        self.triangles()
            .iter()
            .map(|t| {
                let [a, b, c] = t.v.map(|i| self.vertices[i as usize]);
                a.dot(b.cross(c)) / 6.0
            })
            .sum()
    }

    /// Axis-aligned bounds of the used vertices.
    pub fn bounds(&self) -> (DVec3, DVec3) {
        let (mut lo, mut hi) = (DVec3::INFINITY, DVec3::NEG_INFINITY);
        for f in &self.faces {
            for &i in f.loops().flatten() {
                lo = lo.min(self.vertices[i as usize]);
                hi = hi.max(self.vertices[i as usize]);
            }
        }
        (lo, hi)
    }

    /// Checks that every edge borders exactly two Faces with opposite
    /// direction, and no Face is degenerate. Whether the surface passes
    /// through itself is not looked at.
    pub fn check_manifold(&self) -> Result<(), String> {
        if let Some(f) = self
            .faces
            .iter()
            .find(|f| f.outer.len() < 3 || self.face_normal(f) == DVec3::ZERO)
        {
            return Err(format!("face {} is degenerate", f.id.0));
        }
        for ((a, b), uses) in edges::by_edge(&mut self.directed_edges()) {
            if !matches!(uses, [(_, (_, d1)), (_, (_, d2))] if d1 != d2) {
                return Err(format!(
                    "edge {a}-{b} is open or shared by more than two faces"
                ));
            }
        }
        Ok(())
    }

    /// Counts the ways the Edges and Faces fail to be Manifold.
    pub fn manifold_report(&self) -> ManifoldReport {
        self.edge_analysis(180.0).report
    }

    /// Edges worth drawing on a triangle mesh: `sharp` ones between two Faces
    /// meeting at more than `min_angle_deg`, and `problems` (open, shared by
    /// more than two Faces, or between Faces facing opposite ways).
    pub fn feature_edges(&self, min_angle_deg: f64) -> (Vec<[u32; 2]>, Vec<[u32; 2]>) {
        let a = self.edge_analysis(min_angle_deg);
        (a.sharp, a.problems)
    }

    /// The Manifold report and the feature Edges (see
    /// [`Self::feature_edges`]) from one pass over the Edges.
    pub fn edge_analysis(&self, min_angle_deg: f64) -> EdgeAnalysis {
        let cos = min_angle_deg.to_radians().cos();
        let normals: Vec<DVec3> = self.faces.iter().map(|f| self.face_normal(f)).collect();
        let mut out = EdgeAnalysis::default();
        out.report.degenerate_faces = self
            .faces
            .iter()
            .zip(&normals)
            .filter(|(f, n)| f.outer.len() < 3 || **n == DVec3::ZERO)
            .count();
        for ((a, b), uses) in edges::by_edge(&mut self.directed_edges()) {
            match uses {
                [(_, (f1, d1)), (_, (f2, d2))] if d1 != d2 => {
                    if normals[*f1 as usize].dot(normals[*f2 as usize]) < cos {
                        out.sharp.push([a, b]);
                    }
                    continue;
                }
                [_] => out.report.open_edges += 1,
                [_, _] => out.report.flipped_edges += 1,
                _ => out.report.overshared_edges += 1,
            }
            out.problems.push([a, b]);
        }
        out
    }

    /// Drops vertices no Face uses and renumbers the rest.
    pub fn compact(&mut self) {
        let mut map = vec![u32::MAX; self.vertices.len()];
        let mut vertices = Vec::new();
        for f in &mut self.faces {
            for ring in std::iter::once(&mut f.outer).chain(f.holes.iter_mut()) {
                for i in ring.iter_mut() {
                    if map[*i as usize] == u32::MAX {
                        map[*i as usize] = vertices.len() as u32;
                        vertices.push(self.vertices[*i as usize]);
                    }
                    *i = map[*i as usize];
                }
            }
        }
        self.vertices = vertices;
    }

    /// Push/pull a Face along its normal by `distance`.
    ///
    /// If every neighbouring Face is perpendicular to the Face, the Face is
    /// simply moved and its neighbours stretch (a box stays a box). Otherwise
    /// the prism swept by the Face is added (pull) or cut away (push) with a
    /// boolean, so pockets, bosses and through-holes come out Manifold. The
    /// Face keeps its id where it survives (the boss top or the pocket floor).
    pub fn push_pull(
        &mut self,
        face_idx: usize,
        distance: f64,
        mut next_id: impl FnMut() -> EntityId,
    ) -> Result<(), String> {
        if is_negligible(distance) {
            return Err("distance is too small".into());
        }
        let face = self.faces[face_idx].clone();
        let normal = self.face_normal(&face);
        let ring: Vec<u32> = face.loops().flatten().copied().collect();
        let neighbours_perpendicular = self.faces.iter().enumerate().all(|(i, f)| {
            i == face_idx
                || !f.loops().flatten().any(|v| ring.contains(v))
                || self.face_normal(f).dot(normal).abs() < 1e-9
        });
        let before = self.clone();
        if neighbours_perpendicular {
            for &v in &ring {
                self.vertices[v as usize] += normal * distance;
            }
            if self.volume() <= 0.0 || self.check_manifold().is_err() {
                *self = before;
                return Err("push/pull would collapse the body".into());
            }
            return Ok(());
        }
        let mut outer = self.face_points(&face);
        let mut holes: Vec<Vec<DVec3>> = face.holes.iter().map(|h| self.loop_points(h)).collect();
        let mut sweep = distance;
        if distance < 0.0 {
            // The cutter starts above the Face and reaches past the Body where its sides
            // would lie on the Body's own side Faces: coplanar only within rounding, they
            // would leave a wall of no thickness where the side should open.
            let base = outer[0];
            let reach = self
                .vertices
                .iter()
                .map(|v| (base - *v).dot(normal))
                .fold(0.0, f64::max);
            let depth = (-distance).min(reach);
            let lift = normal * OVERSHOOT;
            outer = self.cutter_ring(face_idx, &face.outer, normal, depth);
            holes = face
                .holes
                .iter()
                .map(|h| self.cutter_ring(face_idx, h, normal, depth))
                .collect();
            for p in outer.iter_mut().chain(holes.iter_mut().flatten()) {
                *p += lift;
            }
            sweep -= OVERSHOOT;
        }
        let mut tool = FaceMesh::prism_with_holes(&outer, &holes, normal, sweep, &mut next_id);
        tool.faces[1].id = face.id; // the swept Face lives on as the cap
        // Pulled out or pushed in, a coloured Face gets walls of its colour.
        tool.set_face_colors(face.color);
        let op = if distance > 0.0 {
            BooleanOp::Union
        } else {
            BooleanOp::Subtract
        };
        *self =
            boolean(&before, &tool, op, next_id).map_err(|e| format!("push/pull failed: {e}"))?;
        Ok(())
    }

    /// The points of `ring`, a loop of the Face `face_idx` with `normal`, with every edge
    /// moved out by [`OVERSHOOT`] where the Face beyond it is a wall facing out that runs
    /// at least `depth` down from it ([`Self::open_side`]).
    fn cutter_ring(&self, face_idx: usize, ring: &[u32], normal: DVec3, depth: f64) -> Vec<DVec3> {
        let n = ring.len();
        let pts = self.loop_points(ring);
        // Loops run counter-clockwise around the normal and holes clockwise, so the right
        // side of each edge, edge × normal, points away from the Face.
        let out: Vec<DVec3> = (0..n)
            .map(|i| {
                (pts[(i + 1) % n] - pts[i])
                    .cross(normal)
                    .normalize_or_zero()
            })
            .collect();
        let shift: Vec<f64> = (0..n)
            .map(|i| {
                let open =
                    self.open_side(face_idx, ring[i], ring[(i + 1) % n], out[i], normal, depth);
                if open { OVERSHOOT } else { 0.0 }
            })
            .collect();
        let mut moved = Vec::with_capacity(n);
        for i in 0..n {
            let prev = (i + n - 1) % n;
            let (op, oc, dp, dc) = (out[prev], out[i], shift[prev], shift[i]);
            let p = pts[i];
            if dp == 0.0 && dc == 0.0 {
                moved.push(p);
                continue;
            }
            let c = op.dot(oc);
            if 1.0 - c.abs() < 1e-9 {
                // Straight on: a step where only one of the two edges moves.
                moved.push(p + op * dp);
                if dp != dc {
                    moved.push(p + oc * dc);
                }
            } else {
                // Where the two moved edges meet.
                let a = (dp - c * dc) / (1.0 - c * c);
                let b = (dc - c * dp) / (1.0 - c * c);
                moved.push(p + op * a + oc * b);
            }
        }
        moved
    }

    /// True if beyond the edge `a`–`b` of the Face `face_idx` lies a wall at right angles to
    /// it, facing `out`, that covers the strip `depth` down from the edge: there is no Body
    /// just past that wall, so a cutter may reach past it.
    fn open_side(
        &self,
        face_idx: usize,
        a: u32,
        b: u32,
        out: DVec3,
        normal: DVec3,
        depth: f64,
    ) -> bool {
        let wall = self.faces.iter().enumerate().find(|(i, f)| {
            *i != face_idx
                && f.loops()
                    .any(|l| (0..l.len()).any(|k| l[k] == b && l[(k + 1) % l.len()] == a))
        });
        let Some((_, wall)) = wall else {
            return false;
        };
        let wn = self.face_normal(wall);
        if wn.dot(out) < 1.0 - 1e-6 {
            return false;
        }
        let rings: Vec<Vec<glam::DVec2>> = wall
            .loops()
            .map(|l| crate::triangulate::project(&self.loop_points(l), wn))
            .collect();
        let (pa, pb) = (self.vertices[a as usize], self.vertices[b as usize]);
        [0.01, 0.5, 0.99].iter().all(|&t| {
            [0.01, 0.5, 0.99].iter().all(|&s| {
                let q = pa + (pb - pa) * t - normal * (depth * s);
                let q = crate::triangulate::project(&[q], wn)[0];
                crate::triangulate::point_in_polygon(q, &rings[0])
                    && !rings[1..]
                        .iter()
                        .any(|h| crate::triangulate::point_in_polygon(q, h))
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids() -> impl FnMut() -> EntityId {
        let mut n = 100;
        move || {
            n += 1;
            EntityId(n)
        }
    }

    fn rect(w: f64, d: f64) -> Vec<DVec3> {
        vec![
            DVec3::ZERO,
            DVec3::new(w, 0.0, 0.0),
            DVec3::new(w, d, 0.0),
            DVec3::new(0.0, d, 0.0),
        ]
    }

    #[test]
    fn prism_up_is_closed_and_positive() {
        let m = FaceMesh::prism(&rect(20.0, 10.0), DVec3::Z, 5.0, ids());
        m.check_manifold().unwrap();
        assert!((m.volume() - 1000.0).abs() < 1e-9);
        assert_eq!(m.faces.len(), 6);
    }

    #[test]
    fn prism_down_is_closed_and_positive() {
        let m = FaceMesh::prism(&rect(20.0, 10.0), DVec3::Z, -5.0, ids());
        m.check_manifold().unwrap();
        assert!((m.volume() - 1000.0).abs() < 1e-9);
    }

    #[test]
    fn push_pull_top_face_moves_it_at_hundredth_precision() {
        let mut m = FaceMesh::prism(&rect(20.0, 10.0), DVec3::Z, 5.0, ids());
        let top = m
            .faces
            .iter()
            .position(|f| m.face_normal(f).z > 0.9)
            .unwrap();
        m.push_pull(top, 0.01, ids()).unwrap();
        m.check_manifold().unwrap();
        assert!((m.volume() - 20.0 * 10.0 * 5.01).abs() < 1e-9);
        assert_eq!(m.faces.len(), 6, "box stays a box");
        m.push_pull(top, -2.0, ids()).unwrap();
        assert!((m.volume() - 20.0 * 10.0 * 3.01).abs() < 1e-9);
    }

    #[test]
    fn push_through_the_body_is_rejected_and_leaves_it_unchanged() {
        let mut m = FaceMesh::prism(&rect(20.0, 10.0), DVec3::Z, 5.0, ids());
        let before = m.clone();
        let top = m
            .faces
            .iter()
            .position(|f| m.face_normal(f).z > 0.9)
            .unwrap();
        assert!(m.push_pull(top, -6.0, ids()).is_err());
        assert_eq!(m, before);
    }
}
