//! Uniting parts of one mesh that pass through each other.
//!
//! Material is where any of the parts is, so what they form together is
//! clear, and a boolean gives it one surface. Not clear, and left as it is:
//! a surface that passes through itself, a hole that sticks out of its part,
//! and parts that overlap by a hair, which are rather meant to touch.

use std::collections::{HashMap, HashSet};

use crate::boolean::{BooleanKernel, BooleanOp, ManifoldKernel, TaggedMesh};
use crate::import::TriMesh;

/// Overlaps thinner than this on average, in millimetres, can come from round
/// shapes with other corners or from a tight fit.
const HAIR: f64 = 0.05;

/// No more triangles than this go into booleans during one repair, about
/// a minute of work.
const MAX_WORK: usize = 20_000_000;

/// Some parts and what they form together.
struct Lump {
    mesh: TriMesh,
    volume: f64,
    area: f64,
}

impl Lump {
    fn new(mesh: TriMesh) -> Self {
        let (mut volume, mut area) = (0.0, 0.0);
        // Measured from a corner of its own, small volumes far out stay exact.
        let o = mesh.vertices[0];
        for t in 0..mesh.triangles.len() {
            let [a, b, c] = mesh.corners(t).map(|p| p - o);
            volume += a.dot(b.cross(c)) / 6.0;
            area += (b - a).cross(c - a).length() / 2.0;
        }
        Lump { mesh, volume, area }
    }

    fn size(&self) -> usize {
        self.mesh.triangles.len()
    }

    /// Both as one; `None` if that is not clear or does not work out.
    fn united(&self, o: &Lump) -> Option<Lump> {
        let tagged = |m: &TriMesh, first: usize| TaggedMesh {
            vertices: m.vertices.clone(),
            triangles: m.triangles.clone(),
            // Every triangle counts as a Face, so none is merged away.
            tags: (0..m.triangles.len()).map(|t| (first + t) as u32).collect(),
        };
        let (a, b) = (tagged(&self.mesh, 0), tagged(&o.mesh, self.size()));
        let r = ManifoldKernel.apply(&a, &b, BooleanOp::Union).ok()?;
        if r.triangles.is_empty() {
            return None;
        }
        let one = Lump::new(TriMesh {
            vertices: r.vertices,
            colors: (r.tags.iter())
                .map(|&tag| match (tag as usize).checked_sub(self.size()) {
                    Some(t) => o.mesh.color(t),
                    None => self.mesh.color(tag as usize),
                })
                .collect(),
            triangles: r.triangles,
        });
        // What both have in common, by its volume and its surface.
        let volume = self.volume + o.volume - one.volume;
        let area = self.area + o.area - one.area;
        let thick = volume > 0.0 && 2.0 * volume >= HAIR * area;
        let whole = one.volume >= self.volume.max(o.volume) * (1.0 - 1e-9);
        (thick && whole && one.mesh.is_closed() && one.mesh.crossings().is_empty()).then_some(one)
    }
}

impl TriMesh {
    /// Unites closed parts that pass through each other where the result is
    /// clear. Everything else stays as it is. Returns whether anything changed.
    pub(crate) fn unite_crossing_parts(&mut self) -> bool {
        if self.crossings().is_empty() {
            return false;
        }
        let parts = self.clone().parts();
        let mut part_of = vec![0; parts.mesh.triangles.len()];
        for (p, tris) in parts.parts.iter().enumerate() {
            tris.iter().for_each(|&t| part_of[t] = p);
        }
        let mut alone: HashSet<usize> = (parts.closed..parts.parts.len()).collect();
        let mut pairs: Vec<[usize; 2]> = Vec::new();
        for c in parts.mesh.crossings() {
            let mut pair = c.tris.map(|t| part_of[t as usize]);
            pair.sort_unstable();
            match pair[0] == pair[1] {
                true => _ = alone.insert(pair[0]),
                false => pairs.push(pair),
            }
        }
        // Small ones first, so that large ones take part in few booleans.
        let size = |p: usize| parts.parts[p].len();
        pairs.sort_unstable_by_key(|&[a, b]| (size(a) + size(b), a, b));
        pairs.dedup();
        pairs.retain(|pair| !pair.iter().any(|p| alone.contains(p)));

        let paired: HashSet<usize> = pairs.iter().flatten().copied().collect();
        let mut lumps: HashMap<usize, Lump> = HashMap::new();
        for (p, mesh) in parts.meshes().enumerate() {
            if paired.contains(&p) {
                // Open pieces inside, or Edges that belong to several.
                match mesh.is_closed() {
                    true => _ = lumps.insert(p, Lump::new(mesh)),
                    false => _ = alone.insert(p),
                }
            }
        }
        pairs.retain(|pair| !pair.iter().any(|p| alone.contains(p)));
        // The lump each part is in, named after one of its parts.
        let mut lump_of: Vec<usize> = (0..parts.parts.len()).collect();
        let mut work = 0;
        for pair in pairs {
            let [a, b] = pair.map(|p| lump_of[p]);
            if a == b {
                continue;
            }
            work += lumps[&a].size() + lumps[&b].size();
            if work > MAX_WORK {
                break;
            }
            if let Some(one) = lumps[&a].united(&lumps[&b]) {
                lumps.insert(a, one);
                lumps.remove(&b);
                lump_of.iter_mut().filter(|l| **l == b).for_each(|l| *l = a);
            }
        }
        let count = |l: usize| lump_of.iter().filter(|x| **x == l).count();
        lumps.retain(|&l, _| count(l) > 1);
        if lumps.is_empty() {
            return false;
        }
        let mut out = TriMesh {
            vertices: parts.mesh.vertices.clone(),
            ..Default::default()
        };
        for (t, tri) in parts.mesh.triangles.iter().enumerate() {
            if !lumps.contains_key(&lump_of[part_of[t]]) {
                out.push(*tri, parts.mesh.color(t));
            }
        }
        let mut lumps: Vec<(usize, Lump)> = lumps.into_iter().collect();
        lumps.sort_unstable_by_key(|(l, _)| *l);
        for (_, l) in lumps {
            let first = out.vertices.len() as u32;
            out.vertices.extend_from_slice(&l.mesh.vertices);
            for (t, tri) in l.mesh.triangles.iter().enumerate() {
                out.push(tri.map(|i| i + first), l.mesh.color(t));
            }
        }
        out.compact();
        *self = out;
        true
    }
}
