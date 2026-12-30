//! Shells: the closed surfaces a triangle mesh is made of.
//!
//! Where parts touch along an Edge, more than two triangles share it. Sorted
//! by their angle around the Edge, they bound wedges of solid; the two
//! triangles of a wedge belong together ([`Around`]). Following only such
//! pairs from triangle to triangle gives the shells, and giving each shell
//! vertices of its own makes the mesh Manifold without moving anything
//! ([`TriMesh::separate`]).
//!
//! From then on two vertices at the same place are on purpose: welding by
//! position would undo it.

use std::collections::{HashMap, HashSet, VecDeque};

use glam::{DVec2, DVec3};

use crate::edges::{TriEdges, Users};
use crate::import::TriMesh;
use crate::tolerance::MERGE_TOLERANCE;

/// Shells thinner than this enclose nothing: sheets counted from both sides.
const THIN: f64 = MERGE_TOLERANCE;

/// A triangle at an Edge, seen along it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Side {
    pub tri: usize,
    /// Where the triangle lies around the Edge, in radians.
    pub angle: f64,
    /// The angle the rounding of coordinates may be off by.
    slack: f64,
    /// Whether going round by growing angles enters the solid here.
    pub enter: bool,
}

impl Side {
    /// Whether both lie in one direction, as far as coordinates tell.
    pub fn beside(&self, o: &Side) -> bool {
        let d = (self.angle - o.angle).rem_euclid(std::f64::consts::TAU);
        d.min(std::f64::consts::TAU - d) <= self.slack + o.slack
    }
}

/// The triangles around one Edge in order. Where several lie in the same
/// direction, those where the solid ends come first: parts that touch there
/// follow each other instead of overlapping.
pub(crate) struct Around(pub Vec<Side>);

impl Around {
    /// How many more triangles enter the solid than leave it; 0 if the
    /// triangles can be paired.
    pub fn balance(&self) -> i32 {
        self.0.iter().map(|s| if s.enter { 1 } else { -1 }).sum()
    }

    /// Pairs of triangles that bound a wedge of solid between them, the one
    /// where it begins first. All are paired if [`Self::balance`] is 0.
    pub fn wedges(&self) -> Vec<(Side, Side)> {
        let mut open: Vec<Side> = Vec::new();
        let mut out = Vec::new();
        let mut done = vec![false; self.0.len()];
        // The second round closes wedges that reach past the start.
        for _ in 0..2 {
            for (i, s) in self.0.iter().enumerate() {
                if done[i] {
                    continue;
                }
                if s.enter {
                    open.push(*s);
                    done[i] = true;
                } else if let Some(e) = open.pop() {
                    out.push((e, *s));
                    done[i] = true;
                }
            }
        }
        out
    }

    /// Whether `s`, which need not be one of the triangles, lies within solid.
    pub fn is_inside(&self, s: &Side) -> bool {
        self.wedges().iter().any(|(from, to)| {
            let turn = |x: f64| (x - from.angle).rem_euclid(std::f64::consts::TAU);
            !s.beside(from) && !s.beside(to) && !from.beside(to) && turn(s.angle) < turn(to.angle)
        })
    }
}

/// Which triangles lie over a point of the ground plane, for telling whether
/// points are inside closed shells.
pub(crate) struct Columns<'a> {
    mesh: &'a TriMesh,
    lo: DVec2,
    cell: DVec2,
    n: usize,
    /// Where each cell starts in `items`.
    starts: Vec<u32>,
    items: Vec<u32>,
    /// Triangles over many cells, tested for every point.
    wide: Vec<u32>,
}

