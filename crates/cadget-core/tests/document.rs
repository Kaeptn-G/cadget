use cadget_core::boolean::BooleanOp;
use cadget_core::command::{
    Boolean, Delete, DrawCircle, DrawRectangle, Move, PushPull, Rotate, Scale,
};
use cadget_core::{Command, CommandError, DVec3, Document, EntityId, Ray};
use proptest::prelude::*;

fn rect(x: f64, y: f64, w: f64, d: f64) -> Command {
    Command::DrawRectangle(DrawRectangle {
        corner: [x, y, 0.0],
        width: w,
        depth: d,
        ..Default::default()
    })
}

/// A rectangle drawn on the plane at height `z` facing `normal`.
fn rect_on(corner: [f64; 3], w: f64, d: f64, normal: [f64; 3]) -> Command {
    Command::DrawRectangle(DrawRectangle {
        corner,
        width: w,
        depth: d,
        normal: Some(normal),
        x_axis: None,
    })
}

fn circle_on(center: [f64; 3], radius: f64, normal: [f64; 3]) -> Command {
    Command::DrawCircle(DrawCircle {
        center,
        radius,
        normal: Some(normal),
        segments: None,
    })
}

/// A box body from (x, y, 0) of size w × d × h.
fn boxed(doc: &mut Document, x: f64, y: f64, w: f64, d: f64, h: f64) -> EntityId {
    let s = doc.execute(&rect(x, y, w, d)).unwrap().created[0];
    doc.execute(&pp(s, h)).unwrap().created[0]
}

fn body_mesh(doc: &Document, body: EntityId) -> &cadget_core::FaceMesh {
    &doc.scene().body(body).unwrap().mesh
}

fn pp(face: EntityId, distance: f64) -> Command {
    Command::PushPull(PushPull { face, distance })
}

fn top_face(doc: &Document, body: EntityId) -> EntityId {
    let m = &doc.scene().body(body).unwrap().mesh;
    m.faces
        .iter()
        .find(|f| m.face_normal(f).z > 0.9)
        .unwrap()
        .id
}

#[test]
fn rectangle_then_push_pull_makes_a_manifold_box() {
    let mut doc = Document::new();
    let sketch = doc.execute(&rect(0.0, 0.0, 20.0, 10.0)).unwrap().created[0];
    let body = doc.execute(&pp(sketch, 5.0)).unwrap().created[0];
    let scene = doc.scene();
    assert!(scene.sketch.is_empty(), "sketch face is consumed");
    let b = scene.body(body).unwrap();
    b.mesh.check_manifold().unwrap();
    assert!((b.mesh.volume() - 1000.0).abs() < 1e-9);
}

#[test]
fn pulling_a_body_face_by_a_hundredth_is_exact() {
    let mut doc = Document::new();
    let s = doc.execute(&rect(0.0, 0.0, 20.0, 10.0)).unwrap().created[0];
    let body = doc.execute(&pp(s, 5.0)).unwrap().created[0];
    doc.execute(&pp(top_face(&doc, body), 0.01)).unwrap();
    let v = doc.scene().body(body).unwrap().mesh.volume();
    assert!((v - 20.0 * 10.0 * 5.01).abs() < 1e-9, "volume {v}");
}

#[test]
fn undo_redo_walks_history_and_new_command_clears_redo() {
    let mut doc = Document::new();
    let empty = doc.scene().clone();
    let s = doc.execute(&rect(0.0, 0.0, 1.0, 1.0)).unwrap().created[0];
    let after_rect = doc.scene().clone();
    doc.execute(&pp(s, 1.0)).unwrap();
    let after_pp = doc.scene().clone();

    assert!(doc.undo());
    assert_eq!(doc.scene(), &after_rect);
    assert!(doc.undo());
    assert_eq!(doc.scene(), &empty);
    assert!(!doc.undo());
    assert!(doc.redo());
    assert!(doc.redo());
    assert_eq!(doc.scene(), &after_pp);

    doc.undo();
    doc.execute(&rect(5.0, 5.0, 1.0, 1.0)).unwrap();
    assert!(!doc.can_redo());
}

