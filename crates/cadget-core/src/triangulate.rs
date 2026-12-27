//! Triangulation of planar polygons with holes (earcut).

use std::collections::HashMap;

use crate::tolerance::MERGE_TOLERANCE;
use glam::{DVec2, DVec3};

/// Right-handed in-plane axes (u, v) with u × v = normal.
pub fn plane_basis(normal: DVec3) -> (DVec3, DVec3) {
    let (u, _) = normal.any_orthonormal_pair();
    (u, normal.cross(u))
}

/// Projects `pts` onto the plane with `normal`, counter-clockwise stays counter-clockwise.
pub fn project(pts: &[DVec3], normal: DVec3) -> Vec<DVec2> {
    let (u, v) = plane_basis(normal);
    pts.iter().map(|p| DVec2::new(p.dot(u), p.dot(v))).collect()
}

/// Twice the signed area of a 2D polygon (positive if counter-clockwise).
pub fn signed_area2(p: &[DVec2]) -> f64 {
    (0..p.len())
        .map(|i| p[i].perp_dot(p[(i + 1) % p.len()]))
        .sum()
}

/// Even-odd point-in-polygon test.
pub fn point_in_polygon(p: DVec2, poly: &[DVec2]) -> bool {
    let mut inside = false;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x) {
            inside = !inside;
        }
    }
    inside
}

/// Distance from `p` to the segment `a`–`b`.
pub fn point_segment_distance(p: DVec2, a: DVec2, b: DVec2) -> f64 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_squared().max(f64::MIN_POSITIVE)).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

/// Smallest distance between the segments `a`–`b` and `c`–`d` (0 if they cross).
pub fn segment_distance(a: DVec2, b: DVec2, c: DVec2, d: DVec2) -> f64 {
    let side = |p: DVec2, q: DVec2, r: DVec2| (q - p).perp_dot(r - p);
    let (d1, d2) = (side(c, d, a), side(c, d, b));
    let (d3, d4) = (side(a, b, c), side(a, b, d));
    if d1 * d2 < 0.0 && d3 * d4 < 0.0 {
        // Two pieces of one line can seem to cross by rounding errors alone,
        // however far apart they are.
        let at = a + (b - a) * (d1 / (d1 - d2));
        let along = (at - c).dot(d - c);
        if (0.0..=(d - c).length_squared()).contains(&along) {
            return 0.0;
        }
    }
    point_segment_distance(a, c, d)
        .min(point_segment_distance(b, c, d))
        .min(point_segment_distance(c, a, b))
        .min(point_segment_distance(d, a, b))
}

/// Smallest distance between the edges of two closed polygons.
pub fn ring_distance(p: &[DVec2], q: &[DVec2]) -> f64 {
    let mut best = f64::INFINITY;
    for i in 0..p.len() {
        for j in 0..q.len() {
            best = best.min(segment_distance(
                p[i],
                p[(i + 1) % p.len()],
                q[j],
                q[(j + 1) % q.len()],
            ));
        }
    }
    best
}

/// Triangulates a polygon whose outer ring is counter-clockwise around `normal`
/// and whose holes are clockwise. Returns index triples into the concatenation
/// `outer ++ holes[0] ++ holes[1] ++ …`, each counter-clockwise around `normal`.
pub fn triangulate_with_holes(
    outer: &[DVec3],
    holes: &[Vec<DVec3>],
    normal: DVec3,
) -> Vec<[usize; 3]> {
    if outer.len() < 3 {
        return Vec::new();
    }
    let mut all: Vec<DVec3> = outer.to_vec();
    let mut hole_starts = Vec::with_capacity(holes.len());
    for h in holes {
        hole_starts.push(all.len());
        all.extend_from_slice(h);
    }
    let p2 = project(&all, normal);
    if outer.len() == 3 && holes.is_empty() {
        return vec![[0, 1, 2]];
    }
    let tris = cut_ears(&p2, &hole_starts);
    // Earcut winds all triangles alike; decide the turn once for the whole
    // polygon, since a sliver from collinear points has no reliable sign.
    let total: f64 = tris
        .iter()
        .map(|&[a, b, c]| (p2[b] - p2[a]).perp_dot(p2[c] - p2[a]))
        .sum();
    let mut tris: Vec<[usize; 3]> = tris
        .iter()
        .map(|&[a, b, c]| if total < 0.0 { [a, c, b] } else { [a, b, c] })
        .collect();
    // Earcut drops points that lie on a straight run of the boundary; the
    // neighbouring Face still has them, so split the triangle edge they lie on.
    let mut used = vec![false; all.len()];
    tris.iter().flatten().for_each(|&i| used[i] = true);
    for v in (0..all.len()).filter(|&v| !used[v]) {
        let on = |a: usize, b: usize| {
            let ab = p2[b] - p2[a];
            let t = (p2[v] - p2[a]).dot(ab) / ab.length_squared();
            t > 0.0 && t < 1.0 && point_segment_distance(p2[v], p2[a], p2[b]) < MERGE_TOLERANCE
        };
        let hit = tris
            .iter()
            .enumerate()
            .find_map(|(ti, t)| (0..3).find(|&k| on(t[k], t[(k + 1) % 3])).map(|k| (ti, k)));
        if let Some((ti, k)) = hit {
            let t = tris[ti];
            let (a, b, c) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
            tris[ti] = [a, v, c];
            tris.push([v, b, c]);
        }
    }
    // Every closed triangulation has this many triangles. Fewer: earcut left
    // out a flat one between corners in a line, such as those of a hole that
    // points at another corner.
    if tris.len() < all.len() + 2 * holes.len() - 2 {
        close_seams(&mut tris, &p2, &hole_starts);
    }
    tris
}