impl<'a> Columns<'a> {
    pub fn new(mesh: &'a TriMesh, tris: &[usize]) -> Self {
        let n = (tris.len() as f64).sqrt().ceil().clamp(1.0, 1024.0) as usize;
        let (mut lo, mut hi) = (DVec2::INFINITY, DVec2::NEG_INFINITY);
        for p in tris.iter().flat_map(|&t| mesh.corners(t)) {
            lo = lo.min(p.truncate());
            hi = hi.max(p.truncate());
        }
        let mut c = Columns {
            mesh,
            lo,
            cell: ((hi - lo) / n as f64).max(DVec2::splat(1e-9)),
            n,
            starts: Vec::new(),
            items: Vec::new(),
            wide: Vec::new(),
        };
        let mut at: Vec<(u32, u32)> = Vec::with_capacity(tris.len() * 2);
        for &t in tris {
            let [p, q, r] = mesh.corners(t).map(|p| p.truncate());
            let (x0, y0) = c.cell_of(p.min(q).min(r));
            let (x1, y1) = c.cell_of(p.max(q).max(r));
            if (x1 - x0 + 1) * (y1 - y0 + 1) > 64 {
                c.wide.push(t as u32);
                continue;
            }
            for y in y0..=y1 {
                at.extend((x0..=x1).map(|x| ((y * n + x) as u32, t as u32)));
            }
        }
        c.starts = vec![0; n * n + 1];
        for (cell, _) in &at {
            c.starts[*cell as usize + 1] += 1;
        }
        for i in 0..n * n {
            c.starts[i + 1] += c.starts[i];
        }
        let mut next = c.starts.clone();
        c.items = vec![0; at.len()];
        for (cell, t) in at {
            c.items[next[cell as usize] as usize] = t;
            next[cell as usize] += 1;
        }
        c
    }

    fn cell_of(&self, p: DVec2) -> (usize, usize) {
        let c = (p - self.lo) / self.cell;
        let last = self.n as f64 - 1.0;
        (c.x.clamp(0.0, last) as usize, c.y.clamp(0.0, last) as usize)
    }

    /// The heights at which the vertical through `p` passes the triangles.
    fn heights(&self, p: DVec2) -> Vec<f64> {
        let (x, y) = self.cell_of(p);
        let cell = y * self.n + x;
        let near = &self.items[self.starts[cell] as usize..self.starts[cell + 1] as usize];
        let mut out: Vec<f64> = (near.iter().chain(&self.wide))
            .filter_map(|&t| height_over(self.mesh.corners(t as usize), p))
            .collect();
        out.sort_unstable_by(f64::total_cmp);
        out
    }

    /// Whether `p` is inside the closed shells the triangles form.
    pub fn contain(&self, p: DVec3) -> bool {
        let above = self.heights(p.truncate()).into_iter().filter(|z| *z > p.z);
        above.count() % 2 == 1
    }
}

/// The height of a triangle over `p`. Triangles sharing an Edge agree on
/// which side of it `p` is, so a vertical passes a closed shell an even
/// number of times.
fn height_over(t: [DVec3; 3], p: DVec2) -> Option<f64> {
    let mut inside = false;
    for k in 0..3 {
        let (mut a, mut b) = (t[k], t[(k + 1) % 3]);
        if (a.y, a.x) > (b.y, b.x) {
            std::mem::swap(&mut a, &mut b);
        }
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x) {
            inside = !inside;
        }
    }
    let [a, b, c] = t;
    let n = (b - a).cross(c - a);
    inside.then(|| match n.z == 0.0 {
        true => a.z,
        false => a.z - (n.x * (p.x - a.x) + n.y * (p.y - a.y)) / n.z,
    })
}

/// A set of triangles joined by Edges.
pub(crate) struct Shell {
    pub tris: Vec<usize>,
    /// Whether every Edge has exactly two triangles.
    pub closed: bool,
    /// Six times the enclosed volume; negative if it faces inward.
    volume: f64,
    /// Twice the surface.
    area: f64,
    lo: DVec3,
    hi: DVec3,
}

impl Shell {
    /// Whether it encloses anything.
    pub fn is_solid(&self) -> bool {
        self.closed && !self.is_flat()
    }

    pub fn is_flat(&self) -> bool {
        // Volume over half the surface is about the thickness.
        self.volume.abs() / 6.0 <= THIN * self.area / 4.0
    }

    fn may_contain(&self, o: &Shell) -> bool {
        // A part and the cavity it fills are the same up to rounding: neither
        // contains the other.
        let same = 6.0 * THIN * o.area;
        self.is_solid()
            && (!o.closed || self.volume.abs() > o.volume.abs() + same)
            && self.lo.cmple(o.lo).all()
            && self.hi.cmpge(o.hi).all()
    }
}

