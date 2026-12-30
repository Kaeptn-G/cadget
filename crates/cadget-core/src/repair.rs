//! Mending meshes that are not Manifold.
//!
//! In this order: a side only one of two touching parts has is given to the
//! other, faces that are left over are dropped (walls inside the solid, fins,
//! sheets of no thickness), shells that touch get vertices of
//! their own (see `shells`), vertices on the open Edge of a neighbour divide
//! it, and holes are filled. Parts that pass through each other are united at
//! the end (see `unite`). Whatever cannot be decided without guessing
//! stays as it is and shows up as a problem.

use std::collections::{HashMap, HashSet};

use glam::{DVec2, DVec3};

use crate::edges::{TriEdges, key};
use crate::import::TriMesh;
use crate::mesh::polygon_normal;
use crate::shells::Columns;
use crate::tolerance::MERGE_TOLERANCE;
use crate::triangulate::{plane_basis, point_in_polygon, signed_area2, triangulate_with_holes};

/// Twice the area below which a triangle counts as degenerate, as in the clean-up.
const NO_AREA: f64 = 1e-10;

/// A hole this far off a plane is still filled as a flat one.
const FLAT: f64 = 1e-3;

/// Holes with a boundary that overlaps itself seen from the front are filled
/// by a search whose time grows with the cube of their Edges.
const MAX_SEARCH: usize = 256;

impl TriMesh {
    /// Mends a mesh as far as that is possible without guessing. Parts that
    /// pass through each other stay so.
    pub fn repaired(&self) -> TriMesh {
        self.mended().0
    }

    /// [`Self::repaired`], and whether it is known already that nothing passes
    /// through anything in it.
    pub(crate) fn mended(&self) -> (TriMesh, bool) {
        let mut m = self.weld();
        m.drop_bad_triangles();
        m.orient();
        for _ in 0..16 {
            if !m.settle_shared_edges() {
                break;
            }
            m.orient();
        }
        if m.separate() {
            m.drop_flat_shells();
            m.orient();
        }
        m.stitch();
        let (filled, clear) = m.fill_holes();
        if filled > 0 {
            m.orient();
            // A fill can meet an Edge that was there already.
            if m.separate() {
                m.orient();
            }
        }
        m.drop_inner_scraps();
        (m, clear)
    }