#[test]
fn transaction_is_one_undo_step_and_rolls_back_on_error() {
    let mut doc = Document::new();
    let empty = doc.scene().clone();
    doc.transaction(|d| {
        let s = d.execute(&rect(0.0, 0.0, 2.0, 2.0))?.created[0];
        d.execute(&pp(s, 2.0))
    })
    .unwrap();
    assert_eq!(doc.scene().bodies.len(), 1);
    assert!(doc.undo());
    assert_eq!(doc.scene(), &empty);

    let r = doc.transaction(|d| {
        d.execute(&rect(0.0, 0.0, 2.0, 2.0))?;
        d.execute(&Command::Delete(Delete { id: EntityId(999) }))
    });
    assert_eq!(r, Err(CommandError::NotFound(EntityId(999))));
    assert_eq!(doc.scene(), &empty, "partial transaction rolled back");
}

#[test]
fn failing_command_changes_nothing() {
    let mut doc = Document::new();
    let s = doc.execute(&rect(0.0, 0.0, 2.0, 2.0)).unwrap().created[0];
    let body = doc.execute(&pp(s, 2.0)).unwrap().created[0];
    let before = doc.scene().clone();
    assert!(doc.execute(&pp(top_face(&doc, body), -3.0)).is_err());
    assert!(doc.execute(&pp(EntityId(12345), 1.0)).is_err());
    assert!(doc.execute(&rect(0.0, 0.0, 0.0, 1.0)).is_err());
    assert!(doc.execute(&rect(f64::NAN, 0.0, 1.0, 1.0)).is_err());
    assert_eq!(doc.scene(), &before);
}

#[test]
fn pick_finds_the_nearest_face() {
    let mut doc = Document::new();
    let s = doc.execute(&rect(0.0, 0.0, 10.0, 10.0)).unwrap().created[0];
    let body = doc.execute(&pp(s, 5.0)).unwrap().created[0];
    let ray = Ray {
        origin: DVec3::new(5.0, 5.0, 100.0),
        dir: -DVec3::Z,
    };
    let hit = doc.scene().pick(&ray).unwrap();
    assert_eq!(hit.face, top_face(&doc, body));
    assert_eq!(hit.body, Some(body));
    assert!((hit.point.z - 5.0).abs() < 1e-12);
    assert!(
        doc.scene()
            .pick(&Ray {
                origin: DVec3::new(50.0, 5.0, 100.0),
                dir: -DVec3::Z
            })
            .is_none()
    );
}

#[test]
fn rectangle_inside_a_top_face_is_imprinted_and_pushes_into_a_pocket() {
    let mut doc = Document::new();
    let body = boxed(&mut doc, 0.0, 0.0, 20.0, 20.0, 10.0);
    let out = doc
        .execute(&rect_on([5.0, 5.0, 10.0], 4.0, 3.0, [0.0, 0.0, 1.0]))
        .unwrap();
    assert_eq!(out.modified, vec![body], "imprinted into the body");
    assert!(doc.scene().sketch.is_empty());
    let inner = out.created[0];
    assert_eq!(doc.scene().body_of_face(inner).unwrap().id, body);
    body_mesh(&doc, body).check_manifold().unwrap();
    assert!((body_mesh(&doc, body).volume() - 4000.0).abs() < 1e-9);

    doc.execute(&pp(inner, -2.5)).unwrap();
    let m = body_mesh(&doc, body);
    m.check_manifold().unwrap();
    assert!((m.volume() - (4000.0 - 4.0 * 3.0 * 2.5)).abs() < 1e-9);
    let floor = &m.faces[m.face_index(inner).expect("pocket floor keeps the face id")];
    assert!((m.face_points(floor)[0].z - 7.5).abs() < 1e-12);

    // pull the floor back up past the top: a boss of 1 mm
    doc.execute(&pp(inner, 3.5)).unwrap();
    let m = body_mesh(&doc, body);
    m.check_manifold().unwrap();
    assert!((m.volume() - (4000.0 + 4.0 * 3.0 * 1.0)).abs() < 1e-9);
}

#[test]
fn circle_pushed_through_a_plate_makes_a_hole() {
    let mut doc = Document::new();
    let plate = boxed(&mut doc, 0.0, 0.0, 30.0, 30.0, 3.0);
    let hole = doc
        .execute(&circle_on([15.0, 15.0, 3.0], 1.6, [0.0, 0.0, 1.0]))
        .unwrap()
        .created[0];
    doc.execute(&pp(hole, -3.0)).unwrap();
    let m = body_mesh(&doc, plate);
    m.check_manifold().unwrap();
    let polygon_area = {
        let n = cadget_core::draw::default_circle_segments(1.6) as f64;
        0.5 * n * 1.6 * 1.6 * (std::f64::consts::TAU / n).sin()
    };
    assert!((m.volume() - (2700.0 - 3.0 * polygon_area)).abs() < 1e-6);
    assert!(
        m.face_index(hole).is_none(),
        "nothing left of the hole face"
    );
    let holed: Vec<_> = m.faces.iter().filter(|f| !f.holes.is_empty()).collect();
    assert_eq!(holed.len(), 2, "top and bottom have the hole");
}

