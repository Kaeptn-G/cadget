//! Data derived from a Body's mesh, computed once per mesh and shared.
//!
//! A mesh lives in an `Arc` and is never changed in place while it is
//! shared, so derived data can be keyed by the `Arc` itself. The cache holds
//! only a `Weak` to it: `Arc::make_mut` moves a mesh away from outstanding
//! `Weak`s before changing it, so a changed mesh never meets stale data.
//! Each item is computed the first time it is asked for.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use glam::DVec3;

use crate::color::Color;
use crate::crossings::crossings;
use crate::mesh::{EdgeAnalysis, FaceMesh, ManifoldReport, Triangle, places_of};
use crate::pick::Ray;
use crate::scene::{Body, BodyKind, EntityId};
use crate::tolerance::MERGE_TOLERANCE;

/// Up to this many triangles, looking for crossings takes no time worth
/// another thread.
const FEW: usize = 5000;

/// Mesh Bodies draw edges between triangles meeting at more than this.
pub const SHARP_DEGREES: f64 = 30.0;

#[derive(Default)]
struct Derived {
    triangles: OnceLock<Vec<Triangle>>,
    loops: OnceLock<Vec<(EntityId, Vec<DVec3>)>>,
    /// Shared with the meshes a similarity transform made from this one.
    edges: OnceLock<Arc<EdgeAnalysis>>,
    bvh: OnceLock<Bvh>,
    volume: OnceLock<f64>,
    crossings: OnceLock<Crossings>,
    /// Whether another thread was sent to look for them.
    looking: AtomicBool,
    places: OnceLock<Vec<[DVec3; 2]>>,
}

/// Where a surface passes through itself.
#[derive(Default)]
struct Crossings {
    lines: Vec<[DVec3; 2]>,
    /// How many connected runs the lines form.
    places: usize,
}

/// The different colors of the Faces.
type Colors = Arc<OnceLock<Vec<Option<Color>>>>;

type Cache = HashMap<usize, (Weak<FaceMesh>, Arc<Derived>, Colors)>;

fn cache() -> &'static Mutex<Cache> {
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

/// The derived data of `mesh` if any was made.
fn existing(mesh: &Arc<FaceMesh>) -> Option<Arc<Derived>> {
    let c = cache().lock().unwrap_or_else(|e| e.into_inner());
    let (weak, d, _) = c.get(&(Arc::as_ptr(mesh) as usize))?;
    weak.upgrade()
        .is_some_and(|m| Arc::ptr_eq(&m, mesh))
        .then(|| d.clone())
}

/// Lets `to` share the edge analysis of `from`, if that was made. Only for
/// a `to` with the same Faces as `from`, placed by a transform that keeps
/// angles (rigid, mirrored or uniformly scaled): the Manifold report and the
/// sharp and problem edges are then the same. That the surface does not pass
/// through itself carries over, too; where it does is looked for again.
pub(crate) fn carry_edges(from: &Arc<FaceMesh>, to: &Arc<FaceMesh>) {
    let Some(from) = existing(from) else { return };
    if let Some(e) = from.edges.get() {
        let _ = derived(to).edges.set(e.clone());
    }
    if from.crossings.get().is_some_and(|c| c.lines.is_empty()) {
        without_crossings(to);
    }
}

/// Says that the surface of `mesh` is known not to pass through itself.
pub(crate) fn without_crossings(mesh: &Arc<FaceMesh>) {
    let _ = derived(mesh).crossings.set(Crossings::default());
}

/// Lets `to`, which differs from `from` only in the colors of its Faces,
/// share everything made from the mesh but those.
pub(crate) fn recolored(from: &Arc<FaceMesh>, to: &Arc<FaceMesh>) {
    let Some(d) = existing(from) else { return };
    let mut c = cache().lock().unwrap_or_else(|e| e.into_inner());
    let entry = (Arc::downgrade(to), d, Colors::default());
    c.insert(Arc::as_ptr(to) as usize, entry);
}

fn derived(mesh: &Arc<FaceMesh>) -> Arc<Derived> {
    entry(mesh).0
}