/// The smallest solid shell around each shell, by index.
fn containers(mesh: &TriMesh, shells: &[Shell]) -> Vec<Option<usize>> {
    let mut columns: HashMap<usize, Columns> = HashMap::new();
    let mut order: Vec<usize> = (0..shells.len())
        .filter(|&i| shells[i].is_solid())
        .collect();
    order.sort_by(|&a, &b| shells[a].volume.abs().total_cmp(&shells[b].volume.abs()));
    shells
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let mut around = order
                .iter()
                .filter(|&&j| j != i && shells[j].may_contain(s));
            let first = around.next()?;
            // An open piece has no inside: all of it must be in there.
            let points: Vec<DVec3> = if s.is_solid() {
                vec![mesh.point_inside(s)]
            } else {
                let some = s.tris.iter().step_by(s.tris.len() / 32 + 1);
                some.map(|&t| mesh.middle(t)).collect()
            };
            std::iter::once(first).chain(around).copied().find(|&j| {
                let c = (columns.entry(j)).or_insert_with(|| Columns::new(mesh, &shells[j].tris));
                points.iter().all(|p| c.contain(*p))
            })
        })
        .collect()
}

/// What a triangle's Edge leads to.
const OPEN: u32 = u32::MAX;
/// All triangles at the Edge: they cannot be told apart.
const ALL: u32 = u32::MAX - 1;

fn root(parent: &mut [u32], mut i: u32) -> u32 {
    while parent[i as usize] != i {
        parent[i as usize] = parent[parent[i as usize] as usize];
        i = parent[i as usize];
    }
    i
}

fn join(parent: &mut [u32], a: u32, b: u32) {
    let (a, b) = (root(parent, a), root(parent, b));
    parent[a.max(b) as usize] = a.min(b);
}

impl TriMesh {
    pub(crate) fn corners(&self, t: usize) -> [DVec3; 3] {
        self.triangles[t].map(|i| self.vertices[i as usize])
    }

    pub(crate) fn middle(&self, t: usize) -> DVec3 {
        self.corners(t).into_iter().sum::<DVec3>() / 3.0
    }

    /// The triangles `users` around the Edge `a`–`b`.
    pub(crate) fn around(&self, (a, b): (u32, u32), users: impl Iterator<Item = usize>) -> Around {
        use std::f64::consts::{PI, TAU};
        let from = self.vertices[a as usize];
        let along = (self.vertices[b as usize] - from).normalize_or_zero();
        let (u, v) = along.any_orthonormal_pair();
        // `v` must be where growing angles go when looking against the Edge.
        let v = if u.cross(v).dot(along) < 0.0 { -v } else { v };
        let mut sides: Vec<Side> = users
            .map(|t| {
                let tri = self.triangles[t];
                let far = tri.into_iter().find(|&i| i != a && i != b).unwrap_or(a);
                let d = self.vertices[far as usize] - from;
                let (x, y) = (d.dot(u), d.dot(v));
                Side {
                    tri: t,
                    angle: y.atan2(x),
                    slack: (1.5 * MERGE_TOLERANCE / x.hypot(y).max(1e-12)).min(0.05),
                    // A triangle running a → b has its outside at growing angles.
                    enter: !self.runs(t, a, b),
                }
            })
            .collect();
        sides.sort_by(|x, y| x.angle.total_cmp(&y.angle));
        // Start after the widest gap, so nothing in one direction is torn apart.
        let n = sides.len();
        let gap = |i: usize| {
            let before = sides[(i + n - 1) % n].angle;
            (sides[i].angle - before).rem_euclid(TAU)
        };
        if let Some(first) = (0..n).max_by(|&i, &j| gap(i).total_cmp(&gap(j))) {
            sides.rotate_left(first);
        }
        debug_assert!(sides.iter().all(|s| s.angle.abs() <= PI + 1e-9));
        let mut at = 0;
        while at < n {
            let mut end = at + 1;
            while end < n && sides[end].beside(&sides[end - 1]) {
                end += 1;
            }
            sides[at..end].sort_by_key(|s| s.enter);
            at = end;
        }
        Around(sides)
    }