/// The triangles earcut finds. Where long Edges of the outline lie in one line
/// up to rounding errors, such as on both sides of a rod at a wall, it can
/// lay triangles over each other; seen turned a little, it does not.
fn cut_ears(pts: &[DVec2], hole_starts: &[usize]) -> Vec<[usize; 3]> {
    let twice = |[a, b, c]: [usize; 3]| (pts[b] - pts[a]).perp_dot(pts[c] - pts[a]);
    let ring = |from: usize, to: usize| -> f64 {
        (from + 1..to.max(from + 2) - 1)
            .map(|i| twice([from, i, i + 1]))
            .sum()
    };
    let starts = std::iter::once(0).chain(hole_starts.iter().copied());
    let ends = hole_starts.iter().copied().chain([pts.len()]);
    let area = starts.zip(ends).map(|(s, e)| ring(s, e)).sum::<f64>().abs();
    let mut best: Option<(f64, Vec<[usize; 3]>)> = None;
    for turn in [0.0, 0.3, 0.7, 1.1] {
        let by = DVec2::from_angle(turn);
        let seen = pts.iter().map(|p| match turn == 0.0 {
            true => [p.x, p.y],
            false => by.rotate(*p).to_array(),
        });
        let mut out: Vec<usize> = Vec::new();
        earcut::Earcut::new().earcut(seen, hole_starts, &mut out);
        let tris = out.as_chunks::<3>().0.to_vec();
        let covered: f64 = tris.iter().map(|t| twice(*t).abs()).sum();
        let off = (covered - area).abs();
        if best.as_ref().is_none_or(|(least, _)| off < *least) {
            best = Some((off, tris));
        }
        if off <= 1e-6 * area {
            break;
        }
    }
    best.expect("tried at least once").1
}

/// Splits triangles whose edge runs past a point their neighbours end at,
/// until the edges match. `hole_starts` is where the holes begin in `pts`.
fn close_seams(tris: &mut Vec<[usize; 3]>, pts: &[DVec2], hole_starts: &[usize]) {
    // Loops may touch: points at the same place count as one.
    let mut first: HashMap<[u64; 2], usize> = HashMap::new();
    let same: Vec<usize> = (pts.iter().enumerate())
        .map(|(i, p)| {
            let place = [p.x + 0.0, p.y + 0.0].map(f64::to_bits);
            *first.entry(place).or_insert(i)
        })
        .collect();
    let starts = std::iter::once(0).chain(hole_starts.iter().copied());
    let ends = hole_starts.iter().copied().chain([pts.len()]);
    // The boundary, as a neighbour outside would run it.
    let outside: Vec<(usize, usize)> = starts
        .zip(ends)
        .flat_map(|(s, e)| (s..e).map(move |i| (if i + 1 < e { i + 1 } else { s }, i)))
        .map(|(a, b)| (same[a], same[b]))
        .collect();
    // Each round splits at least one edge at a point it had not reached yet.
    for _ in 0..pts.len() {
        let mut open: HashMap<(usize, usize), i32> = HashMap::new();
        let inside = tris.iter().flat_map(|t| {
            let t = t.map(|i| same[i]);
            [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])]
        });
        for (a, b) in inside.chain(outside.iter().copied()) {
            // An edge and the same one the other way round cancel out.
            *open.entry((a, b)).or_default() += 1;
            *open.entry((b, a)).or_default() -= 1;
        }
        open.retain(|_, n| *n > 0);
        let mut loose: Vec<usize> = open.keys().flat_map(|&(a, b)| [a, b]).collect();
        loose.sort_unstable();
        loose.dedup();
        let mut split = false;
        for i in 0..tris.len() {
            let t = tris[i];
            let hit = (0..3).find_map(|k| {
                let (a, b, c) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
                if !open.contains_key(&(same[a], same[b])) {
                    return None;
                }
                let ab = pts[b] - pts[a];
                let on = |v: &usize| {
                    let t = (pts[*v] - pts[a]).dot(ab) / ab.length_squared();
                    let corner = [a, b, c].iter().any(|&x| same[x] == *v);
                    !corner
                        && t > 0.0
                        && t < 1.0
                        && point_segment_distance(pts[*v], pts[a], pts[b]) < MERGE_TOLERANCE
                };
                let v = loose.iter().copied().find(on)?;
                Some((a, b, c, v))
            });
            if let Some((a, b, c, v)) = hit {
                tris[i] = [a, v, c];
                tris.push([v, b, c]);
                split = true;
            }
        }
        if !split {
            return;
        }
    }
}

