//! Chamfers and roundings along Edges of a Body.
//!
//! Along a picked Edge both Faces are cut back and a strip of flat Faces goes
//! between them: one for a chamfer, several for a rounding, all parallel to
//! the Edge. Where a strip ends, at the corners, there are three cases:
//!
//! - one picked Edge: it runs on to the Faces at its end ([`Corner::run_out`]),
//!   and at a wall those before it may, too ([`walls`]);
//! - two: they meet in a mitre ([`Corner::mitre`]);
//! - all of them: a flat triangle or a piece of a sphere fills the corner
//!   ([`Corner::cap`]).
//!
//! Where outer and inner Edges meet, the odd one is done first. The other two
//! then run around what it made.

mod cutters;
mod walls;

use std::collections::{HashMap, HashSet};
use std::f64::consts::TAU;

use glam::{DMat3, DVec3};

use crate::cache::SHARP_DEGREES;
use crate::color::Color;
use crate::draw::default_circle_segments;
use crate::edges;
use crate::mesh::{Face, FaceMesh, Ring};
use crate::scene::EntityId;
use crate::tolerance::{DISPLAY_PRECISION, MERGE_TOLERANCE};

/// Points this close are one where strips meet; more would leave slivers.
const SAME: f64 = 2.0 * MERGE_TOLERANCE;
/// Strips whose lines meet this well are joined line by line.
const EXACT: f64 = 1e-7;
/// How far a corner may lie off the plane of its Face.
const FLAT: f64 = 5.0 * MERGE_TOLERANCE;

/// What replaces an Edge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EdgeShape {
    #[default]
    Chamfer,
    Rounding,
}

/// Why Edges stay as they are, and which ones are to blame.
#[derive(Clone, Debug, PartialEq)]
pub struct Refusal {
    pub reason: String,
    pub at: Vec<[DVec3; 2]>,
}

pub(crate) const TOO_LARGE: &str =
    "the size is too large: there is not enough room on the faces beside the edges";
const MIXED: &str = "an outer and an inner edge meet at a corner: pick the third edge there, too";
const APART: &str = "an outer and an inner edge meet at a corner: leave one of them out";
const MANY: &str = "too many faces meet at the end of an edge";

/// Why a corner does not work out.
type Bad = &'static str;

impl FaceMesh {
    /// Chamfers or rounds `edges` by `size`: the distance from the Edge on
    /// both Faces, or the radius. Outer Edges lose material, inner ones gain
    /// some. The Faces keep their ids; strips and corners get new ones.
    pub fn shape_edges(
        &self,
        edges: &[[u32; 2]],
        shape: EdgeShape,
        size: f64,
        mut next_id: impl FnMut() -> EntityId,
    ) -> Result<FaceMesh, Refusal> {
        let points = |e: &[u32; 2]| e.map(|v| self.vertices[v as usize]);
        let all: Vec<[DVec3; 2]> = edges.iter().map(points).collect();
        let refuse = |reason: &str| Refusal {
            reason: reason.into(),
            at: all.clone(),
        };
        if edges.is_empty() {
            return Err(refuse("there is no edge to work on"));
        }
        if !size.is_finite() || size < DISPLAY_PRECISION {
            return Err(refuse("the size must be at least 0.01 mm"));
        }
        if self.check_manifold().is_err() {
            return Err(refuse("the body is not closed: repair it first"));
        }
        let mut mesh = self.clone();
        let mut left: Vec<u64> = edges.iter().map(|e| edges::key(e[0], e[1])).collect();
        left.sort_unstable();
        left.dedup();
        let mut first = true;
        while !left.is_empty() {
            let done = Work::new(&mesh, &left, shape, size).and_then(|work| {
                work.run(&mut next_id).or_else(|e| {
                    // Why it does not work the first way tells more.
                    let mesh = work.cut(&mut next_id).map_err(|_| e)?;
                    Ok((mesh, Vec::new()))
                })
            });
            let done = done.map_err(|(reason, at)| match first {
                // Later Edges are not where the picked ones were.
                true if !at.is_empty() => Refusal {
                    reason: reason.into(),
                    at: (at.iter().map(|&k| points(&edges::ends(k).into()))).collect(),
                },
                _ => refuse(reason),
            })?;
            (mesh, left) = done;
            first = false;
        }
        if mesh.volume() <= 0.0 || mesh.check_manifold().is_err() {
            return Err(refuse(TOO_LARGE));
        }
        if mesh.passes_through_itself() && !self.passes_through_itself() {
            return Err(refuse(TOO_LARGE));
        }
        mesh.compact();
        Ok(mesh)
    }
}

/// A picked Edge and the lines that bound its strips.
struct Strip {
    /// The Face left of it runs from `u` to `v`.
    u: u32,
    v: u32,
    /// From `u` to `v`, length 1.
    along: DVec3,
    /// Whether it is an outer Edge.
    outer: bool,
    /// Where each line lies, seen from the Edge and at right angles to it:
    /// the first on the Face left of it, the last on the one right of it.
    lines: Vec<DVec3>,
    /// Unit normals of the flat strips between the lines.
    normals: Vec<DVec3>,
    /// Those of the Faces left and right of the Edge.
    sides: [DVec3; 2],
}

/// One round of work: Edges that can be done at the same time.
struct Work<'a> {
    mesh: &'a FaceMesh,
    normals: Vec<DVec3>,
    strips: Vec<Strip>,
    /// The strip of each Edge.
    strip_of: HashMap<u64, usize>,
    /// Edges for a later round.
    later: Vec<u64>,
    /// Corners where the odd Edge is done now and the other two later.
    odd: HashSet<u32>,
    /// The Faces around every end of a picked Edge.
    fans: HashMap<u32, Fan>,
    shape: EdgeShape,
    size: f64,
}

/// The Faces around a vertex, in turn. The Edge from the vertex to `out[i]`
/// lies between `faces[i]`, which leaves the vertex along it, and
/// `faces[i + 1]`. It is called slot `i`.
struct Fan {
    faces: Vec<usize>,
    out: Vec<u32>,
}

