//! A plane through the scene: cutting meshes along it, and the Faces it
//! shows where it passes through material.
//!
//! Vertices within the Merge Tolerance of the plane count as lying on it, so
//! a plane along an existing Face, exactly or only within rounding, never
//! leaves slivers or walls of no thickness.

use std::collections::{HashMap, HashSet};

use glam::{DVec2, DVec3};

use crate::boolean::{Region, TaggedMesh, nest_loops, polygon_faces, trace_loops};
use crate::mesh::{Face, FaceMesh};
use crate::pick::Ray;
use crate::scene::{Body, BodyKind, EntityId};
use crate::tolerance::MERGE_TOLERANCE;
use crate::triangulate::{plane_basis, triangulate_with_holes};

/// How far before the plane picking starts, as a ray parameter.
pub(crate) const HAIR: f64 = 10.0 * MERGE_TOLERANCE;

/// A plane; its normal points to the side a section view hides.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Section {
    pub point: DVec3,
    /// Unit length.
    pub normal: DVec3,
}

/// A section view: a plane, and what it opens.
#[derive(Clone, Debug, PartialEq)]
pub struct SectionView {
    pub plane: Section,
    /// The Bodies it opens; everything else stays whole. `None` opens all
    /// Bodies, and hides Sketch Faces and loose Edges too.
    pub bodies: Option<Vec<EntityId>>,
}

impl From<Section> for SectionView {
    /// Opens everything.
    fn from(plane: Section) -> Self {
        SectionView {
            plane,
            bodies: None,
        }
    }
}

impl SectionView {
    /// The plane, if it opens the Body `id`.
    pub fn of_body(&self, id: EntityId) -> Option<&Section> {
        let opens = self.bodies.as_ref().is_none_or(|b| b.contains(&id));
        opens.then_some(&self.plane)
    }

    /// The plane, if it hides Sketch Faces and loose Edges.
    pub fn of_sketch(&self) -> Option<&Section> {
        self.bodies.is_none().then_some(&self.plane)
    }
}

/// Cut material as a section view shows it, facing the hidden side.
#[derive(Clone, Debug, PartialEq)]
pub struct SectionFace {
    pub outline: Vec<DVec3>,
    pub holes: Vec<Vec<DVec3>>,
}

impl Section {
    /// `None` if a value is not finite or the normal is zero.
    pub fn new(point: DVec3, normal: DVec3) -> Option<Self> {
        let normal = normal.try_normalize()?;
        point.is_finite().then_some(Section { point, normal })
    }

    /// Distance of `p` from the plane, positive on the hidden side.
    pub fn height(&self, p: DVec3) -> f64 {
        (p - self.point).dot(self.normal)
    }

    /// The point of the plane nearest to `p`.
    pub fn project(&self, p: DVec3) -> DVec3 {
        p - self.normal * self.height(p)
    }

    /// Whether `p` lies on the hidden side.
    pub fn hides(&self, p: DVec3) -> bool {
        self.height(p) > MERGE_TOLERANCE
    }

    /// The part of a closed `ring` on the shown side; empty if there is none.
    /// An Edge can be given as a ring of two points.
    pub fn clip_ring(&self, ring: &[DVec3]) -> Vec<DVec3> {
        let mut out = Vec::with_capacity(ring.len() + 2);
        for (i, &a) in ring.iter().enumerate() {
            let b = ring[(i + 1) % ring.len()];
            if !self.hides(a) {
                out.push(a);
            }
            if self.hides(a) != self.hides(b) {
                let (ha, hb) = (self.height(a), self.height(b));
                out.push(a + (b - a) * (ha / (ha - hb)).clamp(0.0, 1.0));
            }
        }
        out
    }

    /// The stretch of `ray` on the shown side, as ray parameters. Starts
    /// [`HAIR`] early, so a Face lying on the plane is still hit.
    pub(crate) fn shown_along(&self, ray: &Ray) -> Option<(f64, f64)> {
        let (h, slope) = (self.height(ray.origin), ray.dir.dot(self.normal));
        let hair = HAIR;
        if h > 0.0 {
            (slope < 0.0).then(|| ((-h / slope - hair).max(0.0), f64::INFINITY))
        } else if slope > 0.0 {
            Some((0.0, -h / slope + hair))
        } else {
            Some((0.0, f64::INFINITY))
        }
    }

