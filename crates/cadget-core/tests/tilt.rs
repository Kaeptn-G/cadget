//! Rotating a Face of a Body: slanted walls, wedges, tilted tops.

use cadget_core::command::{
    ChamferEdges, Command, DrawCircle, DrawRectangle, PushPull, RotateFace, RoundEdges,
};
use cadget_core::{Body, CommandError, Document, EntityId, Outcome};
use glam::DVec3;

fn block(size: [f64; 3]) -> Document {
    let mut doc = Document::new();
    let r = Command::DrawRectangle(DrawRectangle {
        width: size[0],
        depth: size[1],
        ..Default::default()
    });
    let face = doc.execute(&r).unwrap().created[0];
    pull(&mut doc, face, size[2]);
    doc
}

fn circle(doc: &mut Document, center: [f64; 3], radius: f64) -> EntityId {
    let c = Command::DrawCircle(DrawCircle {
        center,
        radius,
        ..Default::default()
    });
    doc.execute(&c).unwrap().created[0]
}

fn cylinder() -> Document {
    let mut doc = Document::new();
    let c = circle(&mut doc, [0.0; 3], 10.0);
    pull(&mut doc, c, 20.0);
    doc
}

fn pull(doc: &mut Document, face: EntityId, distance: f64) {
    doc.execute(&Command::PushPull(PushPull { face, distance }))
        .unwrap();
}

fn rotate(
    doc: &mut Document,
    face: EntityId,
    center: [f64; 3],
    axis: [f64; 3],
    angle: f64,
) -> Result<Outcome, CommandError> {
    doc.execute(&Command::RotateFace(RotateFace {
        face,
        center,
        axis,
        angle,
    }))
}

/// The Body, which must be sound.
fn body(doc: &Document) -> &Body {
    let b = &doc.scene().bodies[0];
    let report = b.cached().report();
    assert!(report.is_manifold(), "{report:?}");
    doc.scene().validate().unwrap();
    b
}

/// The largest Face that looks along `normal`.
fn facing(doc: &Document, normal: [f64; 3]) -> EntityId {
    let (mesh, n) = (&body(doc).mesh, DVec3::from_array(normal).normalize());
    let area = |f: &cadget_core::Face| {
        let p = mesh.face_points(f);
        let sum: DVec3 = (1..p.len() - 1)
            .map(|i| (p[i] - p[0]).cross(p[i + 1] - p[0]))
            .sum();
        sum.length()
    };
    let along = (mesh.faces.iter()).filter(|f| mesh.face_normal(f).dot(n) > 1.0 - 1e-6);
    along.max_by(|a, b| area(a).total_cmp(&area(b))).unwrap().id
}

fn volume(doc: &Document) -> f64 {
    body(doc).mesh.volume()
}

fn sin_cos(degrees: f64) -> (f64, f64) {
    degrees.to_radians().sin_cos()
}

#[test]
fn the_top_of_a_box_about_its_edge_makes_a_wedge() {
    let mut doc = block([20.0, 20.0, 10.0]);
    let top = facing(&doc, [0.0, 0.0, 1.0]);
    rotate(&mut doc, top, [0.0, 0.0, 10.0], [0.0, 1.0, 0.0], -30.0).unwrap();
    let (s, c) = sin_cos(30.0);
    let mesh = &body(&doc).mesh;
    assert_eq!(mesh.faces.len(), 6, "all stay flat");
    // The Face keeps its size, so the wall opposite the axis leans in.
    let far = [20.0 * c, 0.0, 10.0 + 20.0 * s];
    assert!(mesh.vertices.iter().any(|v| v.distance(far.into()) < 1e-9));
    let n = mesh.face_normal(&mesh.faces[mesh.face_index(top).unwrap()]);
    assert!(n.abs_diff_eq(DVec3::new(-s, 0.0, c), 1e-9));
    // The side is 0,0 – 20,0 – far – 0,10.
    let side = (20.0 * far[2] + far[0] * 10.0) / 2.0;
    assert!((volume(&doc) - side * 20.0).abs() < 1e-9);
    // And back.
    rotate(&mut doc, top, [0.0, 0.0, 10.0], [0.0, 1.0, 0.0], 30.0).unwrap();
    assert!((volume(&doc) - 4000.0).abs() < 1e-9);
}