    /// The triangles joined through any Edge.
    pub(crate) fn shells(&self, uses: &TriEdges) -> Vec<Shell> {
        let mut seen = vec![false; self.triangles.len()];
        let mut out = Vec::new();
        for start in 0..self.triangles.len() {
            if seen[start] {
                continue;
            }
            seen[start] = true;
            let mut tris = vec![start];
            let mut closed = true;
            let mut next = 0;
            while let Some(&t) = tris.get(next) {
                next += 1;
                for (_, users) in uses.of(t) {
                    closed &= users.len() == 2;
                    for o in users.iter() {
                        if !std::mem::replace(&mut seen[o], true) {
                            tris.push(o);
                        }
                    }
                }
            }
            out.push(self.shell(tris, closed));
        }
        out
    }

    pub(crate) fn shell(&self, tris: Vec<usize>, closed: bool) -> Shell {
        let mut s = Shell {
            closed,
            volume: 0.0,
            area: 0.0,
            lo: DVec3::INFINITY,
            hi: DVec3::NEG_INFINITY,
            tris,
        };
        // Measured from a corner of its own, small volumes far out stay exact.
        let o = self.corners(s.tris[0])[0];
        for &t in &s.tris {
            let [a, b, c] = self.corners(t);
            s.volume += (a - o).dot((b - o).cross(c - o));
            s.area += (b - a).cross(c - a).length();
            s.lo = s.lo.min(a).min(b).min(c);
            s.hi = s.hi.max(a).max(b).max(c);
        }
        s
    }

    /// A point well inside a solid shell; one on any other.
    fn point_inside(&self, s: &Shell) -> DVec3 {
        let mut best = (0.0, self.middle(s.tris[0]));
        if !s.is_solid() {
            return best.1;
        }
        let flat = |t: usize| self.normal_area(self.triangles[t]).z.abs();
        let largest = (s.tris.iter().copied()).max_by(|&a, &b| flat(a).total_cmp(&flat(b)));
        let some = s.tris.iter().copied().step_by(s.tris.len() / 8 + 1);
        let columns = Columns::new(self, &s.tris);
        for t in largest.into_iter().chain(some) {
            let p = self.middle(t);
            for z in columns.heights(p.truncate()).as_chunks::<2>().0 {
                if z[1] - z[0] > best.0 {
                    best = (z[1] - z[0], p.truncate().extend((z[0] + z[1]) / 2.0));
                }
            }
        }
        best.1
    }

    /// Turns triangles so that neighbours agree, most of them staying as they
    /// are, then every closed shell so that it faces outward, or inward if it
    /// is a cavity. Shells that pass through each other keep facing alike or
    /// not, as the largest of them turns: one that faces inward may be a hole
    /// that sticks out. Returns how many triangles were turned.
    pub fn orient(&mut self) -> usize {
        let uses = self.edge_uses();
        self.orient_with(&uses)
    }

    /// [`Self::orient`] with this mesh's [`Self::edge_uses`].
    pub(crate) fn orient_with(&mut self, uses: &TriEdges) -> usize {
        let mut turned = vec![false; self.triangles.len()];
        let mut seen = vec![false; self.triangles.len()];
        let mut shells = Vec::new();
        let mut turn = |mesh: &mut TriMesh, t: usize| {
            mesh.triangles[t].swap(1, 2);
            turned[t] = !turned[t];
            turned[t]
        };
        for start in 0..self.triangles.len() {
            if seen[start] {
                continue;
            }
            seen[start] = true;
            let mut tris = vec![start];
            let (mut next, mut count, mut closed) = (0, 0, true);
            while let Some(&t) = tris.get(next) {
                next += 1;
                for ((a, b), users) in uses.of(t) {
                    let Some(n) = users.other(t) else {
                        closed = false;
                        continue;
                    };
                    if std::mem::replace(&mut seen[n], true) {
                        continue;
                    }
                    // A neighbour must run the shared Edge the other way.
                    if self.runs(n, a, b) == self.runs(t, a, b) {
                        turn(self, n);
                        count += 1;
                    }
                    tris.push(n);
                }
            }
            if count * 2 > tris.len() {
                tris.iter().for_each(|&t| _ = turn(self, t));
            }
            if closed {
                shells.push(self.shell(tris, true));
            }
        }
        if shells.iter().any(|s| s.volume < 0.0) {
            let around = containers(self, &shells);
            let largest = self.crossing_shells(&shells, &around);
            // From the outside in: whether each was turned, and faces outward now.
            let mut order: Vec<usize> = (0..shells.len()).collect();
            order.sort_by(|&a, &b| shells[b].volume.abs().total_cmp(&shells[a].volume.abs()));
            let mut now: Vec<(bool, bool)> = vec![(false, true); shells.len()];
            for i in order {
                let (turned, in_solid) = around[i].map_or((false, false), |c| now[c]);
                // Inside one that is inside out, a cavity faces outward.
                let outward = (shells[i].volume >= 0.0) != turned;
                let keep = outward || in_solid;
                now[i] = (turned == keep, outward || !in_solid);
                if largest[i] != i {
                    let turned = now[largest[i]].0;
                    now[i] = (turned, (shells[i].volume >= 0.0) != turned);
                }
                if now[i].0 {
                    shells[i].tris.iter().for_each(|&t| _ = turn(self, t));
                }
            }
        }
        turned.iter().filter(|t| **t).count()
    }

