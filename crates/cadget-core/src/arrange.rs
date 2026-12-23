//! Planar arrangement: the regions a set of segments in a plane encloses.
//!
//! Segments are cut where they cross or touch, endpoints closer than the
//! Merge Tolerance become one vertex, and the resulting planar graph is
//! walked face by face. Edges that bound no region (open ends, bridges to
//! islands) are reported as dangling. Drawing tools use this to turn drawn
//! Edges into Faces and to split Faces along them.

use std::collections::BTreeSet;

use glam::DVec2;

use crate::tolerance::MERGE_TOLERANCE;
use crate::triangulate::{point_in_polygon, point_segment_distance, signed_area2};

/// One bounded region: the outer ring counter-clockwise, holes clockwise.
#[derive(Clone, Debug, PartialEq)]
pub struct Region {
    pub outer: Vec<DVec2>,
    pub holes: Vec<Vec<DVec2>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Arrangement {
    pub regions: Vec<Region>,
    /// Pieces of segments that bound no region.
    pub dangling: Vec<[DVec2; 2]>,
}

/// The regions enclosed by `segments` (in any direction and order).
pub fn arrange(segments: &[[DVec2; 2]]) -> Arrangement {
    let mut graph = Graph::default();
    let segs: Vec<(usize, usize)> = segments
        .iter()
        .map(|[a, b]| (graph.vertex(*a), graph.vertex(*b)))
        .filter(|(a, b)| a != b)
        .collect();
    // Crossings become vertices too.
    for (i, &(a, b)) in segs.iter().enumerate() {
        for &(c, d) in &segs[i + 1..] {
            let (pa, pb, pc, pd) = (graph.pts[a], graph.pts[b], graph.pts[c], graph.pts[d]);
            if let Some(x) = crossing(pa, pb, pc, pd) {
                graph.vertex(x);
            }
        }
    }
    // A vertex within the tolerance of a segment moves onto it, so cutting
    // there keeps the segment straight.
    for v in 0..graph.pts.len() {
        for &(a, b) in &segs {
            let (pa, pb, p) = (graph.pts[a], graph.pts[b], graph.pts[v]);
            if v != a && v != b && point_segment_distance(p, pa, pb) < MERGE_TOLERANCE {
                let ab = pb - pa;
                let t = ((p - pa).dot(ab) / ab.length_squared()).clamp(0.0, 1.0);
                graph.pts[v] = pa + ab * t;
                break;
            }
        }
    }
    // Every segment is cut at each vertex lying on it.
    let mut edges = BTreeSet::new();
    for &(a, b) in &segs {
        let (pa, pb) = (graph.pts[a], graph.pts[b]);
        let dir = pb - pa;
        let mut on: Vec<(f64, usize)> = (0..graph.pts.len())
            .filter(|&v| point_segment_distance(graph.pts[v], pa, pb) < MERGE_TOLERANCE)
            .map(|v| ((graph.pts[v] - pa).dot(dir), v))
            .collect();
        on.sort_by(|x, y| x.0.total_cmp(&y.0));
        for w in on.windows(2) {
            let (u, v) = (w[0].1, w[1].1);
            if u != v {
                edges.insert((u.min(v), u.max(v)));
            }
        }
    }
    graph.edges = edges.into_iter().collect();
    graph.alive = vec![true; graph.edges.len()];
    graph.solve()
}

/// The point where segments ab and cd cross, if they do.
pub(crate) fn crossing(a: DVec2, b: DVec2, c: DVec2, d: DVec2) -> Option<DVec2> {
    let (r, s) = (b - a, d - c);
    let denom = r.perp_dot(s);
    if denom.abs() < 1e-12 * r.length() * s.length() {
        return None;
    }
    let t = (c - a).perp_dot(s) / denom;
    let u = (c - a).perp_dot(r) / denom;
    let slack = |len: f64| MERGE_TOLERANCE / len;
    ((-slack(r.length())..=1.0 + slack(r.length())).contains(&t)
        && (-slack(s.length())..=1.0 + slack(s.length())).contains(&u))
    .then(|| a + r * t)
}

#[derive(Default)]
struct Graph {
    pts: Vec<DVec2>,
    edges: Vec<(usize, usize)>,
    alive: Vec<bool>,
}

impl Graph {
    /// The vertex at `p`, merged with an existing one within the tolerance.
    fn vertex(&mut self, p: DVec2) -> usize {
        match self
            .pts
            .iter()
            .position(|q| q.distance(p) < MERGE_TOLERANCE)
        {
            Some(i) => i,
            None => {
                self.pts.push(p);
                self.pts.len() - 1
            }
        }
    }

    fn solve(mut self) -> Arrangement {
        let mut dangling = Vec::new();
        let cycles = loop {
            self.prune_open_ends(&mut dangling);
            let cycles = self.trace();
            // An edge with the same cycle on both sides is a bridge.
            let mut owner = vec![usize::MAX; self.edges.len() * 2];
            for (ci, c) in cycles.iter().enumerate() {
                for &h in c {
                    owner[h] = ci;
                }
            }
            let bridges: Vec<usize> = (0..self.edges.len())
                .filter(|&e| self.alive[e] && owner[2 * e] == owner[2 * e + 1])
                .collect();
            if bridges.is_empty() {
                break cycles;
            }
            for e in bridges {
                self.kill(e, &mut dangling);
            }
        };
        Arrangement {
            regions: self.regions(&cycles),
            dangling,
        }
    }

