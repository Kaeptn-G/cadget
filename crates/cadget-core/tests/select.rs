//! Rectangle selection, seen from the top at 10 px per mm
//! (screen x = 10·x, screen y = −10·y).

use std::collections::BTreeSet;

use cadget_core::command::{DrawCircle, DrawRectangle, PushPull};
use cadget_core::select::{RectMode, edge_near, select_in_rect};
use cadget_core::{Command, DVec3, Document, EntityId, Scene};
use glam::DVec2;

/// Box 10..20 × 10..20 × 0..5 and a loose circle of radius 5 around (−20, 0, 0).
fn scene() -> (Scene, EntityId, EntityId) {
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
    let body = doc
        .execute(&Command::PushPull(PushPull {
            face: s,
            distance: 5.0,
        }))
        .unwrap()
        .created[0];
    let circle = doc
        .execute(&Command::DrawCircle(DrawCircle {
            center: [-20.0, 0.0, 0.0],
            radius: 5.0,
            normal: None,
            segments: None,
        }))
        .unwrap()
        .created[0];
    (doc.scene().clone(), body, circle)
}

fn to_screen(p: DVec3) -> Option<DVec2> {
    Some(DVec2::new(p.x, -p.y) * 10.0)
}

/// Selects with the world rectangle from (x0, y0) to (x1, y1).
fn select(scene: &Scene, x0: f64, y0: f64, x1: f64, y1: f64, mode: RectMode) -> BTreeSet<EntityId> {
    let (a, b) = (
        to_screen(DVec3::new(x0, y0, 0.0)).unwrap(),
        to_screen(DVec3::new(x1, y1, 0.0)).unwrap(),
    );
    select_in_rect(scene, &to_screen, a.min(b), a.max(b), mode, None)
        .into_iter()
        .collect()
}

#[test]
fn window_and_crossing_table() {
    let (s, body, circle) = scene();
    let none = BTreeSet::new();
    let b: BTreeSet<_> = [body].into();
    let c: BTreeSet<_> = [circle].into();
    let both: BTreeSet<_> = [body, circle].into();
    #[rustfmt::skip]
    let table: &[(&str, [f64; 4], RectMode, &BTreeSet<EntityId>)] = &[
        ("window around the box",       [9.0, 9.0, 21.0, 21.0],    RectMode::Window,   &b),
        ("window cutting the box",      [9.0, 9.0, 15.0, 21.0],    RectMode::Window,   &none),
        ("window around everything",    [-30.0, -10.0, 25.0, 25.0], RectMode::Window,  &both),
        ("crossing over a box corner",  [18.0, 18.0, 25.0, 25.0],  RectMode::Crossing, &b),
        ("crossing through an edge",    [12.0, 5.0, 13.0, 11.0],   RectMode::Crossing, &b),
        ("crossing inside the face",    [14.0, 14.0, 16.0, 16.0],  RectMode::Crossing, &b),
        ("crossing inside the circle",  [-21.0, -1.0, -19.0, 1.0], RectMode::Crossing, &c),
        ("crossing over nothing",       [30.0, 30.0, 40.0, 40.0],  RectMode::Crossing, &none),
    ];
    for &(name, [x0, y0, x1, y1], mode, want) in table {
        assert_eq!(&select(&s, x0, y0, x1, y1, mode), want, "{name}");
    }
}

#[test]
fn points_behind_the_camera_never_count_as_inside() {
    let (s, body, _) = scene();
    // A projection that puts everything above z = 3 behind the camera.
    let clipped = |p: DVec3| (p.z < 3.0).then(|| DVec2::new(p.x, -p.y) * 10.0);
    let (a, b) = (DVec2::new(90.0, -210.0), DVec2::new(210.0, -90.0));
    assert!(select_in_rect(&s, &clipped, a, b, RectMode::Window, None).is_empty());
    assert_eq!(
        select_in_rect(&s, &clipped, a, b, RectMode::Crossing, None),
        vec![body]
    );
}

#[test]
fn loose_edges_are_selected_too() {
    let mut doc = Document::new();
    let e = doc
        .execute(&Command::DrawLine(cadget_core::command::DrawLine {
            points: vec![[0.0, 0.0, 0.0], [10.0, 0.0, 0.0]],
        }))
        .unwrap()
        .created[0];
    let s = doc.scene().clone();
    let one = BTreeSet::from([e]);
    assert_eq!(select(&s, -1.0, -1.0, 11.0, 1.0, RectMode::Window), one);
    assert!(select(&s, -1.0, -1.0, 5.0, 1.0, RectMode::Window).is_empty());
    assert_eq!(select(&s, 4.0, -1.0, 6.0, 1.0, RectMode::Crossing), one);
    let near = |x: f64, y: f64| {
        edge_near(
            &s,
            &cadget_core::Ray {
                origin: DVec3::new(x, y, 1000.0),
                dir: DVec3::NEG_Z,
            },
            &to_screen,
            to_screen(DVec3::new(x, y, 0.0)).unwrap(),
            5.0,
            None,
            &|_| true,
        )
    };
    assert_eq!(near(5.0, 0.4), Some(e));
    assert_eq!(near(5.0, 0.6), None);
    assert_eq!(near(10.4, 0.0), Some(e));
}