    /// For each shell the largest of those it hangs together with by passing
    /// through each other, itself if there are none. Looks only at shells that
    /// are in no other and where one of them faces inward.
    fn crossing_shells(&self, shells: &[Shell], around: &[Option<usize>]) -> Vec<usize> {
        let mut largest: Vec<u32> = (0..shells.len() as u32).collect();
        let free: Vec<usize> = (0..shells.len())
            .filter(|&i| around[i].is_none() && shells[i].is_solid())
            .collect();
        let meet = |a: &Shell, b: &Shell| a.lo.cmple(b.hi).all() && a.hi.cmpge(b.lo).all();
        let mut near: HashSet<usize> = HashSet::new();
        for &i in free.iter().filter(|&&i| shells[i].volume < 0.0) {
            for &j in free.iter().filter(|&&j| j != i) {
                if meet(&shells[i], &shells[j]) {
                    near.extend([i, j]);
                }
            }
        }
        if !near.is_empty() {
            // From the largest on, whose number `join` keeps.
            let mut near: Vec<usize> = near.into_iter().collect();
            let size = |i: usize| shells[i].volume.abs();
            near.sort_by(|&a, &b| size(b).total_cmp(&size(a)).then(a.cmp(&b)));
            let mut of = Vec::new();
            let mut some = TriMesh {
                vertices: self.vertices.clone(),
                ..Default::default()
            };
            for (k, &i) in near.iter().enumerate() {
                of.resize(of.len() + shells[i].tris.len(), k as u32);
                let tris = shells[i].tris.iter().map(|&t| self.triangles[t]);
                some.triangles.extend(tris);
            }
            let mut group: Vec<u32> = (0..near.len() as u32).collect();
            for c in some.crossings() {
                let [a, b] = c.tris.map(|t| of[t as usize]);
                join(&mut group, a, b);
            }
            for (k, &i) in near.iter().enumerate() {
                largest[i] = near[root(&mut group, k as u32) as usize] as u32;
            }
        }
        largest.into_iter().map(|i| i as usize).collect()
    }