type Failed = (Bad, Vec<u64>);

impl<'a> Work<'a> {
    fn new(
        mesh: &'a FaceMesh,
        picked: &[u64],
        shape: EdgeShape,
        size: f64,
    ) -> Result<Self, Failed> {
        let normals: Vec<DVec3> = mesh.faces.iter().map(|f| mesh.face_normal(f)).collect();
        let ends: HashSet<u32> = picked
            .iter()
            .flat_map(|&k| <[u32; 2]>::from(edges::ends(k)))
            .collect();
        // Per vertex: Face, the vertex before and the vertex after.
        let mut around: HashMap<u32, Vec<(usize, u32, u32)>> = HashMap::new();
        for (fi, f) in mesh.faces.iter().enumerate() {
            for l in f.loops() {
                for i in 0..l.len() {
                    if ends.contains(&l[i]) {
                        let (p, q) = (l[(i + l.len() - 1) % l.len()], l[(i + 1) % l.len()]);
                        around.entry(l[i]).or_default().push((fi, p, q));
                    }
                }
            }
        }
        let mut fans = HashMap::new();
        for (v, faces) in around {
            let fan = Fan::new(&faces).ok_or_else(|| {
                let at = picked.iter().copied().filter(|&k| touches(k, v)).collect();
                (MANY, at)
            })?;
            fans.insert(v, fan);
        }
        let mut work = Work {
            mesh,
            normals,
            strips: Vec::new(),
            strip_of: HashMap::new(),
            later: Vec::new(),
            odd: HashSet::new(),
            fans,
            shape,
            size,
        };
        let mut sides: Vec<Side> = picked
            .iter()
            .map(|&k| work.side(k).ok_or((TOO_LARGE, vec![k])))
            .collect::<Result<_, _>>()?;
        let outer: HashMap<u64, bool> = sides.iter().map(|s| (s.key, s.outer)).collect();
        let now = work.first_round(picked, &outer)?;
        sides.retain(|s| now.contains(&s.key));
        // As many strips everywhere, so that they meet line by line.
        let count = match shape {
            EdgeShape::Chamfer => 1,
            EdgeShape::Rounding => {
                let step = TAU / f64::from(default_circle_segments(size));
                let count = |s: &Side| ((s.bend() / step - 1e-9).ceil() as usize).max(2);
                sides.iter().map(count).max().unwrap_or(2)
            }
        };
        for s in sides {
            work.strip_of.insert(s.key, work.strips.len());
            work.strips.push(s.strip(shape, size, count));
        }
        Ok(work)
    }

    /// The Faces beside the Edge `key`.
    fn side(&self, key: u64) -> Option<Side> {
        let (u, v) = edges::ends(key);
        let fan = self.fans.get(&u)?;
        let slot = fan.out.iter().position(|&w| w == v)?;
        let n = [slot, slot + 1].map(|i| self.normals[fan.face(i)]);
        let along = (self.at(v) - self.at(u)).try_normalize()?;
        Some(Side::new(key, [u, v], along, n))
    }

    fn at(&self, v: u32) -> DVec3 {
        self.mesh.vertices[v as usize]
    }

    /// Which Edges to do now; the rest goes to `later`.
    fn first_round(
        &mut self,
        picked: &[u64],
        outer: &HashMap<u64, bool>,
    ) -> Result<HashSet<u64>, Failed> {
        let index: HashMap<u64, usize> = picked.iter().copied().zip(0..).collect();
        // Edges that meet at a corner are done together.
        let mut parent: Vec<usize> = (0..picked.len()).collect();
        fn root(parent: &[usize], mut i: usize) -> usize {
            while parent[i] != i {
                i = parent[i];
            }
            i
        }
        // The odd Edge at a corner before the others, and the corner.
        let mut before: Vec<(usize, usize, u32)> = Vec::new();
        for (&v, fan) in &self.fans {
            let here: Vec<u64> = (fan.out.iter().map(|&w| edges::key(v, w)))
                .filter(|k| index.contains_key(k))
                .collect();
            let (out, inn): (Vec<u64>, Vec<u64>) = here.iter().partition(|k| outer[k]);
            let mut join = |same: &[u64]| {
                for w in same.windows(2) {
                    let (a, b) = (root(&parent, index[&w[0]]), root(&parent, index[&w[1]]));
                    parent[a] = b;
                }
            };
            join(&out);
            join(&inn);
            match (out.len(), inn.len()) {
                (0, _) | (_, 0) => {}
                (1, 2) if fan.out.len() == 3 => before.push((index[&out[0]], index[&inn[0]], v)),
                (2, 1) if fan.out.len() == 3 => before.push((index[&inn[0]], index[&out[0]], v)),
                (1, 1) if fan.out.len() == 3 => {
                    // A soft Edge cannot be picked.
                    let third = (0..3).find(|&i| !index.contains_key(&edges::key(v, fan.out[i])));
                    let third = third.expect("two of three");
                    let [f, g] = [third, third + 1].map(|i| self.normals[fan.face(i)]);
                    let soft = f.angle_between(g) <= SHARP_DEGREES.to_radians();
                    return Err((if soft { APART } else { MIXED }, here));
                }
                _ => return Err((MANY, here)),
            }
        }
        let waits: HashSet<usize> = before.iter().map(|&(_, b, _)| root(&parent, b)).collect();
        let now: HashSet<u64> = (picked.iter().enumerate())
            .filter(|(i, _)| !waits.contains(&root(&parent, *i)))
            .map(|(_, &k)| k)
            .collect();
        if now.is_empty() {
            return Err((
                "outer and inner edges meet at too many corners: pick fewer edges at once",
                Vec::new(),
            ));
        }
        for (a, _, v) in before {
            if now.contains(&picked[a]) {
                self.odd.insert(v);
            }
        }
        self.later = (picked.iter().copied())
            .filter(|k| !now.contains(k))
            .collect();
        Ok(now)
    }