#[test]
fn drawing_on_a_side_face_uses_its_normal() {
    let mut doc = Document::new();
    let body = boxed(&mut doc, 0.0, 0.0, 20.0, 10.0, 10.0);
    // front face y = 0 faces -Y; plane x runs along +X, y up along +Z
    let r = doc
        .execute(&rect_on([5.0, 0.0, 2.0], 4.0, 3.0, [0.0, -1.0, 0.0]))
        .unwrap()
        .created[0];
    let m = body_mesh(&doc, body);
    let f = &m.faces[m.face_index(r).unwrap()];
    let pts = m.face_points(f);
    assert!(m.face_normal(f).abs_diff_eq(DVec3::NEG_Y, 1e-12));
    let (lo, hi) = pts
        .iter()
        .fold((DVec3::INFINITY, DVec3::NEG_INFINITY), |(l, h), p| {
            (l.min(*p), h.max(*p))
        });
    assert!(
        lo.abs_diff_eq(DVec3::new(5.0, 0.0, 2.0), 1e-12)
            && hi.abs_diff_eq(DVec3::new(9.0, 0.0, 5.0), 1e-12)
    );
    doc.execute(&pp(r, 2.0)).unwrap();
    assert!((body_mesh(&doc, body).volume() - (2000.0 + 24.0)).abs() < 1e-9);
}

#[test]
fn shapes_crossing_a_face_edge_are_imprinted_but_not_on_the_ground_below() {
    let mut doc = Document::new();
    let body = boxed(&mut doc, 0.0, 0.0, 10.0, 10.0, 10.0);
    let out = doc
        .execute(&rect_on([5.0, 5.0, 10.0], 10.0, 2.0, [0.0, 0.0, 1.0]))
        .unwrap();
    assert_eq!(out.modified, vec![body]);
    assert!(body_mesh(&doc, body).check_manifold().is_ok());
    assert!(
        doc.scene().sketch.is_empty(),
        "the part outside stays loose Edges"
    );
    let before = body_mesh(&doc, body).clone();
    // the body's bottom faces down; a ground drawing faces up, so it is not imprinted
    doc.execute(&rect(2.0, 2.0, 1.0, 1.0)).unwrap();
    assert_eq!(doc.scene().sketch.len(), 1);
    assert_eq!(body_mesh(&doc, body), &before);
}

#[test]
fn boolean_command_subtracts_and_removes_the_tool() {
    let mut doc = Document::new();
    let a = boxed(&mut doc, 0.0, 0.0, 10.0, 10.0, 10.0);
    let b = boxed(&mut doc, 5.0, 5.0, 10.0, 10.0, 5.0);
    let top = top_face(&doc, a);
    let out = doc
        .execute(&Command::Boolean(Boolean {
            op: BooleanOp::Subtract,
            target: a,
            tool: b,
            also: vec![],
            keep_tool: false,
            colors: Default::default(),
        }))
        .unwrap();
    assert_eq!((out.modified, out.removed), (vec![a], vec![b]));
    let m = body_mesh(&doc, a);
    m.check_manifold().unwrap();
    assert!((m.volume() - (1000.0 - 125.0)).abs() < 1e-9);
    assert!(m.face_index(top).is_some());
    assert_eq!(doc.scene().bodies.len(), 1);
    assert_eq!(doc.scene().body(a).unwrap().name, "Body 1");
    assert!(doc.undo());
    assert_eq!(doc.scene().bodies.len(), 2);
}