    /// Looks at Edges with a triangle too many or too few. Adds what one of
    /// two touching parts lacks, or drops patches that are clearly left over:
    /// walls within the solid, fins that end in the open, and one of two
    /// patches covering each other. Returns whether anything changed.
    fn settle_shared_edges(&mut self) -> bool {
        #[derive(Default)]
        struct Patch {
            tris: Vec<usize>,
            /// Length of the Edges shared with other patches, and of open ones.
            shared: f64,
            open: f64,
            /// Edges that are right once this patch is gone.
            good: Vec<u64>,
            /// All of those lie in solid.
            inner: bool,
            /// At all of those another patch lies in the same direction.
            covered: bool,
            /// Beside it two parts touch, and only one of them has it.
            between: bool,
            /// Edges that are only right without other patches, too.
            cross: Vec<u64>,
        }
        let uses = self.edge_uses();
        if uses.all().all(|(_, u)| u.len() <= 2) {
            return false;
        }
        // Patches end at Edges shared by more than two.
        let mut patch_of = vec![usize::MAX; self.triangles.len()];
        let mut patches: Vec<Patch> = Vec::new();
        for start in 0..self.triangles.len() {
            if patch_of[start] != usize::MAX {
                continue;
            }
            patch_of[start] = patches.len();
            let mut tris = vec![start];
            let mut next = 0;
            while let Some(&t) = tris.get(next) {
                next += 1;
                for n in uses.of(t).filter_map(|(_, users)| users.other(t)) {
                    if patch_of[n] == usize::MAX {
                        patch_of[n] = patches.len();
                        tris.push(n);
                    }
                }
            }
            patches.push(Patch {
                tris,
                inner: true,
                covered: true,
                ..Default::default()
            });
        }
        let mut users_of: HashMap<u64, Vec<usize>> = HashMap::new();
        for ((a, b), users) in uses.all().filter(|(_, u)| u.len() != 2) {
            let length = self.vertices[a as usize].distance(self.vertices[b as usize]);
            if users.len() == 1 {
                patches[patch_of[users.get(0)]].open += length;
                continue;
            }
            let edge = key(a, b);
            let at: Vec<usize> = users.iter().map(|t| patch_of[t]).collect();
            let around = self.around((a, b), users.iter());
            let balance = around.balance();
            for (i, s) in around.0.iter().enumerate() {
                let p = patch_of[s.tri];
                patches[p].shared += length;
                let alone = at.iter().filter(|x| **x == p).count() == 1;
                if !(alone && balance == if s.enter { 1 } else { -1 }) {
                    patches[p].cross.push(edge);
                    continue;
                }
                let mut rest = crate::shells::Around(around.0.clone());
                rest.0.remove(i);
                let touch = rest.0.iter().any(|x| {
                    let mut others = rest.0.iter();
                    x.enter && !x.beside(s) && others.any(|y| !y.enter && y.beside(x))
                });
                let covered = rest.0.iter().any(|o| o.enter == s.enter && o.beside(s));
                let p = &mut patches[p];
                p.good.push(edge);
                p.inner &= rest.is_inside(s);
                p.covered &= covered;
                p.between |= touch;
            }
            users_of.insert(edge, at);
        }
        // Where parts touch but one lacks a piece of its side, the other's is
        // also its own, the other way round.
        let missing = |p: &&Patch| p.between && p.cross.is_empty();
        let backs: Vec<[u32; 3]> = (patches.iter().filter(missing))
            .flat_map(|p| &p.tris)
            .map(|&t| self.triangles[t])
            .map(|[a, b, c]| [a, c, b])
            .collect();
        if !backs.is_empty() {
            self.triangles.extend(backs);
            return true;
        }
        let inner = |p: &Patch| !p.good.is_empty() && p.inner;
        // A flat fin is at least as long outside as where it is attached.
        let fin = |p: &Patch| !p.good.is_empty() && p.open > 0.0 && p.open >= 0.9 * p.shared;
        // Where one patch is a wall in the solid as long as another, a fin,
        // is part of it, either may be the one left over.
        let unclear = |i: usize| {
            let p = &patches[i];
            let others = p.good.iter().flat_map(|e| &users_of[e]);
            let mut others = others.filter(|&&o| o != i).map(|&o| &patches[o]);
            others.any(|o| {
                let same = o.good.iter().any(|e| p.good.contains(e));
                same && ((inner(p) && !fin(p) && fin(o) && !inner(o))
                    || (fin(p) && !inner(p) && inner(o) && !fin(o)))
            })
        };
        let mut out: HashSet<usize> = (0..patches.len())
            .filter(|&i| (inner(&patches[i]) || fin(&patches[i])) && !unclear(i))
            .collect();
        loop {
            let stays: Vec<usize> = (out.iter().copied())
                .filter(|&i| {
                    let mut cross = patches[i].cross.iter();
                    !cross.all(|e| users_of[e].iter().all(|p| out.contains(p)))
                })
                .collect();
            if stays.is_empty() {
                break;
            }
            stays.iter().for_each(|i| _ = out.remove(i));
        }
        // The same flat patch twice, divided into other triangles.
        let mut twins: HashMap<Vec<u64>, usize> = HashMap::new();
        for (i, p) in patches.iter_mut().enumerate() {
            let whole = p.covered && p.cross.is_empty() && p.open == 0.0 && !p.good.is_empty();
            if !whole || out.contains(&i) || !self.is_flat(&p.tris) {
                continue;
            }
            p.good.sort_unstable();
            if twins.insert(p.good.clone(), i).is_some() {
                out.insert(i);
                twins.remove(&p.good);
            }
        }
        if out.is_empty() || out.len() == patches.len() {
            return false;
        }
        let drop: Vec<bool> = patch_of.iter().map(|p| out.contains(p)).collect();
        self.drop_triangles(&drop);
        true
    }

