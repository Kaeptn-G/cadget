//! Triangle meshes from outside (STL): clean-up and the two kinds of Body
//! they become.
//!
//! An imported mesh is welded on the merge-tolerance grid, degenerate and
//! duplicate triangles are dropped and the triangles are turned to face
//! outward consistently (see `shells`; `repair` mends what is left). A closed
//! mesh whose coplanar triangles merge into far fewer Faces becomes an
//! Editable Body; anything else a Mesh Body, whose Faces are single triangles.

use std::collections::{HashMap, VecDeque};

use glam::DVec3;

use crate::boolean::{TaggedMesh, faces_from_tags};
use crate::color::Color;
use crate::edges::TriEdges;
use crate::mesh::{Face, FaceMesh};
use crate::scene::EntityId;

/// Grid that imported coordinates are rounded to: 1 / MERGE_TOLERANCE.
const GRID: f64 = 1e5;

/// Plain shared-vertex triangles.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TriMesh {
    pub vertices: Vec<DVec3>,
    pub triangles: Vec<[u32; 3]>,
    /// The colors of the triangles from the first on; those it does not reach,
    /// such as patches added at the end, have none. Read it with [`Self::color`].
    pub colors: Vec<Option<Color>>,
}

/// Rounds a coordinate to the grid. Dividing the integer by the grid gives
/// the double nearest the decimal (12.35, not 12.350000000000001).
pub fn snap(x: f64) -> f64 {
    (x * GRID).round() / GRID
}

impl TriMesh {
    /// The triangles of every Face of `mesh`.
    pub fn from_faces(mesh: &FaceMesh) -> Self {
        let triangles = mesh.triangles();
        let mut colors = Vec::new();
        if mesh.has_face_colors() {
            // Triangles come Face by Face.
            let mut faces = mesh.faces.iter().peekable();
            colors.extend(triangles.iter().map(|t| {
                while faces.next_if(|f| f.id != t.face).is_some() {}
                faces.peek().expect("a triangle is of a Face").color
            }));
        }
        TriMesh {
            vertices: mesh.vertices.clone(),
            triangles: triangles.into_iter().map(|t| t.v).collect(),
            colors,
        }
    }

    /// The color of triangle `t`; `None` for that of the Body.
    pub fn color(&self, t: usize) -> Option<Color> {
        self.colors.get(t).copied().flatten()
    }

    /// Adds a triangle.
    pub(crate) fn push(&mut self, t: [u32; 3], color: Option<Color>) {
        if color.is_some() {
            self.colors.resize(self.triangles.len(), None);
            self.colors.push(color);
        }
        self.triangles.push(t);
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
            colors: self.colors.clone(),
        };
        out.compact();
        out
    }

    /// Drops vertices no triangle uses.
    pub(crate) fn compact(&mut self) {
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

    pub(crate) fn normal_area(&self, t: [u32; 3]) -> DVec3 {
        let [a, b, c] = t.map(|i| self.vertices[i as usize]);
        (b - a).cross(c - a)
    }

    /// Drops triangles without area and repeats of a triangle. Of two that
    /// cover each other but face opposite ways both stay if parts touch
    /// there. Returns how many were dropped.
    pub fn drop_bad_triangles(&mut self) -> usize {
        let before = self.triangles.len();
        // Sorted corners, winding and position: repeats end up next to each other.
        let mut keys: Vec<([u32; 3], bool, u32)> = self
            .triangles
            .iter()
            .enumerate()
            .map(|(i, &t)| {
                let mut key = t;
                key.sort_unstable();
                let forward = (0..3).any(|k| t[k] == key[0] && t[(k + 1) % 3] == key[1]);
                (key, forward, i as u32)
            })
            .collect();
        keys.sort_unstable();
        let mut keep = vec![false; self.triangles.len()];
        let mut backs = false;
        for (k, &(key, forward, i)) in keys.iter().enumerate() {
            let same = k > 0 && keys[k - 1].0 == key;
            keep[i as usize] = key[0] != key[1]
                && key[1] != key[2]
                && !(same && keys[k - 1].1 == forward)
                && self.normal_area(self.triangles[i as usize]).length() > 1e-10;
            backs |= same && keep[i as usize];
        }
        let mut place = 0;
        let new: Vec<u32> = keep
            .iter()
            .map(|k| {
                place += u32::from(*k);
                place.wrapping_sub(1)
            })
            .collect();
        let dropped: Vec<bool> = keep.iter().map(|k| !k).collect();
        self.drop_triangles(&dropped);
        if backs {
            let pairs: Vec<(u32, u32)> = keys
                .iter()
                .filter(|k| keep[k.2 as usize])
                .collect::<Vec<_>>()
                .windows(2)
                .filter(|w| w[0].0 == w[1].0)
                .map(|w| (new[w[0].2 as usize], new[w[1].2 as usize]))
                .collect();
            self.drop_backs(&pairs);
        }
        before - self.triangles.len()
    }

    /// Undirected Edges with the triangles using them. Stays valid while
    /// triangles are only turned over ([`Self::orient_with`]).
    pub(crate) fn edge_uses(&self) -> TriEdges {
        TriEdges::new(&self.triangles)
    }

    /// True if triangle `t` runs from `a` to `b`.
    pub(crate) fn runs(&self, t: usize, a: u32, b: u32) -> bool {
        let t = self.triangles[t];
        (0..3).any(|k| t[k] == a && t[(k + 1) % 3] == b)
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
                .enumerate()
                .map(|(i, t)| Face::new(next_id(), t.to_vec()).with_color(self.color(i)))
                .collect(),
        }
    }

    /// Groups adjacent coplanar triangles of one color into regions; returns the region of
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
            let (n, color) = (normals[seed], self.color(seed));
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
                        if on.dot(n) > 1.0 - 1e-6 && flat && self.color(o) == color {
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

    /// An Editable Body's geometry: adjacent coplanar triangles of one color merged into
    /// polygon Faces. Fails unless the mesh is closed.
    pub fn polygon_faces(&self, next_id: impl FnMut() -> EntityId) -> Result<FaceMesh, String> {
        if !self.is_closed() {
            return Err("the mesh is not closed".into());
        }
        let (region, count) = self.coplanar_regions(&self.edge_uses(), u32::MAX);
        let mut colors = vec![None; count as usize];
        for (t, &r) in region.iter().enumerate() {
            colors[r as usize] = self.color(t);
        }
        let tagged = TaggedMesh {
            vertices: self.vertices.clone(),
            triangles: self.triangles.clone(),
            tags: region,
        };
        let mesh = faces_from_tags(&tagged, &colors, next_id)?;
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