    /// The new mesh, and the Edges that are left to do in it.
    fn run(&self, mut next_id: impl FnMut() -> EntityId) -> Result<(FaceMesh, Vec<u64>), Failed> {
        let mut out = Built {
            vertices: self.mesh.vertices.clone(),
            ..Default::default()
        };
        let mut corners: Vec<u32> = self.fans.keys().copied().collect();
        corners.sort_unstable();
        let colors = self.strip_colors();
        // One for each of the patches: that of the strips at the corner, unless they differ.
        let mut patch_colors = Vec::new();
        for v in corners {
            let fan = &self.fans[&v];
            let slots: Vec<Option<usize>> = (fan.out.iter())
                .map(|&w| self.strip_of.get(&edges::key(v, w)).copied())
                .collect();
            let picked: Vec<usize> = (0..slots.len()).filter(|&i| slots[i].is_some()).collect();
            if picked.is_empty() {
                continue;
            }
            let corner = Corner {
                work: self,
                v,
                at: self.at(v),
                fan,
                slots: &slots,
            };
            let made = match picked[..] {
                [s] => corner.run_out(s, &mut out),
                [a, b] => corner.mitre(a, b, &mut out),
                _ if picked.len() == fan.out.len() => corner.cap(&mut out),
                _ => Err(MANY),
            };
            made.map_err(|e| (e, self.picked_at(v)))?;
            let mut around = slots.iter().flatten().map(|&s| colors[s]);
            let first = around.next().flatten();
            let color = first.filter(|_| around.all(|c| c == first));
            patch_colors.resize(out.patches.len(), color);
        }
        self.end_at_walls(&mut out)?;
        self.check_lengths(&out)?;
        let changed = |v: &u32| self.fans.contains_key(v) || out.beside.contains(v);
        let mut faces = Vec::with_capacity(self.mesh.faces.len());
        // Where they are now and were before.
        let mut touched = Vec::new();
        for (fi, f) in self.mesh.faces.iter().enumerate() {
            if out.vanished.contains(&fi) {
                continue;
            }
            let mut f = f.clone();
            if !f.loops().flatten().any(changed) {
                faces.push(f);
                continue;
            }
            touched.push((faces.len(), fi));
            for ring in std::iter::once(&mut f.outer).chain(&mut f.holes) {
                *ring = ring
                    .iter()
                    .flat_map(|v| match out.corners.get(&(fi, *v)) {
                        Some(list) => list.clone(),
                        None => vec![*v],
                    })
                    .collect();
                drop_repeats(ring);
            }
            faces.push(f);
        }
        let mut rings: Vec<(Vec<u32>, Option<Color>)> = Vec::new();
        for (i, s) in self.strips.iter().enumerate() {
            let [from, to] = [false, true].map(|end| &out.ends[&(i, end)]);
            for k in 0..s.normals.len() {
                let ring = from[k].iter().chain(to[k].iter().rev()).copied();
                rings.push((ring.collect(), colors[i]));
            }
        }
        patch_colors.resize(out.patches.len(), None);
        rings.extend(out.patches.drain(..).zip(patch_colors));
        for (patch, color) in rings {
            let mut ring: Ring = patch.into_iter().collect();
            drop_repeats(&mut ring);
            // At a wall a strip can end before it is one.
            if ring.len() > 2 {
                faces.push(Face::new(next_id(), ring).with_color(color));
            }
        }
        let mesh = FaceMesh {
            vertices: out.vertices,
            faces,
        };
        for (now, fi) in touched {
            let shape = mesh.check_shape(&mesh.faces[now], self.normals[fi], FLAT);
            if shape.is_err() {
                let ring: HashSet<u32> = (self.mesh.faces[fi].loops().flatten().copied()).collect();
                let at = (self.strips.iter())
                    .filter(|s| ring.contains(&s.u) || ring.contains(&s.v))
                    .map(|s| edges::key(s.u, s.v));
                return Err((TOO_LARGE, at.collect()));
            }
        }
        let mut left: Vec<u64> = (self.later.iter())
            .filter(|k| !out.gone.contains(k))
            .map(|&k| {
                let (a, b) = edges::ends(k);
                let to = |v: u32, w: u32| *out.moved.get(&(v, w)).unwrap_or(&v);
                edges::key(to(a, b), to(b, a))
            })
            .collect();
        left.extend(out.around);
        Ok((mesh, left))
    }

    /// The color of each strip: that of the Faces on both sides if they have
    /// the same, else that of the Body.
    fn strip_colors(&self) -> Vec<Option<Color>> {
        if !self.mesh.has_face_colors() {
            return vec![None; self.strips.len()];
        }
        let mut left_of: HashMap<(u32, u32), Option<Color>> = HashMap::new();
        for f in &self.mesh.faces {
            for ring in f.loops() {
                let next = ring.iter().cycle().skip(1);
                left_of.extend(ring.iter().zip(next).map(|(a, b)| ((*a, *b), f.color)));
            }
        }
        let of = |a, b| left_of.get(&(a, b)).copied().flatten();
        (self.strips.iter())
            .map(|s| of(s.u, s.v).filter(|c| of(s.v, s.u) == Some(*c)))
            .collect()
    }

    fn picked_at(&self, v: u32) -> Vec<u64> {
        let strips = self.strips.iter().filter(|s| s.u == v || s.v == v);
        strips.map(|s| edges::key(s.u, s.v)).collect()
    }

    /// Fails where an Edge would be shorter than nothing.
    fn check_lengths(&self, out: &Built) -> Result<(), Failed> {
        let p = |v: u32| out.vertices[v as usize];
        for (i, s) in self.strips.iter().enumerate() {
            let [from, to] = [false, true].map(|end| &out.ends[&(i, end)]);
            let long = |a: u32, b: u32| (p(b) - p(a)).dot(s.along) > MERGE_TOLERANCE;
            let dead = |line: usize| out.dead.contains(&(i, line));
            let good = (from.iter().zip(to).enumerate()).all(|(k, (a, b))| {
                (dead(k) || long(a[0], b[0]))
                    && (dead(k + 1) || long(a[a.len() - 1], b[b.len() - 1]))
            });
            if !good {
                return Err((TOO_LARGE, vec![edges::key(s.u, s.v)]));
            }
        }
        for (&(v, w), &new) in &out.moved {
            let other = *out.moved.get(&(w, v)).unwrap_or(&w);
            let was = (self.at(w) - self.at(v)).normalize_or_zero();
            if (p(other) - p(new)).dot(was) <= MERGE_TOLERANCE {
                let mut at = self.picked_at(v);
                at.extend(self.picked_at(w));
                return Err((TOO_LARGE, at));
            }
        }
        Ok(())
    }
}