#[test]
fn boolean_applies_several_tools_in_one_step_or_none() {
    let mut doc = Document::new();
    let a = boxed(&mut doc, 0.0, 0.0, 10.0, 10.0, 10.0);
    let b = boxed(&mut doc, 5.0, 5.0, 10.0, 10.0, 5.0);
    let c = boxed(&mut doc, -5.0, -5.0, 10.0, 10.0, 5.0);
    let before = doc.scene().clone();
    let subtract = |also| {
        Command::Boolean(Boolean {
            op: BooleanOp::Subtract,
            target: a,
            tool: b,
            also,
            keep_tool: false,
            colors: Default::default(),
        })
    };
    for wrong in [a, b, EntityId(999)] {
        assert!(doc.execute(&subtract(vec![wrong])).is_err());
        assert_eq!(doc.scene(), &before);
    }
    let out = doc.execute(&subtract(vec![c])).unwrap();
    assert_eq!((out.modified, out.removed), (vec![a], vec![b, c]));
    body_mesh(&doc, a).check_manifold().unwrap();
    assert!((body_mesh(&doc, a).volume() - 750.0).abs() < 1e-9);
    assert!(doc.undo());
    assert_eq!(doc.scene(), &before);
}

#[test]
fn boolean_rejects_empty_results_and_bad_ids() {
    let mut doc = Document::new();
    let a = boxed(&mut doc, 0.0, 0.0, 1.0, 1.0, 1.0);
    let b = boxed(&mut doc, 5.0, 0.0, 1.0, 1.0, 1.0);
    let before = doc.scene().clone();
    let op = |op, target, tool| {
        Command::Boolean(Boolean {
            op,
            target,
            tool,
            also: vec![],
            keep_tool: true,
            colors: Default::default(),
        })
    };
    assert!(doc.execute(&op(BooleanOp::Intersect, a, b)).is_err());
    assert!(doc.execute(&op(BooleanOp::Union, a, a)).is_err());
    assert!(
        doc.execute(&op(BooleanOp::Union, a, EntityId(999)))
            .is_err()
    );
    assert_eq!(doc.scene(), &before);
    doc.execute(&op(BooleanOp::Union, a, b)).unwrap();
    assert_eq!(doc.scene().bodies.len(), 2, "keep_tool keeps it");
    assert!((body_mesh(&doc, a).volume() - 2.0).abs() < 1e-12);
}

proptest! {
    /// Random boxes combined with any operation give Manifold results whose
    /// volume matches inclusion–exclusion of the boxes.
    #[test]
    fn booleans_of_boxes_match_analytic_volumes(
        a in (-20.0f64..20.0, -20.0f64..20.0, 0.01f64..30.0, 0.01f64..30.0, 0.01f64..30.0),
        b in (-20.0f64..20.0, -20.0f64..20.0, 0.01f64..30.0, 0.01f64..30.0, 0.01f64..30.0),
        op in prop_oneof![Just(BooleanOp::Union), Just(BooleanOp::Subtract), Just(BooleanOp::Intersect)],
    ) {
        let r = |v: f64| (v * 100.0).round() / 100.0; // the 0.01 mm grid
        let (a, b) = ((r(a.0), r(a.1), r(a.2), r(a.3), r(a.4)), (r(b.0), r(b.1), r(b.2), r(b.3), r(b.4)));
        prop_assume!(a.2 > 0.0 && a.3 > 0.0 && a.4 > 0.0 && b.2 > 0.0 && b.3 > 0.0 && b.4 > 0.0);
        let mut doc = Document::new();
        let ia = boxed(&mut doc, a.0, a.1, a.2, a.3, a.4);
        let ib = boxed(&mut doc, b.0, b.1, b.2, b.3, b.4);
        let overlap = |a0: f64, aw: f64, b0: f64, bw: f64| ((a0 + aw).min(b0 + bw) - a0.max(b0)).max(0.0);
        let inter = overlap(a.0, a.2, b.0, b.2) * overlap(a.1, a.3, b.1, b.3) * a.4.min(b.4);
        let (va, vb) = (a.2 * a.3 * a.4, b.2 * b.3 * b.4);
        let expected = match op {
            BooleanOp::Union => va + vb - inter,
            BooleanOp::Subtract => va - inter,
            BooleanOp::Intersect => inter,
        };
        let res = doc.execute(&Command::Boolean(Boolean { op, target: ia, tool: ib, also: vec![], keep_tool: false, colors: Default::default() }));
        if expected < 1e-9 {
            prop_assert!(res.is_err());
        } else {
            res.unwrap();
            let m = body_mesh(&doc, ia);
            prop_assert!(m.check_manifold().is_ok());
            prop_assert_eq!(doc.scene().body(ia).unwrap().cached().report().describe(), None);
            prop_assert!((m.volume() - expected).abs() <= 1e-9 * expected.max(1.0), "{} vs {}", m.volume(), expected);
        }
    }
}