    /// Whether `tris` lie in one plane.
    fn is_flat(&self, tris: &[usize]) -> bool {
        let sum: DVec3 = tris
            .iter()
            .map(|&t| self.normal_area(self.triangles[t]))
            .sum();
        let n = sum.normalize_or_zero();
        let d = self.corners(tris[0])[0].dot(n);
        let mut points = tris.iter().flat_map(|&t| self.corners(t));
        n != DVec3::ZERO && points.all(|p| (p.dot(n) - d).abs() < 10.0 * MERGE_TOLERANCE)
    }

    /// Drops closed shells that enclose nothing, unless there is nothing else.
    fn drop_flat_shells(&mut self) {
        let shells = self.shells(&self.edge_uses());
        let mut drop = vec![false; self.triangles.len()];
        let flat = |s: &&crate::shells::Shell| s.closed && s.is_flat();
        if shells.iter().all(|s| flat(&s)) {
            return;
        }
        for s in shells.iter().filter(flat) {
            s.tris.iter().for_each(|&t| drop[t] = true);
        }
        self.drop_triangles(&drop);
    }

    /// Drops open pieces that lie within the solid of a closed shell: no
    /// hole of theirs could be filled, and they show nowhere.
    fn drop_inner_scraps(&mut self) {
        let uses = self.edge_uses();
        let shells = self.shells(&uses);
        if shells.iter().all(|s| s.closed) || !shells.iter().any(|s| s.closed) {
            return;
        }
        let solid = shells.iter().filter(|s| s.is_solid());
        let solid: Vec<usize> = solid.flat_map(|s| s.tris.iter().copied()).collect();
        if solid.is_empty() {
            return;
        }
        let mut drop = vec![false; self.triangles.len()];
        {
            let columns = Columns::new(self, &solid);
            // Only loose ones: at an Edge shared by more, it is not clear what is what.
            let loose = |t: usize| uses.of(t).all(|(_, u)| u.len() <= 2);
            for s in shells.iter().filter(|s| !s.closed) {
                if (s.tris.iter()).all(|&t| loose(t) && columns.contain(self.middle(t))) {
                    s.tris.iter().for_each(|&t| drop[t] = true);
                }
            }
        }
        if drop.contains(&true) {
            self.drop_triangles(&drop);
        }
    }

    /// The closed loops of open Edges, as the triangles there run them. No
    /// loop passes a vertex twice.
    fn boundary(&self, uses: &TriEdges) -> Vec<Vec<u32>> {
        let mut next: HashMap<u32, Vec<u32>> = HashMap::new();
        let mut starts = Vec::new();
        for ((a, b), users) in uses.all().filter(|(_, u)| u.len() == 1) {
            let (from, to) = match self.runs(users.get(0), a, b) {
                true => (a, b),
                false => (b, a),
            };
            next.entry(from).or_default().push(to);
            starts.push(from);
        }
        starts.sort_unstable();
        let mut rings = Vec::new();
        let mut place: HashMap<u32, usize> = HashMap::new();
        for start in starts {
            let mut path = vec![start];
            place.insert(start, 0);
            while let Some(to) = path.last().and_then(|v| next.get_mut(v)?.pop()) {
                match place.get(&to) {
                    // Back on the path: the loop from there on is complete.
                    Some(&i) => {
                        for v in &path[i + 1..] {
                            place.remove(v);
                        }
                        rings.push(path[i..].to_vec());
                        path.truncate(i + 1);
                    }
                    None => {
                        place.insert(to, path.len());
                        path.push(to);
                    }
                }
            }
            for v in &path {
                place.remove(v);
            }
        }
        rings
    }