    /// The Faces where the plane passes through `body`'s material. None for
    /// a Body that is not closed: it has no inside.
    pub fn faces(&self, body: &Body) -> Vec<SectionFace> {
        let cached = body.cached();
        if !cached.is_closed() {
            return Vec::new();
        }
        let mut clip = Clip::new(&body.mesh.vertices, self);
        // Only triangles at the plane bound the cut.
        clip.near_only = true;
        let normal = |v: &[u32; 3]| {
            let [a, b, c] = v.map(|i| body.mesh.vertices[i as usize]);
            (b - a).cross(c - a)
        };
        for run in cached.triangles().chunk_by(|a, b| a.face == b.face) {
            let sum: DVec3 = run.iter().map(|t| normal(&t.v)).sum();
            clip.face(0, run.iter().map(|t| t.v), sum);
        }
        let Ok(caps) = clip.caps(0, self.normal) else {
            return Vec::new();
        };
        let points =
            |l: &[u32]| -> Vec<DVec3> { l.iter().map(|&i| clip.vertices[i as usize]).collect() };
        caps.iter()
            .map(|(outer, holes)| SectionFace {
                outline: points(outer),
                holes: holes.iter().map(|h| points(h)).collect(),
            })
            .collect()
    }

    /// Cuts `body`'s mesh in two: the part on the shown side, then the one
    /// on the hidden side. `None` if the plane does not pass through it. A
    /// closed mesh gives closed parts, any other stays open at the cut. The
    /// first part keeps the Face ids; the second those of Faces it has alone.
    pub(crate) fn split(
        &self,
        body: &Body,
        mut next_id: impl FnMut() -> EntityId,
    ) -> Result<Option<[(BodyKind, FaceMesh); 2]>, String> {
        let mesh = &body.mesh;
        let mut clip = Clip::new(&mesh.vertices, self);
        if !clip.side.contains(&-1) || !clip.side.contains(&1) {
            return Ok(None);
        }
        for (fi, f) in mesh.faces.iter().enumerate() {
            let tris = mesh.face_triangles(f);
            clip.face(fi as u32, tris.iter().map(|t| t.v), mesh.face_normal(f));
        }
        let closed = body.cached().is_closed();
        let mut used: HashSet<EntityId> = HashSet::new();
        let mut part = |k: usize| -> Result<(BodyKind, FaceMesh), String> {
            let tagged = TaggedMesh {
                vertices: clip.vertices.clone(),
                triangles: clip.parts[k].iter().map(|(_, t)| *t).collect(),
                tags: clip.parts[k].iter().map(|(tag, _)| *tag).collect(),
            };
            let out = if k == 0 { self.normal } else { -self.normal };
            let caps = if closed {
                clip.caps(k, out)?
            } else {
                Vec::new()
            };
            // An open mesh has no polygon Faces to rebuild reliably.
            let kind = if closed { body.kind } else { BodyKind::Mesh };
            let mut out_mesh = FaceMesh {
                vertices: Vec::new(),
                faces: Vec::new(),
            };
            let mut id_of = |tag: u32, next_id: &mut dyn FnMut() -> EntityId| {
                let id = mesh.faces[tag as usize].id;
                if used.insert(id) { id } else { next_id() }
            };
            match kind {
                BodyKind::Editable => {
                    out_mesh.faces = polygon_faces(&tagged, |tag| {
                        (id_of(tag, &mut next_id), mesh.faces[tag as usize].color)
                    })?;
                    for (outer, holes) in caps {
                        out_mesh.faces.push(Face {
                            id: next_id(),
                            outer: outer.into(),
                            holes: holes.into_iter().map(Into::into).collect(),
                            color: None,
                        });
                    }
                }
                BodyKind::Mesh => {
                    for (t, &tag) in tagged.triangles.iter().zip(&tagged.tags) {
                        let face = Face::new(id_of(tag, &mut next_id), t.to_vec());
                        let color = mesh.faces[tag as usize].color;
                        out_mesh.faces.push(face.with_color(color));
                    }
                    for (outer, holes) in &caps {
                        let index: Vec<u32> = outer
                            .iter()
                            .chain(holes.iter().flatten())
                            .copied()
                            .collect();
                        let points = |l: &[u32]| -> Vec<DVec3> {
                            l.iter().map(|&i| clip.vertices[i as usize]).collect()
                        };
                        let holes: Vec<Vec<DVec3>> = holes.iter().map(|h| points(h)).collect();
                        for t in triangulate_with_holes(&points(outer), &holes, out) {
                            let t = t.map(|i| index[i]);
                            out_mesh.faces.push(Face::new(next_id(), t.to_vec()));
                        }
                    }
                }
            }
            out_mesh.vertices = tagged.vertices;
            if kind == BodyKind::Editable {
                drop_straight_points(&mut out_mesh, mesh.vertices.len() as u32);
            }
            out_mesh.compact();
            if closed {
                out_mesh
                    .check_manifold()
                    .map_err(|e| format!("a part would not be manifold: {e}"))?;
            }
            Ok((kind, out_mesh))
        };
        Ok(Some([part(0)?, part(1)?]))
    }
}