proptest! {
    /// Any rectangle pulled to any height, then any sequence of top-face push/pulls,
    /// leaves a Manifold body whose volume matches the analytic value; undoing
    /// everything restores the empty scene exactly.
    #[test]
    fn push_pull_keeps_bodies_manifold_and_undo_is_exact(
        w in 0.01f64..500.0, d in 0.01f64..500.0, h in 0.01f64..200.0,
        steps in prop::collection::vec(-50.0f64..50.0, 0..8),
    ) {
        let mut doc = Document::new();
        let empty = doc.scene().clone();
        let s = doc.execute(&rect(1.5, -2.25, w, d)).unwrap().created[0];
        let body = doc.execute(&pp(s, h)).unwrap().created[0];
        let mut height = h;
        let mut done = 2;
        for step in steps {
            let ok = doc.execute(&pp(top_face(&doc, body), step)).is_ok();
            prop_assert_eq!(ok, height + step > 0.0 && step.abs() >= 1e-5);
            if ok { height += step; done += 1; }
            let m = &doc.scene().body(body).unwrap().mesh;
            prop_assert!(m.check_manifold().is_ok());
            prop_assert_eq!(doc.scene().body(body).unwrap().cached().report().describe(), None);
            prop_assert!((m.volume() - w * d * height).abs() <= 1e-9 * (w * d * height).max(1.0));
        }
        for _ in 0..done { prop_assert!(doc.undo()); }
        prop_assert_eq!(doc.scene(), &empty);
    }
}

fn mv(ids: &[EntityId], offset: [f64; 3], copy: bool) -> Command {
    Command::Move(Move {
        ids: ids.to_vec(),
        offset,
        copy,
    })
}

#[test]
fn move_translates_a_body_exactly_and_undoes() {
    let mut doc = Document::new();
    let b = boxed(&mut doc, 0.0, 0.0, 10.0, 10.0, 5.0);
    let before = doc.scene().clone();
    let out = doc.execute(&mv(&[b], [0.01, -20.0, 3.0], false)).unwrap();
    assert_eq!(out.modified, vec![b]);
    let m = body_mesh(&doc, b);
    let (lo, hi) = m.bounds();
    assert!(lo.abs_diff_eq(DVec3::new(0.01, -20.0, 3.0), 1e-12));
    assert!(hi.abs_diff_eq(DVec3::new(10.01, -10.0, 8.0), 1e-12));
    assert!((m.volume() - 500.0).abs() < 1e-9);
    doc.undo();
    assert_eq!(doc.scene(), &before);
}

#[test]
fn copy_makes_a_new_body_with_fresh_ids_and_keeps_the_original() {
    let mut doc = Document::new();
    let b = boxed(&mut doc, 0.0, 0.0, 10.0, 10.0, 5.0);
    let original = body_mesh(&doc, b).clone();
    let out = doc.execute(&mv(&[b], [15.0, 0.0, 0.0], true)).unwrap();
    assert_eq!(out.created.len(), 1);
    let c = out.created[0];
    assert_ne!(c, b);
    assert_eq!(body_mesh(&doc, b), &original, "original untouched");
    let copy = body_mesh(&doc, c);
    copy.check_manifold().unwrap();
    assert!(
        copy.bounds()
            .0
            .abs_diff_eq(DVec3::new(15.0, 0.0, 0.0), 1e-12)
    );
    let ids: std::collections::HashSet<_> = doc
        .scene()
        .bodies
        .iter()
        .flat_map(|b| std::iter::once(b.id).chain(b.mesh.faces.iter().map(|f| f.id)))
        .collect();
    assert_eq!(ids.len(), 2 * (1 + original.faces.len()), "all ids unique");
    // The copy is a Body of its own: push/pull on it leaves the original alone.
    doc.execute(&pp(top_face(&doc, c), 1.0)).unwrap();
    assert_eq!(body_mesh(&doc, b), &original);
}

