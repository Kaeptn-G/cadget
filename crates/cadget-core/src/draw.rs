//! Drawing planar shapes: on the ground, in space, or onto a Body Face.

use glam::{DVec2, DVec3};

use crate::command::Outcome;
use crate::mesh::{Face, Ring};
use crate::scene::{Scene, SketchFace};
use crate::tolerance::{CHORD_TOLERANCE, MERGE_TOLERANCE};
use crate::triangulate::{plane_basis, point_in_polygon, ring_distance};

/// In-plane axes (u, v) of a drawing plane with u × v = `normal`.
///
/// `u` is `x_axis` projected into the plane if given, otherwise the world X
/// axis for horizontal planes and the horizontal direction Z × normal for all
/// others (so on a front face u runs along X and v up along Z).
pub fn drawing_axes(normal: DVec3, x_axis: Option<DVec3>) -> Option<(DVec3, DVec3)> {
    let n = normal.try_normalize()?;
    let u = match x_axis {
        Some(x) => (x - n * x.dot(n)).try_normalize()?,
        None if n.z.abs() > 1.0 - 1e-9 => DVec3::X,
        None => DVec3::Z.cross(n).normalize(),
    };
    Some((u, n.cross(u)))
}

/// Number of segments that keeps a circle of `radius` within `chord_tolerance`.
pub fn circle_segments(radius: f64, chord_tolerance: f64) -> u32 {
    let tol = chord_tolerance.max(1e-6).min(radius * 0.5);
    let n = (std::f64::consts::PI / (1.0 - tol / radius).acos()).ceil();
    (n as u32).clamp(8, 4096)
}

pub fn default_circle_segments(radius: f64) -> u32 {
    circle_segments(radius, CHORD_TOLERANCE)
}

/// Places a closed outline (counter-clockwise around `normal`).
///
/// If the outline lies strictly inside a Body Face with the same plane and
/// orientation, it is imprinted there: the Face gets a hole and the outline
/// becomes a new Face of the Body, ready to push/pull into a pocket or boss.
/// If it crosses the edge of a Body Face facing the same way, the Face is split along it like along
/// drawn Edges; the parts outside stay loose Edges, those along the Body's own Edges are not needed. Otherwise it
/// becomes a loose Sketch Face.
pub fn place_outline(scene: &mut Scene, outline: Vec<DVec3>, normal: DVec3) -> Outcome {
    if let Some((bi, fi)) = find_host_face(scene, &outline, normal) {
        let id = scene.alloc_id();
        let body = &mut scene.bodies[bi];
        let mesh = std::sync::Arc::make_mut(&mut body.mesh);
        let start = mesh.vertices.len() as u32;
        mesh.vertices.extend_from_slice(&outline);
        let ring: Vec<u32> = (start..start + outline.len() as u32).collect();
        let (u, v) = plane_basis(normal);
        let p2: Vec<DVec2> = outline
            .iter()
            .map(|p| DVec2::new(p.dot(u), p.dot(v)))
            .collect();
        let host = &mesh.faces[fi];
        // Holes of the host that the new outline encloses move into the new Face.
        let (inner, outer_holes): (Vec<Ring>, Vec<Ring>) =
            host.holes.iter().cloned().partition(|h| {
                let p = mesh.vertices[h[0] as usize];
                point_in_polygon(DVec2::new(p.dot(u), p.dot(v)), &p2)
            });
        let mut host_holes = outer_holes;
        host_holes.push(ring.iter().rev().copied().collect());
        mesh.faces[fi].holes = host_holes;
        mesh.faces.push(Face {
            id,
            outer: ring.into(),
            holes: inner,
            color: mesh.faces[fi].color,
        });
        return Outcome {
            created: vec![id],
            modified: vec![body.id],
            ..Default::default()
        };
    }
    if crate::sketch::crosses_body_face(scene, &outline, normal) {
        let before = scene.clone();
        let mut closed = outline.clone();
        closed.push(outline[0]);
        crate::sketch::draw_line(scene, &closed);
        crate::sketch::drop_edges_on_bodies(scene, &before);
        return crate::sketch::changes(&before, scene);
    }
    let id = scene.alloc_id();
    scene.sketch.push(SketchFace {
        id,
        outline,
        holes: Vec::new(),
        normal,
    });
    Outcome {
        created: vec![id],
        ..Default::default()
    }
}

/// The Body Face (body index, face index) that strictly contains `outline`.
fn find_host_face(scene: &Scene, outline: &[DVec3], normal: DVec3) -> Option<(usize, usize)> {
    let (u, v) = plane_basis(normal);
    let to2 = |p: DVec3| DVec2::new(p.dot(u), p.dot(v));
    let new2: Vec<DVec2> = outline.iter().map(|p| to2(*p)).collect();
    let offset = normal.dot(outline[0]);
    let editable = scene
        .bodies
        .iter()
        .enumerate()
        .filter(|(_, b)| b.kind == crate::scene::BodyKind::Editable);
    for (bi, b) in editable {
        for (fi, f) in b.mesh.faces.iter().enumerate() {
            let fp = b.mesh.face_points(f);
            let fnormal = b.mesh.face_normal(f);
            if fnormal.dot(normal) < 1.0 - 1e-9
                || (fnormal.dot(fp[0]) - offset).abs() > MERGE_TOLERANCE
            {
                continue;
            }
            let outer2: Vec<DVec2> = fp.iter().map(|p| to2(*p)).collect();
            let inside_outer = new2.iter().all(|p| point_in_polygon(*p, &outer2))
                && ring_distance(&new2, &outer2) > MERGE_TOLERANCE;
            if !inside_outer {
                continue;
            }
            let holes_ok = f.holes.iter().all(|h| {
                let h2: Vec<DVec2> = b.mesh.loop_points(h).iter().map(|p| to2(*p)).collect();
                ring_distance(&new2, &h2) > MERGE_TOLERANCE && !point_in_polygon(new2[0], &h2)
            });
            if holes_ok {
                return Some((bi, fi));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axes_are_right_handed_and_follow_conventions() {
        let (u, v) = drawing_axes(DVec3::Z, None).unwrap();
        assert_eq!((u, v), (DVec3::X, DVec3::Y));
        let (u, v) = drawing_axes(DVec3::NEG_Y, None).unwrap();
        assert!(u.abs_diff_eq(DVec3::X, 1e-12) && v.abs_diff_eq(DVec3::Z, 1e-12));
        let (u, v) = drawing_axes(DVec3::NEG_Z, None).unwrap();
        assert!(u.cross(v).abs_diff_eq(DVec3::NEG_Z, 1e-12));
        assert!(drawing_axes(DVec3::ZERO, None).is_none());
    }

    #[test]
    fn circle_segments_follow_the_chord_tolerance() {
        let n = circle_segments(1.5, 0.01);
        let sagitta = 1.5 * (1.0 - (std::f64::consts::PI / n as f64).cos());
        assert!(sagitta <= 0.01 && n < 40, "n = {n}");
        assert!(circle_segments(100.0, 0.01) > circle_segments(10.0, 0.01));
    }
}