/// Triangles sorted, and where needed divided, by a plane.
struct Clip {
    normal: DVec3,
    vertices: Vec<DVec3>,
    height: Vec<f64>,
    /// -1 on the shown side, 1 on the hidden side, 0 on the plane.
    side: Vec<i8>,
    /// Where the plane crosses each Edge (lower index first).
    crossings: HashMap<(u32, u32), u32>,
    /// Tagged triangles on the shown and on the hidden side.
    parts: [Vec<(u32, [u32; 3])>; 2],
    /// Keep only triangles with an Edge on the plane.
    near_only: bool,
}

impl Clip {
    fn new(vertices: &[DVec3], s: &Section) -> Self {
        let height: Vec<f64> = vertices.iter().map(|v| s.height(*v)).collect();
        let side = height
            .iter()
            .map(|h| {
                if h.abs() <= MERGE_TOLERANCE {
                    0
                } else {
                    h.signum() as i8
                }
            })
            .collect();
        Clip {
            normal: s.normal,
            vertices: vertices.to_vec(),
            height,
            side,
            crossings: HashMap::new(),
            parts: [Vec::new(), Vec::new()],
            near_only: false,
        }
    }

    /// Adds the triangles of one Face with `normal` (of any length).
    fn face(&mut self, tag: u32, tris: impl Iterator<Item = [u32; 3]> + Clone, normal: DVec3) {
        let mut flat_part = None;
        for t in tris.clone() {
            let s = t.map(|i| self.side[i as usize]);
            let on = s.iter().filter(|&&x| x == 0).count();
            let (shown, hidden) = (s.contains(&-1), s.contains(&1));
            if on == 3 {
                // If the whole Face lies on the plane, its material is
                // behind it; a sliver of a Face at an angle goes with the rest.
                let part = *flat_part.get_or_insert_with(|| {
                    let mut sides = tris.clone().flatten().map(|i| self.side[i as usize]);
                    match sides.clone().any(|x| x != 0) {
                        true => usize::from(!sides.any(|x| x < 0)),
                        false => usize::from(normal.dot(self.normal) < 0.0),
                    }
                });
                self.parts[part].push((tag, t));
            } else if shown && hidden {
                self.divide(tag, t);
            } else if !self.near_only || on == 2 {
                self.parts[usize::from(hidden)].push((tag, t));
            }
        }
    }