#[test]
fn move_and_copy_sketch_faces() {
    let mut doc = Document::new();
    let s = doc.execute(&rect(0.0, 0.0, 4.0, 2.0)).unwrap().created[0];
    doc.execute(&mv(&[s], [1.0, 1.0, 0.0], false)).unwrap();
    assert!(doc.scene().sketch[0].outline[0].abs_diff_eq(DVec3::new(1.0, 1.0, 0.0), 1e-12));
    let c = doc
        .execute(&mv(&[s], [0.0, 0.0, 2.0], true))
        .unwrap()
        .created[0];
    let copy = doc.scene().sketch.iter().find(|f| f.id == c).unwrap();
    assert!(copy.outline[0].abs_diff_eq(DVec3::new(1.0, 1.0, 2.0), 1e-12));
    assert_eq!(doc.scene().sketch.len(), 2);
}

#[test]
fn move_rejects_bad_input() {
    let mut doc = Document::new();
    let b = boxed(&mut doc, 0.0, 0.0, 10.0, 10.0, 5.0);
    let face = top_face(&doc, b);
    for (cmd, why) in [
        (mv(&[], [1.0, 0.0, 0.0], false), "no ids"),
        (mv(&[EntityId(999)], [1.0, 0.0, 0.0], false), "unknown id"),
        (mv(&[face], [1.0, 0.0, 0.0], false), "a Face of a Body"),
        (mv(&[b, b], [1.0, 0.0, 0.0], false), "duplicate id"),
        (mv(&[b], [0.0, 0.0, 0.0], false), "zero move"),
        (mv(&[b], [f64::NAN, 0.0, 0.0], true), "not finite"),
    ] {
        assert!(doc.execute(&cmd).is_err(), "{why}");
    }
    // Copying in place is allowed: the copy can be used as a boolean tool.
    assert!(doc.execute(&mv(&[b], [0.0, 0.0, 0.0], true)).is_ok());
}

fn rot(ids: &[EntityId], center: [f64; 3], axis: [f64; 3], angle: f64, copy: bool) -> Command {
    Command::Rotate(Rotate {
        ids: ids.to_vec(),
        center,
        axis,
        angle,
        copy,
    })
}

#[test]
fn rotating_by_quarter_turns_is_exact() {
    let mut doc = Document::new();
    let b = boxed(&mut doc, 0.0, 0.0, 10.0, 4.0, 2.0);
    let before = doc.scene().clone();
    // 90° about Z through (0, 0): x 0..10, y 0..4 becomes x −4..0, y 0..10.
    doc.execute(&rot(&[b], [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], 90.0, false))
        .unwrap();
    let (lo, hi) = body_mesh(&doc, b).bounds();
    assert_eq!(lo, DVec3::new(-4.0, 0.0, 0.0), "no rounding noise");
    assert_eq!(hi, DVec3::new(0.0, 10.0, 2.0));
    // Another 270° brings it back exactly.
    doc.execute(&rot(&[b], [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], 270.0, false))
        .unwrap();
    assert_eq!(body_mesh(&doc, b), &*before.body(b).unwrap().mesh);
    doc.undo();
    doc.undo();
    assert_eq!(doc.scene(), &before);
}

#[test]
fn rotating_keeps_bodies_manifold_and_outward() {
    let mut doc = Document::new();
    let b = boxed(&mut doc, 0.0, 0.0, 10.0, 4.0, 2.0);
    doc.execute(&rot(&[b], [5.0, 2.0, 1.0], [1.0, 1.0, 0.5], 37.5, false))
        .unwrap();
    let m = body_mesh(&doc, b);
    m.check_manifold().unwrap();
    assert!(
        (m.volume() - 80.0).abs() < 1e-9,
        "volume stays positive: {}",
        m.volume()
    );
    // Rotating about an axis through the center keeps the center.
    let (lo, hi) = m.bounds();
    assert!(((lo + hi) / 2.0).abs_diff_eq(DVec3::new(5.0, 2.0, 1.0), 1e-9));
}

#[test]
fn rotated_copy_and_sketch_normals() {
    let mut doc = Document::new();
    let s = doc.execute(&rect(0.0, 0.0, 4.0, 2.0)).unwrap().created[0];
    // Stand the sketch up: +90° about X turns its +Z normal into −Y.
    let c = doc
        .execute(&rot(&[s], [0.0, 0.0, 0.0], [1.0, 0.0, 0.0], 90.0, true))
        .unwrap()
        .created[0];
    let copy = doc.scene().sketch.iter().find(|f| f.id == c).unwrap();
    assert_eq!(copy.normal, DVec3::NEG_Y);
    assert_eq!(doc.scene().sketch.len(), 2, "original kept");
    // The standing copy pulls out into a manifold Body.
    doc.execute(&pp(c, 3.0)).unwrap();
    let body = &doc.scene().bodies[0].mesh;
    body.check_manifold().unwrap();
    assert!((body.volume() - 24.0).abs() < 1e-9);
}

