//! Loose Edges drawn with draw_line, and the Sketch Faces they form.

use cadget_core::command::{Delete, DrawLine, DrawRectangle, Move, PushPull};
use cadget_core::{Command, CommandError, DVec3, Document, EntityId, Scene, SketchFace};

fn line(doc: &mut Document, pts: &[[f64; 3]]) -> Result<cadget_core::Outcome, CommandError> {
    doc.execute(&Command::DrawLine(DrawLine {
        points: pts.to_vec(),
    }))
}

fn rect(doc: &mut Document, x: f64, y: f64, w: f64, d: f64) -> EntityId {
    doc.execute(&Command::DrawRectangle(DrawRectangle {
        corner: [x, y, 0.0],
        width: w,
        depth: d,
        ..Default::default()
    }))
    .unwrap()
    .created[0]
}

/// Area of a ring around `normal` (positive when counter-clockwise).
fn area(ring: &[DVec3], normal: DVec3) -> f64 {
    (0..ring.len())
        .map(|i| ring[i].cross(ring[(i + 1) % ring.len()]))
        .sum::<DVec3>()
        .dot(normal)
        / 2.0
}

/// Every Sketch Face as (outline area, [hole areas]), sorted by area.
fn faces(scene: &Scene) -> Vec<(f64, Vec<f64>)> {
    let r = |x: f64| (x * 1e6).round() / 1e6;
    let mut out: Vec<(f64, Vec<f64>)> = scene
        .sketch
        .iter()
        .map(|s| {
            (
                r(area(&s.outline, s.normal)),
                s.holes.iter().map(|h| r(area(h, s.normal))).collect(),
            )
        })
        .collect();
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

fn edge_length(scene: &Scene) -> f64 {
    let total: f64 = scene.edges.iter().map(|e| e.a.distance(e.b)).sum();
    (total * 1e6).round() / 1e6
}

const SQUARE: [[f64; 3]; 5] = [
    [0.0, 0.0, 0.0],
    [10.0, 0.0, 0.0],
    [10.0, 10.0, 0.0],
    [0.0, 10.0, 0.0],
    [0.0, 0.0, 0.0],
];

#[test]
fn a_single_line_is_a_loose_edge() {
    let mut doc = Document::new();
    let out = line(&mut doc, &[[0.0, 0.0, 0.0], [10.0, 0.0, 0.0]]).unwrap();
    assert_eq!(out.created.len(), 1);
    assert_eq!(doc.scene().edges.len(), 1);
    assert_eq!(doc.scene().edges[0].id, out.created[0]);
    assert!(doc.scene().sketch.is_empty());
}

#[test]
fn a_closed_polyline_becomes_a_face() {
    let mut doc = Document::new();
    let out = line(&mut doc, &SQUARE).unwrap();
    let s = doc.scene();
    assert_eq!(faces(s), vec![(100.0, vec![])]);
    assert_eq!(s.sketch[0].normal, DVec3::Z);
    assert!(s.edges.is_empty());
    assert_eq!(out.created, vec![s.sketch[0].id]);
}

#[test]
fn the_last_of_four_lines_closes_the_face() {
    let mut doc = Document::new();
    for w in SQUARE.windows(2) {
        assert!(doc.scene().sketch.is_empty());
        line(&mut doc, w).unwrap();
    }
    assert_eq!(faces(doc.scene()), vec![(100.0, vec![])]);
    assert!(doc.scene().edges.is_empty());
    doc.undo();
    assert!(doc.scene().sketch.is_empty());
    assert_eq!(doc.scene().edges.len(), 3);
}

#[test]
fn a_line_across_a_face_splits_it() {
    let mut doc = Document::new();
    let face = rect(&mut doc, 0.0, 0.0, 10.0, 10.0);
    let out = line(&mut doc, &[[5.0, -5.0, 0.0], [5.0, 15.0, 0.0]]).unwrap();
    let s = doc.scene();
    assert_eq!(faces(s), vec![(50.0, vec![]), (50.0, vec![])]);
    assert_eq!(edge_length(s), 10.0);
    assert!(
        s.sketch.iter().any(|f| f.id == face),
        "one half keeps the id"
    );
    assert_eq!(out.modified, vec![face]);
    assert_eq!(out.created.len(), 3, "the other half and two edge pieces");
}

#[test]
fn a_loop_inside_a_face_cuts_a_hole() {
    let mut doc = Document::new();
    rect(&mut doc, 0.0, 0.0, 10.0, 10.0);
    let inner = SQUARE.map(|[x, y, z]| [3.0 + x * 0.4, 3.0 + y * 0.4, z]);
    line(&mut doc, &inner).unwrap();
    assert_eq!(
        faces(doc.scene()),
        vec![(16.0, vec![]), (100.0, vec![-16.0])]
    );
}

#[test]
fn a_face_with_a_hole_pulls_into_a_body_with_a_hole() {
    let mut doc = Document::new();
    rect(&mut doc, 0.0, 0.0, 10.0, 10.0);
    let inner = SQUARE.map(|[x, y, z]| [3.0 + x * 0.4, 3.0 + y * 0.4, z]);
    line(&mut doc, &inner).unwrap();
    let outer: &SketchFace = doc
        .scene()
        .sketch
        .iter()
        .find(|f| !f.holes.is_empty())
        .unwrap();
    let id = outer.id;
    let body = doc
        .execute(&Command::PushPull(PushPull {
            face: id,
            distance: 2.0,
        }))
        .unwrap()
        .created[0];
    let mesh = &doc.scene().body(body).unwrap().mesh;
    assert!(mesh.check_manifold().is_ok());
    assert!((mesh.volume() - 168.0).abs() < 1e-9);
}

#[test]
fn a_vertical_loop_becomes_a_vertical_face() {
    let mut doc = Document::new();
    let pts = SQUARE.map(|[x, y, _]| [x, 0.0, y]);
    line(&mut doc, &pts).unwrap();
    let s = &doc.scene().sketch[0];
    assert!(s.normal.abs().abs_diff_eq(DVec3::Y, 1e-12));
    assert!((area(&s.outline, s.normal) - 100.0).abs() < 1e-9);
}

#[test]
fn a_loop_that_is_not_flat_stays_edges() {
    let mut doc = Document::new();
    let pts = [
        [0.0, 0.0, 0.0],
        [10.0, 0.0, 0.0],
        [10.0, 10.0, 0.0],
        [0.0, 10.0, 5.0],
        [0.0, 0.0, 0.0],
    ];
    line(&mut doc, &pts).unwrap();
    assert!(doc.scene().sketch.is_empty());
    assert_eq!(doc.scene().edges.len(), 4);
}

#[test]
fn a_line_beside_a_face_leaves_it_alone() {
    let mut doc = Document::new();
    let face = rect(&mut doc, 0.0, 0.0, 10.0, 10.0);
    let before = doc.scene().sketch.clone();
    line(&mut doc, &[[20.0, 0.0, 0.0], [30.0, 0.0, 0.0]]).unwrap();
    assert_eq!(doc.scene().sketch, before);
    assert_eq!(doc.scene().sketch[0].id, face);
    assert_eq!(doc.scene().edges.len(), 1);
}

#[test]
fn faces_that_enclose_an_empty_area_do_not_fill_it() {
    // Two L-shaped faces around an empty square; a new line elsewhere in the plane.
    let mut doc = Document::new();
    rect(&mut doc, 0.0, 0.0, 30.0, 10.0);
    rect(&mut doc, 0.0, 20.0, 30.0, 10.0);
    rect(&mut doc, 0.0, 10.0, 10.0, 10.0);
    rect(&mut doc, 20.0, 10.0, 10.0, 10.0);
    line(&mut doc, &[[40.0, 0.0, 0.0], [50.0, 0.0, 0.0]]).unwrap();
    let total: f64 = faces(doc.scene()).iter().map(|f| f.0).sum();
    assert!((total - 800.0).abs() < 1e-6, "total {total}");
}

#[test]
fn edges_can_be_moved_and_deleted() {
    let mut doc = Document::new();
    let id = line(&mut doc, &[[0.0, 0.0, 0.0], [10.0, 0.0, 0.0]])
        .unwrap()
        .created[0];
    doc.execute(&Command::Move(Move {
        ids: vec![id],
        offset: [0.0, 5.0, 0.0],
        copy: false,
    }))
    .unwrap();
    assert_eq!(doc.scene().edges[0].a, DVec3::new(0.0, 5.0, 0.0));
    doc.execute(&Command::Delete(Delete { id })).unwrap();
    assert!(doc.scene().edges.is_empty());
}

#[test]
fn bad_lines_are_rejected() {
    let mut doc = Document::new();
    for pts in [
        vec![[0.0, 0.0, 0.0]],
        vec![[0.0, 0.0, 0.0], [0.0, 0.0, 0.0]],
        vec![[0.0, 0.0, 0.0], [f64::NAN, 0.0, 0.0]],
    ] {
        assert!(line(&mut doc, &pts).is_err(), "{pts:?}");
    }
    assert!(!doc.can_undo());
}
