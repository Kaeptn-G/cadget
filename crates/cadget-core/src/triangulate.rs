//! Triangulation of planar polygons with holes (earcut).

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
        return 0.0;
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
    let mut out: Vec<usize> = Vec::new();
    earcut::Earcut::new().earcut(p2.iter().map(|p| [p.x, p.y]), &hole_starts, &mut out);
    let tris = out.as_chunks::<3>().0;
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
    tris
}

/// Triangulates a simple polygon (counter-clockwise around `normal`).
pub fn triangulate(poly: &[DVec3], normal: DVec3) -> Vec<[usize; 3]> {
    triangulate_with_holes(poly, &[], normal)
}

#[cfg(test)]
mod tests {
    use super::*;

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
