//! Splitting Body Faces along drawn Edges.

use cadget_core::command::{DrawLine, DrawRectangle, PushPull, Rotate};
use cadget_core::{Command, DVec3, Document, EntityId, FaceMesh};

/// Box 0..10 × 0..10 × 0..5; returns the Document and the Body id.
fn boxed() -> (Document, EntityId) {
    let mut doc = Document::new();
    let s = doc
        .execute(&Command::DrawRectangle(DrawRectangle {
            corner: [0.0, 0.0, 0.0],
            width: 10.0,
            depth: 10.0,
            ..Default::default()
        }))
        .unwrap()
        .created[0];
    let body = doc
        .execute(&Command::PushPull(PushPull {
            face: s,
            distance: 5.0,
        }))
        .unwrap()
        .created[0];
    (doc, body)
}

fn line(doc: &mut Document, pts: &[[f64; 3]]) {
    doc.execute(&Command::DrawLine(DrawLine {
        points: pts.to_vec(),
    }))
    .unwrap();
}

fn mesh(doc: &Document, body: EntityId) -> &FaceMesh {
    &doc.scene().body(body).unwrap().mesh
}

/// Areas of the Faces on the plane z = 5 facing up (holes subtracted), sorted.
fn top_areas(m: &FaceMesh) -> Vec<f64> {
    let area = |r: &[DVec3]| {
        (0..r.len())
            .map(|i| r[i].cross(r[(i + 1) % r.len()]))
            .sum::<DVec3>()
            .z
            / 2.0
    };
    let mut out: Vec<f64> = m
        .faces
        .iter()
        .filter(|f| m.face_normal(f).abs_diff_eq(DVec3::Z, 1e-9))
        .filter(|f| (m.vertices[f.outer[0] as usize].z - 5.0).abs() < 1e-9)
        .map(|f| {
            let a: f64 = f.loops().map(|l| area(&m.loop_points(l))).sum();
            (a * 1e6).round() / 1e6
        })
        .collect();
    out.sort_by(f64::total_cmp);
    out
}

fn loose_length(doc: &Document) -> f64 {
    let l: f64 = doc.scene().edges.iter().map(|e| e.a.distance(e.b)).sum();
    (l * 1e6).round() / 1e6
}

#[test]
fn a_line_from_edge_to_edge_splits_the_face() {
    let (mut doc, body) = boxed();
    line(&mut doc, &[[5.0, 0.0, 5.0], [5.0, 10.0, 5.0]]);
    let m = mesh(&doc, body);
    assert!(m.check_manifold().is_ok(), "{:?}", m.check_manifold());
    assert_eq!(top_areas(m), vec![50.0, 50.0]);
    assert_eq!(m.faces.len(), 7);
    assert!(doc.scene().edges.is_empty());
    assert!((m.volume() - 500.0).abs() < 1e-9);
}

#[test]
fn one_half_can_be_pulled_up() {
    let (mut doc, body) = boxed();
    line(&mut doc, &[[5.0, 0.0, 5.0], [5.0, 10.0, 5.0]]);
    let m = mesh(&doc, body);
    let half = m
        .faces
        .iter()
        .find(|f| {
            m.face_normal(f).abs_diff_eq(DVec3::Z, 1e-9)
                && m.face_points(f).iter().all(|p| p.x >= 5.0 && p.z == 5.0)
        })
        .unwrap()
        .id;
    doc.execute(&Command::PushPull(PushPull {
        face: half,
        distance: 3.0,
    }))
    .unwrap();
    let m = mesh(&doc, body);
    assert!(m.check_manifold().is_ok(), "{:?}", m.check_manifold());
    assert!((m.volume() - 650.0).abs() < 1e-9, "volume {}", m.volume());
}

#[test]
fn a_line_into_the_face_stays_a_loose_edge() {
    let (mut doc, body) = boxed();
    line(&mut doc, &[[5.0, 0.0, 5.0], [5.0, 4.0, 5.0]]);
    let m = mesh(&doc, body);
    assert!(m.check_manifold().is_ok(), "{:?}", m.check_manifold());
    assert_eq!(top_areas(m), vec![100.0]);
    assert_eq!(loose_length(&doc), 4.0);
}

#[test]
fn a_line_reaching_past_the_face_leaves_loose_ends() {
    let (mut doc, body) = boxed();
    line(&mut doc, &[[5.0, -3.0, 5.0], [5.0, 12.0, 5.0]]);
    let m = mesh(&doc, body);
    assert!(m.check_manifold().is_ok(), "{:?}", m.check_manifold());
    assert_eq!(top_areas(m), vec![50.0, 50.0]);
    assert_eq!(loose_length(&doc), 5.0);
}