/// Takes out what stands in a ring twice in a row.
fn drop_repeats(ring: &mut Ring) {
    ring.dedup();
    while ring.len() > 1 && ring.first() == ring.last() {
        ring.pop();
    }
}

fn touches(key: u64, v: u32) -> bool {
    let (a, b) = edges::ends(key);
    a == v || b == v
}

/// A picked Edge and the two Faces beside it.
struct Side {
    key: u64,
    u: u32,
    v: u32,
    along: DVec3,
    outer: bool,
    /// Normals of the Faces left and right of it.
    n: [DVec3; 2],
    /// In each Face, away from the Edge.
    into: [DVec3; 2],
}

impl Side {
    fn new(key: u64, [u, v]: [u32; 2], along: DVec3, n: [DVec3; 2]) -> Side {
        let into = [n[0].cross(along), -n[1].cross(along)];
        Side {
            key,
            u,
            v,
            along,
            outer: into[0].dot(n[1]) < 0.0,
            n,
            into,
        }
    }

    /// By how much the surface bends here.
    fn bend(&self) -> f64 {
        self.n[0].angle_between(self.n[1])
    }

    fn strip(self, shape: EdgeShape, size: f64, count: usize) -> Strip {
        let lines: Vec<DVec3> = match shape {
            EdgeShape::Chamfer => self.into.map(|d| d * size).to_vec(),
            EdgeShape::Rounding => {
                let back = size * (self.bend() / 2.0).tan();
                let out = match self.outer {
                    true => size,
                    false => -size,
                };
                let center = self.into[0] * back - self.n[0] * out;
                (0..=count)
                    .map(|k| match k {
                        0 => self.into[0] * back,
                        k if k == count => self.into[1] * back,
                        k => {
                            let t = k as f64 / count as f64;
                            center + slerp(self.n[0], self.n[1], t) * out
                        }
                    })
                    .collect()
            }
        };
        let normals = (lines.windows(2))
            .map(|l| (l[1] - l[0]).cross(self.along).normalize_or_zero())
            .collect();
        Strip {
            u: self.u,
            v: self.v,
            along: self.along,
            outer: self.outer,
            lines,
            normals,
            sides: self.n,
        }
    }
}

/// The direction at `t` on the way from `a` to `b`, both of length 1.
fn slerp(a: DVec3, b: DVec3, t: f64) -> DVec3 {
    let angle = a.cross(b).length().atan2(a.dot(b));
    if angle < 1e-9 {
        return a;
    }
    (a * ((1.0 - t) * angle).sin() + b * (t * angle).sin()).normalize()
}

impl Fan {
    fn new(around: &[(usize, u32, u32)]) -> Option<Fan> {
        let (mut faces, mut out) = (Vec::new(), Vec::new());
        let mut at = around[0];
        loop {
            faces.push(at.0);
            out.push(at.2);
            at = *around.iter().find(|x| x.1 == at.2)?;
            if at == around[0] {
                break;
            }
            if faces.len() == around.len() {
                return None;
            }
        }
        // Else other Faces touch the vertex, or one comes to it twice.
        let once: HashSet<&usize> = faces.iter().collect();
        (once.len() == around.len()).then_some(Fan { faces, out })
    }

    fn face(&self, i: usize) -> usize {
        self.faces[i % self.faces.len()]
    }
}

/// What the corners give, over the old vertices and new ones.
#[derive(Default)]
struct Built {
    vertices: Vec<DVec3>,
    /// What stands in a Face in place of a vertex.
    corners: HashMap<(usize, u32), Vec<u32>>,
    /// The ends of each strip, at its `v` if true: per flat strip the points
    /// from its first line to its second.
    ends: HashMap<(usize, bool), Vec<Vec<u32>>>,
    /// Where an Edge that is not picked now ends: at its first vertex, on the
    /// way to its second.
    moved: HashMap<(u32, u32), u32>,
    /// Faces that fill corners.
    patches: Vec<Vec<u32>>,
    /// Edges the later ones run along, around what was made here.
    around: Vec<u64>,
    /// Lines of strips that end behind a wall before they begin.
    dead: HashSet<(usize, usize)>,
    /// Vertices at walls that change without being an end of a picked Edge.
    beside: HashSet<u32>,
    /// Faces and Edges that are no longer there.
    vanished: HashSet<usize>,
    gone: HashSet<u64>,
}

impl Built {
    fn add(&mut self, p: DVec3) -> u32 {
        self.vertices.push(p);
        self.vertices.len() as u32 - 1
    }
}

/// An end of picked Edges.
struct Corner<'a> {
    work: &'a Work<'a>,
    v: u32,
    at: DVec3,
    fan: &'a Fan,
    /// The strip of each slot.
    slots: &'a [Option<usize>],
}