#[test]
fn rotate_rejects_bad_input() {
    let mut doc = Document::new();
    let b = boxed(&mut doc, 0.0, 0.0, 10.0, 10.0, 5.0);
    for (cmd, why) in [
        (
            rot(&[b], [0.0; 3], [0.0, 0.0, 0.0], 45.0, false),
            "zero axis",
        ),
        (
            rot(&[b], [0.0; 3], [0.0, 0.0, 1.0], 0.0, false),
            "zero angle",
        ),
        (
            rot(&[b], [0.0; 3], [0.0, 0.0, 1.0], 360.0, false),
            "full turn",
        ),
        (rot(&[], [0.0; 3], [0.0, 0.0, 1.0], 45.0, false), "no ids"),
        (
            rot(&[EntityId(999)], [0.0; 3], [0.0, 0.0, 1.0], 45.0, false),
            "unknown id",
        ),
        (
            rot(&[b], [0.0; 3], [0.0, 0.0, 1.0], f64::INFINITY, false),
            "not finite",
        ),
    ] {
        assert!(doc.execute(&cmd).is_err(), "{why}");
    }
}

fn scl(ids: &[EntityId], center: [f64; 3], factors: [f64; 3], copy: bool) -> Command {
    Command::Scale(Scale {
        ids: ids.to_vec(),
        center,
        factors,
        copy,
    })
}

#[test]
fn uniform_and_per_axis_scaling() {
    let mut doc = Document::new();
    let b = boxed(&mut doc, 0.0, 0.0, 10.0, 4.0, 2.0);
    let before = doc.scene().clone();
    doc.execute(&scl(&[b], [0.0; 3], [2.0, 2.0, 2.0], false))
        .unwrap();
    let m = body_mesh(&doc, b);
    assert_eq!(m.bounds(), (DVec3::ZERO, DVec3::new(20.0, 8.0, 4.0)));
    assert!((m.volume() - 640.0).abs() < 1e-9);
    doc.undo();
    assert_eq!(doc.scene(), &before);
    // Only along X, about the box's center: it grows to both sides.
    doc.execute(&scl(&[b], [5.0, 2.0, 1.0], [1.5, 1.0, 1.0], false))
        .unwrap();
    let (lo, hi) = body_mesh(&doc, b).bounds();
    assert_eq!((lo.x, hi.x), (-2.5, 12.5));
    assert_eq!((lo.y, hi.y, lo.z, hi.z), (0.0, 4.0, 0.0, 2.0));
}

#[test]
fn negative_factors_mirror_and_keep_bodies_outward() {
    let mut doc = Document::new();
    let b = boxed(&mut doc, 1.0, 0.0, 10.0, 4.0, 2.0);
    let c = doc
        .execute(&scl(&[b], [0.0; 3], [-1.0, 1.0, 1.0], true))
        .unwrap()
        .created[0];
    let m = body_mesh(&doc, c);
    m.check_manifold().unwrap();
    assert!((m.volume() - 80.0).abs() < 1e-9, "outward: {}", m.volume());
    assert_eq!(
        m.bounds(),
        (DVec3::new(-11.0, 0.0, 0.0), DVec3::new(-1.0, 4.0, 2.0))
    );
    // The mirrored copy still push/pulls outward.
    let top = top_face(&doc, c);
    doc.execute(&pp(top, 1.0)).unwrap();
    assert!((body_mesh(&doc, c).volume() - 120.0).abs() < 1e-9);
}

#[test]
fn mirrored_sketch_faces_flip_their_normal() {
    let mut doc = Document::new();
    let s = doc.execute(&rect(0.0, 0.0, 4.0, 2.0)).unwrap().created[0];
    doc.execute(&scl(&[s], [0.0, 0.0, 1.0], [1.0, 1.0, -1.0], false))
        .unwrap();
    let f = &doc.scene().sketch[0];
    assert_eq!(f.normal, DVec3::NEG_Z);
    assert!(f.outline.iter().all(|p| p.z == 2.0));
    // Pulled along its (now downward) normal it makes a proper Body.
    let b = doc.execute(&pp(s, 1.0)).unwrap().created[0];
    let m = body_mesh(&doc, b);
    m.check_manifold().unwrap();
    assert!((m.volume() - 8.0).abs() < 1e-9);
    assert_eq!(m.bounds().0.z, 1.0);
}