#[test]
fn a_loop_on_the_face_cuts_a_new_face() {
    let (mut doc, body) = boxed();
    line(
        &mut doc,
        &[
            [2.0, 2.0, 5.0],
            [4.0, 2.0, 5.0],
            [4.0, 4.0, 5.0],
            [2.0, 4.0, 5.0],
            [2.0, 2.0, 5.0],
        ],
    );
    let m = mesh(&doc, body);
    assert!(m.check_manifold().is_ok(), "{:?}", m.check_manifold());
    assert_eq!(top_areas(m), vec![4.0, 96.0]);
    assert!(doc.scene().edges.is_empty());
}

/// Edges on a Face's boundary stay loose Edges, so loops next to a Body
/// (on the ground beside a box, say) can still close.
#[test]
fn a_line_along_an_existing_edge_leaves_the_body_alone() {
    let (mut doc, body) = boxed();
    let before = mesh(&doc, body).clone();
    line(&mut doc, &[[0.0, 0.0, 5.0], [10.0, 0.0, 5.0]]);
    assert_eq!(mesh(&doc, body), &before);
    assert_eq!(loose_length(&doc), 10.0);
}

#[test]
fn a_loop_beside_a_box_on_the_ground_becomes_a_face() {
    let (mut doc, body) = boxed();
    let before = mesh(&doc, body).clone();
    line(
        &mut doc,
        &[
            [10.0, 0.0, 0.0],
            [15.0, 0.0, 0.0],
            [15.0, 10.0, 0.0],
            [10.0, 10.0, 0.0],
            [10.0, 0.0, 0.0],
        ],
    );
    assert_eq!(mesh(&doc, body), &before);
    assert_eq!(doc.scene().sketch.len(), 1);
}

#[test]
fn a_rectangle_along_the_face_edges_leaves_no_loose_edges() {
    let (mut doc, body) = boxed();
    // Drawn before, so it stays.
    line(&mut doc, &[[0.0, 0.0, 5.0], [10.0, 0.0, 5.0]]);
    doc.execute(&Command::DrawRectangle(DrawRectangle {
        corner: [0.0, 10.0, 5.0],
        width: 10.0,
        depth: -2.0,
        ..Default::default()
    }))
    .unwrap();
    assert_eq!(top_areas(mesh(&doc, body)), vec![20.0, 80.0]);
    assert_eq!(loose_length(&doc), 10.0);
}

#[test]
fn a_rectangle_across_a_face_edge_is_imprinted() {
    let (mut doc, body) = boxed();
    doc.execute(&Command::DrawRectangle(DrawRectangle {
        corner: [5.0, 5.0, 5.0],
        width: 10.0,
        depth: 2.0,
        ..Default::default()
    }))
    .unwrap();
    let m = mesh(&doc, body);
    assert!(m.check_manifold().is_ok(), "{:?}", m.check_manifold());
    assert_eq!(top_areas(m), vec![10.0, 90.0]);
    assert_eq!(loose_length(&doc), 12.0);
    assert!(doc.scene().sketch.is_empty());
    let notch = m
        .faces
        .iter()
        .find(|f| {
            m.face_normal(f).abs_diff_eq(DVec3::Z, 1e-9)
                && m.face_points(f)
                    .iter()
                    .all(|p| p.x >= 5.0 && (5.0..=7.0).contains(&p.y))
        })
        .unwrap()
        .id;
    doc.execute(&Command::PushPull(PushPull {
        face: notch,
        distance: -2.0,
    }))
    .unwrap();
    let m = mesh(&doc, body);
    assert!(m.check_manifold().is_ok(), "{:?}", m.check_manifold());
    assert!((m.volume() - 480.0).abs() < 1e-9, "volume {}", m.volume());
}

/// Two Faces meeting back to back along an Edge: a wall of no thickness. Such a mesh still
/// passes check_manifold and has the right volume, but shows a wedge where a side should be open.
fn fins(m: &FaceMesh) -> Vec<(EntityId, EntityId)> {
    let mut by_edge = std::collections::HashMap::<(u32, u32), Vec<usize>>::new();
    for (fi, f) in m.faces.iter().enumerate() {
        for l in f.loops() {
            for i in 0..l.len() {
                let (a, b) = (l[i], l[(i + 1) % l.len()]);
                by_edge.entry((a.min(b), a.max(b))).or_default().push(fi);
            }
        }
    }
    let mut out = Vec::new();
    for fs in by_edge.values() {
        for (k, &i) in fs.iter().enumerate() {
            for &j in &fs[k + 1..] {
                let (a, b) = (&m.faces[i], &m.faces[j]);
                if m.face_normal(a).dot(m.face_normal(b)) < -0.999 {
                    out.push((a.id, b.id));
                }
            }
        }
    }
    out
}