impl Corner<'_> {
    fn count(&self) -> usize {
        self.fan.faces.len()
    }

    /// The direction of the Edge of slot `s`, away from here.
    fn dir(&self, s: usize) -> DVec3 {
        let w = self.fan.out[s % self.count()];
        (self.work.at(w) - self.at).normalize_or_zero()
    }

    fn normal(&self, face: usize) -> DVec3 {
        self.work.normals[self.fan.face(face)]
    }

    fn strip(&self, s: usize) -> (&Strip, bool) {
        let strip = &self.work.strips[self.slots[s % self.count()].expect("a picked slot")];
        (strip, strip.v == self.v)
    }

    /// The lines of slot `s`, from its Face `s` to its Face `s + 1`.
    fn lines(&self, s: usize) -> Vec<DVec3> {
        let (strip, at_v) = self.strip(s);
        let mut lines = strip.lines.clone();
        if at_v {
            lines.reverse();
        }
        lines
    }

    fn strip_normals(&self, s: usize) -> Vec<DVec3> {
        let (strip, at_v) = self.strip(s);
        let mut normals = strip.normals.clone();
        if at_v {
            normals.reverse();
        }
        normals
    }

    /// Notes where the strips of slot `s` end, given in the order of [`Self::lines`].
    fn end(&self, s: usize, mut runs: Vec<Vec<u32>>, out: &mut Built) {
        let (_, at_v) = self.strip(s);
        if at_v {
            runs.reverse();
            runs.iter_mut().for_each(|r| r.reverse());
        }
        let strip = self.slots[s % self.count()].expect("a picked slot");
        out.ends.insert((strip, at_v), runs);
    }

    fn face_corner(&self, face: usize, list: Vec<u32>, out: &mut Built) {
        out.corners.insert((self.fan.face(face), self.v), list);
    }

    fn moved(&self, s: usize, to: u32, out: &mut Built) {
        let w = self.fan.out[s % self.count()];
        out.moved.insert((self.v, w), to);
    }

    /// How far along the Edge of slot `s` the points `p` (from here) and the
    /// ray in slot `s` part, and how far out the nearest point of the ray is.
    fn off_edge(&self, p: DVec3, s: usize) -> (f64, f64) {
        let d = self.dir(s);
        let along = p.dot(d);
        ((p - d * along).length(), along)
    }

    /// A single picked Edge: its lines run on to the Faces at its end.
    fn run_out(&self, s: usize, out: &mut Built) -> Result<(), Bad> {
        let m = self.count();
        if m < 3 {
            return Err(MANY);
        }
        let along = self.dir(s);
        let mut lines = self.lines(s);
        // From the Face s + 1 through those at the end to the Face s.
        lines.reverse();
        let last = m - 3; // of the Faces at the end, s + 2 + j
        let mut j = 0;
        let mut lists: Vec<Vec<u32>> = vec![Vec::new()];
        let mut runs: Vec<Vec<u32>> = Vec::new();
        for k in 0..lines.len() {
            if k > 0 {
                // Edges between those Faces on the way from the line before.
                while j < last {
                    let slot = s + 2 + j;
                    let d = self.dir(slot);
                    let flat = d - along * d.dot(along);
                    let Some((t, reach)) = crossing(lines[k - 1], lines[k], flat, along) else {
                        break;
                    };
                    let step = lines[k].distance(lines[k - 1]);
                    if reach <= 0.0 || t * step > step - SAME {
                        break;
                    }
                    if t * step < -SAME {
                        return Err(MANY);
                    }
                    let p = out.add(self.at + d * reach);
                    self.moved(slot, p, out);
                    lists[j].push(p);
                    runs[k - 1].push(p);
                    lists.push(vec![p]);
                    j += 1;
                }
            }
            let n = self.normal(s + 2 + j);
            let slope = n.dot(along);
            if slope.abs() < 1e-6 {
                return Err(
                    "an edge ends at a face that runs along it: pick another edge there, too",
                );
            }
            let p = self.at + lines[k] - along * (n.dot(lines[k]) / slope);
            let p = out.add(p);
            lists[j].push(p);
            if k > 0 {
                runs[k - 1].push(p);
            }
            if k + 1 < lines.len() {
                runs.push(vec![p]);
            }
            // The line may meet an Edge between two of the Faces itself.
            if j < last && k > 0 && k + 1 < lines.len() {
                let here = out.vertices[p as usize] - self.at;
                let (off, reach) = self.off_edge(here, s + 2 + j);
                if off < SAME && reach > 0.0 {
                    self.moved(s + 2 + j, p, out);
                    lists.push(vec![p]);
                    j += 1;
                }
            }
        }
        if j != last {
            return Err(MANY);
        }
        let (start, stop) = (runs[0][0], *runs[runs.len() - 1].last().expect("two ends"));
        self.face_corner(s + 1, vec![start], out);
        self.face_corner(s, vec![stop], out);
        self.moved(s + 1, start, out);
        self.moved(s + m - 1, stop, out);
        if self.work.odd.contains(&self.v) {
            let list = &lists[0];
            out.around
                .extend(list.windows(2).map(|w| edges::key(w[0], w[1])));
        }
        for (j, list) in lists.into_iter().enumerate() {
            self.face_corner(s + 2 + j, list, out);
        }
        runs.reverse();
        runs.iter_mut().for_each(|r| r.reverse());
        self.end(s, runs, out);
        Ok(())
    }

    /// Two picked Edges, in slots `a` and `b`.
    fn mitre(&self, a: usize, b: usize, out: &mut Built) -> Result<(), Bad> {
        let m = self.count();
        // How many Faces lie from a to b and from b on to a.
        let (one, two) = (b - a, m - (b - a));
        if one > 2 || two > 2 {
            return Err(MANY);
        }
        if let Some(points) = self.pairs(a, b, one, two) {
            let x: Vec<u32> = points.iter().map(|p| out.add(self.at + *p)).collect();
            let runs = |x: &[u32]| x.windows(2).map(<[u32]>::to_vec).collect::<Vec<_>>();
            self.end(b, runs(&x), out);
            let back: Vec<u32> = x.iter().rev().copied().collect();
            self.end(a, runs(&back), out);
            for (first, faces, p) in [(a + 1, one, x[0]), (b + 1, two, x[x.len() - 1])] {
                for f in 0..faces {
                    self.face_corner(first + f, vec![p], out);
                }
                if faces == 2 {
                    self.moved(first, p, out);
                }
            }
            return Ok(());
        }
        match (one, two) {
            (1, 2) => self.march(a, b, out),
            (2, 1) => self.march(b, a, out),
            _ => Err(MANY),
        }
    }

    /// Where the lines of slots `a` and `b` meet one by one, seen from here
    /// and starting with the Faces from `a` to `b`; `None` if they miss each
    /// other or the Edge between two Faces there.
    fn pairs(&self, a: usize, b: usize, one: usize, two: usize) -> Option<Vec<DVec3>> {
        let mut la = self.lines(a);
        la.reverse();
        let lb = self.lines(b);
        let (da, db) = (self.dir(a), self.dir(b));
        let last = lb.len() - 1;
        // An Edge between the Faces of either side.
        let between = |line: usize| match line {
            0 if one == 2 => Some(a + 1),
            l if l == last && two == 2 => Some(b + 1),
            _ => None,
        };
        if da.cross(db).length() < 1e-9 {
            if da.dot(db) > 0.0 || la.iter().zip(&lb).any(|(p, q)| p.distance(*q) > EXACT) {
                return None;
            }
            // Straight on. Lines on the Faces end at an Edge drawn there.
            let shift = |line: usize| match between(line) {
                None => Some(0.0),
                Some(slot) => {
                    let p = nearest([lb[line], db], [DVec3::ZERO, self.dir(slot)])?;
                    (p[0].distance(p[1]) < EXACT).then(|| (p[0] - lb[line]).dot(db))
                }
            };
            let (s0, s1) = (shift(0)?, shift(last)?);
            let at = |k: usize| lb[k] + db * (s0 + (s1 - s0) * k as f64 / last as f64);
            return Some((0..=last).map(at).collect());
        }
        (0..=last)
            .map(|k| {
                let [p, q] = nearest([la[k], da], [lb[k], db])?;
                let mid = (p + q) / 2.0;
                let on_edge = between(k).is_none_or(|slot| self.off_edge(mid, slot).0 < EXACT);
                (p.distance(q) < EXACT && on_edge).then_some(mid)
            })
            .collect()
    }

    /// The seam of the strips of slots `a` and `b`, which share the Face
    /// `a + 1`: plane by plane from there to the Edge between the Faces
    /// `b + 1` and `a`. The one that comes to its Face first runs on beside
    /// the other on that.
    fn march(&self, a: usize, b: usize, out: &mut Built) -> Result<(), Bad> {
        let mut la = self.lines(a);
        let mut na = self.strip_normals(a);
        la.reverse();
        na.reverse();
        na.push(self.normal(a));
        let lb = self.lines(b);
        let mut nb = self.strip_normals(b);
        nb.push(self.normal(b + 1));
        let sides = [(la, na, self.dir(a)), (lb, nb, self.dir(b))];
        let n = sides[0].0.len() - 1;
        let [p, q] =
            nearest([sides[0].0[0], sides[0].2], [sides[1].0[0], sides[1].2]).ok_or(MANY)?;
        let mut at = (p + q) / 2.0;
        let mut points = vec![out.add(self.at + at)];
        // Per side: the strip the seam is on, and where it came to each.
        let mut on = [0, 0];
        let mut reached = [vec![0], vec![0]];
        while on != [n, n] {
            let dir = (sides[0].1[on[0]].cross(sides[1].1[on[1]]))
                .try_normalize()
                .ok_or(MANY)?;
            // How far to the next line of each side, and how fast.
            let next = [0, 1].map(|i| {
                let (lines, _, along) = &sides[i];
                let k = on[i];
                (k < n).then(|| {
                    let across = lines[k + 1] - lines[k];
                    let across = (across - *along * across.dot(*along)).normalize_or_zero();
                    ((lines[k + 1] - at).dot(across), dir.dot(across))
                })
            });
            let sign = match next[0].or(next[1]).expect("not at the end").1 > 0.0 {
                true => 1.0,
                false => -1.0,
            };
            let mut ways = [f64::INFINITY; 2];
            for i in 0..2 {
                if let Some((left, speed)) = next[i] {
                    if speed * sign < 1e-9 {
                        return Err(TOO_LARGE);
                    }
                    ways[i] = left / (speed * sign);
                }
            }
            let way = ways[0].min(ways[1]);
            let both = (ways[0] - ways[1]).abs() < SAME;
            at += dir * sign * if both { (ways[0] + ways[1]) / 2.0 } else { way };
            points.push(out.add(self.at + at));
            for i in 0..2 {
                if both || ways[i] == way {
                    on[i] += 1;
                    reached[i].push(points.len() - 1);
                }
            }
        }
        let [ra, rb] = reached;
        let runs = |r: &[usize]| -> Vec<Vec<u32>> {
            r.windows(2).map(|w| points[w[0]..=w[1]].to_vec()).collect()
        };
        let mut back = runs(&ra);
        back.reverse();
        back.iter_mut().for_each(|r| r.reverse());
        self.end(a, back, out);
        self.end(b, runs(&rb), out);
        self.face_corner(a + 1, vec![points[0]], out);
        self.face_corner(b + 1, points[rb[n]..].to_vec(), out);
        let mut list = points[ra[n]..].to_vec();
        list.reverse();
        self.face_corner(a, list, out);
        self.moved(b + 1, points[points.len() - 1], out);
        Ok(())
    }

    /// All Edges here are picked: a flat Face or a piece of a sphere between
    /// the new corners of the Faces.
    fn cap(&self, out: &mut Built) -> Result<(), Bad> {
        let m = self.count();
        let mut corners = Vec::with_capacity(m);
        for i in 0..m {
            let before = (self.lines(i + m - 1), self.dir(i + m - 1));
            let after = (self.lines(i), self.dir(i));
            let (p, q) = (before.0[before.0.len() - 1], after.0[0]);
            corners.push(match nearest([p, before.1], [q, after.1]) {
                Some([p, q]) if p.distance(q) < FLAT => (p + q) / 2.0,
                None if p.distance(q) < FLAT => p,
                _ => return Err(MANY),
            });
        }
        match self.work.shape {
            EdgeShape::Chamfer => self.flat_cap(&corners, out),
            EdgeShape::Rounding => self.round_cap(&corners, out),
        }
    }

    fn flat_cap(&self, corners: &[DVec3], out: &mut Built) -> Result<(), Bad> {
        let m = corners.len();
        let x: Vec<u32> = corners.iter().map(|p| out.add(self.at + *p)).collect();
        for i in 0..m {
            self.face_corner(i, vec![x[i]], out);
            self.end(i, vec![vec![x[i], x[(i + 1) % m]]], out);
        }
        let pts: Vec<DVec3> = corners.iter().rev().copied().collect();
        let normal = crate::mesh::polygon_normal(&pts);
        let flat = pts
            .iter()
            .all(|p| (*p - pts[0]).dot(normal).abs() < MERGE_TOLERANCE);
        if flat {
            out.patches.push(x.into_iter().rev().collect());
            return Ok(());
        }
        if m != 4 {
            return Err(MANY);
        }
        // Folded so that an outer corner bulges and an inner one is hollow.
        let n = (corners[2] - corners[0]).cross(corners[1] - corners[0]);
        let bulges = (corners[3] - corners[0]).dot(n) < 0.0;
        let (outer, s) = (self.strip(0).0.outer, |i: usize| x[i % 4]);
        let i = usize::from(bulges != outer);
        out.patches.push(vec![s(i + 2), s(i + 1), s(i)]);
        out.patches.push(vec![s(i + 4), s(i + 3), s(i + 2)]);
        Ok(())
    }

    fn round_cap(&self, corners: &[DVec3], out: &mut Built) -> Result<(), Bad> {
        let m = corners.len();
        let radius = match self.strip(0).0.outer {
            true => self.work.size,
            false => -self.work.size,
        };
        let center = |i: usize| corners[i] - self.normal(i) * radius;
        let first = center(0);
        if (1..m).all(|i| center(i).distance(first) < FLAT) {
            let x: Vec<u32> = corners.iter().map(|p| out.add(self.at + *p)).collect();
            let arcs: Vec<Vec<u32>> = (0..m)
                .map(|i| self.arc(i, first, [x[i], x[(i + 1) % m]], out))
                .collect();
            for (i, x) in x.iter().enumerate() {
                self.face_corner(i, vec![*x], out);
            }
            let ball = Ball {
                center: self.at + first,
                radius,
            };
            if m == 3 {
                let back: Vec<u32> = arcs[2].iter().rev().copied().collect();
                ball.triangle([&arcs[0], &back, &arcs[1]], out);
                return Ok(());
            }
            let sum: DVec3 = (0..m).map(|i| self.normal(i)).sum();
            let middle = sum.try_normalize().ok_or(MANY)?;
            let count = arcs[0].len() - 1;
            let top = out.add(ball.at(middle));
            let spokes: Vec<Vec<u32>> = (0..m)
                .map(|i| ball.arc(middle, self.normal(i), [top, x[i]], count, out))
                .collect();
            for i in 0..m {
                ball.triangle([&spokes[i], &spokes[(i + 1) % m], &arcs[i]], out);
            }
            return Ok(());
        }
        if m != 4 {
            return Err(MANY);
        }
        // A ball does not touch all four Faces at once: it rolls from the
        // corner of three to that of the other three, touching two opposite
        // Faces on the way.
        let touching = |i: usize| {
            let rows = DMat3::from_cols(self.normal(i), self.normal(i + 1), self.normal(i + 2));
            let rows = rows.transpose();
            (rows.determinant().abs() > 1e-9).then(|| rows.inverse() * DVec3::splat(-radius))
        };
        let clear = |i: usize| {
            touching(i).filter(|c| {
                let depth = -self.normal(i + 3).dot(*c) * radius.signum();
                depth > radius.abs()
            })
        };
        let s = (0..2)
            .find(|&i| clear(i).is_some() && clear(i + 2).is_some())
            .ok_or(MANY)?;
        let centers = [clear(s).expect("found"), clear(s + 2).expect("found")];
        let foot = |c: DVec3, face: usize| self.at + c + self.normal(face) * radius;
        let mut halves = Vec::new();
        for (h, c) in centers.into_iter().enumerate() {
            // Touches the Faces f, f + 1 and f + 2.
            let f = s + 2 * h;
            let x = [0, 1, 2].map(|i| out.add(foot(c, f + i)));
            let ball = Ball {
                center: self.at + c,
                radius,
            };
            let one = self.arc(f, c, [x[0], x[1]], out);
            let two = self.arc(f + 1, c, [x[1], x[2]], out);
            let count = one.len() - 1;
            let across = ball.arc(self.normal(f), self.normal(f + 2), [x[0], x[2]], count, out);
            ball.triangle([&one, &across, &two], out);
            self.face_corner(f + 1, vec![x[1]], out);
            halves.push((x, across));
        }
        let [(xa, a), (xb, b)] = &halves[..] else {
            unreachable!()
        };
        self.face_corner(s, vec![xb[2], xa[0]], out);
        self.face_corner(s + 2, vec![xa[2], xb[0]], out);
        // Between them, from the Face s + 2 to the Face s.
        let count = a.len() - 1;
        for k in 0..count {
            let (p, q) = (a[count - k], a[count - k - 1]);
            out.patches.push(vec![p, q, b[k + 1], b[k]]);
        }
        Ok(())
    }

    /// The end of the strips of slot `s` around a ball at `center` (from
    /// here), between the points `ends` on the two Faces.
    fn arc(&self, s: usize, center: DVec3, ends: [u32; 2], out: &mut Built) -> Vec<u32> {
        let (lines, dir) = (self.lines(s), self.dir(s));
        let along = dir * center.dot(dir);
        let last = lines.len() - 1;
        let arc: Vec<u32> = (0..=last)
            .map(|k| match k {
                0 => ends[0],
                k if k == last => ends[1],
                k => out.add(self.at + lines[k] + along),
            })
            .collect();
        self.end(s, arc.windows(2).map(<[u32]>::to_vec).collect(), out);
        arc
    }
}