fn entry(mesh: &Arc<FaceMesh>) -> (Arc<Derived>, Colors) {
    let key = Arc::as_ptr(mesh) as usize;
    let mut c = cache().lock().unwrap_or_else(|e| e.into_inner());
    if let Some((weak, d, colors)) = c.get(&key)
        && weak.upgrade().is_some_and(|m| Arc::ptr_eq(&m, mesh))
    {
        return (d.clone(), colors.clone());
    }
    c.retain(|_, (w, ..)| w.strong_count() > 0);
    let (d, colors) = (Arc::new(Derived::default()), Colors::default());
    c.insert(key, (Arc::downgrade(mesh), d.clone(), colors.clone()));
    (d, colors)
}

/// Warms the caches of `bodies` ([`Cached::warm`]) on another thread, so
/// that a large mesh is ready to draw and pick by the time it is needed.
/// Whoever asks for an item still being computed waits for it; nothing is
/// computed twice. The handle (`None` if there was nothing to do) may be
/// dropped.
pub fn warm_in_background(bodies: Vec<Body>) -> Option<std::thread::JoinHandle<()>> {
    let cold: Vec<Body> = bodies
        .into_iter()
        .filter(|b| !b.cached().is_warm())
        .collect();
    if cold.is_empty() {
        return None;
    }
    let thread = std::thread::Builder::new()
        .name("cadget cache warm-up".into())
        .spawn(move || {
            for b in cold {
                b.cached().warm();
            }
        })
        .expect("spawn a thread");
    Some(thread)
}

impl crate::Scene {
    /// The Bodies whose meshes `before` does not have: new or changed ones,
    /// whose caches are still cold.
    pub fn bodies_changed_since(&self, before: &crate::Scene) -> Vec<Body> {
        let old: std::collections::HashSet<*const FaceMesh> =
            before.bodies.iter().map(|b| Arc::as_ptr(&b.mesh)).collect();
        self.bodies
            .iter()
            .filter(|b| !old.contains(&Arc::as_ptr(&b.mesh)))
            .cloned()
            .collect()
    }
}

/// A Body's mesh together with its cached derived data.
pub struct Cached<'a> {
    mesh: &'a Arc<FaceMesh>,
    kind: BodyKind,
    d: Arc<Derived>,
    colors: Colors,
}

impl Body {
    pub fn cached(&self) -> Cached<'_> {
        let (d, colors) = entry(&self.mesh);
        Cached {
            mesh: &self.mesh,
            kind: self.kind,
            d,
            colors,
        }
    }

    /// The different colors to be seen on it, `None` first.
    pub fn colors(&self) -> Vec<Option<Color>> {
        let cached = self.cached();
        let seen = cached.face_colors().iter().map(|c| c.or(self.color));
        let mut seen: Vec<_> = seen.collect();
        seen.sort_unstable();
        seen.dedup();
        seen
    }
}