/// Area of a Face, holes subtracted.
fn face_area(m: &FaceMesh, f: &cadget_core::Face) -> f64 {
    let n = m.face_normal(f);
    f.loops()
        .map(|l| {
            let r = m.loop_points(l);
            (0..r.len())
                .map(|i| r[i].cross(r[(i + 1) % r.len()]))
                .sum::<DVec3>()
                .dot(n)
                / 2.0
        })
        .sum()
}

/// The box turned by `angle`° about Z, a rectangle drawn on its top from the box's own
/// (`x`, `y`) with the box's x axis, and that rectangle's piece pushed or pulled by `distance`.
/// Returns the mesh and the volume it should have.
fn notch_in_turned_box(
    angle: f64,
    (x, y, w, d): (f64, f64, f64, f64),
    distance: f64,
) -> (FaceMesh, f64) {
    let (mut doc, body) = boxed();
    doc.execute(&Command::Rotate(Rotate {
        ids: vec![body],
        center: [0.0, 0.0, 0.0],
        axis: [0.0, 0.0, 1.0],
        angle,
        copy: false,
    }))
    .unwrap();
    let (sin, cos) = angle.to_radians().sin_cos();
    let (u, v) = (DVec3::new(cos, sin, 0.0), DVec3::new(-sin, cos, 0.0));
    doc.execute(&Command::DrawRectangle(DrawRectangle {
        corner: (u * x + v * y + DVec3::Z * 5.0).to_array(),
        width: w,
        depth: d,
        normal: None,
        x_axis: Some(u.to_array()),
    }))
    .unwrap();
    let m = mesh(&doc, body);
    // The rectangle's piece: the top Face holding its inner corner.
    let inner = u * (x + 0.01) + v * (y + 0.01) + DVec3::Z * 5.0;
    let notch = m
        .faces
        .iter()
        .filter(|f| m.face_normal(f).abs_diff_eq(DVec3::Z, 1e-9))
        .min_by(|a, b| {
            let near = |f: &cadget_core::Face| {
                m.face_points(f)
                    .iter()
                    .map(|p| p.distance(inner))
                    .fold(f64::MAX, f64::min)
            };
            near(a).total_cmp(&near(b))
        })
        .unwrap();
    let expected = m.volume() + face_area(m, notch) * distance;
    let id = notch.id;
    doc.execute(&Command::PushPull(PushPull { face: id, distance }))
        .unwrap();
    (mesh(&doc, body).clone(), expected)
}

/// The box turned about Z leaves no coordinate exact, so a rectangle imprinted across an edge
/// lies on the side Face only within rounding. Pushed in, it must still open that side.
#[test]
fn a_notch_at_the_edge_of_a_turned_box_opens_its_side() {
    for angle in [17.0, 30.0, 45.0, 60.0, 73.3] {
        for rect in [
            (5.0, 5.0, 10.0, 2.0),
            (5.0, 5.3, 10.0, 2.7),
            (2.5, 1.3, 10.0, 1.1),
            (2.5, 8.0, 3.0, 5.0),
            (-1.0, -1.0, 4.0, 4.0),
        ] {
            for distance in [-2.0, -5.0, 2.0] {
                let (m, expected) = notch_in_turned_box(angle, rect, distance);
                let case = format!("{angle}° {rect:?} by {distance}");
                assert!(
                    m.check_manifold().is_ok(),
                    "{case}: {:?}",
                    m.check_manifold()
                );
                assert_eq!(fins(&m), vec![], "{case}");
                assert!(
                    (m.volume() - expected).abs() < 1e-6,
                    "{case}: volume {} not {expected}",
                    m.volume()
                );
            }
        }
    }
}

/// A notch pushed deeper than the wall below its edge must not cut into the step beside it.
#[test]
fn a_notch_deeper_than_the_step_beside_it_leaves_the_step_whole() {
    let (mut doc, body) = boxed();
    doc.execute(&Command::DrawRectangle(DrawRectangle {
        corner: [0.0, 0.0, 5.0],
        width: 10.0,
        depth: 5.0,
        ..Default::default()
    }))
    .unwrap();
    let m = mesh(&doc, body);
    let half = m
        .faces
        .iter()
        .find(|f| {
            m.face_normal(f).abs_diff_eq(DVec3::Z, 1e-9)
                && m.face_points(f).iter().all(|p| p.y <= 5.0)
        })
        .unwrap()
        .id;
    doc.execute(&Command::PushPull(PushPull {
        face: half,
        distance: 5.0,
    }))
    .unwrap();
    // A 2 × 2 notch on the high part, its edge on the step's edge at y = 5.
    line(
        &mut doc,
        &[
            [2.0, 3.0, 10.0],
            [4.0, 3.0, 10.0],
            [4.0, 5.0, 10.0],
            [2.0, 5.0, 10.0],
            [2.0, 3.0, 10.0],
        ],
    );
    let m = mesh(&doc, body);
    let notch = m
        .faces
        .iter()
        .find(|f| {
            m.face_normal(f).abs_diff_eq(DVec3::Z, 1e-9) && (face_area(m, f) - 4.0).abs() < 1e-9
        })
        .unwrap()
        .id;
    doc.execute(&Command::PushPull(PushPull {
        face: notch,
        distance: -7.0,
    }))
    .unwrap();
    let m = mesh(&doc, body);
    assert!(m.check_manifold().is_ok(), "{:?}", m.check_manifold());
    assert_eq!(fins(m), vec![]);
    assert!(
        (m.volume() - (750.0 - 28.0)).abs() < 1e-9,
        "volume {}",
        m.volume()
    );
}