    /// Divides a triangle with corners on both sides.
    fn divide(&mut self, tag: u32, t: [u32; 3]) {
        let mut polygons: [Vec<u32>; 2] = Default::default();
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            let (sa, sb) = (self.side[a as usize], self.side[b as usize]);
            if sa <= 0 {
                polygons[0].push(a);
            }
            if sa >= 0 {
                polygons[1].push(a);
            }
            if sa * sb < 0 {
                let x = self.crossing(a, b);
                polygons[0].push(x);
                polygons[1].push(x);
            }
        }
        for (part, p) in self.parts.iter_mut().zip(&polygons) {
            for k in 1..p.len() - 1 {
                part.push((tag, [p[0], p[k], p[k + 1]]));
            }
        }
    }

    /// The vertex where the plane crosses the Edge `a`–`b`, the same one for
    /// both Faces at the Edge.
    fn crossing(&mut self, a: u32, b: u32) -> u32 {
        let (a, b) = (a.min(b), a.max(b));
        *self.crossings.entry((a, b)).or_insert_with(|| {
            let (ha, hb) = (self.height[a as usize], self.height[b as usize]);
            let (pa, pb) = (self.vertices[a as usize], self.vertices[b as usize]);
            self.vertices.push(pa + (pb - pa) * (ha / (ha - hb)));
            self.height.push(0.0);
            self.side.push(0);
            self.vertices.len() as u32 - 1
        })
    }

    /// The Faces that close part `k` of a closed mesh at the plane, facing `out`.
    fn caps(&self, k: usize, out: DVec3) -> Result<Vec<Region>, String> {
        let on = |i: u32| self.side[i as usize] == 0;
        // Edges on the plane with a triangle on one side only.
        let mut open: HashMap<(u32, u32), i32> = HashMap::new();
        for (_, t) in &self.parts[k] {
            for e in 0..3 {
                let (a, b) = (t[e], t[(e + 1) % 3]);
                if !(on(a) && on(b)) {
                    continue;
                }
                // A cap runs the Edge the other way than the triangle there.
                match open.get_mut(&(a, b)) {
                    Some(c) if *c > 0 => *c -= 1,
                    _ => *open.entry((b, a)).or_default() += 1,
                }
            }
        }
        let (u, v) = plane_basis(out);
        let p2 = |i: u32| {
            let p = self.vertices[i as usize];
            DVec2::new(p.dot(u), p.dot(v))
        };
        nest_loops(trace_loops(&open, &p2)?, &p2)
    }
}

/// Removes the vertices from index `first` on that only lie on a straight
/// run between two Faces: where the cut crossed the triangulation of a Face.
fn drop_straight_points(mesh: &mut FaceMesh, first: u32) {
    // Where each new vertex is used: Face and loop.
    let mut uses: HashMap<u32, Vec<(usize, usize)>> = HashMap::new();
    for (fi, f) in mesh.faces.iter().enumerate() {
        for (li, l) in f.loops().enumerate() {
            for &i in l.iter().filter(|&&i| i >= first) {
                uses.entry(i).or_default().push((fi, li));
            }
        }
    }
    let mut points: Vec<u32> = uses.keys().copied().collect();
    points.sort_unstable();
    for x in points {
        let [one, two] = uses[&x][..] else { continue };
        let around = |(fi, li): (usize, usize)| {
            let l = mesh.faces[fi].loops().nth(li).expect("counted above");
            let k = l.iter().position(|&i| i == x).expect("counted above");
            let n = l.len();
            (n > 3).then(|| (l[(k + n - 1) % n], l[(k + 1) % n]))
        };
        let (Some((a, b)), Some((c, d))) = (around(one), around(two)) else {
            continue;
        };
        let p = |i: u32| mesh.vertices[i as usize];
        let along = (p(b) - p(a)).normalize_or_zero();
        let off = (p(x) - p(a)).cross(along).length();
        if (a, b) != (d, c) || off > MERGE_TOLERANCE || (p(x) - p(a)).dot(p(b) - p(x)) <= 0.0 {
            continue;
        }
        for (fi, li) in [one, two] {
            let f = &mut mesh.faces[fi];
            let l = match li {
                0 => &mut f.outer,
                _ => &mut f.holes[li - 1],
            };
            l.retain(|i| *i != x);
        }
    }
}
