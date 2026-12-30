//! draw_sphere: a sphere as an Editable Body of flat Faces.

use cadget_core::boolean::BooleanOp;
use cadget_core::command::{Boolean, DrawRectangle, DrawSphere, PushPull};
use cadget_core::{BodyKind, Command, CommandError, DVec3, Document, EntityId};

fn sphere(doc: &mut Document, center: [f64; 3], radius: f64, segments: Option<u32>) -> EntityId {
    doc.execute(&Command::DrawSphere(DrawSphere {
        center,
        radius,
        segments,
    }))
    .unwrap()
    .created[0]
}

#[test]
fn a_sphere_is_a_closed_editable_body_on_its_radius() {
    let mut doc = Document::new();
    let c = DVec3::new(10.0, -5.0, 20.0);
    let id = sphere(&mut doc, c.to_array(), 15.0, None);
    let body = doc.scene().body(id).unwrap();
    assert_eq!(body.kind, BodyKind::Editable);
    assert_eq!(body.name, "Body 1");
    body.mesh.check_manifold().unwrap();
    for v in &body.mesh.vertices {
        assert!((v.distance(c) - 15.0).abs() < 1e-9, "{v}");
    }
    let (lo, hi) = body.mesh.bounds();
    assert_eq!(
        (lo.z, hi.z),
        (5.0, 35.0),
        "the poles lie exactly on the axis"
    );
    let exact = 4.0 / 3.0 * std::f64::consts::PI * 15.0f64.powi(3);
    let v = body.mesh.volume();
    // Faces lie within about the chord tolerance (0.01 mm, in two directions)
    // inside the true sphere, so at most that much of its surface is missing.
    let surface = 4.0 * std::f64::consts::PI * 15.0f64.powi(2);
    assert!(v < exact && v > exact - 0.02 * surface, "{v} vs {exact}");
}

#[test]
fn segments_run_around_the_equator_and_half_as_many_bands_pole_to_pole() {
    let mut doc = Document::new();
    let id = sphere(&mut doc, [0.0; 3], 10.0, Some(12));
    let mesh = &doc.scene().body(id).unwrap().mesh;
    // 6 bands of 12: triangles at the poles, quads between.
    assert_eq!(mesh.faces.len(), 72);
    assert_eq!(mesh.faces.iter().filter(|f| f.outer.len() == 3).count(), 24);
    assert_eq!(mesh.faces.iter().filter(|f| f.outer.len() == 4).count(), 48);
    assert_eq!(mesh.vertices.len(), 2 + 5 * 12);
    for f in &mesh.faces {
        let n = mesh.face_normal(f);
        let pts = mesh.face_points(f);
        // Flat, and facing outward.
        assert!(pts.iter().all(|p| (p - pts[0]).dot(n).abs() < 1e-9));
        let mid = pts.iter().sum::<DVec3>() / pts.len() as f64;
        assert!(mid.dot(n) > 0.0);
    }
}

#[test]
fn the_default_follows_the_chord_tolerance_within_bounds() {
    let mut doc = Document::new();
    let faces = |doc: &Document, id| doc.scene().body(id).unwrap().mesh.faces.len();
    let small = sphere(&mut doc, [0.0; 3], 0.5, None);
    let mid = sphere(&mut doc, [0.0; 3], 10.0, None);
    let huge = sphere(&mut doc, [0.0; 3], 5000.0, None);
    assert!(faces(&doc, small) < faces(&doc, mid));
    assert!(faces(&doc, small) >= 8 * 4);
    assert!(faces(&doc, huge) <= 128 * 64);
}

#[test]
fn a_sphere_can_be_subtracted_from_a_box() {
    let mut doc = Document::new();
    let s = doc
        .execute(&Command::DrawRectangle(DrawRectangle {
            corner: [0.0, 0.0, 0.0],
            width: 20.0,
            depth: 20.0,
            ..Default::default()
        }))
        .unwrap()
        .created[0];
    let block = doc
        .execute(&Command::PushPull(PushPull {
            face: s,
            distance: 20.0,
        }))
        .unwrap()
        .created[0];
    let ball = sphere(&mut doc, [20.0, 20.0, 20.0], 8.0, Some(24));
    doc.execute(&Command::Boolean(Boolean {
        op: BooleanOp::Subtract,
        target: block,
        tool: ball,
        also: vec![],
        keep_tool: false,
        colors: Default::default(),
    }))
    .unwrap();
    let mesh = &doc.scene().body(block).unwrap().mesh;
    mesh.check_manifold().unwrap();
    assert!(mesh.volume() < 8000.0 - 200.0);
    assert!(doc.scene().body(ball).is_none());
}

#[test]
fn bad_spheres_are_refused() {
    let mut doc = Document::new();
    for (radius, segments) in [(0.0, None), (-3.0, None), (5.0, Some(3)), (5.0, Some(1000))] {
        let r = doc.execute(&Command::DrawSphere(DrawSphere {
            center: [0.0; 3],
            radius,
            segments,
        }));
        assert!(
            matches!(r, Err(CommandError::Invalid(_))),
            "{radius} {segments:?}"
        );
    }
    let r = doc.execute(&Command::DrawSphere(DrawSphere {
        center: [f64::NAN, 0.0, 0.0],
        radius: 1.0,
        segments: None,
    }));
    assert!(matches!(r, Err(CommandError::Invalid(_))));
    assert!(doc.scene().bodies.is_empty());
}

#[test]
fn the_command_is_offered_to_agents() {
    let c = Command::from_call(
        "draw_sphere",
        serde_json::json!({"center": [0, 0, 5], "radius": 5}),
    )
    .unwrap();
    assert_eq!(c.name(), "draw_sphere");
}
