//! Inference table tests, seen from the top in an orthographic view at
//! 10 px per mm (screen x = 10·x, screen y = −10·y) with an 8 px capture radius.

use cadget_core::command::{ConvertBody, DrawCircle, DrawRectangle, PushPull};
use cadget_core::inference::{
    Axis, Constraint, Inference, InferenceKind as K, Query, hovered_circle_centers, infer,
};
use cadget_core::sight::Eye;
use cadget_core::{BodyKind, Command, DVec3, Document, Ray, Scene};
use glam::DVec2;

const PX_PER_MM: f64 = 10.0;

/// Box 10..20 × 10..20 × 0..5 and a loose circle of radius 5 around (−20, 0, 0).
fn scene() -> Scene {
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
    doc.execute(&Command::DrawCircle(DrawCircle {
        center: [-20.0, 0.0, 0.0],
        radius: 5.0,
        normal: None,
        segments: None,
    }))
    .unwrap();
    doc.scene().clone()
}

fn to_screen(p: DVec3) -> Option<DVec2> {
    Some(DVec2::new(p.x, -p.y) * PX_PER_MM)
}

/// A query with the cursor over the world point (x, y).
fn query(
    x: f64,
    y: f64,
    start: Option<DVec3>,
    constraint: Constraint,
    snap: bool,
) -> Query<'static> {
    Query {
        ray: Ray {
            origin: DVec3::new(x, y, 1000.0),
            dir: DVec3::NEG_Z,
        },
        cursor: DVec2::new(x, -y) * PX_PER_MM,
        to_screen: &to_screen,
        radius_px: 8.0,
        start,
        constraint,
        snap,
        exclude: &[],
        section: None,
        cut: None,
        eye: Some(Eye::Towards(DVec3::Z)),
    }
}

/// Inference with the cursor over the world point (x, y).
fn at(
    scene: &Scene,
    x: f64,
    y: f64,
    start: Option<DVec3>,
    constraint: Constraint,
    snap: bool,
) -> Inference {
    infer(scene, &query(x, y, start, constraint, snap)).expect("an inference")
}

fn v(x: f64, y: f64, z: f64) -> DVec3 {
    DVec3::new(x, y, z)
}

#[test]
fn free_cursor_table() {
    let s = scene();
    let x_axis = K::OnAxis {
        axis: Axis::X,
        from_start: false,
    };
    #[rustfmt::skip]
    let table: &[(&str, f64, f64, K, DVec3)] = &[
        ("origin",              0.3,   0.2,  K::Origin,   v(0.0, 0.0, 0.0)),
        ("top corner wins",     10.2,  10.1, K::Endpoint, v(10.0, 10.0, 5.0)),
        ("midpoint",            15.2,  10.3, K::Midpoint, v(15.0, 10.0, 5.0)),
        ("on top edge",         13.0,  10.3, K::OnEdge,   v(13.0, 10.0, 5.0)),
        ("circle center",       -20.1, 0.2,  K::Center,   v(-20.0, 0.0, 0.0)),
        ("on red axis",         30.0,  0.4,  x_axis,      v(30.0, 0.0, 0.0)),
        ("on face",             15.0,  15.0, K::OnFace,   v(15.0, 15.0, 5.0)),
        ("beyond the radius",   11.0,  11.0, K::OnFace,   v(11.0, 11.0, 5.0)),
        ("ground",              40.0,  40.0, K::Ground,   v(40.0, 40.0, 0.0)),
    ];
    for &(name, x, y, kind, point) in table {
        let i = at(&s, x, y, None, Constraint::None, true);
        assert_eq!(i.kind, kind, "{name}");
        assert!(i.point.abs_diff_eq(point, 1e-9), "{name}: {}", i.point);
    }
}

#[test]
fn mesh_bodies_offer_only_the_corners_of_the_triangle_under_the_cursor() {
    let editable = scene();
    let mut doc = Document::from_scene(editable.clone());
    doc.execute(&Command::ConvertBody(ConvertBody {
        id: editable.bodies[0].id,
        to: BodyKind::Mesh,
    }))
    .unwrap();
    let mesh = doc.scene().clone();
    let none = Constraint::None;
    // Over the top: its corner snaps, as on the Editable Body. (Its centre
    // would be the midpoint of a triangle's diagonal, so stay off those.)
    for s in [&editable, &mesh] {
        let i = at(s, 10.2, 10.1, None, none, true);
        assert_eq!((i.kind, i.point), (K::Endpoint, v(10.0, 10.0, 5.0)));
        let i = at(s, 12.5, 15.0, None, none, true);
        assert_eq!((i.kind, i.point), (K::OnFace, v(12.5, 15.0, 5.0)));
    }
    // Just beside the Body, the corner within the capture radius snaps only
    // on the Editable Body: a Mesh Body has no triangle under the cursor.
    assert_eq!(
        at(&editable, 20.5, 10.3, None, none, true).kind,
        K::Endpoint
    );
    assert_ne!(at(&mesh, 20.5, 10.3, None, none, true).kind, K::Endpoint);
}