    /// Gives every shell vertices of its own where shells touch along an
    /// Edge, and so also a shell that touches itself. Edges whose triangles
    /// cannot be paired stay as they are. Returns whether anything changed.
    pub(crate) fn separate(&mut self) -> bool {
        let uses = self.edge_uses();
        let shared: Vec<((u32, u32), Users)> = uses.all().filter(|(_, u)| u.len() > 2).collect();
        if shared.is_empty() {
            return false;
        }
        // Per Edge of a triangle, where it leads: a triangle, `OPEN` or `ALL`.
        let mut mate = vec![OPEN; self.triangles.len() * 3];
        let mut shell: Vec<u32> = (0..self.triangles.len() as u32).collect();
        for (_, users) in uses.all().filter(|(_, u)| u.len() == 2) {
            let (s, t) = (users.slot(0), users.slot(1));
            (mate[s], mate[t]) = (t as u32 / 3, s as u32 / 3);
            join(&mut shell, s as u32 / 3, t as u32 / 3);
        }
        let mut touched: HashSet<u32> = HashSet::new();
        let mut paired: Vec<(u32, u32)> = Vec::new();
        let mut unclear: Vec<((u32, u32), Users)> = Vec::new();
        let slot = |users: &Users, t: usize| {
            let i = users.iter().position(|u| u == t).expect("a user");
            users.slot(i)
        };
        let mut odd: Vec<((u32, u32), Users, Around)> = Vec::new();
        let mut pair = |around: &Around, edge, users: &Users, shell: &mut [u32]| {
            for (x, y) in around.wedges() {
                mate[slot(users, x.tri)] = y.tri as u32;
                mate[slot(users, y.tri)] = x.tri as u32;
                join(shell, x.tri as u32, y.tri as u32);
            }
            touched.extend(<[u32; 2]>::from(edge));
            paired.push(edge);
        };
        for (edge, users) in &shared {
            let around = self.around(*edge, users.iter());
            match around.balance() {
                0 => pair(&around, *edge, users, &mut shell),
                _ => odd.push((*edge, *users, around)),
            }
        }
        let single = self.at_holes(&uses, &odd, &mut shell);
        for ((edge, users, mut around), single) in odd.into_iter().zip(single) {
            if let Some(t) = single {
                around.0.retain(|s| s.tri != t);
                pair(&around, edge, &users, &mut shell);
                continue;
            }
            unclear.push((edge, users));
        }
        for (_, users) in unclear {
            for t in users.iter() {
                mate[slot(&users, t)] = ALL;
                join(&mut shell, users.get(0) as u32, t as u32);
            }
        }
        paired.sort_unstable();
        // Vertices at which a shell touches itself along an Edge.
        let mut own: HashSet<(u32, u32)> = HashSet::new();
        for (edge, users) in shared
            .iter()
            .filter(|(e, _)| paired.binary_search(e).is_ok())
        {
            let mut count: HashMap<u32, usize> = HashMap::new();
            for t in users.iter() {
                *count.entry(root(&mut shell, t as u32)).or_default() += 1;
            }
            for (s, _) in count.into_iter().filter(|(_, n)| *n > 2) {
                own.extend([(edge.0, s), (edge.1, s)]);
            }
        }
        // The triangles at each touched vertex.
        let mut at: Vec<(u32, u32)> = (self.triangles.iter().enumerate())
            .flat_map(|(t, tri)| tri.map(|v| (v, t as u32)))
            .filter(|(v, _)| touched.contains(v))
            .collect();
        at.sort_unstable();
        let mut changed = false;
        for fan in at.chunk_by(|x, y| x.0 == y.0) {
            let v = fan[0].0;
            let place = |t: u32| fan.binary_search(&(v, t)).ok().map(|i| i as u32);
            let mut group: Vec<u32> = (0..fan.len() as u32).collect();
            let mut first: HashMap<u32, u32> = HashMap::new();
            for (i, &(_, t)) in fan.iter().enumerate() {
                let i = i as u32;
                let tri = self.triangles[t as usize];
                let edges = uses.of(t as usize).enumerate();
                for (k, (_, users)) in edges.filter(|(k, _)| tri[*k] == v || tri[(k + 1) % 3] == v)
                {
                    match mate[t as usize * 3 + k] {
                        OPEN => {}
                        ALL => users.iter().for_each(|o| {
                            join(&mut group, i, place(o as u32).expect("at the same vertex"));
                        }),
                        o => join(&mut group, i, place(o).expect("at the same vertex")),
                    }
                }
                // One vertex per shell is enough unless it touches itself.
                let s = root(&mut shell, t);
                if !own.contains(&(v, s)) {
                    let f = *first.entry(s).or_insert(i);
                    join(&mut group, i, f);
                }
            }
            let mut copy: HashMap<u32, u32> = HashMap::from([(0, v)]);
            for (i, &(_, t)) in fan.iter().enumerate() {
                let g = root(&mut group, i as u32);
                let w = *copy.entry(g).or_insert_with(|| {
                    self.vertices.push(self.vertices[v as usize]);
                    self.vertices.len() as u32 - 1
                });
                if w != v {
                    changed = true;
                    let tri = &mut self.triangles[t as usize];
                    tri.iter_mut().filter(|i| **i == v).for_each(|i| *i = w);
                }
            }
        }
        self.divide_touching_edges() || changed
    }

