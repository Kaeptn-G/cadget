//! Scaling a Face of a Body: cones, pyramids, countersinks.

use std::f64::consts::PI;

use cadget_core::command::{Boolean, Command, DrawCircle, DrawRectangle, PushPull, ScaleFace};
use cadget_core::{Body, CommandError, Document, EntityId, Outcome};

fn circle(doc: &mut Document, center: [f64; 3], radius: f64) -> EntityId {
    let cmd = Command::DrawCircle(DrawCircle {
        center,
        radius,
        ..Default::default()
    });
    doc.execute(&cmd).unwrap().created[0]
}

fn rectangle(doc: &mut Document, corner: [f64; 3], width: f64, depth: f64) -> EntityId {
    let cmd = Command::DrawRectangle(DrawRectangle {
        corner,
        width,
        depth,
        ..Default::default()
    });
    doc.execute(&cmd).unwrap().created[0]
}

fn pull(doc: &mut Document, face: EntityId, distance: f64) {
    doc.execute(&Command::PushPull(PushPull { face, distance }))
        .unwrap();
}

fn scale(doc: &mut Document, face: EntityId, factor: f64) -> Result<Outcome, CommandError> {
    doc.execute(&Command::ScaleFace(ScaleFace {
        face,
        factor,
        center: None,
    }))
}

fn body(doc: &Document) -> &Body {
    let b = &doc.scene().bodies[0];
    b.mesh.check_manifold().unwrap();
    b
}

/// The upward Face at height `z`.
fn top(doc: &Document, z: f64) -> EntityId {
    let mesh = &body(doc).mesh;
    let at = |f: &&cadget_core::Face| {
        mesh.face_normal(f).z > 0.99 && (mesh.face_points(f)[0].z - z).abs() < 1e-9
    };
    mesh.faces.iter().find(at).unwrap().id
}

fn cylinder(radius: f64, height: f64) -> Document {
    let mut doc = Document::new();
    let c = circle(&mut doc, [5.0, 7.0, 0.0], radius);
    pull(&mut doc, c, height);
    doc
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.003 * b.abs()
}

#[test]
fn a_cylinder_becomes_a_truncated_cone_and_can_go_back() {
    let mut doc = cylinder(10.0, 20.0);
    let face = top(&doc, 20.0);
    let before = body(&doc).mesh.volume();
    scale(&mut doc, face, 0.5).unwrap();
    let volume = PI * 20.0 / 3.0 * (100.0 + 50.0 + 25.0);
    assert!(near(body(&doc).mesh.volume(), volume));
    assert_eq!(top(&doc, 20.0), face, "the face keeps its id");
    scale(&mut doc, face, 2.0).unwrap();
    assert!((body(&doc).mesh.volume() - before).abs() < 1e-6);
}

#[test]
fn zero_makes_a_cone_with_its_tip_above_the_center() {
    let mut doc = cylinder(10.0, 20.0);
    let sides = body(&doc).mesh.faces.len() - 2;
    let face = top(&doc, 20.0);
    scale(&mut doc, face, 0.0).unwrap();
    let mesh = &body(&doc).mesh;
    assert!(near(mesh.volume(), PI * 100.0 * 20.0 / 3.0));
    assert_eq!(mesh.faces.len(), sides + 1);
    let tips: Vec<_> = mesh.vertices.iter().filter(|v| v.z > 0.0).collect();
    assert_eq!(tips.len(), 1);
    assert_eq!(tips[0].to_array(), [5.0, 7.0, 20.0], "exactly");
    assert!(doc.undo());
    assert_eq!(top(&doc, 20.0), face);
}

#[test]
fn a_box_becomes_a_pyramid_also_with_its_tip_over_a_corner() {
    let mut doc = Document::new();
    let r = rectangle(&mut doc, [0.0; 3], 30.0, 20.0);
    pull(&mut doc, r, 12.0);
    let face = top(&doc, 12.0);
    doc.execute(&Command::ScaleFace(ScaleFace {
        face,
        factor: 0.0,
        center: Some([0.0, 0.0, 99.0]),
    }))
    .unwrap();
    let mesh = &body(&doc).mesh;
    assert!((mesh.volume() - 30.0 * 20.0 * 12.0 / 3.0).abs() < 1e-9);
    assert_eq!(mesh.faces.len(), 5);
    assert!(
        mesh.vertices
            .iter()
            .any(|v| v.to_array() == [0.0, 0.0, 12.0])
    );
}

#[test]
fn the_floor_of_a_pocket_makes_a_countersink() {
    let mut doc = Document::new();
    let r = rectangle(&mut doc, [0.0; 3], 20.0, 20.0);
    pull(&mut doc, r, 5.0);
    let head = circle(&mut doc, [10.0, 10.0, 5.0], 4.0);
    pull(&mut doc, head, -2.0);
    let floor = top(&doc, 3.0);
    scale(&mut doc, floor, 0.5).unwrap();
    let sink = PI * 2.0 / 3.0 * (16.0 + 8.0 + 4.0);
    assert!(near(body(&doc).mesh.volume(), 2000.0 - sink));
    // The rest of the hole goes through.
    pull(&mut doc, floor, -3.0);
    assert!(near(
        body(&doc).mesh.volume(),
        2000.0 - sink - PI * 4.0 * 3.0
    ));
}

