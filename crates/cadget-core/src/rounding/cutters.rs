//! The other way to chamfer and round: a cutter along each Edge, taken off the
//! Body or, for inner Edges, joined to it with a boolean.
//!
//! It is for corners where strips swallow each other, such as the rim of a
//! shaft with a flat side, whose last piece of arc is shorter than the mitre,
//! or a rim around corners that were rounded with the same radius before. It
//! is slower and knows no triangles or balls at corners.

use std::collections::HashSet;

use glam::DVec3;

use super::{Bad, Failed, MANY, Strip, TOO_LARGE, Work};
use crate::boolean::{BooleanOp, boolean};
use crate::edges;
use crate::mesh::{Face, FaceMesh};
use crate::scene::EntityId;
use crate::tolerance::MERGE_TOLERANCE;

/// How far a cutter stands out of the Faces beside its Edge.
const MARGIN: f64 = 100.0 * MERGE_TOLERANCE;
/// With more cutters times Faces than this it would take too long.
const MOST: usize = 3_000_000;

/// How a cutter goes on at an end of its Edge.
#[derive(Clone, Copy, PartialEq)]
enum End {
    /// Past it, into the open.
    Beyond,
    /// Around the corner, along the strip with this number.
    Around(usize),
}

impl Work<'_> {
    pub(super) fn cut(&self, mut next_id: impl FnMut() -> EntityId) -> Result<FaceMesh, Failed> {
        let all = || (self.strips.iter()).map(|s| edges::key(s.u, s.v)).collect();
        if !self.later.is_empty() || self.strips.len() * self.mesh.faces.len() > MOST {
            return Err((TOO_LARGE, all()));
        }
        let mut ends = Vec::with_capacity(self.strips.len());
        for (i, s) in self.strips.iter().enumerate() {
            let end = |v| self.end_of(i, v).map_err(|e| (e, self.picked_at(v)));
            ends.push([end(s.u)?, end(s.v)?]);
        }
        let mut ours: HashSet<EntityId> = self.mesh.faces.iter().map(|f| f.id).collect();
        let mut mesh = self.mesh.clone();
        let colors = self.strip_colors();
        for run in runs(&ends) {
            let (mut tool, strips) = self.cutter(&run, &ends, &mut next_id);
            // A run goes around Faces, mostly of one color.
            let color = colors[run[0].0];
            let common = color.filter(|c| run.iter().all(|(i, _)| colors[*i] == Some(*c)));
            tool.set_face_colors(common);
            ours.extend(strips);
            let op = match self.strips[run[0].0].outer {
                true => BooleanOp::Subtract,
                false => BooleanOp::Union,
            };
            mesh = boolean(&mesh, &tool, op, &mut next_id).map_err(|_| (TOO_LARGE, all()))?;
        }
        if !self.is_whole(&mesh, &ours) {
            return Err((TOO_LARGE, all()));
        }
        Ok(mesh)
    }

    /// Whether only the picked Edges changed: every Face and every corner
    /// elsewhere is still there, and nothing of a cutter shows but its strips.
    fn is_whole(&self, mesh: &FaceMesh, ours: &HashSet<EntityId>) -> bool {
        let left: HashSet<EntityId> = mesh.faces.iter().map(|f| f.id).collect();
        if !self.mesh.faces.iter().all(|f| left.contains(&f.id)) || !left.is_subset(ours) {
            return false;
        }
        let cell = |p: DVec3| (p / MERGE_TOLERANCE).round().to_array().map(|c| c as i64);
        let corners: HashSet<[i64; 3]> = mesh.vertices.iter().map(|p| cell(*p)).collect();
        let is_there = |p: DVec3| {
            let [x, y, z] = cell(p);
            (-1..=1).any(|i| {
                (-1..=1).any(|j| (-1..=1).any(|k| corners.contains(&[x + i, y + j, z + k])))
            })
        };
        let used: HashSet<u32> = (self.mesh.faces.iter())
            .flat_map(|f| f.loops().flatten().copied())
            .collect();
        (used.into_iter())
            .filter(|v| !self.fans.contains_key(v))
            .all(|v| is_there(self.at(v)))
            && !mesh.has_short_edge(&(0..mesh.faces.len()).collect::<Vec<_>>())
    }

    /// What the cutter of the strip `i` does at the vertex `v`.
    fn end_of(&self, i: usize, v: u32) -> Result<End, Bad> {
        let (fan, m) = (&self.fans[&v], self.fans[&v].faces.len());
        let s = &self.strips[i];
        let strip = |slot: usize| self.strip_of.get(&edges::key(v, fan.out[slot])).copied();
        let slot = (0..m).find(|&k| strip(k) == Some(i)).ok_or(MANY)?;
        let others: Vec<(usize, usize)> = (0..m)
            .filter_map(|k| Some((k, strip(k)?)))
            .filter(|(k, _)| *k != slot)
            .collect();
        if others.len() > 1 {
            return Err(TOO_LARGE);
        }
        let away = if s.u == v { -s.along } else { s.along };
        let open = |face: usize| (self.normals[fan.face(face)].dot(away) > 1e-6) == s.outer;
        if (2..m).all(|k| open(slot + k)) {
            return Ok(End::Beyond);
        }
        // Where the cutter would run into the Body it turns with the next Edge.
        match others[..] {
            [(_, j)] if self.turns(i, j, v) => Ok(End::Around(j)),
            _ => Err(TOO_LARGE),
        }
    }

    /// Whether the lines of the strips `i` and `j` meet one by one at `v`.
    fn turns(&self, i: usize, j: usize, v: u32) -> bool {
        let (a, b) = (self.mitred(i, v, Some(j)), self.mitred(j, v, Some(i)));
        let same = (self.strips[i].u == v) != (self.strips[j].u == v);
        let n = a.len();
        (0..n).all(|k| {
            // The outer corner comes last.
            let l = match same {
                _ if k == n - 1 => k,
                true => k,
                false => n - 2 - k,
            };
            a[k].distance(b[l]) < 0.1 * MERGE_TOLERANCE
        })
    }

    /// The corners of the cutter of strip `i` at its end `v`: along the lines
    /// from the Face left of the Edge to the one right of it, then the corner
    /// outside. With `other` they lie where the two strips meet.
    fn mitred(&self, i: usize, v: u32, other: Option<usize>) -> Vec<DVec3> {
        let s = &self.strips[i];
        let shape = outline(s);
        let at = self.at(v);
        let away = if s.u == v { -s.along } else { s.along };
        match other {
            None => {
                let far = shape.iter().map(|p| p.length()).fold(0.0, f64::max);
                shape.iter().map(|p| at + *p + away * 4.0 * far).collect()
            }
            Some(j) => {
                let t = &self.strips[j];
                let on = if t.u == v { t.along } else { -t.along };
                let normal = (away + on).normalize_or(away);
                let slope = normal.dot(away);
                shape
                    .iter()
                    .map(|p| at + *p - away * (normal.dot(*p) / slope))
                    .collect()
            }
        }
    }

    /// The cutter along `run`, strips with whether each is taken from `v` to
    /// `u`, and the ids of the Faces that make the new surface.
    fn cutter(
        &self,
        run: &[(usize, bool)],
        ends: &[[End; 2]],
        next_id: &mut impl FnMut() -> EntityId,
    ) -> (FaceMesh, Vec<EntityId>) {
        let mut mesh = FaceMesh::default();
        let mut strips = Vec::new();
        // The corners at the start and the end of a strip on the way.
        let ring = |&(i, back): &(usize, bool), end: usize| {
            let s = &self.strips[i];
            let side = end ^ usize::from(back);
            let other = match ends[i][side] {
                End::Beyond => None,
                End::Around(j) => Some(j),
            };
            let mut ring = self.mitred(i, [s.u, s.v][side], other);
            if back {
                // The Faces left and right change places.
                let n = ring.len();
                ring[..n - 1].reverse();
            }
            ring
        };
        let n = ring(&run[0], 0).len() as u32;
        let closed = run.len() > 2 && {
            let (i, back) = run[0];
            ends[i][usize::from(back)] != End::Beyond
        };
        for (k, piece) in run.iter().enumerate() {
            if k == 0 {
                mesh.vertices.extend(ring(piece, 0));
            }
            if !(closed && k + 1 == run.len()) {
                mesh.vertices.extend(ring(piece, 1));
            }
        }
        let rings = mesh.vertices.len() as u32 / n;
        for k in 0..run.len() as u32 {
            let (a, b) = (k * n, (k + 1) % rings * n);
            for i in 0..n {
                let j = (i + 1) % n;
                let id = next_id();
                // The last two run along the corner outside.
                if i + 2 < n {
                    strips.push(id);
                }
                mesh.faces
                    .push(Face::new(id, vec![a + i, b + i, b + j, a + j]));
            }
        }
        if !closed {
            let last = (rings - 1) * n;
            mesh.faces
                .push(Face::new(next_id(), (0..n).collect::<Vec<_>>()));
            mesh.faces.push(Face::new(
                next_id(),
                (last..last + n).rev().collect::<Vec<_>>(),
            ));
        }
        // The corners run around the Edge one way for outer Edges and the
        // other way for inner ones.
        if mesh.volume() < 0.0 {
            for f in &mut mesh.faces {
                f.outer.reverse();
            }
        }
        (mesh, strips)
    }
}

