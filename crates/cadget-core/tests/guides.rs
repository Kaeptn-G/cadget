//! Guides: construction lines and points made with add_guide, and the
//! Inferences they offer.

use cadget_core::command::{AddGuide, Delete, DrawRectangle, Move, PushPull, Rotate, Scale};
use cadget_core::inference::{Constraint, InferenceKind as K, Query, infer};
use cadget_core::{Command, CommandError, DVec3, Document, EntityId, Ray, Scene};
use glam::DVec2;

fn guide(doc: &mut Document, point: [f64; 3], direction: Option<[f64; 3]>) -> EntityId {
    doc.execute(&Command::AddGuide(AddGuide { point, direction }))
        .unwrap()
        .created[0]
}

fn v(x: f64, y: f64, z: f64) -> DVec3 {
    DVec3::new(x, y, z)
}

#[test]
fn add_guide_lines_and_points() {
    let mut doc = Document::new();
    let line = guide(&mut doc, [1.0, 2.0, 0.0], Some([0.0, 3.0, 0.0]));
    let point = guide(&mut doc, [5.0, 5.0, 5.0], None);
    let g = &doc.scene().guides;
    assert_eq!(g.len(), 2);
    assert_eq!(g[0].id, line);
    assert_eq!(g[0].point, v(1.0, 2.0, 0.0));
    assert_eq!(g[0].direction, Some(DVec3::Y), "directions are normalized");
    assert_eq!(g[1].id, point);
    assert_eq!(g[1].direction, None);
    assert!(doc.scene().contains(line));

    for bad in [
        AddGuide {
            point: [0.0; 3],
            direction: Some([0.0; 3]),
        },
        AddGuide {
            point: [f64::NAN, 0.0, 0.0],
            direction: None,
        },
        AddGuide {
            point: [0.0; 3],
            direction: Some([f64::INFINITY, 0.0, 0.0]),
        },
    ] {
        assert!(matches!(
            doc.execute(&Command::AddGuide(bad)),
            Err(CommandError::Invalid(_))
        ));
    }
    assert_eq!(doc.scene().guides.len(), 2);
}

#[test]
fn guides_are_deleted_undone_and_listed() {
    let mut doc = Document::new();
    let id = guide(&mut doc, [0.0, 0.0, 0.0], Some([1.0, 0.0, 0.0]));
    let p = guide(&mut doc, [1.0, 2.0, 3.0], None);
    let summary = doc.scene().summary();
    assert_eq!(summary["guides"][0]["id"], id.0);
    assert_eq!(
        summary["guides"][0]["direction"],
        serde_json::json!([1.0, 0.0, 0.0])
    );
    assert_eq!(
        summary["guides"][1]["point"],
        serde_json::json!([1.0, 2.0, 3.0])
    );
    assert!(summary["guides"][1].get("direction").is_none());

    doc.execute(&Command::Delete(Delete { id })).unwrap();
    assert_eq!(doc.scene().guides.len(), 1);
    assert!(doc.undo());
    assert_eq!(doc.scene().guides.len(), 2);
    doc.execute(&Command::Delete(Delete { id: p })).unwrap();

    let json = serde_json::to_string(doc.scene()).unwrap();
    let back: Scene = serde_json::from_str(&json).unwrap();
    assert_eq!(&back, doc.scene());
}

#[test]
fn guides_move_rotate_and_scale() {
    let mut doc = Document::new();
    let line = guide(&mut doc, [1.0, 0.0, 0.0], Some([1.0, 1.0, 0.0]));
    let point = guide(&mut doc, [1.0, 0.0, 0.0], None);
    let ids = vec![line, point];
    let find = |doc: &Document, id| {
        doc.scene()
            .guides
            .iter()
            .find(|g| g.id == id)
            .cloned()
            .unwrap()
    };

    doc.execute(&Command::Move(Move {
        ids: ids.clone(),
        offset: [0.0, 0.0, 2.0],
        copy: false,
    }))
    .unwrap();
    assert_eq!(find(&doc, point).point, v(1.0, 0.0, 2.0));
    let d = find(&doc, line).direction.unwrap();
    assert!(d.abs_diff_eq(v(1.0, 1.0, 0.0).normalize(), 1e-12));

    doc.execute(&Command::Rotate(Rotate {
        ids: ids.clone(),
        center: [0.0; 3],
        axis: [0.0, 0.0, 1.0],
        angle: 90.0,
        copy: false,
    }))
    .unwrap();
    assert_eq!(find(&doc, point).point, v(0.0, 1.0, 2.0));
    let d = find(&doc, line).direction.unwrap();
    assert!(d.abs_diff_eq(v(-1.0, 1.0, 0.0).normalize(), 1e-12), "{d}");

    let out = doc
        .execute(&Command::Scale(Scale {
            ids: vec![line],
            center: [0.0; 3],
            factors: [1.0, 3.0, 1.0],
            copy: true,
        }))
        .unwrap();
    assert_eq!(doc.scene().guides.len(), 3);
    let copy = find(&doc, out.created[0]);
    assert_eq!(copy.point, v(0.0, 3.0, 2.0));
    let d = copy.direction.unwrap();
    assert!(d.abs_diff_eq(v(-1.0, 3.0, 0.0).normalize(), 1e-12), "{d}");
}

