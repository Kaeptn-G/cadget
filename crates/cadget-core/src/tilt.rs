//! Rotating one Face of a Body: it keeps its shape, and the Faces around it
//! follow the Edges they share with it. One that cannot stay flat is folded.

use std::collections::{HashMap, HashSet};

use glam::{DMat3, DVec3};

use crate::cache::SHARP_DEGREES;
use crate::mesh::{Face, FaceMesh, Ring, polygon_normal};
use crate::scene::EntityId;
use crate::taper::FLAT;
use crate::triangulate::triangulate_with_holes;

/// Faces that meet at less than this lie in one plane.
const STRAIGHT_DEGREES: f64 = 0.1;

impl FaceMesh {
    /// Rotates the Face `face_idx` by `turn` about `center`. The Faces around
    /// it keep their other corners. Where one would not stay flat it falls
    /// into flat pieces: the largest keeps its id, the others get new ones.
    ///
    /// Fails, leaving the mesh as it was, if the Body would run into itself
    /// or the Face is a strip of something round.
    pub fn rotate_face(
        &mut self,
        face_idx: usize,
        center: DVec3,
        turn: DMat3,
        mut next_id: impl FnMut() -> EntityId,
    ) -> Result<(), String> {
        if self.is_strip(face_idx) {
            return Err("a strip of a round surface cannot be rotated on its own".into());
        }
        let moved: HashSet<u32> = self.faces[face_idx].loops().flatten().copied().collect();
        let mut new = self.clone();
        for &v in &moved {
            let p = &mut new.vertices[v as usize];
            *p = center + turn * (*p - center);
        }
        let (mut faces, mut changed) = (Vec::with_capacity(new.faces.len()), Vec::new());
        for f in &self.faces {
            let follows = |v: &u32| moved.contains(v);
            if !f.loops().flatten().any(follows) {
                faces.push(f.clone());
                continue;
            }
            let before = self.face_normal(f);
            let pieces = if f.loops().flatten().all(follows) {
                new.check_shape(f, turn * before, FLAT)?;
                vec![f.clone()]
            } else if new.is_flat(f) {
                new.check_shape(f, before, FLAT)?;
                vec![f.clone()]
            } else {
                new.folded(self, f, before, &mut next_id)?
            };
            changed.extend(faces.len()..faces.len() + pieces.len());
            faces.extend(pieces);
        }
        new.faces = faces;
        if new.has_short_edge(&changed) {
            return Err("an edge would get too short".into());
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

    fn is_flat(&self, f: &Face) -> bool {
        let normal = self.face_normal(f);
        let on_plane = self.vertices[f.outer[0] as usize];
        let off = |v: &u32| normal.dot(self.vertices[*v as usize] - on_plane).abs();
        f.loops().flatten().all(|v| off(v) <= FLAT)
    }

    /// The Face `f`, which looked along `normal` in `old`, in flat pieces.
    fn folded(
        &self,
        old: &FaceMesh,
        f: &Face,
        normal: DVec3,
        next_id: &mut impl FnMut() -> EntityId,
    ) -> Result<Vec<Face>, String> {
        // Its new shape seen from the front says how to divide it. Where that
        // overlaps, the old one may still do.
        let try_as = |shape: &FaceMesh| {
            let mut divided = shape.divided(f, normal);
            self.flatten(&mut divided, normal);
            let pieces = self.pieces(divided);
            let sound = |p: &Face| self.check_shape(p, normal, FLAT);
            pieces.iter().try_for_each(sound).map(|()| pieces)
        };
        let pieces = try_as(self).or_else(|_| try_as(old))?;
        let mut id = Some(f.id);
        let named = pieces.into_iter().map(|piece| Face {
            id: id.take().unwrap_or_else(&mut *next_id),
            color: f.color,
            ..piece
        });
        Ok(named.collect())
    }

    /// The Face `f` in triangles that do not overlap seen against `normal`.
    fn divided(&self, f: &Face, normal: DVec3) -> Vec<[u32; 3]> {
        let holes: Vec<Vec<DVec3>> = f.holes.iter().map(|h| self.loop_points(h)).collect();
        let index: Vec<u32> = f.loops().flatten().copied().collect();
        triangulate_with_holes(&self.face_points(f), &holes, normal)
            .into_iter()
            .map(|t| t.map(|k| index[k]))
            .collect()
    }

    /// Turns Edges between two of the triangles where that makes the steeper
    /// one lean less from `normal`: else a sliver at a hole can stand upright.
    fn flatten(&self, tris: &mut [[u32; 3]], normal: DVec3) {
        let look = |[a, b, c]: [u32; 3]| {
            let [a, b, c] = [a, b, c].map(|v| self.vertices[v as usize]);
            polygon_normal(&[a, b, c]).dot(normal)
        };
        // Each turn makes a pair flatter, so it ends; but never hold up a preview.
        for _ in 0..tris.len() {
            let mut of_side = HashMap::new();
            for (i, t) in tris.iter().enumerate() {
                for k in 0..3 {
                    of_side.insert((t[k], t[(k + 1) % 3]), (i, t[(k + 2) % 3]));
                }
            }
            let mut touched = HashSet::new();
            let mut inner: Vec<_> = (of_side.iter())
                .filter(|((a, b), _)| a < b)
                .filter_map(|(&(a, b), &one)| Some(((a, b), one, *of_side.get(&(b, a))?)))
                .collect();
            inner.sort_unstable();
            for ((a, b), (i, c), (j, d)) in inner {
                if touched.contains(&i) || touched.contains(&j) {
                    continue;
                }
                let turned = [[a, d, c], [d, b, c]];
                // Overlapping ones, of a pair that is not convex, look away.
                let after = look(turned[0]).min(look(turned[1]));
                let before = look(tris[i]).min(look(tris[j]));
                if after > before + 1e-9 {
                    [tris[i], tris[j]] = turned;
                    touched.extend([i, j]);
                }
            }
            if touched.is_empty() {
                return;
            }
        }
    }

    /// `left` with triangles in one plane put together, without ids, the
    /// largest first.
    fn pieces(&self, mut left: Vec<[u32; 3]>) -> Vec<Face> {
        let area = |t: &[u32; 3]| {
            let [a, b, c] = t.map(|v| self.vertices[v as usize]);
            (b - a).cross(c - a).length()
        };
        left.sort_by(|a, b| area(b).total_cmp(&area(a)));
        let mut pieces: Vec<(f64, Face)> = Vec::new();
        while !left.is_empty() {
            let mut piece = vec![left.remove(0)];
            let [a, b, c] = piece[0].map(|v| self.vertices[v as usize]);
            let normal = polygon_normal(&[a, b, c]);
            let mut edges: HashSet<(u32, u32)> = sides(&piece[0]).collect();
            // What goes on from it in the same plane.
            while let Some(i) = left.iter().position(|t| {
                sides(t).any(|(a, b)| edges.contains(&(b, a)))
                    && (t.iter()).all(|v| normal.dot(self.vertices[*v as usize] - a).abs() <= FLAT)
                    && normal.dot(polygon_normal(&t.map(|v| self.vertices[v as usize]))) > 0.0
            }) {
                edges.extend(sides(&left[i]));
                piece.push(left.remove(i));
            }
            match self.outlined(&edges, normal) {
                Some(face) => pieces.push((piece.iter().map(area).sum(), face)),
                None => pieces
                    .extend((piece.iter()).map(|t| (area(t), Face::new(EntityId(0), t.to_vec())))),
            }
        }
        pieces.sort_by(|a, b| b.0.total_cmp(&a.0));
        pieces.into_iter().map(|(_, piece)| piece).collect()
    }

    /// The Face, still without an id, that triangles with these `sides` form
    /// together. `None` if it would touch itself in a corner.
    fn outlined(&self, sides: &HashSet<(u32, u32)>, normal: DVec3) -> Option<Face> {
        let mut next: HashMap<u32, u32> = HashMap::new();
        for &(a, b) in sides.iter().filter(|(a, b)| !sides.contains(&(*b, *a))) {
            if next.insert(a, b).is_some() {
                return None;
            }
        }
        let (mut outer, mut holes) = (None, Vec::new());
        // In a fixed order, so that the same Command gives the same Body.
        while let Some(&first) = next.keys().min() {
            let mut ring = Ring::new();
            let mut at = first;
            while let Some(to) = next.remove(&at) {
                ring.push(at);
                at = to;
            }
            match polygon_normal(&self.loop_points(&ring)).dot(normal) > 0.0 {
                true if outer.is_some() => return None,
                true => outer = Some(ring),
                false => holes.push(ring),
            }
        }
        Some(Face {
            id: EntityId(0),
            outer: outer?,
            holes,
            color: None,
        })
    }

    /// Whether the Face goes on smoothly on two sides in Faces of about its
    /// size, as the strips of a rounding or a cylinder do. A wall between two
    /// roundings is larger than their strips.
    fn is_strip(&self, face_idx: usize) -> bool {
        let edges = |f: &Face| -> HashSet<(u32, u32)> {
            let around = |l: &Ring| {
                let next = l.iter().skip(1).chain(l.first()).copied();
                l.iter().copied().zip(next).collect::<Vec<_>>()
            };
            f.loops().flat_map(around).collect()
        };
        let area = |f: &Face| -> f64 {
            let corner = |v: u32| self.vertices[v as usize];
            let double = |[a, b, c]: [u32; 3]| {
                let (a, b, c) = (corner(a), corner(b), corner(c));
                (b - a).cross(c - a).length()
            };
            self.face_triangles(f).iter().map(|t| double(t.v)).sum()
        };
        let face = &self.faces[face_idx];
        let (own, normal, size) = (edges(face), self.face_normal(face), area(face));
        let smooth = |f: &Face| {
            let bend = normal.dot(self.face_normal(f)).clamp(-1.0, 1.0).acos();
            (STRAIGHT_DEGREES..SHARP_DEGREES).contains(&bend.to_degrees())
        };
        let beside = (self.faces.iter().enumerate())
            .filter(|(i, f)| *i != face_idx && smooth(f))
            .filter(|(_, f)| edges(f).iter().any(|(a, b)| own.contains(&(*b, *a))))
            .filter(|(_, f)| size <= 2.0 * area(f));
        beside.count() >= 2
    }
}

fn sides(&[a, b, c]: &[u32; 3]) -> impl Iterator<Item = (u32, u32)> {
    [(a, b), (b, c), (c, a)].into_iter()
}