/// Triangulates a simple polygon (counter-clockwise around `normal`).
pub fn triangulate(poly: &[DVec3], normal: DVec3) -> Vec<[usize; 3]> {
    triangulate_with_holes(poly, &[], normal)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::polygon_normal;

    #[test]
    fn pieces_of_one_line_do_not_cross() {
        // The edges of a wall on both sides of a rod, 8 mm apart.
        let (a, b) = (
            DVec2::new(86.4659165658033, 16.36505646474515),
            DVec2::new(4.206351831321994, 0.3967787128903298),
        );
        let (c, d) = (
            DVec2::new(-4.048399737175669, -1.2056387840147633),
            DVec2::new(-86.30886616839258, -17.174091573799444),
        );
        assert!(segment_distance(a, b, c, d) > 8.0);
        let across = segment_distance(a, d, DVec2::new(0.0, 50.0), DVec2::new(1.0, -50.0));
        assert_eq!(across, 0.0);
    }

    /// A slanted wall behind a rod, whose edges go on in one line on the other
    /// side of it.
    #[test]
    fn triangles_do_not_lie_over_each_other() {
        let ring = [
            [-3.9199497532490546, 14.266750034516757, 0.0],
            [-78.05122808741882, 42.365518082771075, 0.0],
            [86.71871852664573, -19.49860288187476, -4.0],
            [86.52304992631318, -20.01482350220944, 0.0],
            [12.39542780171556, 8.082558693986035, 0.0],
            [13.640441698882785, 6.394376414874436, 8.240502948268889],
            [17.08655919886196, 4.828461756897939, 10.0],
            [86.03387842548179, -21.305375053046134, 10.0],
            [85.5447069246504, -22.59592660388283, 20.0],
            [-79.0295710890816, 39.78441498109768, 20.0],
            [-78.54039958825021, 41.07496653193438, 10.0],
            [-9.591034892735172, 14.940354406127309, 10.0],
            [-8.488326343793018, 14.543773467606009, 9.85507520050495],
            [-6.07274532644, 13.845409506207991, 8.383230792788803],
            [-5.376310632262788, 13.779846015417576, 7.038935757637955],
        ]
        .map(DVec3::from_array);
        let normal = polygon_normal(&ring);
        let twice = |a: DVec3, b: DVec3, c: DVec3| (b - a).cross(c - a).dot(normal);
        let area: f64 = (1..ring.len() - 1)
            .map(|i| twice(ring[0], ring[i], ring[i + 1]))
            .sum();
        let covered: f64 = (triangulate(&ring, normal).iter())
            .map(|t| twice(ring[t[0]], ring[t[1]], ring[t[2]]).abs())
            .sum();
        assert!((covered - area).abs() < 1e-3, "{covered} is not {area}");
    }

    /// Points on a straight run of the boundary must still be used, so the
    /// triangles meet a neighbouring Face that has them without T-junctions.
    #[test]
    fn collinear_boundary_points_are_kept() {
        let pts: Vec<DVec3> = [
            (0.0, 0.0),
            (6.0, 0.0),
            (7.0, 0.0),
            (10.0, 0.0),
            (10.0, 10.0),
            (0.0, 10.0),
        ]
        .iter()
        .map(|&(x, y)| DVec3::new(x, y, 5.0))
        .collect();
        let tris = triangulate(&pts, DVec3::Z);
        let mut used: Vec<usize> = tris.iter().flatten().copied().collect();
        used.sort();
        used.dedup();
        assert_eq!(used, (0..6).collect::<Vec<_>>());
        assert!((area(&pts, &tris) - 100.0).abs() < 1e-9);
        for t in &tris {
            let [a, b, c] = t.map(|i| pts[i]);
            assert!((b - a).cross(c - a).z >= 0.0, "counter-clockwise");
        }
    }

    /// The corner of a hole points at a corner of the outline, both corners of
    /// its side in a line with it.
    #[test]
    fn a_hole_in_line_with_a_corner_leaves_no_seam() {
        let outer = [
            (0.0, 0.0),
            (10.0, 0.0),
            (10.0, 0.2708333333333333),
            (10.0, 10.0),
            (0.0, 10.0),
        ];
        let hole = [
            (5.0, 5.0),
            (5.33, 5.33),
            (5.523170731707319, 5.120731707317072),
        ];
        let p = |&(x, y): &(f64, f64)| DVec3::new(x, y, 5.0);
        let outer: Vec<DVec3> = outer.iter().map(p).collect();
        let hole: Vec<DVec3> = hole.iter().map(p).collect();
        let tris = triangulate_with_holes(&outer, std::slice::from_ref(&hole), DVec3::Z);
        let mut open: Vec<[usize; 2]> = Vec::new();
        for t in &tris {
            for e in [[t[0], t[1]], [t[1], t[2]], [t[2], t[0]]] {
                match open.iter().position(|o| *o == [e[1], e[0]]) {
                    Some(i) => _ = open.swap_remove(i),
                    None => open.push(e),
                }
            }
        }
        open.sort_unstable();
        let outline = [
            [0, 1],
            [1, 2],
            [2, 3],
            [3, 4],
            [4, 0],
            [5, 6],
            [6, 7],
            [7, 5],
        ];
        assert_eq!(open, outline);
    }

    fn area(pts: &[DVec3], tris: &[[usize; 3]]) -> f64 {
        tris.iter()
            .map(|t| 0.5 * (pts[t[1]] - pts[t[0]]).cross(pts[t[2]] - pts[t[0]]).z)
            .sum()
    }

    #[test]
    fn square_gives_two_triangles() {
        let sq = [DVec3::ZERO, DVec3::X, DVec3::new(1.0, 1.0, 0.0), DVec3::Y];
        assert_eq!(triangulate(&sq, DVec3::Z).len(), 2);
    }

    #[test]
    fn concave_l_shape() {
        let l = [
            DVec3::new(0.0, 0.0, 0.0),
            DVec3::new(2.0, 0.0, 0.0),
            DVec3::new(2.0, 1.0, 0.0),
            DVec3::new(1.0, 1.0, 0.0),
            DVec3::new(1.0, 2.0, 0.0),
            DVec3::new(0.0, 2.0, 0.0),
        ];
        let tris = triangulate(&l, DVec3::Z);
        assert_eq!(tris.len(), 4);
        assert!((area(&l, &tris) - 3.0).abs() < 1e-12);
    }

    #[test]
    fn square_with_square_hole_keeps_orientation_and_area() {
        let outer = vec![
            DVec3::ZERO,
            DVec3::new(10.0, 0.0, 0.0),
            DVec3::new(10.0, 10.0, 0.0),
            DVec3::new(0.0, 10.0, 0.0),
        ];
        // clockwise hole, 0.01 mm wide
        let hole = vec![
            DVec3::new(5.0, 5.0, 0.0),
            DVec3::new(5.0, 5.01, 0.0),
            DVec3::new(5.01, 5.01, 0.0),
            DVec3::new(5.01, 5.0, 0.0),
        ];
        let tris = triangulate_with_holes(&outer, std::slice::from_ref(&hole), DVec3::Z);
        let all: Vec<DVec3> = outer.iter().chain(&hole).copied().collect();
        assert!((area(&all, &tris) - (100.0 - 0.0001)).abs() < 1e-9);
        assert!(tris.iter().all(|t| area(&all, &[*t]) > 0.0));
    }

    #[test]
    fn downward_normal_keeps_triangles_facing_down() {
        let sq = [DVec3::ZERO, DVec3::Y, DVec3::new(1.0, 1.0, 0.0), DVec3::X];
        let tris = triangulate(&sq, -DVec3::Z);
        assert!((area(&sq, &tris) + 1.0).abs() < 1e-12);
    }
}