#[test]
fn a_boss_on_a_body_can_lean_and_a_drawn_shape_can_grow() {
    let mut doc = Document::new();
    let r = rectangle(&mut doc, [0.0; 3], 40.0, 40.0);
    pull(&mut doc, r, 4.0);
    let c = circle(&mut doc, [20.0, 20.0, 4.0], 5.0);
    scale(&mut doc, c, 2.0).unwrap();
    let grown = body(&doc).mesh.volume();
    assert!((grown - 6400.0).abs() < 1e-6, "only a drawing so far");
    assert!(scale(&mut doc, c, 2.5).is_err(), "over the edge");
    pull(&mut doc, c, 6.0);
    scale(&mut doc, c, 0.0).unwrap();
    assert!(near(body(&doc).mesh.volume() - 6400.0, PI * 100.0 * 2.0));
}

#[test]
fn a_body_that_would_run_into_itself_is_refused() {
    let mut doc = Document::new();
    let r = rectangle(&mut doc, [0.0; 3], 40.0, 20.0);
    pull(&mut doc, r, 4.0);
    for x in [10.0, 30.0] {
        let c = circle(&mut doc, [x, 10.0, 4.0], 5.0);
        pull(&mut doc, c, 6.0);
    }
    let before = body(&doc).clone();
    let face = top(&doc, 10.0);
    let e = scale(&mut doc, face, 3.2).unwrap_err().to_string();
    assert!(e.contains("run into itself"), "{e}");
    assert_eq!(*body(&doc), before);
    scale(&mut doc, face, 1.9).unwrap();
    // A pocket wider at the bottom, as far as there is material.
    let mut doc = Document::new();
    let r = rectangle(&mut doc, [0.0; 3], 20.0, 20.0);
    pull(&mut doc, r, 10.0);
    let c = circle(&mut doc, [10.0, 10.0, 10.0], 5.0);
    pull(&mut doc, c, -5.0);
    let floor = top(&doc, 5.0);
    assert!(scale(&mut doc, floor, 2.1).is_err());
    scale(&mut doc, floor, 1.5).unwrap();
}

#[test]
fn a_face_beside_it_has_to_stay_flat() {
    // An L: its upper top shares the back with the lower part.
    let mut doc = Document::new();
    let r = rectangle(&mut doc, [0.0; 3], 20.0, 20.0);
    pull(&mut doc, r, 5.0);
    let r = rectangle(&mut doc, [0.0, 0.0, 5.0], 20.0, 8.0);
    pull(&mut doc, r, 10.0);
    let before = body(&doc).clone();
    let face = top(&doc, 15.0);
    let e = scale(&mut doc, face, 0.5).unwrap_err().to_string();
    assert!(e.contains("flat"), "{e}");
    assert_eq!(*body(&doc), before);
}

#[test]
fn what_makes_no_sense_is_refused() {
    let mut doc = cylinder(10.0, 20.0);
    let face = top(&doc, 20.0);
    for factor in [1.0, -1.0, f64::NAN] {
        assert!(scale(&mut doc, face, factor).is_err());
    }
    assert!(scale(&mut doc, face, 1e-9).is_err(), "neither tip nor face");
    assert!(scale(&mut doc, EntityId(9999), 0.5).is_err());
    // A tube has no tip.
    let hole = circle(&mut doc, [5.0, 7.0, 20.0], 4.0);
    pull(&mut doc, hole, -20.0);
    let ring = top(&doc, 20.0);
    let e = scale(&mut doc, ring, 0.0).unwrap_err().to_string();
    assert!(e.contains("hole"), "{e}");
    scale(&mut doc, ring, 0.5).unwrap();
}

#[test]
fn a_sketch_face_scales_but_not_to_nothing() {
    let mut doc = Document::new();
    let c = circle(&mut doc, [5.0, 7.0, 0.0], 10.0);
    scale(&mut doc, c, 0.5).unwrap();
    let r = doc.scene().sketch[0].outline[0].distance([5.0, 7.0, 0.0].into());
    assert!((r - 5.0).abs() < 1e-9);
    assert!(scale(&mut doc, c, 0.0).is_err());
}

#[test]
fn cones_work_in_booleans() {
    let mut doc = cylinder(10.0, 20.0);
    let face = top(&doc, 20.0);
    scale(&mut doc, face, 0.0).unwrap();
    let r = rectangle(&mut doc, [-20.0, -20.0, 0.0], 50.0, 50.0);
    pull(&mut doc, r, 10.0);
    let [cone, plate] = [0, 1].map(|i| doc.scene().bodies[i].id);
    doc.execute(&Command::Boolean(Boolean {
        op: cadget_core::boolean::BooleanOp::Subtract,
        target: cone,
        tool: plate,
        also: vec![],
        keep_tool: false,
        colors: Default::default(),
    }))
    .unwrap();
    assert!(near(body(&doc).mesh.volume(), PI * 25.0 * 10.0 / 3.0));
}