    /// Divides triangles where vertices of the same hole lie on their open
    /// Edge, so that a crack of no width closes.
    fn stitch(&mut self) {
        for _ in 0..8 {
            let uses = self.edge_uses();
            // By triangle, its Edge and the vertices along it.
            let mut cuts: HashMap<usize, (u32, u32, Vec<u32>)> = HashMap::new();
            let open: HashMap<u64, usize> = (uses.all())
                .filter(|(_, u)| u.len() == 1)
                .map(|((a, b), u)| (key(a, b), u.get(0)))
                .collect();
            for ring in self.boundary(&uses).iter().filter(|r| r.len() <= 4096) {
                let at = |i: u32| self.vertices[i as usize];
                for (k, &a) in ring.iter().enumerate() {
                    let b = ring[(k + 1) % ring.len()];
                    let (p, along) = (at(a), at(b) - at(a));
                    let length = along.length();
                    let dir = along / length;
                    let mut on: Vec<(f64, u32)> = ring
                        .iter()
                        .filter_map(|&v| {
                            let d = at(v) - p;
                            let t = d.dot(dir);
                            let near = 2.0 * MERGE_TOLERANCE;
                            let on = t > near && t < length - near;
                            (on && (d - dir * t).length() <= near).then_some((t, v))
                        })
                        .collect();
                    let t = open[&key(a, b)];
                    if on.is_empty() || on.iter().any(|(_, v)| self.triangles[t].contains(v)) {
                        continue;
                    }
                    on.sort_by(|x, y| x.0.total_cmp(&y.0));
                    // The other Edges of a triangle have their turn next time.
                    let on = on.into_iter().map(|(_, v)| v).collect();
                    cuts.entry(t).or_insert((a, b, on));
                }
            }
            if cuts.is_empty() {
                return;
            }
            for (t, (a, b, on)) in cuts {
                self.divide(t, a, b, &on);
            }
        }
    }

    /// Divides triangle `t`, which runs from `a` to `b`, at the vertices `on` between.
    pub(crate) fn divide(&mut self, t: usize, a: u32, b: u32, on: &[u32]) {
        let tri = self.triangles[t];
        let c = tri
            .into_iter()
            .find(|&i| i != a && i != b)
            .expect("three corners");
        self.triangles[t] = [a, on[0], c];
        for (i, &v) in on.iter().enumerate() {
            let to = on.get(i + 1).copied().unwrap_or(b);
            self.push([v, to, c], self.color(t));
        }
    }

    /// Fills holes with triangles where that is possible without overlaps.
    /// A flat loop within another in the same plane is an island: only what
    /// is between them is filled. A hole stays open if its fill would pass
    /// through something. Returns how many triangles were added, and whether
    /// it turned out that nothing passes through anything.
    fn fill_holes(&mut self) -> (usize, bool) {
        let uses = self.edge_uses();
        // The fill runs every open Edge the other way.
        let mut rings = self.boundary(&uses);
        rings.retain(|r| r.len() >= 3);
        if rings.is_empty() {
            return (0, false);
        }
        rings.iter_mut().for_each(|r| r.reverse());
        let points =
            |r: &[u32]| -> Vec<DVec3> { r.iter().map(|&i| self.vertices[i as usize]).collect() };
        /// The plane of a flat loop, and its size.
        struct Flat {
            normal: DVec3,
            offset: f64,
            area: f64,
        }
        let flat: Vec<Option<Flat>> = rings
            .iter()
            .map(|r| {
                let pts = points(r);
                let normal = polygon_normal(&pts);
                let offset = pts.iter().map(|p| p.dot(normal)).sum::<f64>() / pts.len() as f64;
                let off = |p: &DVec3| (p.dot(normal) - offset).abs();
                (normal != DVec3::ZERO && pts.iter().all(|p| off(p) < FLAT)).then(|| Flat {
                    normal,
                    offset,
                    area: signed_area2(&in_plane(&pts, normal)),
                })
            })
            .collect();
        // Each island goes to the smallest hole around it.
        let mut islands: Vec<Vec<usize>> = vec![Vec::new(); rings.len()];
        let mut is_island = vec![false; rings.len()];
        for (j, island) in flat.iter().enumerate() {
            let Some(f) = island else { continue };
            let hole = (flat.iter().enumerate())
                .filter_map(|(i, o)| {
                    let o = o.as_ref()?;
                    let same_plane =
                        f.normal.dot(o.normal) < -1.0 + 1e-6 && (f.offset + o.offset).abs() < FLAT;
                    (i != j && same_plane && o.area > f.area).then_some((i, o))
                })
                .filter(|(i, o)| {
                    let ring = in_plane(&points(&rings[*i]), o.normal);
                    let inner = in_plane(&points(&rings[j]), o.normal);
                    let inside = |p: &&DVec2| point_in_polygon(**p, &ring);
                    // Corners may lie on the outline; most tell.
                    inner.iter().filter(inside).count() * 2 > inner.len()
                })
                .min_by(|x, y| x.1.area.total_cmp(&y.1.area));
            if let Some((i, _)) = hole {
                islands[i].push(j);
                is_island[j] = true;
            }
        }
        let first = self.triangles.len();
        for i in (0..rings.len()).filter(|&i| !is_island[i]) {
            let loops: Vec<&[u32]> = std::iter::once(&rings[i][..])
                .chain(islands[i].iter().map(|&j| &rings[j][..]))
                .collect();
            let fill = self.fill(&loops);
            self.triangles.extend(fill.into_iter().flatten());
        }
        self.drop_flat_fills(first);
        let clear = self.drop_crossing_fills(first);
        (self.triangles.len() - first, clear)
    }