/// The ball that rounds a corner; its radius is negative for an inner corner,
/// where the surface faces its center.
struct Ball {
    center: DVec3,
    radius: f64,
}

impl Ball {
    fn at(&self, dir: DVec3) -> DVec3 {
        self.center + dir * self.radius
    }

    fn dir(&self, p: DVec3) -> DVec3 {
        ((p - self.center) / self.radius).normalize_or_zero()
    }

    /// The arc from `a` to `b` in `count` steps, whose ends are there already.
    fn arc(&self, a: DVec3, b: DVec3, ends: [u32; 2], count: usize, out: &mut Built) -> Vec<u32> {
        (0..=count)
            .map(|k| match k {
                0 => ends[0],
                k if k == count => ends[1],
                k => out.add(self.at(slerp(a, b, k as f64 / count as f64))),
            })
            .collect()
    }

    /// Fills the spherical triangle between two `sides` from the same tip and
    /// the side across from it, which runs from the end of the first to the
    /// end of the second.
    fn triangle(&self, [left, right, across]: [&[u32]; 3], out: &mut Built) {
        let count = across.len() - 1;
        let mut row = vec![left[0]];
        for j in 1..=count {
            let next = match j == count {
                true => across.to_vec(),
                false => {
                    let [a, b] = [left[j], right[j]].map(|v| self.dir(out.vertices[v as usize]));
                    self.arc(a, b, [left[j], right[j]], j, out)
                }
            };
            for i in 0..j {
                out.patches.push(vec![row[i], next[i + 1], next[i]]);
                if i + 1 < j {
                    out.patches.push(vec![next[i + 1], row[i], row[i + 1]]);
                }
            }
            row = next;
        }
    }
}