    fn kill(&mut self, e: usize, dangling: &mut Vec<[DVec2; 2]>) {
        self.alive[e] = false;
        let (a, b) = self.edges[e];
        dangling.push([self.pts[a], self.pts[b]]);
    }

    /// Removes edges with a free end until none is left.
    fn prune_open_ends(&mut self, dangling: &mut Vec<[DVec2; 2]>) {
        loop {
            let mut degree = vec![0; self.pts.len()];
            for (e, &(a, b)) in self.edges.iter().enumerate() {
                if self.alive[e] {
                    degree[a] += 1;
                    degree[b] += 1;
                }
            }
            let open: Vec<usize> = (0..self.edges.len())
                .filter(|&e| {
                    let (a, b) = self.edges[e];
                    self.alive[e] && (degree[a] == 1 || degree[b] == 1)
                })
                .collect();
            if open.is_empty() {
                return;
            }
            for e in open {
                self.kill(e, dangling);
            }
        }
    }

    /// Half-edge `h` runs from `from(h)` to `to(h)`; `h ^ 1` is its twin.
    fn from(&self, h: usize) -> usize {
        let (a, b) = self.edges[h / 2];
        if h.is_multiple_of(2) { a } else { b }
    }

    fn to(&self, h: usize) -> usize {
        self.from(h ^ 1)
    }

    /// Every face boundary as a cycle of half-edges with its face on the left.
    fn trace(&self) -> Vec<Vec<usize>> {
        let mut out: Vec<Vec<usize>> = vec![Vec::new(); self.pts.len()];
        for h in 0..self.edges.len() * 2 {
            if self.alive[h / 2] {
                out[self.from(h)].push(h);
            }
        }
        let angle = |h: usize| {
            let d = self.pts[self.to(h)] - self.pts[self.from(h)];
            d.y.atan2(d.x)
        };
        for list in &mut out {
            list.sort_by(|x, y| angle(*x).total_cmp(&angle(*y)));
        }
        // Arriving at v, leave by the outgoing edge just clockwise of the way back.
        let next = |h: usize| {
            let list = &out[self.to(h)];
            let back = list
                .iter()
                .position(|&x| x == h ^ 1)
                .expect("twin is outgoing");
            list[(back + list.len() - 1) % list.len()]
        };
        let mut seen = vec![false; self.edges.len() * 2];
        let mut cycles = Vec::new();
        for start in 0..self.edges.len() * 2 {
            if seen[start] || !self.alive[start / 2] {
                continue;
            }
            let mut cycle = Vec::new();
            let mut h = start;
            while !seen[h] {
                seen[h] = true;
                cycle.push(h);
                h = next(h);
            }
            cycles.push(cycle);
        }
        cycles
    }

    /// Counter-clockwise cycles are regions; clockwise ones bound a
    /// connected piece from outside and become a hole of the smallest
    /// region of another piece around them.
    fn regions(&self, cycles: &[Vec<usize>]) -> Vec<Region> {
        let ring =
            |c: &Vec<usize>| -> Vec<DVec2> { c.iter().map(|&h| self.pts[self.from(h)]).collect() };
        let piece = self.pieces();
        let rings: Vec<(Vec<DVec2>, f64, usize)> = cycles
            .iter()
            .map(|c| {
                let r = ring(c);
                let area = signed_area2(&r) / 2.0;
                (r, area, piece[self.from(c[0])])
            })
            .collect();
        let mut regions: Vec<Region> = Vec::new();
        let mut index = vec![usize::MAX; rings.len()];
        for (i, (r, area, _)) in rings.iter().enumerate() {
            if *area > 0.0 {
                index[i] = regions.len();
                regions.push(Region {
                    outer: r.clone(),
                    holes: Vec::new(),
                });
            }
        }
        for (r, area, p) in &rings {
            if *area > 0.0 {
                continue;
            }
            let around = rings
                .iter()
                .enumerate()
                .filter(|(_, (o, a, q))| *a > 0.0 && q != p && point_in_polygon(r[0], o))
                .min_by(|x, y| x.1.1.total_cmp(&y.1.1));
            if let Some((i, _)) = around {
                regions[index[i]].holes.push(r.clone());
            }
        }
        regions
    }

    /// The connected piece each vertex belongs to (union–find over live edges).
    fn pieces(&self) -> Vec<usize> {
        let mut parent: Vec<usize> = (0..self.pts.len()).collect();
        fn root(parent: &mut [usize], mut v: usize) -> usize {
            while parent[v] != v {
                parent[v] = parent[parent[v]];
                v = parent[v];
            }
            v
        }
        for (e, &(a, b)) in self.edges.iter().enumerate() {
            if self.alive[e] {
                let (ra, rb) = (root(&mut parent, a), root(&mut parent, b));
                parent[ra] = rb;
            }
        }
        (0..self.pts.len()).map(|v| root(&mut parent, v)).collect()
    }
}