impl Cached<'_> {
    pub(crate) fn vertices(&self) -> &[DVec3] {
        &self.mesh.vertices
    }

    /// The different colors of the Faces, `None` for that of the Body.
    pub fn face_colors(&self) -> &[Option<Color>] {
        self.colors.get_or_init(|| {
            let mut seen: Vec<Option<Color>> = Vec::new();
            for f in &self.mesh.faces {
                if !seen.contains(&f.color) {
                    seen.push(f.color);
                }
            }
            seen.sort_unstable();
            seen
        })
    }

    /// Every Face's triangles, Face by Face.
    pub fn triangles(&self) -> &[Triangle] {
        self.d.triangles.get_or_init(|| self.mesh.triangles())
    }

    /// Every loop (outline or hole) of every Face as points, with the Face's
    /// id. Empty for a Mesh Body, whose loops are just its triangles.
    pub fn loops(&self) -> &[(EntityId, Vec<DVec3>)] {
        self.d.loops.get_or_init(|| match self.kind {
            BodyKind::Mesh => Vec::new(),
            BodyKind::Editable => self
                .mesh
                .faces
                .iter()
                .flat_map(|f| f.loops().map(|l| (f.id, self.mesh.loop_points(l))))
                .collect(),
        })
    }

    fn edges(&self) -> &EdgeAnalysis {
        self.d
            .edges
            .get_or_init(|| Arc::new(self.mesh.edge_analysis(SHARP_DEGREES)))
    }

    /// What keeps the Body from being Manifold. For a large mesh it can take
    /// a moment to find out; see [`Self::report_so_far`].
    pub fn report(&self) -> ManifoldReport {
        ManifoldReport {
            crossings: self.crossings().places,
            ..self.edges().report
        }
    }

    /// [`Self::report`] for those who cannot wait, such as a window: `None`
    /// while another thread still looks for places where the surface passes
    /// through itself. The first call sends that thread.
    pub fn report_so_far(&self) -> Option<ManifoldReport> {
        if self.d.crossings.get().is_none() && self.triangles().len() > FEW {
            if !self.d.looking.swap(true, Ordering::Relaxed) {
                let (mesh, kind, d) = (self.mesh.clone(), self.kind, self.d.clone());
                std::thread::Builder::new()
                    .name("cadget crossings".into())
                    .spawn(move || {
                        let mesh = &mesh;
                        let colors = Colors::default();
                        let cached = Cached {
                            mesh,
                            kind,
                            d,
                            colors,
                        };
                        cached.crossings();
                    })
                    .expect("spawn a thread");
            }
            return None;
        }
        Some(self.report())
    }

    /// Whether the surface has no holes or stray sides, so that it has an
    /// inside, even if it passes through itself.
    pub fn is_closed(&self) -> bool {
        self.edges().report.is_manifold()
    }

    fn crossings(&self) -> &Crossings {
        self.d.crossings.get_or_init(|| {
            let found = crossings(&self.mesh.vertices, self.triangles(), self.bvh());
            let lines: Vec<[DVec3; 2]> = found.iter().map(|c| c.line).collect();
            let places = places_of(lines.iter().copied()).len();
            Crossings { lines, places }
        })
    }

    /// The lines where the surface passes through itself; none while
    /// [`Self::report_so_far`] does not know them yet.
    pub fn crossing_lines(&self) -> &[[DVec3; 2]] {
        self.d.crossings.get().map_or(&[], |c| &c.lines)
    }

    /// Sharp edges (over [`SHARP_DEGREES`]) and problem edges.
    pub fn feature_edges(&self) -> (&[[u32; 2]], &[[u32; 2]]) {
        let e = self.edges();
        (&e.sharp, &e.problems)
    }

    /// Where the Body is not Manifold: the bounds of each run of connected
    /// problem edges and lines where the surface passes through itself, the
    /// longest run first.
    pub fn problem_places(&self) -> &[[DVec3; 2]] {
        self.d.places.get_or_init(|| {
            let at = |i: u32| self.mesh.vertices[i as usize];
            let edges = self.edges().problems.iter().map(|e| e.map(at));
            places_of(edges.chain(self.crossings().lines.iter().copied()))
        })
    }

    pub fn volume(&self) -> f64 {
        *self.d.volume.get_or_init(|| {
            self.triangles()
                .iter()
                .map(|t| {
                    let [a, b, c] = t.v.map(|i| self.mesh.vertices[i as usize]);
                    a.dot(b.cross(c)) / 6.0
                })
                .sum()
        })
    }

    fn bvh(&self) -> &Bvh {
        let tris = self.triangles();
        self.d
            .bvh
            .get_or_init(|| Bvh::build(&self.mesh.vertices, tris))
    }

    /// The nearest triangle `ray` hits: ray parameter and triangle.
    pub fn pick(&self, ray: &Ray) -> Option<(f64, Triangle)> {
        let tris = self.triangles();
        self.bvh()
            .pick(ray, &self.mesh.vertices, tris)
            .map(|(t, i)| (t, tris[i]))
    }

    /// Whether `ray` hits a triangle between the ray parameters `from` and
    /// `to`, other than those whose plane it starts on; `counts` is asked
    /// with the ray parameter and the unit normal.
    pub(crate) fn blocks(
        &self,
        ray: &Ray,
        [from, to]: [f64; 2],
        counts: impl Fn(f64, DVec3) -> bool,
    ) -> bool {
        let tris = self.triangles();
        let vertices = &self.mesh.vertices;
        let mut found = false;
        self.bvh().visit(ray, to, |i, _| {
            let [a, b, c] = tris[i].v.map(|k| vertices[k as usize]);
            found = ray
                .hit_triangle_within(a, b, c, 1e-9)
                .filter(|t| (from..=to).contains(t))
                .is_some_and(|t| {
                    let normal = (b - a).cross(c - a).normalize_or_zero();
                    (ray.origin - a).dot(normal).abs() > MERGE_TOLERANCE && counts(t, normal)
                });
            // One hit is enough.
            if found { -1.0 } else { to }
        });
        found
    }

    /// Computes what drawing and picking need, triangles, edges and the BVH,
    /// and then where the surface passes through itself.
    pub fn warm(&self) {
        self.edges();
        self.bvh();
        self.crossings();
    }

    /// True once [`Self::warm`] has nothing left to do.
    pub fn is_warm(&self) -> bool {
        self.d.triangles.get().is_some()
            && self.d.edges.get().is_some()
            && self.d.bvh.get().is_some()
            && self.d.crossings.get().is_some()
    }
}

