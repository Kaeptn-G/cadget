//! Triangle meshes from outside (STL): clean-up, hole filling, and the two
//! kinds of Body they become.
//!
//! An imported mesh is welded on the merge-tolerance grid, degenerate and
//! duplicate triangles are dropped and the triangles are turned to face
//! outward consistently. A closed mesh whose coplanar triangles merge into
//! far fewer Faces becomes an Editable Body; anything else a Mesh Body,
//! whose Faces are single triangles.

use std::collections::{HashMap, VecDeque};

use glam::DVec3;

use crate::boolean::{TaggedMesh, faces_from_tags};
use crate::edges::TriEdges;
use crate::mesh::{Face, FaceMesh, polygon_normal};
use crate::scene::EntityId;
use crate::triangulate::triangulate;

/// Grid that imported coordinates are rounded to: 1 / MERGE_TOLERANCE.
const GRID: f64 = 1e5;

/// Holes with more boundary Edges than this are left open by repair.
pub const MAX_HOLE_EDGES: usize = 256;

/// Plain shared-vertex triangles.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TriMesh {
    pub vertices: Vec<DVec3>,
    pub triangles: Vec<[u32; 3]>,
}

/// Rounds a coordinate to the grid. Dividing the integer by the grid gives
/// the double nearest the decimal (12.35, not 12.350000000000001).
pub fn snap(x: f64) -> f64 {
    (x * GRID).round() / GRID
}

impl TriMesh {
    /// The triangles of every Face of `mesh`.
    pub fn from_faces(mesh: &FaceMesh) -> Self {
        TriMesh {
            vertices: mesh.vertices.clone(),
            triangles: mesh.triangles().into_iter().map(|t| t.v).collect(),
        }
    }

    /// Merges vertices that round to the same grid point and drops unused ones.
    pub fn weld(&self) -> Self {
        let mut index: HashMap<[i64; 3], u32> = HashMap::new();
        let mut vertices = Vec::new();
        let map: Vec<u32> = self
            .vertices
            .iter()
            .map(|p| {
                let key = p.to_array().map(|c| (c * GRID).round() as i64);
                *index.entry(key).or_insert_with(|| {
                    vertices.push(DVec3::from_array(key.map(|k| k as f64 / GRID)));
                    vertices.len() as u32 - 1
                })
            })
            .collect();
        let mut out = TriMesh {
            vertices,
            triangles: self
                .triangles
                .iter()
                .map(|t| t.map(|i| map[i as usize]))
                .collect(),
        };
        out.compact();
        out
    }

    /// Drops vertices no triangle uses.
    fn compact(&mut self) {
        let mut map = vec![u32::MAX; self.vertices.len()];
        let mut vertices = Vec::new();
        for t in &mut self.triangles {
            for i in t.iter_mut() {
                if map[*i as usize] == u32::MAX {
                    map[*i as usize] = vertices.len() as u32;
                    vertices.push(self.vertices[*i as usize]);
                }
                *i = map[*i as usize];
            }
        }
        self.vertices = vertices;
    }

    fn normal_area(&self, t: [u32; 3]) -> DVec3 {
        let [a, b, c] = t.map(|i| self.vertices[i as usize]);
        (b - a).cross(c - a)
    }

    /// Drops triangles without area and repeats of a triangle (in any order).
    /// Returns how many were dropped.
    pub fn drop_bad_triangles(&mut self) -> usize {
        let before = self.triangles.len();
        // Sorted corners and position: repeats end up next to each other.
        let mut keys: Vec<([u32; 3], u32)> = self
            .triangles
            .iter()
            .enumerate()
            .map(|(i, &t)| {
                let mut key = t;
                key.sort_unstable();
                (key, i as u32)
            })
            .collect();
        keys.sort_unstable();
        let mut keep = vec![false; self.triangles.len()];
        for (k, w) in keys.iter().enumerate() {
            let (key, i) = *w;
            keep[i as usize] = key[0] != key[1]
                && key[1] != key[2]
                && (k == 0 || keys[k - 1].0 != key)
                && self.normal_area(self.triangles[i as usize]).length() > 1e-10;
        }
        let tris = std::mem::take(&mut self.triangles);
        self.triangles = tris
            .into_iter()
            .zip(keep)
            .filter_map(|(t, k)| k.then_some(t))
            .collect();
        self.compact();
        before - self.triangles.len()
    }