// ---------- inference ----------

const PX_PER_MM: f64 = 10.0;

fn to_screen(p: DVec3) -> Option<DVec2> {
    Some(DVec2::new(p.x, -p.y) * PX_PER_MM)
}

/// Inference seen from the top, cursor over the world point (x, y).
fn at(scene: &Scene, x: f64, y: f64) -> (K, DVec3) {
    let q = Query {
        ray: Ray {
            origin: DVec3::new(x, y, 1000.0),
            dir: DVec3::NEG_Z,
        },
        cursor: DVec2::new(x, -y) * PX_PER_MM,
        to_screen: &to_screen,
        radius_px: 8.0,
        start: None,
        constraint: Constraint::None,
        snap: true,
        exclude: &[],
        section: None,
        cut: None,
        eye: Some(cadget_core::sight::Eye::Towards(DVec3::Z)),
    };
    let i = infer(scene, &q).expect("an inference");
    (i.kind, i.point)
}

/// Box 10..20 × 10..20 × 0..5, a guide along X through (0, 30, 0), a guide
/// along Y through (40, 0, 0), a guide along Y through (12, 0, 5) crossing the
/// box's top Face, and a guide point at (−30, −30, 0).
fn guide_scene() -> Scene {
    let mut doc = Document::new();
    let s = doc
        .execute(&Command::DrawRectangle(DrawRectangle {
            corner: [10.0, 10.0, 0.0],
            width: 10.0,
            depth: 10.0,
            ..Default::default()
        }))
        .unwrap()
        .created[0];
    doc.execute(&Command::PushPull(PushPull {
        face: s,
        distance: 5.0,
    }))
    .unwrap();
    guide(&mut doc, [0.0, 30.0, 0.0], Some([1.0, 0.0, 0.0]));
    guide(&mut doc, [40.0, 0.0, 0.0], Some([0.0, 1.0, 0.0]));
    guide(&mut doc, [12.0, 0.0, 5.0], Some([0.0, 1.0, 0.0]));
    guide(&mut doc, [-30.0, -30.0, 0.0], None);
    doc.scene().clone()
}

#[test]
fn guides_infer_points_lines_and_intersections() {
    let s = guide_scene();
    #[rustfmt::skip]
    let table: &[(&str, f64, f64, K, DVec3)] = &[
        ("on a guide far from its point", 300.0, 30.3, K::OnGuide,      v(300.0, 30.0, 0.0)),
        ("guide point",                   -30.2, -29.9, K::GuidePoint,  v(-30.0, -30.0, 0.0)),
        ("two guides cross",              40.3,  29.8, K::Intersection, v(40.0, 30.0, 0.0)),
        ("guide crosses a box edge",      12.2,  10.4, K::Intersection, v(12.0, 10.0, 5.0)),
        ("box corner still wins nearby",  10.1,  10.1, K::Endpoint,     v(10.0, 10.0, 5.0)),
    ];
    for &(name, x, y, kind, point) in table {
        let (k, p) = at(&s, x, y);
        assert_eq!(k, kind, "{name}");
        assert!(p.abs_diff_eq(point, 1e-9), "{name}: {p}");
    }
    assert_eq!(K::OnGuide.label(), Some("On Guide"));
    assert_eq!(K::Intersection.label(), Some("Intersection"));
    assert_eq!(K::GuidePoint.label(), Some("Guide Point"));
    assert!(K::OnGuide.is_exact() && K::Intersection.is_exact() && K::GuidePoint.is_exact());
}

#[test]
fn guides_are_picked_near_the_cursor_and_guide_points_by_rectangle() {
    use cadget_core::select::{RectMode, guide_near, select_in_rect};
    let mut doc = Document::new();
    let line = guide(&mut doc, [0.0, 30.0, 0.0], Some([1.0, 0.0, 0.0]));
    let point = guide(&mut doc, [-30.0, -30.0, 0.0], None);
    let s = doc.scene();
    let near = |x: f64, y: f64| {
        let ray = Ray {
            origin: DVec3::new(x, y, 1000.0),
            dir: DVec3::NEG_Z,
        };
        guide_near(
            s,
            &ray,
            &to_screen,
            DVec2::new(x, -y) * PX_PER_MM,
            5.0,
            &|_| true,
        )
    };
    assert_eq!(near(500.0, 30.2), Some(line));
    assert_eq!(near(-30.3, -30.1), Some(point));
    assert_eq!(near(0.0, 0.0), None);

    let rect = |a: DVec2, b: DVec2, mode| select_in_rect(s, &to_screen, a, b, mode, None);
    // Around the guide point; guide lines are never caught by a rectangle.
    let (a, b) = (DVec2::new(-400.0, -100.0), DVec2::new(400.0, 400.0));
    assert_eq!(rect(a, b, RectMode::Window), vec![point]);
    assert_eq!(rect(a, b, RectMode::Crossing), vec![point]);
}