#[test]
fn faces_report_the_hit() {
    let s = scene();
    let i = at(&s, 15.0, 15.0, None, Constraint::None, true);
    let hit = i.face.expect("face hit");
    assert!(hit.body.is_some());
    assert!(hit.normal.abs_diff_eq(DVec3::Z, 1e-12));
}

#[test]
fn snapping_off_keeps_only_faces_and_ground() {
    let s = scene();
    let i = at(&s, 10.2, 10.1, None, Constraint::None, false);
    assert_eq!(i.kind, K::OnFace);
    assert!(i.point.abs_diff_eq(v(10.2, 10.1, 5.0), 1e-9));
    let i = at(&s, 0.3, 0.2, None, Constraint::None, false);
    assert_eq!(i.kind, K::Ground);
}

#[test]
fn axes_through_the_start_point() {
    let s = scene();
    let i = at(
        &s,
        40.3,
        55.0,
        Some(v(40.0, 40.0, 0.0)),
        Constraint::None,
        true,
    );
    assert_eq!(
        i.kind,
        K::OnAxis {
            axis: Axis::Y,
            from_start: true
        }
    );
    assert!(i.point.abs_diff_eq(v(40.0, 55.0, 0.0), 1e-9));
    assert_eq!(i.direction, Some(DVec3::Y));
}

#[test]
fn plane_constraint_projects_inferences_onto_the_plane() {
    let s = scene();
    let top = Constraint::Plane {
        point: v(0.0, 0.0, 5.0),
        normal: DVec3::Z,
    };
    let i = at(&s, -20.1, 0.2, None, top, true);
    assert_eq!(i.kind, K::Center);
    assert!(i.point.abs_diff_eq(v(-20.0, 0.0, 5.0), 1e-9));
    assert!(i.from.unwrap().abs_diff_eq(v(-20.0, 0.0, 0.0), 1e-9));

    let i = at(&s, 40.0, 40.0, None, top, true);
    assert_eq!(i.kind, K::OnPlane);
    assert!(i.point.abs_diff_eq(v(40.0, 40.0, 5.0), 1e-9));
}

#[test]
fn line_constraint_projects_inferences_onto_the_line() {
    let s = scene();
    let line = Constraint::Line {
        point: v(40.0, 0.0, 0.0),
        dir: DVec3::X,
    };
    let i = at(&s, 10.2, 10.1, None, line, true);
    assert_eq!(i.kind, K::Endpoint);
    assert!(i.point.abs_diff_eq(v(10.0, 0.0, 0.0), 1e-9));
    assert_eq!(i.from, Some(v(10.0, 10.0, 5.0)));

    // Away from any geometry the cursor slides along the line.
    let i = at(&s, 50.0, 3.0, None, line, true);
    assert_eq!(
        i.kind,
        K::OnAxis {
            axis: Axis::X,
            from_start: true
        }
    );
    assert!(i.point.abs_diff_eq(v(50.0, 0.0, 0.0), 1e-9));

    // A locked direction that is no axis.
    let diagonal = Constraint::Line {
        point: v(40.0, 40.0, 0.0),
        dir: v(1.0, 1.0, 0.0),
    };
    let i = at(&s, 50.0, 51.0, None, diagonal, false);
    assert_eq!(i.kind, K::OnLine);
    assert!(i.point.abs_diff_eq(v(50.5, 50.5, 0.0), 1e-9));
}

#[test]
fn labels() {
    assert_eq!(K::Endpoint.label(), Some("Endpoint"));
    assert_eq!(
        K::OnAxis {
            axis: Axis::X,
            from_start: false
        }
        .label(),
        Some("On red axis")
    );
    assert_eq!(K::Ground.label(), None);
    assert!(K::Midpoint.is_exact() && !K::OnFace.is_exact());
}