    /// Undirected Edges with the triangles using them. Stays valid while
    /// triangles are only turned over ([`Self::orient_with`]).
    pub(crate) fn edge_uses(&self) -> TriEdges {
        TriEdges::new(&self.triangles)
    }

    /// True if triangle `t` runs from `a` to `b`.
    fn runs(&self, t: usize, a: u32, b: u32) -> bool {
        let t = self.triangles[t];
        (0..3).any(|k| t[k] == a && t[(k + 1) % 3] == b)
    }

    /// Connected pieces (through Edges shared by exactly two triangles).
    fn components(&self, uses: &TriEdges) -> Vec<Vec<usize>> {
        let mut seen = vec![false; self.triangles.len()];
        let mut out = Vec::new();
        for start in 0..self.triangles.len() {
            if seen[start] {
                continue;
            }
            seen[start] = true;
            let mut comp = vec![start];
            let mut queue = VecDeque::from([start]);
            while let Some(t) = queue.pop_front() {
                for (_, users) in uses.of(t) {
                    let Some(n) = users.other(t) else {
                        continue;
                    };
                    if !seen[n] {
                        seen[n] = true;
                        comp.push(n);
                        queue.push_back(n);
                    }
                }
            }
            out.push(comp);
        }
        out
    }

    /// Turns triangles so that neighbours agree, then every closed piece so
    /// that it faces outward. Returns how many triangles were turned.
    pub fn orient(&mut self) -> usize {
        let uses = self.edge_uses();
        self.orient_with(&uses)
    }

    /// [`Self::orient`] with this mesh's [`Self::edge_uses`].
    pub(crate) fn orient_with(&mut self, uses: &TriEdges) -> usize {
        let mut flipped = vec![false; self.triangles.len()];
        let mut seen = vec![false; self.triangles.len()];
        for start in 0..self.triangles.len() {
            if seen[start] {
                continue;
            }
            seen[start] = true;
            let mut queue = VecDeque::from([start]);
            while let Some(t) = queue.pop_front() {
                for ((a, b), users) in uses.of(t) {
                    let Some(n) = users.other(t) else {
                        continue;
                    };
                    if seen[n] {
                        continue;
                    }
                    seen[n] = true;
                    // A neighbour must run the shared Edge the other way.
                    if self.runs(n, a, b) == self.runs(t, a, b) {
                        self.triangles[n].swap(1, 2);
                        flipped[n] = !flipped[n];
                    }
                    queue.push_back(n);
                }
            }
        }
        for comp in self.components(uses) {
            let closed = comp
                .iter()
                .all(|&t| uses.of(t).all(|(_, users)| users.len() == 2));
            let volume: f64 = comp
                .iter()
                .map(|&t| {
                    let [a, b, c] = self.triangles[t].map(|i| self.vertices[i as usize]);
                    a.dot(b.cross(c))
                })
                .sum();
            if closed && volume < 0.0 {
                for &t in &comp {
                    self.triangles[t].swap(1, 2);
                    flipped[t] = !flipped[t];
                }
            }
        }
        flipped.iter().filter(|f| **f).count()
    }

    /// Closes every hole whose boundary has at most `max_edges` Edges with
    /// triangles. Returns how many holes were filled.
    pub fn fill_holes(&mut self, max_edges: usize) -> usize {
        let uses = self.edge_uses();
        // Boundary Edges as the existing triangles run them.
        let mut next: HashMap<u32, Vec<u32>> = HashMap::new();
        for ((a, b), users) in uses.all() {
            if users.len() == 1 {
                let (from, to) = if self.runs(users.get(0), a, b) {
                    (a, b)
                } else {
                    (b, a)
                };
                next.entry(from).or_default().push(to);
            }
        }
        let edge_count = uses.count();
        let mut starts: Vec<u32> = next.keys().copied().collect();
        starts.sort_unstable();
        let mut filled = 0;
        for start in starts {
            while let Some(first) = next.get_mut(&start).and_then(Vec::pop) {
                let mut ring = vec![start];
                let mut cur = first;
                let mut closed = true;
                while cur != start {
                    ring.push(cur);
                    match next.get_mut(&cur).and_then(Vec::pop) {
                        Some(n) if ring.len() <= edge_count => cur = n,
                        _ => {
                            closed = false;
                            break;
                        }
                    }
                }
                if !closed || ring.len() < 3 || ring.len() > max_edges {
                    continue;
                }
                // The fill runs every boundary Edge the other way.
                ring.reverse();
                let pts: Vec<DVec3> = ring.iter().map(|&i| self.vertices[i as usize]).collect();
                let normal = polygon_normal(&pts);
                if normal == DVec3::ZERO {
                    continue;
                }
                for t in triangulate(&pts, normal) {
                    self.triangles.push(t.map(|k| ring[k]));
                }
                filled += 1;
            }
        }
        filled
    }