    /// Takes back every fill that passes through another surface or itself,
    /// such as a lid across a part that sticks out of the hole. Returns
    /// whether nothing at all passes through anything.
    fn drop_crossing_fills(&mut self, first: usize) -> bool {
        if self.triangles.len() == first {
            return false;
        }
        let is_fill = |t: usize| t >= first;
        let crossings = self.crossings();
        let mut bad: Vec<usize> = (crossings.iter().flat_map(|c| c.tris))
            .map(|t| t as usize)
            .filter(|&t| is_fill(t))
            .collect();
        if bad.is_empty() {
            return crossings.is_empty();
        }
        // The triangles of one fill hang together.
        let uses = self.edge_uses();
        let mut drop = vec![false; self.triangles.len()];
        while let Some(t) = bad.pop() {
            if std::mem::replace(&mut drop[t], true) {
                continue;
            }
            for (_, users) in uses.of(t) {
                bad.extend(users.iter().filter(|&o| is_fill(o)));
            }
        }
        self.drop_triangles(&drop);
        false
    }

    /// Takes back fills that only cover an open sheet from behind. `first`
    /// is where the fills start.
    fn drop_flat_fills(&mut self, first: usize) {
        let mut drop = vec![false; self.triangles.len()];
        for s in self.shells(&self.edge_uses()) {
            if s.closed && s.is_flat() {
                (s.tris.iter().filter(|&&t| t >= first)).for_each(|&t| drop[t] = true);
            }
        }
        if drop.contains(&true) {
            self.drop_triangles(&drop);
        }
    }