/// The points nearest to each other on two lines, each a point and a unit
/// direction; `None` if they are parallel.
fn nearest([p, d]: [DVec3; 2], [q, e]: [DVec3; 2]) -> Option<[DVec3; 2]> {
    let n = d.cross(e);
    let len2 = n.length_squared();
    if len2 < 1e-18 {
        return None;
    }
    let w = q - p;
    let s = w.cross(e).dot(n) / len2;
    let t = w.cross(d).dot(n) / len2;
    Some([p + d * s, q + e * t])
}

/// Where the segment `a`–`b` crosses the line from the origin along `ray`,
/// all at right angles to `axis`: how far along each, as a share of its length.
fn crossing(a: DVec3, b: DVec3, ray: DVec3, axis: DVec3) -> Option<(f64, f64)> {
    let cross = |p: DVec3, q: DVec3| p.cross(q).dot(axis);
    let d = b - a;
    let det = cross(d, ray);
    if det.abs() < 1e-12 {
        return None;
    }
    Some((-cross(a, ray) / det, -cross(a, d) / det))
}

/// The largest bend between Edges that still count as one run.
fn runs_on(from: DVec3, to: DVec3) -> bool {
    from.angle_between(to) < SHARP_DEGREES.to_radians()
}

/// Which Edges of a Body can be picked, and which belong together.
pub struct SharpEdges<'a> {
    mesh: &'a FaceMesh,
    edges: &'a [[u32; 2]],
    /// The sharp Edges at every vertex.
    at: HashMap<u32, Vec<usize>>,
}