    /// True if every Edge is shared by exactly two triangles running it
    /// opposite ways.
    pub fn is_closed(&self) -> bool {
        self.is_closed_with(&self.edge_uses())
    }

    /// [`Self::is_closed`] with this mesh's [`Self::edge_uses`].
    pub(crate) fn is_closed_with(&self, uses: &TriEdges) -> bool {
        uses.all().all(|((a, b), users)| {
            users.len() == 2 && self.runs(users.get(0), a, b) != self.runs(users.get(1), a, b)
        })
    }

    /// A Mesh Body's geometry: one Face per triangle.
    pub fn triangle_faces(&self, mut next_id: impl FnMut() -> EntityId) -> FaceMesh {
        FaceMesh {
            vertices: self.vertices.clone(),
            faces: self
                .triangles
                .iter()
                .map(|t| Face::new(next_id(), t.to_vec()))
                .collect(),
        }
    }

    /// Groups adjacent coplanar triangles into regions; returns the region of
    /// every triangle and the number of regions. Stops early once there are
    /// more than `limit` regions.
    fn coplanar_regions(&self, uses: &TriEdges, limit: u32) -> (Vec<u32>, u32) {
        let normals: Vec<DVec3> = self
            .triangles
            .iter()
            .map(|&t| self.normal_area(t).normalize_or_zero())
            .collect();
        let mut region = vec![u32::MAX; self.triangles.len()];
        let mut count = 0;
        for seed in 0..self.triangles.len() {
            if region[seed] != u32::MAX {
                continue;
            }
            if count > limit {
                break;
            }
            let n = normals[seed];
            let d = n.dot(self.vertices[self.triangles[seed][0] as usize]);
            region[seed] = count;
            let mut queue = VecDeque::from([seed]);
            while let Some(t) = queue.pop_front() {
                for (_, users) in uses.of(t) {
                    for o in users.iter() {
                        if region[o] != u32::MAX {
                            continue;
                        }
                        let on = normals[o];
                        let flat = self.triangles[o]
                            .iter()
                            .all(|&i| (n.dot(self.vertices[i as usize]) - d).abs() < 1e-4);
                        if on.dot(n) > 1.0 - 1e-6 && flat {
                            region[o] = count;
                            queue.push_back(o);
                        }
                    }
                }
            }
            count += 1;
        }
        (region, count)
    }

    /// An Editable Body's geometry: adjacent coplanar triangles merged into
    /// polygon Faces. Fails unless the mesh is closed.
    pub fn polygon_faces(&self, next_id: impl FnMut() -> EntityId) -> Result<FaceMesh, String> {
        if !self.is_closed() {
            return Err("the mesh is not closed".into());
        }
        let (region, count) = self.coplanar_regions(&self.edge_uses(), u32::MAX);
        let tagged = TaggedMesh {
            vertices: self.vertices.clone(),
            triangles: self.triangles.clone(),
            tags: region,
        };
        let mesh = faces_from_tags(&tagged, count as usize, next_id)?;
        mesh.check_manifold()?;
        Ok(mesh)
    }

    /// True if merging coplanar triangles at least halves the number of Faces,
    /// which marks an angular part rather than an organic shape.
    pub fn looks_angular(&self) -> bool {
        self.looks_angular_with(&self.edge_uses())
    }

    /// [`Self::looks_angular`] with this mesh's [`Self::edge_uses`].
    pub(crate) fn looks_angular_with(&self, uses: &TriEdges) -> bool {
        let half = (self.triangles.len() / 2) as u32;
        let (_, regions) = self.coplanar_regions(uses, half);
        regions <= half
    }
}