/// The section of a cutter, seen from the Edge: the lines of the strips, the
/// first and the last moved on out of the Body, and a corner outside.
fn outline(s: &Strip) -> Vec<DVec3> {
    let n = s.lines.len();
    let sign = if s.outer { 1.0 } else { -1.0 };
    let [left, right] = s.sides.map(|n| n * sign);
    let mut shape = s.lines.clone();
    let on = |from: DVec3, to: DVec3, normal: DVec3| {
        let d = (to - from).normalize_or_zero();
        to + d * (MARGIN / d.dot(normal))
    };
    shape[0] = on(s.lines[1], s.lines[0], left);
    shape[n - 1] = on(s.lines[n - 2], s.lines[n - 1], right);
    shape.push((left + right) * (MARGIN / (1.0 + left.dot(right))));
    shape
}

/// The strips in the runs that one cutter takes, each with whether it is
/// taken from its `v` to its `u`.
fn runs(ends: &[[End; 2]]) -> Vec<Vec<(usize, bool)>> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    // First those with an open end, then the closed ones.
    let starts = (0..ends.len()).flat_map(|i| [(i, false), (i, true)]);
    let open = |&(i, back): &(usize, bool)| ends[i][usize::from(back)] == End::Beyond;
    let (first, then): (Vec<_>, Vec<_>) = starts.partition(open);
    for start in first.into_iter().chain(then) {
        if seen.contains(&start.0) {
            continue;
        }
        let mut run = Vec::new();
        let mut at = start;
        while seen.insert(at.0) {
            run.push(at);
            let End::Around(j) = ends[at.0][usize::from(!at.1)] else {
                break;
            };
            // It comes in at the end of `j` that turns to this one.
            let comes = [0, 1].map(|e| ends[j][e] == End::Around(at.0));
            at = (j, !comes[0]);
        }
        out.push(run);
    }
    out
}