/// Issue 32: the triangle between the lines has a side in line with a corner
/// of the box.
#[test]
fn a_tiny_triangle_where_three_lines_nearly_meet_can_be_pulled_and_pushed() {
    let (mut doc, body) = boxed();
    line(&mut doc, &[[9.75, 9.75, 5.0], [3.25, 3.25, 5.0]]);
    line(&mut doc, &[[10.25, 0.0, 5.0], [1.25, 9.75, 5.0]]);
    line(&mut doc, &[[1.75, 4.25, 5.0], [8.25, 5.75, 5.0]]);
    let m = mesh(&doc, body).clone();
    let up = |f: &&cadget_core::Face| m.face_normal(f).abs_diff_eq(DVec3::Z, 1e-9);
    let top: Vec<_> = m.faces.iter().filter(up).map(|f| f.id).collect();
    assert_eq!(top.len(), 2);
    for face in top {
        for distance in [1.0, -1.0] {
            let mut d = Document::from_scene(doc.scene().clone());
            d.execute(&Command::PushPull(PushPull { face, distance }))
                .unwrap();
            assert!(mesh(&d, body).check_manifold().is_ok());
        }
    }
}

/// The Faces that stay on the top meet the pulled one in a corner whose
/// coordinates are rounded.
#[test]
fn faces_that_meet_in_a_corner_do_not_pass_through_each_other() {
    let (mut doc, body) = boxed();
    line(&mut doc, &[[11.5, 9.5, 5.0], [1.0, 7.0, 5.0]]);
    line(&mut doc, &[[2.5, 11.75, 5.0], [1.0, -1.0, 5.0]]);
    line(&mut doc, &[[8.75, 5.75, 5.0], [8.25, 10.25, 5.0]]);
    let m = mesh(&doc, body).clone();
    let up = |f: &&cadget_core::Face| m.face_normal(f).abs_diff_eq(DVec3::Z, 1e-9);
    for face in m.faces.iter().filter(up).map(|f| f.id) {
        let mut d = Document::from_scene(doc.scene().clone());
        d.execute(&Command::PushPull(PushPull {
            face,
            distance: 1.0,
        }))
        .unwrap();
        let report = d.scene().body(body).unwrap().cached().report();
        assert!(report.is_manifold(), "{report:?}");
    }
}

proptest::proptest! {
    /// Lines across the top keep the box manifold and its volume, and every
    /// resulting top Face can still be pulled up.
    #[test]
    fn random_lines_on_the_top_keep_the_box_whole(
        lines in proptest::collection::vec(
            ((-2.0..12.0f64, -2.0..12.0f64), (-2.0..12.0f64, -2.0..12.0f64)),
            1..5,
        )
    ) {
        let (mut doc, body) = boxed();
        for ((x0, y0), (x1, y1)) in lines {
            let r = |x: f64| (x * 4.0).round() / 4.0;
            let (a, b) = ([r(x0), r(y0), 5.0], [r(x1), r(y1), 5.0]);
            if a != b {
                line(&mut doc, &[a, b]);
            }
        }
        let m = mesh(&doc, body).clone();
        proptest::prop_assert!(m.check_manifold().is_ok(), "{:?}", m.check_manifold());
        proptest::prop_assert!((m.volume() - 500.0).abs() < 1e-6, "volume {}", m.volume());
        let total: f64 = top_areas(&m).iter().sum();
        proptest::prop_assert!((total - 100.0).abs() < 1e-5, "top area {total}");
        for f in m.faces.iter().filter(|f| m.face_normal(f).abs_diff_eq(DVec3::Z, 1e-9)) {
            let mut d = Document::from_scene(doc.scene().clone());
            d.execute(&Command::PushPull(PushPull { face: f.id, distance: 1.0 })).unwrap();
            let pulled = &d.scene().body(body).unwrap().mesh;
            proptest::prop_assert!(pulled.check_manifold().is_ok(), "after pull: {:?}", pulled.check_manifold());
            let report = d.scene().body(body).unwrap().cached().report();
            proptest::prop_assert_eq!(report.crossings, 0, "after pull");
        }
    }
}