#[test]
fn hovering_a_circle_shows_its_center() {
    let mut s = scene();
    // A hole drawn into the box top: the top Face gets a circular hole.
    let mut doc = Document::from_scene(s.clone());
    doc.execute(&Command::DrawCircle(DrawCircle {
        center: [15.0, 15.0, 5.0],
        radius: 3.0,
        normal: None,
        segments: None,
    }))
    .unwrap();
    s = doc.scene().clone();
    let centers =
        |x, y, snap| hovered_circle_centers(&s, &query(x, y, None, Constraint::None, snap));
    let close = |got: Vec<DVec3>, want: &[DVec3]| {
        got.len() == want.len() && got.iter().zip(want).all(|(a, b)| a.abs_diff_eq(*b, 1e-9))
    };
    #[rustfmt::skip]
    let table: &[(&str, f64, f64, &[DVec3])] = &[
        ("circle face",          -18.0, 1.0,  &[v(-20.0, 0.0, 0.0)]),
        ("circle edge, outside", -14.8, 0.3,  &[v(-20.0, 0.0, 0.0)]),
        ("face with a round hole", 11.0, 11.0, &[v(15.0, 15.0, 5.0)]),
        ("inside the hole face",  15.5, 15.5, &[v(15.0, 15.0, 5.0)]),
        ("ground",                40.0, 40.0, &[]),
    ];
    for &(name, x, y, want) in table {
        let got = centers(x, y, true);
        assert!(close(got.clone(), want), "{name}: {got:?}");
    }
    assert!(
        centers(-18.0, 1.0, false).is_empty(),
        "no display without auto-snap"
    );
}

#[test]
fn excluded_entities_are_ignored() {
    let s = scene();
    let body = s.bodies[0].id;
    let mut q = query(10.2, 10.1, None, Constraint::None, true);
    let ids = [body];
    q.exclude = &ids;
    let i = infer(&s, &q).unwrap();
    assert_eq!(
        i.kind,
        K::Ground,
        "neither the corner nor the face of the moved body"
    );
    let circle = s.sketch[0].id;
    let ids = [circle];
    let mut q = query(-18.0, 1.0, None, Constraint::None, true);
    q.exclude = &ids;
    assert!(hovered_circle_centers(&s, &q).is_empty());
}

#[test]
fn loose_edges_offer_endpoints_midpoints_and_on_edge() {
    let mut doc = Document::new();
    doc.execute(&Command::DrawLine(cadget_core::command::DrawLine {
        points: vec![[30.0, 0.0, 0.0], [40.0, 0.0, 0.0]],
    }))
    .unwrap();
    let s = doc.scene().clone();
    let cases = [
        ((40.3, 0.2), K::Endpoint, v(40.0, 0.0, 0.0)),
        ((35.2, -0.3), K::Midpoint, v(35.0, 0.0, 0.0)),
        ((32.0, 0.3), K::OnEdge, v(32.0, 0.0, 0.0)),
    ];
    for ((x, y), kind, point) in cases {
        let i = at(&s, x, y, None, Constraint::None, true);
        assert_eq!(i.kind, kind, "({x}, {y})");
        assert!(i.point.abs_diff_eq(point, 1e-9), "({x}, {y}): {}", i.point);
    }
}

/// Seen from above at an angle, the back of a cylinder lies behind its top.
#[test]
fn a_cylinder_leaves_the_cursor_free_over_its_top() {
    let mut doc = Document::new();
    let circle = Command::DrawCircle(DrawCircle {
        center: [0.0; 3],
        radius: 10.0,
        ..Default::default()
    });
    let face = doc.execute(&circle).unwrap().created[0];
    doc.execute(&Command::PushPull(PushPull {
        face,
        distance: 20.0,
    }))
    .unwrap();
    let center = v(0.0, 0.0, 20.0);
    let dir = v(0.0, 1.0, -1.0).normalize();
    let up = v(0.0, 1.0, 1.0).normalize();
    let screen = |p: DVec3| Some(DVec2::new(p.x, -p.dot(up)) * PX_PER_MM);
    let body = [doc.scene().bodies[0].id];
    let radius = |target: DVec3, eye: Option<Eye>, exclude: &[_]| {
        let q = Query {
            ray: Ray {
                origin: target - dir * 1000.0,
                dir,
            },
            cursor: screen(target).unwrap(),
            to_screen: &screen,
            exclude,
            eye,
            ..query(
                0.0,
                0.0,
                Some(center),
                Constraint::Plane {
                    point: center,
                    normal: DVec3::Z,
                },
                true,
            )
        };
        infer(doc.scene(), &q).unwrap().point.distance(center)
    };
    for (x, y) in [(3.0, 4.0), (-4.0, 3.0), (3.0, -4.0)] {
        let target = center + v(x, y, 0.0);
        // The hidden edges of the side are everywhere, all at the full radius.
        assert!((radius(target, None, &[]) - 10.0).abs() < 0.1);
        assert!((radius(target, None, &body) - 5.0).abs() < 1e-6);
        // Unless the cylinder is transparent they do not attract the cursor.
        let eye = Some(Eye::Towards(-dir));
        assert!((radius(target, eye, &[]) - 5.0).abs() < 1e-6);
    }
}