    /// Triangles that fill `loops`, a hole and the islands in it. `None` if
    /// they would overlap.
    fn fill(&self, loops: &[&[u32]]) -> Option<Vec<[u32; 3]>> {
        // Without the points on straight runs, which come back below: the
        // triangulation would have to look for each of them.
        let corners: Vec<Vec<u32>> = loops.iter().map(|l| self.corners_of(l)).collect();
        if corners[0].len() < 3 {
            return None;
        }
        let points =
            |r: &Vec<u32>| -> Vec<DVec3> { r.iter().map(|&i| self.vertices[i as usize]).collect() };
        let outer = points(&corners[0]);
        let holes: Vec<Vec<DVec3>> = corners[1..].iter().map(points).collect();
        let normal = polygon_normal(&outer);
        let index: Vec<u32> = corners.iter().flatten().copied().collect();
        let mut fill = if corners.iter().skip(1).any(|c| c.len() < 3) {
            return None;
        } else if simple(&outer, &holes, normal) {
            let tris = triangulate_with_holes(&outer, &holes, normal);
            let tris: Vec<[u32; 3]> = tris.iter().map(|t| t.map(|i| index[i])).collect();
            self.covers(&tris, &corners, normal).then_some(tris)
        } else {
            None
        };
        if fill.is_none() && corners.len() == 1 && index.len() <= MAX_SEARCH {
            fill = smallest_fill(&outer).map(|f| f.iter().map(|t| t.map(|i| index[i])).collect());
        }
        let mut fill = fill?;
        // The points on straight runs divide the triangles there.
        let mut at: HashMap<(u32, u32), usize> = HashMap::new();
        for (t, tri) in fill.iter().enumerate() {
            (0..3).for_each(|k| _ = at.insert((tri[k], tri[(k + 1) % 3]), t));
        }
        for (all, kept) in loops.iter().zip(&corners) {
            let start = all.iter().position(|v| *v == kept[0])?;
            let mut run = Vec::new();
            let mut a = kept[0];
            let mut left = kept[1..].iter().chain(&kept[..1]);
            let mut b = *left.next()?;
            for k in 1..=all.len() {
                let v = all[(start + k) % all.len()];
                if v != b {
                    run.push(v);
                    continue;
                }
                if !run.is_empty() {
                    let t = at[&(a, b)];
                    let c = fill[t].into_iter().find(|&i| i != a && i != b)?;
                    fill[t] = [a, run[0], c];
                    for (i, &v) in run.iter().enumerate() {
                        let to = run.get(i + 1).copied().unwrap_or(b);
                        // The last one takes over the Edge from `b`.
                        at.insert((to, c), fill.len());
                        fill.push([v, to, c]);
                    }
                    run.clear();
                }
                a = b;
                if let Some(&n) = left.next() {
                    b = n;
                }
            }
        }
        Some(fill)
    }

    /// `ring` without the points on straight runs.
    fn corners_of(&self, ring: &[u32]) -> Vec<u32> {
        let at = |i: usize| self.vertices[ring[i % ring.len()] as usize];
        let n = ring.len();
        let bends = |a: DVec3, b: DVec3, c: DVec3| {
            let (x, y) = (b - a, c - b);
            x.dot(y) <= 0.0 || x.cross(y).length() > 1e-9 * x.length() * y.length()
        };
        let Some(start) = (0..n).find(|&i| bends(at(i + n - 1), at(i), at(i + 1))) else {
            return Vec::new();
        };
        let mut out = vec![ring[start]];
        let mut last = at(start);
        for i in start + 1..start + n {
            if bends(last, at(i), at(i + 1)) {
                out.push(ring[i % n]);
                last = at(i);
            }
        }
        out
    }

    /// Whether `tris` have exactly `loops` as their outline and cover what
    /// is within, seen along `normal`, once.
    fn covers(&self, tris: &[[u32; 3]], loops: &[Vec<u32>], normal: DVec3) -> bool {
        let area = |r: &[u32]| {
            let pts: Vec<DVec3> = r.iter().map(|&i| self.vertices[i as usize]).collect();
            signed_area2(&in_plane(&pts, normal))
        };
        let whole: f64 = loops.iter().map(|l| area(l)).sum();
        let mut sum = 0.0;
        let mut edges: HashSet<(u32, u32)> = HashSet::with_capacity(tris.len() * 3);
        for t in tris {
            sum += area(t).abs();
            let fresh = (0..3).all(|k| edges.insert((t[k], t[(k + 1) % 3])));
            if !fresh || self.normal_area(*t).length() <= NO_AREA {
                return false;
            }
        }
        let outline = edges.iter().filter(|(a, b)| !edges.contains(&(*b, *a)));
        let ring =
            |l: &Vec<u32>| (0..l.len()).all(|k| edges.contains(&(l[k], l[(k + 1) % l.len()])));
        outline.count() == loops.iter().map(Vec::len).sum::<usize>()
            && loops.iter().all(ring)
            && (sum - whole).abs() <= 1e-6 * whole
    }
}

fn in_plane(pts: &[DVec3], normal: DVec3) -> Vec<DVec2> {
    let (u, v) = plane_basis(normal);
    // Measured from a point of its own, areas far out stay exact.
    let o = pts[0];
    pts.iter()
        .map(|p| DVec2::new((*p - o).dot(u), (*p - o).dot(v)))
        .collect()
}