    /// For each of the `odd` Edges, with one triangle too few, the triangle
    /// that has a hole beside it there, if that is clear: open Edges of the
    /// same shell must go on at both ends. `shell` tells what is joined so far.
    fn at_holes(
        &self,
        uses: &TriEdges,
        odd: &[((u32, u32), Users, Around)],
        shell: &mut [u32],
    ) -> Vec<Option<usize>> {
        if odd.is_empty() {
            return Vec::new();
        }
        // How many open Edges, or Edges that may be, each shell has at a vertex.
        let mut ends: HashMap<(u32, u32), usize> = HashMap::new();
        for ((a, b), users) in uses.all().filter(|(_, u)| u.len() == 1) {
            let s = root(shell, users.get(0) as u32);
            *ends.entry((a, s)).or_default() += 1;
            *ends.entry((b, s)).or_default() += 1;
        }
        let mut may: Vec<(usize, u32, usize)> = Vec::new();
        for (i, ((a, b), _, around)) in odd.iter().enumerate() {
            let balance = around.balance();
            for x in around
                .0
                .iter()
                .filter(|x| balance == if x.enter { 1 } else { -1 })
            {
                let s = root(shell, x.tri as u32);
                *ends.entry((*a, s)).or_default() += 1;
                *ends.entry((*b, s)).or_default() += 1;
                may.push((i, s, x.tri));
            }
        }
        loop {
            let before = may.len();
            may.retain(|&(i, s, _)| {
                let (a, b) = odd[i].0;
                let goes_on = ends[&(a, s)] > 1 && ends[&(b, s)] > 1;
                if !goes_on {
                    *ends.get_mut(&(a, s)).expect("counted") -= 1;
                    *ends.get_mut(&(b, s)).expect("counted") -= 1;
                }
                goes_on
            });
            if may.len() == before {
                break;
            }
        }
        let mut out = vec![None; odd.len()];
        for at in may.chunk_by(|x, y| x.0 == y.0) {
            if let [(i, _, t)] = at {
                out[*i] = Some(*t);
            }
        }
        out
    }

    /// Where a shell touches itself along a single Edge, both ends of it can
    /// belong to one surface; then only a point between them tells the two
    /// pairs of triangles apart. Returns whether there were any such Edges.
    fn divide_touching_edges(&mut self) -> bool {
        for round in 0..16 {
            let uses = self.edge_uses();
            let mut busy: HashSet<usize> = HashSet::new();
            let mut cuts = Vec::new();
            for (edge, users) in uses.all().filter(|(_, u)| u.len() > 2) {
                let around = self.around(edge, users.iter());
                if around.balance() != 0 || users.iter().any(|t| busy.contains(&t)) {
                    continue;
                }
                busy.extend(users.iter());
                cuts.push((edge, around.wedges()));
            }
            if cuts.is_empty() {
                return round > 0;
            }
            for ((a, b), pairs) in cuts {
                let middle = (self.vertices[a as usize] + self.vertices[b as usize]) / 2.0;
                for (enter, leave) in pairs {
                    let v = self.vertices.len() as u32;
                    self.vertices.push(middle);
                    self.divide(leave.tri, a, b, &[v]);
                    self.divide(enter.tri, b, a, &[v]);
                }
            }
        }
        true
    }

    /// The parts of a clean mesh ([`Self::weld`], [`Self::drop_bad_triangles`],
    /// [`Self::orient`]): its solid shells, each with the cavities and open
    /// pieces inside it, in the order of the file. Open pieces outside of all
    /// of them come last, together.
    pub fn parts(mut self) -> Parts {
        if self.separate() {
            self.orient();
        }
        let shells = self.shells(&self.edge_uses());
        let solid = |s: &Shell| s.is_solid() && s.volume > 0.0;
        let around = containers(&self, &shells);
        let mut of: Vec<Option<usize>> = vec![None; shells.len()];
        let mut parts: Vec<Vec<usize>> = Vec::new();
        for (i, s) in shells.iter().enumerate().filter(|(_, s)| solid(s)) {
            of[i] = Some(parts.len());
            parts.push(s.tris.clone());
        }
        let closed = parts.len();
        let mut rest = Vec::new();
        for (i, s) in shells.iter().enumerate().filter(|(_, s)| !solid(s)) {
            let mut c = around[i];
            while let Some(j) = c.filter(|&j| of[j].is_none()) {
                c = around[j];
            }
            match c.and_then(|j| of[j]) {
                Some(p) => parts[p].extend(&s.tris),
                None => rest.extend(&s.tris),
            }
        }
        if !rest.is_empty() {
            parts.push(rest);
        }
        parts.iter_mut().for_each(|p| p.sort_unstable());
        Parts {
            mesh: self,
            parts,
            closed,
        }
    }