/// What building a [`Bvh`] reads.
struct Builder<'a> {
    vertices: &'a [DVec3],
    tris: &'a [Triangle],
    centroids: &'a [DVec3],
}

impl Builder<'_> {
    /// Bounds of `items` and of their centroids.
    fn bounds(&self, items: &[u32]) -> [DVec3; 4] {
        let (mut lo, mut hi) = (DVec3::INFINITY, DVec3::NEG_INFINITY);
        let (mut clo, mut chi) = (DVec3::INFINITY, DVec3::NEG_INFINITY);
        for &i in items {
            for k in self.tris[i as usize].v {
                let p = self.vertices[k as usize];
                lo = lo.min(p);
                hi = hi.max(p);
            }
            clo = clo.min(self.centroids[i as usize]);
            chi = chi.max(self.centroids[i as usize]);
        }
        [lo, hi, clo, chi]
    }

    /// Sorts `items` (starting at `start` in the order) into a subtree and
    /// returns its nodes, root first, child indices relative to the root.
    fn subtree(&self, items: &mut [u32], start: usize) -> Vec<Node> {
        if items.len() <= PARALLEL {
            let mut out = Vec::new();
            self.sequential(items, start, &mut out);
            return out;
        }
        let [lo, hi, clo, chi] = self.bounds(items);
        let mid = self.split(items, clo, chi);
        let (a, b) = items.split_at_mut(mid);
        let (left, right) = rayon::join(|| self.subtree(a, start), || self.subtree(b, start + mid));
        let mut out = Vec::with_capacity(1 + left.len() + right.len());
        let r = 1 + left.len() as u32;
        out.push(Node {
            lo,
            hi,
            first: 1,
            count: 0,
            right: r,
        });
        for (shift, nodes) in [(1, left), (r, right)] {
            out.extend(nodes.into_iter().map(|mut n| {
                if n.count == 0 {
                    n.first += shift;
                    n.right += shift;
                }
                n
            }));
        }
        out
    }

    /// Like [`Self::subtree`], appending to `out`; indices are into `out`.
    fn sequential(&self, items: &mut [u32], start: usize, out: &mut Vec<Node>) {
        let [lo, hi, clo, chi] = self.bounds(items);
        let n = out.len();
        out.push(Node {
            lo,
            hi,
            first: start as u32,
            count: items.len() as u32,
            right: 0,
        });
        if items.len() <= LEAF || (chi - clo).max_element() <= 0.0 {
            return;
        }
        let mid = self.split(items, clo, chi);
        let (a, b) = items.split_at_mut(mid);
        out[n].count = 0;
        out[n].first = out.len() as u32;
        self.sequential(a, start, out);
        out[n].right = out.len() as u32;
        self.sequential(b, start + mid, out);
    }

    /// Splits `items` at the median centroid along the longest axis of the
    /// centroid bounds; returns where the right half starts.
    fn split(&self, items: &mut [u32], clo: DVec3, chi: DVec3) -> usize {
        let axis = (chi - clo).max_position();
        let mid = items.len() / 2;
        items.select_nth_unstable_by(mid, |&a, &b| {
            self.centroids[a as usize][axis].total_cmp(&self.centroids[b as usize][axis])
        });
        mid
    }
}

/// See [`Bvh::near_pairs`].
pub(crate) const NO_PATCH: u32 = u32::MAX;

/// Bounding volume hierarchy over triangles, for picking and for finding
/// triangles near each other.
pub(crate) struct Bvh {
    nodes: Vec<Node>,
    /// Triangle indices, grouped by leaf.
    order: Vec<u32>,
}

struct Node {
    lo: DVec3,
    hi: DVec3,
    /// Leaf: first index into `order`. Inner: the left child.
    first: u32,
    /// Leaf: number of triangles. Inner: 0.
    count: u32,
    /// Inner: the right child.
    right: u32,
}

const LEAF: usize = 8;

/// Subtrees with more triangles than this are built in parallel.
const PARALLEL: usize = 32 * 1024;