#[test]
fn scale_rejects_bad_input() {
    let mut doc = Document::new();
    let b = boxed(&mut doc, 0.0, 0.0, 10.0, 10.0, 5.0);
    for (cmd, why) in [
        (scl(&[b], [0.0; 3], [1.0, 0.0, 1.0], false), "zero factor"),
        (scl(&[b], [0.0; 3], [1.0, 1.0, 1.0], false), "no change"),
        (
            scl(&[b], [0.0; 3], [1e-7, 1.0, 1.0], false),
            "edges collapse",
        ),
        (
            scl(&[b], [0.0; 3], [f64::NAN, 1.0, 1.0], false),
            "not finite",
        ),
        (scl(&[], [0.0; 3], [2.0, 2.0, 2.0], false), "no ids"),
        (
            scl(&[EntityId(999)], [0.0; 3], [2.0, 2.0, 2.0], false),
            "unknown id",
        ),
    ] {
        assert!(doc.execute(&cmd).is_err(), "{why}");
    }
}

#[test]
fn revisions_change_with_the_scene_and_come_back_with_undo() {
    let mut doc = Document::new();
    let r0 = doc.revision();
    doc.execute(&rect(0.0, 0.0, 1.0, 1.0)).unwrap();
    let r1 = doc.revision();
    assert_ne!(r0, r1);
    assert!(doc.execute(&rect(0.0, 0.0, 0.0, 1.0)).is_err());
    assert_eq!(doc.revision(), r1, "a failed Command changes nothing");
    doc.undo();
    assert_eq!(doc.revision(), r0);
    doc.redo();
    assert_eq!(doc.revision(), r1);
    // A rolled-back Transaction restores the revision; a new change gets a new one.
    let _ = doc.transaction(|d| {
        d.execute(&rect(5.0, 0.0, 1.0, 1.0))?;
        d.execute(&rect(0.0, 0.0, 0.0, 1.0))
    });
    assert_eq!(doc.revision(), r1);
    doc.undo();
    doc.execute(&rect(9.0, 0.0, 1.0, 1.0)).unwrap();
    assert!(![r0, r1].contains(&doc.revision()));
}

#[test]
fn a_failed_transaction_keeps_redo() {
    let mut doc = Document::new();
    doc.execute(&rect(0.0, 0.0, 5.0, 5.0)).unwrap();
    let drawn = doc.scene().clone();
    doc.undo();
    let r = doc.transaction(|d| {
        d.execute(&rect(20.0, 0.0, 5.0, 5.0))?;
        d.execute(&pp(EntityId(999), 1.0))
    });
    assert!(r.is_err() && !doc.can_undo());
    assert!(doc.redo());
    assert_eq!(*doc.scene(), drawn);

    // One that changes something ends it, as a single Command does.
    doc.undo();
    doc.transaction(|d| d.execute(&rect(20.0, 0.0, 5.0, 5.0)))
        .unwrap();
    assert!(!doc.can_redo());
}

#[test]
fn a_panic_inside_a_transaction_rolls_it_back() {
    let mut doc = Document::new();
    doc.execute(&rect(0.0, 0.0, 5.0, 5.0)).unwrap();
    let before = doc.scene().clone();
    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = doc.transaction(|d| -> Result<(), CommandError> {
            d.execute(&rect(20.0, 0.0, 5.0, 5.0))?;
            panic!("a bug in the kernel");
        });
    }));
    assert!(panicked.is_err());
    assert_eq!(*doc.scene(), before);
    assert!(doc.undo(), "the transaction is closed");
}

#[test]
fn a_kept_tool_shares_no_faces_with_the_result() {
    let mut doc = Document::new();
    let target = boxed(&mut doc, 0.0, 0.0, 10.0, 10.0, 10.0);
    let tool = boxed(&mut doc, 5.0, 5.0, 10.0, 10.0, 10.0);
    doc.execute(&Command::Boolean(Boolean {
        op: BooleanOp::Subtract,
        target,
        tool,
        also: vec![],
        keep_tool: true,
        colors: Default::default(),
    }))
    .unwrap();
    let kept = body_mesh(&doc, tool).clone();
    let result = body_mesh(&doc, target);
    assert!(kept.faces.iter().all(|f| result.face_index(f.id).is_none()));
}