impl<'a> SharpEdges<'a> {
    /// `edges`: the sharp ones, from [`Cached::feature_edges`](crate::cache::Cached::feature_edges).
    pub fn new(mesh: &'a FaceMesh, edges: &'a [[u32; 2]]) -> Self {
        let mut at: HashMap<u32, Vec<usize>> = HashMap::new();
        for (i, e) in edges.iter().enumerate() {
            for v in e {
                at.entry(*v).or_default().push(i);
            }
        }
        SharpEdges { mesh, edges, at }
    }

    /// The Edge `edge` with those that run on from it softly, such as all of a
    /// round rim.
    pub fn run(&self, edge: usize) -> Vec<usize> {
        let p = |v: u32| self.mesh.vertices[v as usize];
        let mut found = vec![edge];
        let mut seen: HashSet<usize> = [edge].into();
        for start in 0..2 {
            let mut v = self.edges[edge][start];
            let mut dir = p(v) - p(self.edges[edge][1 - start]);
            let far = |i: usize, v: u32| self.edges[i][usize::from(self.edges[i][0] == v)];
            loop {
                let next = (self.at[&v].iter().copied())
                    .map(|i| (i, p(far(i, v)) - p(v)))
                    .filter(|(i, d)| !seen.contains(i) && runs_on(dir, *d))
                    .min_by(|a, b| dir.angle_between(a.1).total_cmp(&dir.angle_between(b.1)));
                let Some((i, d)) = next else { break };
                seen.insert(i);
                found.push(i);
                (v, dir) = (far(i, v), d);
            }
        }
        found
    }

    /// The runs of all Edges, each Edge in one.
    pub fn runs(&self) -> Vec<Vec<usize>> {
        self.runs_from(0..self.edges.len())
    }

    /// The runs of the sharp Edges of the Face `face`.
    pub fn runs_of_face(&self, face: &Face) -> Vec<Vec<usize>> {
        let around: HashSet<u64> = face
            .loops()
            .flat_map(|l| (0..l.len()).map(|i| edges::key(l[i], l[(i + 1) % l.len()])))
            .collect();
        let ours = |&i: &usize| {
            let [a, b] = self.edges[i];
            around.contains(&edges::key(a, b))
        };
        self.runs_from((0..self.edges.len()).filter(ours))
    }

    fn runs_from(&self, edges: impl Iterator<Item = usize>) -> Vec<Vec<usize>> {
        let mut seen = HashSet::new();
        let mut runs = Vec::new();
        for i in edges {
            if !seen.contains(&i) {
                let run = self.run(i);
                seen.extend(run.iter().copied());
                runs.push(run);
            }
        }
        runs
    }

    /// The Edge nearest to `p`, and how far away it is.
    pub fn nearest(&self, p: DVec3) -> Option<(usize, f64)> {
        let distance = |e: &[u32; 2]| {
            let [a, b] = e.map(|v| self.mesh.vertices[v as usize]);
            let d = b - a;
            let t = ((p - a).dot(d) / d.length_squared()).clamp(0.0, 1.0);
            p.distance(a + d * t)
        };
        (self.edges.iter().map(distance).enumerate()).min_by(|a, b| a.1.total_cmp(&b.1))
    }
}