#[test]
fn a_wall_leans_and_takes_the_top_along() {
    let mut doc = block([20.0, 20.0, 10.0]);
    let wall = facing(&doc, [1.0, 0.0, 0.0]);
    rotate(&mut doc, wall, [20.0, 0.0, 0.0], [0.0, 1.0, 0.0], 45.0).unwrap();
    let mesh = &body(&doc).mesh;
    assert_eq!(mesh.faces.len(), 6);
    let d = 10.0 * 0.5f64.sqrt();
    let edge = [20.0 + d, 20.0, d];
    assert!(mesh.vertices.iter().any(|v| v.distance(edge.into()) < 1e-9));
}

#[test]
fn a_cylinder_gets_a_tilted_top_and_folded_sides() {
    let mut doc = cylinder();
    let sides = body(&doc).mesh.faces.len() - 2;
    let top = facing(&doc, [0.0, 0.0, 1.0]);
    let outcome = rotate(&mut doc, top, [0.0, 0.0, 20.0], [1.0, 0.0, 0.0], 20.0).unwrap();
    assert_eq!(outcome.modified, [doc.scene().bodies[0].id]);
    let (s, c) = sin_cos(20.0);
    let mesh = &body(&doc).mesh;
    let n = mesh.face_normal(&mesh.faces[mesh.face_index(top).unwrap()]);
    assert!(n.abs_diff_eq(DVec3::new(0.0, -s, c), 1e-9));
    let now = mesh.faces.len() - 2;
    assert!(now > sides && now <= 2 * sides, "{sides} → {now}");
    // The folds are too gentle to show.
    let sharp = body(&doc).cached().feature_edges().0.len();
    assert_eq!(sharp, 2 * sides, "only the two rims");
    assert!(doc.undo());
    assert_eq!(body(&doc).mesh.faces.len() - 2, sides);
}

#[test]
fn a_neighbour_with_a_hole_folds_around_it() {
    let mut doc = block([40.0, 30.0, 10.0]);
    let hole = circle(&mut doc, [20.0, 15.0, 10.0], 5.0);
    pull(&mut doc, hole, -10.0);
    let before = body(&doc).mesh.faces.len();
    let edges = body(&doc).cached().feature_edges().0.len();
    let (top, wall) = (facing(&doc, [0.0, 0.0, 1.0]), facing(&doc, [1.0, 0.0, 0.0]));
    rotate(&mut doc, wall, [40.0, 0.0, 0.0], [0.0, 1.0, 0.0], 20.0).unwrap();
    let mesh = &body(&doc).mesh;
    assert!(mesh.faces.len() > before);
    // The folds are gentle: none is drawn, only what was an edge before.
    let sharp = body(&doc).cached().feature_edges().0.len();
    assert_eq!(sharp, edges);
    assert!(mesh.face_index(top).is_some(), "a piece keeps the id");
    // The hole itself is as it was.
    let rim = |v: &&DVec3| (v.truncate() - glam::DVec2::new(20.0, 15.0)).length() < 5.1;
    assert!(
        mesh.vertices
            .iter()
            .filter(rim)
            .all(|v| v.z == 0.0 || v.z == 10.0)
    );
}

#[test]
fn a_wall_can_twist_about_its_normal_or_any_axis() {
    for axis in [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 2.0, 3.0]] {
        for angle in [-12.0, 7.5, 25.0] {
            let mut doc = block([30.0, 20.0, 15.0]);
            let wall = facing(&doc, [1.0, 0.0, 0.0]);
            rotate(&mut doc, wall, [30.0, 10.0, 7.5], axis, angle).unwrap();
            let v = volume(&doc);
            assert!((v - 9000.0).abs() < 2500.0, "{axis:?} {angle}: {v}");
        }
    }
}

#[test]
fn whatever_the_angle_the_body_is_sound_or_unchanged() {
    let mut done = 0;
    for step in -35..=35 {
        let angle = f64::from(step) * 5.0;
        for axis in [
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.0, 1.0, 0.2],
        ] {
            for mut doc in [block([20.0, 20.0, 10.0]), cylinder()] {
                let before = body(&doc).clone();
                let z = before.mesh.bounds().1.z;
                let top = facing(&doc, [0.0, 0.0, 1.0]);
                match rotate(&mut doc, top, [3.0, 2.0, z], axis, angle) {
                    Ok(_) => {
                        body(&doc);
                        done += 1;
                    }
                    Err(_) => assert_eq!(*body(&doc), before),
                }
            }
        }
    }
    assert!(done > 100, "{done}");
}