impl Bvh {
    pub(crate) fn build(vertices: &[DVec3], tris: &[Triangle]) -> Bvh {
        use rayon::prelude::*;
        let centroids: Vec<DVec3> = tris
            .par_iter()
            .map(|t| {
                let [a, b, c] = t.v.map(|i| vertices[i as usize]);
                (a + b + c) / 3.0
            })
            .collect();
        let mut order: Vec<u32> = (0..tris.len() as u32).collect();
        let nodes = if tris.is_empty() {
            Vec::new()
        } else {
            let b = Builder {
                vertices,
                tris,
                centroids: &centroids,
            };
            b.subtree(&mut order, 0)
        };
        Bvh { nodes, order }
    }

    /// Bounds of all triangles; `None` without any.
    pub(crate) fn bounds(&self) -> Option<(DVec3, DVec3)> {
        self.nodes.first().map(|n| (n.lo, n.hi))
    }

    /// Calls `f` once for every two triangles whose bounds are no more than
    /// `slack` apart, on several threads, each with a result of its own;
    /// `merge` puts these together. Triangles of one patch are left out if
    /// `patches` tells the patch of each ([`NO_PATCH`] for none). `None` if
    /// there are more pairs than `limit`.
    pub(crate) fn near_pairs<T: Default + Send>(
        &self,
        vertices: &[DVec3],
        tris: &[Triangle],
        slack: f64,
        (patches, limit): (Option<&[u32]>, usize),
        f: impl Fn(u32, u32, &mut T) + Sync,
        merge: impl Fn(&mut T, T) + Sync + Send,
    ) -> Option<T> {
        use rayon::prelude::*;
        let patch_of = |t: u32| patches.map_or(NO_PATCH, |p| p[t as usize]);
        // The patch all triangles below a node belong to; children come later.
        let mut patch = vec![NO_PATCH; self.nodes.len()];
        for (i, n) in self.nodes.iter().enumerate().rev() {
            if patches.is_none() {
                break;
            }
            patch[i] = if n.count == 0 {
                let (l, r) = (patch[n.first as usize], patch[n.right as usize]);
                if l == r { l } else { NO_PATCH }
            } else {
                let mut of = (self.order[n.first as usize..][..n.count as usize].iter())
                    .map(|&t| patch_of(t));
                let first = of.next().unwrap_or(NO_PATCH);
                if of.all(|p| p == first) {
                    first
                } else {
                    NO_PATCH
                }
            };
        }
        let count = AtomicUsize::new(0);
        let slack = DVec3::splat(slack);
        // In the order of the leaves.
        let bounds: Vec<(DVec3, DVec3)> = (self.order.par_iter())
            .map(|&t| {
                let [a, b, c] = tris[t as usize].v.map(|i| vertices[i as usize]);
                (a.min(b).min(c), a.max(b).max(c))
            })
            .collect();
        let near =
            |lo: DVec3, hi: DVec3, o: (DVec3, DVec3)| lo.cmple(o.1).all() && hi.cmpge(o.0).all();
        let leaf = |n: &Node| n.first as usize..(n.first + n.count) as usize;
        let one = |mut out: T, i: usize| {
            let node = &self.nodes[i];
            if node.count == 0 || count.load(Ordering::Relaxed) > limit {
                return out;
            }
            let mut pairs = 0;
            let (lo, hi) = (node.lo - slack, node.hi + slack);
            // Leaves before this one have looked for it themselves.
            let mut stack = vec![0];
            while let Some(j) = stack.pop() {
                let other = &self.nodes[j];
                let one = patch[i] != NO_PATCH && patch[i] == patch[j];
                if one || !near(lo, hi, (other.lo, other.hi)) {
                    continue;
                }
                if other.count == 0 {
                    stack.push(other.right as usize);
                    if other.right as usize > i {
                        stack.push(other.first as usize);
                    }
                    continue;
                }
                if j < i {
                    continue;
                }
                for x in leaf(node) {
                    let (lo, hi) = (bounds[x].0 - slack, bounds[x].1 + slack);
                    for y in leaf(other).filter(|&y| y > x) {
                        if near(lo, hi, bounds[y]) {
                            pairs += 1;
                            f(self.order[x], self.order[y], &mut out);
                        }
                    }
                }
                if pairs > limit {
                    break;
                }
            }
            count.fetch_add(pairs, Ordering::Relaxed);
            out
        };
        let merged = |mut all: T, some: T| {
            merge(&mut all, some);
            all
        };
        let all = (0..self.nodes.len())
            .into_par_iter()
            .fold(T::default, one)
            .reduce(T::default, merged);
        (count.into_inner() <= limit).then_some(all)
    }