    /// Drops one of each two triangles that cover each other and face
    /// opposite ways, unless parts touch there. `pairs` are those triangles.
    pub(crate) fn drop_backs(&mut self, pairs: &[(u32, u32)]) {
        let uses = self.edge_uses();
        let mut twin: HashMap<usize, usize> = HashMap::new();
        for &(a, b) in pairs {
            twin.insert(a as usize, b as usize);
            twin.insert(b as usize, a as usize);
        }
        let mut drop = vec![false; self.triangles.len()];
        let mut seen: HashSet<usize> = HashSet::new();
        for &(start, _) in pairs {
            if seen.contains(&(start as usize)) {
                continue;
            }
            // The pairs around this one, and what lies at their Edges.
            let mut patch = Vec::new();
            let mut queue = VecDeque::from([start as usize]);
            let (mut one, mut more, mut rim) = (0, 0, 0);
            while let Some(t) = queue.pop_front() {
                if !seen.insert(t) {
                    continue;
                }
                seen.insert(twin[&t]);
                patch.push(t);
                for (_, users) in uses.of(t) {
                    let others = users.iter().filter(|u| !twin.contains_key(u)).count();
                    match (others, users.len()) {
                        (0, 2) => rim += 1,
                        (0, _) => {}
                        (1, _) => one += 1,
                        _ => more += 1,
                    }
                    queue.extend(users.iter().filter(|u| twin.contains_key(u)));
                }
            }
            let keep = if one + more > 0 {
                // Beside a single triangle, one of the two is surplus.
                more > one
            } else if rim > 0 {
                false // a sheet drawn from both sides
            } else {
                // A closed shell twice: a part that fills a cavity exactly,
                // or everything drawn from both sides.
                let mut one = TriMesh {
                    vertices: self.vertices.clone(),
                    triangles: patch.iter().map(|&t| self.triangles[t]).collect(),
                    colors: Vec::new(),
                };
                one.orient();
                let p = one.point_inside(&one.shell((0..patch.len()).collect(), true));
                let ours: HashSet<usize> = patch.iter().flat_map(|t| [*t, twin[t]]).collect();
                let rest: Vec<usize> = (0..self.triangles.len())
                    .filter(|t| !ours.contains(t))
                    .collect();
                !rest.is_empty() && Columns::new(self, &rest).contain(p)
            };
            if !keep {
                patch.iter().for_each(|t| drop[(*t).max(twin[t])] = true);
            }
        }
        self.drop_triangles(&drop);
    }

    pub(crate) fn drop_triangles(&mut self, drop: &[bool]) {
        let kept = |i: &mut usize| {
            *i += 1;
            !drop[*i - 1]
        };
        let (mut i, mut j) = (0, 0);
        self.triangles.retain(|_| kept(&mut i));
        self.colors.retain(|_| kept(&mut j));
        self.compact();
    }
}

/// What [`TriMesh::parts`] finds.
pub struct Parts {
    /// The mesh, with vertices of its own for each part.
    pub mesh: TriMesh,
    /// The triangles of each part.
    pub parts: Vec<Vec<usize>>,
    /// How many of the parts are closed.
    pub closed: usize,
}

impl Parts {
    /// Each part as a mesh of its own.
    pub fn meshes(&self) -> impl Iterator<Item = TriMesh> + '_ {
        // Each vertex belongs to one part, or is copied to the next.
        let mut map = vec![(u32::MAX, 0); self.mesh.vertices.len()];
        self.parts.iter().enumerate().map(move |(i, tris)| {
            let mut out = TriMesh::default();
            for &t in tris {
                let tri = self.mesh.triangles[t].map(|v| {
                    let m = &mut map[v as usize];
                    if m.0 != i as u32 {
                        *m = (i as u32, out.vertices.len() as u32);
                        out.vertices.push(self.mesh.vertices[v as usize]);
                    }
                    m.1
                });
                out.push(tri, self.mesh.color(t));
            }
            out
        })
    }
}