/// Whether no two Edges of the loops cross, seen along `normal`.
pub(crate) fn simple(outer: &[DVec3], holes: &[Vec<DVec3>], normal: DVec3) -> bool {
    if normal == DVec3::ZERO {
        return false;
    }
    let (u, v) = plane_basis(normal);
    // Askew, so that the points along a side do not all have the same x.
    let (u, v) = (u * 0.8 + v * 0.6, v * 0.8 - u * 0.6);
    let flat = |p: &DVec3| DVec2::new((*p - outer[0]).dot(u), (*p - outer[0]).dot(v));
    let mut edges: Vec<[DVec2; 2]> = Vec::new();
    for ring in std::iter::once(outer).chain(holes.iter().map(Vec::as_slice)) {
        let p: Vec<DVec2> = ring.iter().map(flat).collect();
        edges.extend((0..p.len()).map(|i| [p[i], p[(i + 1) % p.len()]]));
    }
    edges.sort_by(|x, y| x[0].x.min(x[1].x).total_cmp(&y[0].x.min(y[1].x)));
    let side = |[a, b]: [DVec2; 2], p: DVec2| (b - a).perp_dot(p - a);
    edges.iter().enumerate().all(|(i, &e)| {
        let end = e[0].x.max(e[1].x);
        let (lo, hi) = (e[0].y.min(e[1].y), e[0].y.max(e[1].y));
        (edges[i + 1..].iter())
            .take_while(|f| f[0].x.min(f[1].x) <= end)
            .filter(|f| f[0].y.min(f[1].y) <= hi && f[0].y.max(f[1].y) >= lo)
            .all(|&f| {
                let across = side(e, f[0]) * side(e, f[1]) < 0.0;
                !(across && side(f, e[0]) * side(f, e[1]) < 0.0)
            })
    })
}

/// The triangles with the least area that fill the loop `p`, however it
/// bends in space. `None` if they would pass through each other.
fn smallest_fill(p: &[DVec3]) -> Option<Vec<[usize; 3]>> {
    let n = p.len();
    let area = |a: usize, b: usize, c: usize| {
        let twice = (p[b] - p[a]).cross(p[c] - p[a]).length();
        if twice <= NO_AREA {
            f64::INFINITY
        } else {
            twice
        }
    };
    // The least area between the points i and j, and the corner it takes.
    let mut best = vec![(0.0, 0usize); n * n];
    for span in 2..n {
        for i in 0..n - span {
            let j = i + span;
            best[i * n + j] = (i + 1..j)
                .map(|k| (best[i * n + k].0 + best[k * n + j].0 + area(i, k, j), k))
                .min_by(|x, y| x.0.total_cmp(&y.0))
                .expect("at least one corner between");
        }
    }
    if !best[n - 1].0.is_finite() {
        return None;
    }
    let mut out = Vec::with_capacity(n - 2);
    let mut open = vec![(0, n - 1)];
    while let Some((i, j)) = open.pop() {
        if j - i < 2 {
            continue;
        }
        let k = best[i * n + j].1;
        out.push([i, k, j]);
        open.extend([(i, k), (k, j)]);
    }
    let pierces = |[a, b]: [usize; 2], t: [usize; 3]| {
        if t.contains(&a) || t.contains(&b) {
            return false;
        }
        let volume = |x: usize, y: usize, z: usize, w: usize| {
            (p[y] - p[x]).cross(p[z] - p[x]).dot(p[w] - p[x])
        };
        let [x, y, z] = t;
        let around = [volume(a, b, x, y), volume(a, b, y, z), volume(a, b, z, x)];
        volume(x, y, z, a) * volume(x, y, z, b) < 0.0
            && (around.iter().all(|v| *v > 0.0) || around.iter().all(|v| *v < 0.0))
    };
    let clear = out.iter().all(|s| {
        let edges = [[s[0], s[1]], [s[1], s[2]], [s[2], s[0]]];
        (out.iter()).all(|t| edges.iter().all(|e| !pierces(*e, *t)))
    });
    clear.then_some(out)
}