    /// Ray parameter where `ray` enters the box, if it does before `max`.
    fn enters(lo: DVec3, hi: DVec3, ray: &Ray, max: f64) -> Option<f64> {
        let (mut near, mut far) = (0.0f64, max);
        for k in 0..3 {
            let (o, d) = (ray.origin[k], ray.dir[k]);
            if d == 0.0 {
                // Parallel to this slab: inside it (its faces included) or never.
                if o < lo[k] || o > hi[k] {
                    return None;
                }
                continue;
            }
            let (t1, t2) = ((lo[k] - o) / d, (hi[k] - o) / d);
            near = near.max(t1.min(t2));
            far = far.min(t1.max(t2));
        }
        (near <= far).then_some(near)
    }

    fn pick(&self, ray: &Ray, vertices: &[DVec3], tris: &[Triangle]) -> Option<(f64, usize)> {
        let mut best: Option<(f64, usize)> = None;
        self.visit(ray, f64::INFINITY, |i, max| {
            let [a, b, c] = tris[i].v.map(|k| vertices[k as usize]);
            match ray.hit_triangle(a, b, c) {
                Some(t) if t < max => {
                    best = Some((t, i));
                    t
                }
                _ => max,
            }
        });
        best
    }

    /// Calls `f` with the triangles in the boxes `ray` enters before `max`,
    /// and `max`; `f` returns the new `max`, a negative one to stop.
    fn visit(&self, ray: &Ray, mut max: f64, mut f: impl FnMut(usize, f64) -> f64) {
        let mut stack = Vec::with_capacity(64);
        if !self.nodes.is_empty() {
            stack.push(0usize);
        }
        while let Some(n) = stack.pop() {
            let node = &self.nodes[n];
            if Self::enters(node.lo, node.hi, ray, max).is_none() {
                continue;
            }
            if node.count > 0 {
                let (first, count) = (node.first as usize, node.count as usize);
                for &i in &self.order[first..first + count] {
                    max = f(i as usize, max);
                    if max < 0.0 {
                        return;
                    }
                }
            } else {
                stack.extend([node.first as usize, node.right as usize]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_bvh_finds_the_same_triangle_as_testing_them_all() {
        // A wavy 200 × 200 grid: 80k triangles, so the top levels are built in parallel.
        let n = 200u32;
        let vertices: Vec<DVec3> = (0..=n)
            .flat_map(|y| (0..=n).map(move |x| (x, y)))
            .map(|(x, y)| {
                let (x, y) = (x as f64, y as f64);
                DVec3::new(x, y, (x * 0.3).sin() * 4.0 + (y * 0.2).cos() * 3.0)
            })
            .collect();
        let at = |x: u32, y: u32| y * (n + 1) + x;
        let mut tris = Vec::new();
        for y in 0..n {
            for x in 0..n {
                let id = EntityId(tris.len() as u64);
                tris.push(Triangle {
                    face: id,
                    v: [at(x, y), at(x + 1, y), at(x + 1, y + 1)],
                });
                tris.push(Triangle {
                    face: id,
                    v: [at(x, y), at(x + 1, y + 1), at(x, y + 1)],
                });
            }
        }
        assert!(tris.len() > 2 * PARALLEL);
        let bvh = Bvh::build(&vertices, &tris);
        for k in 0..200 {
            let k = k as f64;
            let ray = Ray {
                origin: DVec3::new((k * 7.3) % 200.0, (k * 13.7) % 200.0, 50.0),
                dir: DVec3::new((k * 0.37).sin() * 0.4, (k * 0.71).cos() * 0.4, -1.0),
            };
            let brute = tris
                .iter()
                .enumerate()
                .filter_map(|(i, t)| {
                    let [a, b, c] = t.v.map(|i| vertices[i as usize]);
                    ray.hit_triangle(a, b, c).map(|d| (d, i))
                })
                .min_by(|x, y| x.0.total_cmp(&y.0));
            let got = bvh.pick(&ray, &vertices, &tris);
            assert_eq!(got.map(|g| g.0), brute.map(|b| b.0), "ray {k}");
        }
    }
}