#[test]
fn a_body_that_would_run_into_itself_is_refused() {
    let mut doc = block([20.0, 20.0, 10.0]);
    let before = body(&doc).clone();
    let top = facing(&doc, [0.0, 0.0, 1.0]);
    // The far edge would go through the bottom.
    assert!(rotate(&mut doc, top, [0.0, 0.0, 10.0], [0.0, 1.0, 0.0], 40.0).is_err());
    // The far edge would lie in the bottom one.
    let exact = (0.5f64).asin().to_degrees();
    assert!(rotate(&mut doc, top, [0.0, 0.0, 10.0], [0.0, 1.0, 0.0], exact).is_err());
    assert_eq!(*body(&doc), before);
}

#[test]
fn a_strip_of_something_round_is_refused_but_not_a_wall_or_a_chamfer() {
    let strip = |doc: &Document, normal: [f64; 3]| {
        let (mesh, n) = (&body(doc).mesh, DVec3::from_array(normal).normalize());
        let best = (mesh.faces.iter())
            .max_by(|a, b| {
                let along = |f| mesh.face_normal(f).dot(n);
                along(a).total_cmp(&along(b))
            })
            .unwrap();
        (best.id, mesh.face_points(best)[0].to_array())
    };
    let mut doc = cylinder();
    let (id, at) = strip(&doc, [1.0, 0.1, 0.0]);
    let e = rotate(&mut doc, id, at, [0.0, 0.0, 1.0], 3.0).unwrap_err();
    assert!(e.to_string().contains("strip"), "{e}");

    let edges = |doc: &mut Document, round: bool| {
        let body = doc.scene().bodies[0].id;
        let points = vec![[20.0, 0.0, 5.0], [20.0, 20.0, 5.0]];
        let cmd = match round {
            true => Command::RoundEdges(RoundEdges {
                body,
                size: 3.0,
                points,
                ..Default::default()
            }),
            false => Command::ChamferEdges(ChamferEdges {
                body,
                size: 3.0,
                points,
                ..Default::default()
            }),
        };
        doc.execute(&cmd).unwrap();
    };
    let mut doc = block([20.0, 20.0, 10.0]);
    edges(&mut doc, true);
    let (id, at) = strip(&doc, [1.0, 1.0, 0.0]);
    assert!(rotate(&mut doc, id, at, [0.0, 0.0, 1.0], 3.0).is_err());
    let wall = facing(&doc, [1.0, 0.0, 0.0]);
    rotate(&mut doc, wall, [20.0, 10.0, 0.0], [0.0, 1.0, 0.0], 5.0).unwrap();
    body(&doc);

    let mut doc = block([20.0, 20.0, 10.0]);
    edges(&mut doc, false);
    let (id, _) = strip(&doc, [1.0, 1.0, 0.0]);
    // About its edge at the wall, twice: it stays adjustable.
    for _ in 0..2 {
        rotate(&mut doc, id, [20.0, 17.0, 0.0], [0.0, 0.0, 1.0], 10.0).unwrap();
        body(&doc);
    }
}

#[test]
fn what_makes_no_sense_is_refused() {
    let mut doc = block([20.0, 20.0, 10.0]);
    let top = facing(&doc, [0.0, 0.0, 1.0]);
    let up = [0.0, 0.0, 1.0];
    for (axis, angle) in [(up, 0.0), (up, 360.0), (up, f64::NAN), ([0.0; 3], 5.0)] {
        assert!(rotate(&mut doc, top, [0.0; 3], axis, angle).is_err());
    }
    assert!(rotate(&mut doc, EntityId(9999), [0.0; 3], up, 5.0).is_err());
    let sketch = circle(&mut doc, [50.0, 0.0, 0.0], 5.0);
    let e = rotate(&mut doc, sketch, [50.0, 0.0, 0.0], up, 5.0).unwrap_err();
    assert!(e.to_string().contains("only a face of a body"), "{e}");
}
