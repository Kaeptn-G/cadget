//! place_on_plane: put a selection onto the ground or another plane, as it
//! is or turned so a chosen Face lies on the plane.

use cadget_core::command::{DrawRectangle, MakeGroup, Move, PlaceOnPlane, PushPull, Rotate};
use cadget_core::{Command, CommandError, DVec3, Document, EntityId};

/// A box `w` × `d` × `h` with its lower corner at `corner`.
fn block(doc: &mut Document, corner: [f64; 3], w: f64, d: f64, h: f64) -> EntityId {
    let s = doc
        .execute(&Command::DrawRectangle(DrawRectangle {
            corner,
            width: w,
            depth: d,
            ..Default::default()
        }))
        .unwrap()
        .created[0];
    doc.execute(&Command::PushPull(PushPull {
        face: s,
        distance: h,
    }))
    .unwrap()
    .created[0]
}

fn lift(doc: &mut Document, id: EntityId, offset: [f64; 3]) {
    doc.execute(&Command::Move(Move {
        ids: vec![id],
        offset,
        copy: false,
    }))
    .unwrap();
}

fn vertices(doc: &Document, id: EntityId) -> Vec<DVec3> {
    doc.scene().body(id).unwrap().mesh.vertices.clone()
}

fn bounds(doc: &Document, id: EntityId) -> (DVec3, DVec3) {
    doc.scene().body(id).unwrap().mesh.bounds()
}

/// The Face of Body `id` whose outward normal is `dir`.
fn face_facing(doc: &Document, id: EntityId, dir: DVec3) -> EntityId {
    let mesh = &doc.scene().body(id).unwrap().mesh;
    mesh.faces
        .iter()
        .find(|f| mesh.face_normal(f).normalize().dot(dir) > 0.999)
        .expect("a Face facing that way")
        .id
}

fn face_normal(doc: &Document, face: EntityId) -> DVec3 {
    let body = doc.scene().body_of_face(face).unwrap();
    let f = &body.mesh.faces[body.mesh.face_index(face).unwrap()];
    body.mesh.face_normal(f).normalize()
}

fn face_points(doc: &Document, face: EntityId) -> Vec<DVec3> {
    let body = doc.scene().body_of_face(face).unwrap();
    let f = &body.mesh.faces[body.mesh.face_index(face).unwrap()];
    body.mesh.face_points(f)
}

fn place(doc: &mut Document, c: PlaceOnPlane) -> Result<cadget_core::Outcome, CommandError> {
    doc.execute(&Command::PlaceOnPlane(c))
}

fn on_ground(ids: Vec<EntityId>) -> PlaceOnPlane {
    PlaceOnPlane {
        ids,
        ..Default::default()
    }
}

fn close(a: DVec3, b: DVec3) -> bool {
    a.distance(b) < 1e-9
}

#[test]
fn a_raised_body_drops_onto_the_ground_without_moving_sideways() {
    let mut doc = Document::new();
    let id = block(&mut doc, [1.0, 2.0, 0.0], 10.0, 6.0, 4.0);
    lift(&mut doc, id, [0.0, 0.0, 7.5]);
    let before = bounds(&doc, id);
    let out = place(&mut doc, on_ground(vec![id])).unwrap();
    assert_eq!(out.modified, vec![id]);
    let (min, max) = bounds(&doc, id);
    assert_eq!(min, DVec3::new(before.0.x, before.0.y, 0.0));
    assert_eq!(max, DVec3::new(before.1.x, before.1.y, 4.0));
}

#[test]
fn a_body_sunk_into_the_ground_comes_up_onto_it() {
    let mut doc = Document::new();
    let id = block(&mut doc, [0.0, 0.0, 0.0], 10.0, 10.0, 10.0);
    lift(&mut doc, id, [0.0, 0.0, -3.0]);
    place(&mut doc, on_ground(vec![id])).unwrap();
    assert_eq!(bounds(&doc, id).0.z, 0.0);
}

#[test]
fn placing_is_one_undo_step() {
    let mut doc = Document::new();
    let id = block(&mut doc, [0.0, 0.0, 0.0], 10.0, 10.0, 10.0);
    lift(&mut doc, id, [0.0, 0.0, 5.0]);
    let before = vertices(&doc, id);
    place(&mut doc, on_ground(vec![id])).unwrap();
    assert!(doc.undo());
    assert_eq!(vertices(&doc, id), before);
}

#[test]
fn a_side_face_is_turned_down_onto_the_ground() {
    let mut doc = Document::new();
    let id = block(&mut doc, [0.0, 0.0, 0.0], 10.0, 6.0, 4.0);
    lift(&mut doc, id, [0.0, 0.0, 2.0]);
    let side = face_facing(&doc, id, DVec3::X);
    let centre = |doc: &Document| {
        let p = face_points(doc, side);
        p.iter().sum::<DVec3>() / p.len() as f64
    };
    let (cx, cy) = (centre(&doc).x, centre(&doc).y);
    let volume = doc.scene().body(id).unwrap().mesh.volume();
    place(
        &mut doc,
        PlaceOnPlane {
            face: Some(side),
            ..on_ground(vec![id])
        },
    )
    .unwrap();
    assert!(close(face_normal(&doc, side), -DVec3::Z));
    assert!(face_points(&doc, side).iter().all(|p| p.z == 0.0));
    assert!((doc.scene().body(id).unwrap().mesh.volume() - volume).abs() < 1e-9);
    // The box was 10 long in x: it now stands 10 high, turned about the Face's centre.
    let (min, max) = bounds(&doc, id);
    assert_eq!((min.z, max.z), (0.0, 10.0));
    assert!((centre(&doc).x - cx).abs() < 1e-9 && (centre(&doc).y - cy).abs() < 1e-9);
}

#[test]
fn quarter_and_half_turns_keep_coordinates_exact() {
    let mut doc = Document::new();
    let id = block(&mut doc, [0.0, 0.0, 0.0], 10.0, 6.0, 4.0);
    for dir in [DVec3::Y, DVec3::NEG_X, DVec3::Z] {
        let face = face_facing(&doc, id, dir);
        place(
            &mut doc,
            PlaceOnPlane {
                face: Some(face),
                ..on_ground(vec![id])
            },
        )
        .unwrap();
        assert_eq!(face_normal(&doc, face), -DVec3::Z, "{dir}");
        for p in vertices(&doc, id) {
            // Turned about a Face's centre: whole or half millimetres, no drift.
            assert_eq!(p * 2.0, (p * 2.0).round(), "{dir}: {p}");
        }
    }
}

#[test]
fn the_bottom_face_needs_no_turn_only_a_drop() {
    let mut doc = Document::new();
    let id = block(&mut doc, [0.0, 0.0, 0.0], 10.0, 6.0, 4.0);
    lift(&mut doc, id, [0.0, 0.0, 3.0]);
    let bottom = face_facing(&doc, id, -DVec3::Z);
    let before = vertices(&doc, id);
    place(
        &mut doc,
        PlaceOnPlane {
            face: Some(bottom),
            ..on_ground(vec![id])
        },
    )
    .unwrap();
    let after = vertices(&doc, id);
    for (a, b) in before.iter().zip(&after) {
        assert_eq!(*b, *a - DVec3::Z * 3.0);
    }
}

#[test]
fn a_tilted_face_is_laid_flat() {
    let mut doc = Document::new();
    let id = block(&mut doc, [0.0, 0.0, 0.0], 10.0, 6.0, 4.0);
    doc.execute(&Command::Rotate(Rotate {
        ids: vec![id],
        center: [0.0, 0.0, 0.0],
        axis: [1.0, 2.0, 0.5],
        angle: 33.0,
        copy: false,
    }))
    .unwrap();
    let face = doc.scene().body(id).unwrap().mesh.faces[0].id;
    place(
        &mut doc,
        PlaceOnPlane {
            face: Some(face),
            ..on_ground(vec![id])
        },
    )
    .unwrap();
    assert!(close(face_normal(&doc, face), -DVec3::Z));
    assert!(face_points(&doc, face).iter().all(|p| p.z.abs() < 1e-9));
    assert!(vertices(&doc, id).iter().all(|p| p.z > -1e-9));
}

#[test]
fn a_body_is_placed_onto_the_plane_of_another_bodys_face() {
    let mut doc = Document::new();
    let table = block(&mut doc, [0.0, 0.0, 0.0], 40.0, 40.0, 12.0);
    let cup = block(&mut doc, [5.0, 5.0, 0.0], 4.0, 4.0, 6.0);
    lift(&mut doc, cup, [0.0, 0.0, 30.0]);
    place(
        &mut doc,
        PlaceOnPlane {
            point: Some([0.0, 0.0, 12.0]),
            normal: Some([0.0, 0.0, 1.0]),
            ..on_ground(vec![cup])
        },
    )
    .unwrap();
    assert_eq!(bounds(&doc, cup).0.z, 12.0);
    // The same through the Face itself, here a side of the table: the cup
    // lands beside it, standing on that side with its bottom.
    let side = face_facing(&doc, table, DVec3::X);
    let bottom = face_facing(&doc, cup, -DVec3::Z);
    place(
        &mut doc,
        PlaceOnPlane {
            onto: Some(side),
            face: Some(bottom),
            ..on_ground(vec![cup])
        },
    )
    .unwrap();
    assert!(close(face_normal(&doc, bottom), -DVec3::X));
    assert!(
        face_points(&doc, bottom)
            .iter()
            .all(|p| (p.x - 40.0).abs() < 1e-9)
    );
}

#[test]
fn a_plane_with_a_tilted_normal_is_touched_from_its_upper_side() {
    let mut doc = Document::new();
    let id = block(&mut doc, [0.0, 0.0, 20.0], 10.0, 10.0, 10.0);
    let n = DVec3::new(0.0, 1.0, 1.0).normalize();
    place(
        &mut doc,
        PlaceOnPlane {
            point: Some([0.0, 0.0, 0.0]),
            normal: Some([0.0, 1.0, 1.0]),
            ..on_ground(vec![id])
        },
    )
    .unwrap();
    let lowest = vertices(&doc, id)
        .iter()
        .map(|p| p.dot(n))
        .fold(f64::INFINITY, f64::min);
    assert!(lowest.abs() < 1e-9);
}

#[test]
fn groups_sketches_and_edges_are_placed_together_by_their_lowest_point() {
    let mut doc = Document::new();
    let a = block(&mut doc, [0.0, 0.0, 5.0], 10.0, 10.0, 10.0);
    let b = block(&mut doc, [20.0, 0.0, 8.0], 10.0, 10.0, 10.0);
    let g = doc
        .execute(&Command::Group(MakeGroup {
            ids: vec![a, b],
            name: None,
        }))
        .unwrap()
        .created[0];
    let sketch = doc
        .execute(&Command::DrawRectangle(DrawRectangle {
            corner: [0.0, 30.0, 9.0],
            width: 5.0,
            depth: 5.0,
            ..Default::default()
        }))
        .unwrap()
        .created[0];
    place(&mut doc, on_ground(vec![g, sketch])).unwrap();
    assert_eq!(bounds(&doc, a).0.z, 0.0);
    assert_eq!(bounds(&doc, b).0.z, 3.0);
    let s = doc.scene().sketch.iter().find(|s| s.id == sketch).unwrap();
    assert!(s.outline.iter().all(|p| p.z == 4.0));
}

#[test]
fn bad_requests_are_refused_and_change_nothing() {
    let mut doc = Document::new();
    let a = block(&mut doc, [0.0, 0.0, 0.0], 10.0, 10.0, 10.0);
    let b = block(&mut doc, [20.0, 0.0, 5.0], 10.0, 10.0, 10.0);
    let other_face = face_facing(&doc, b, DVec3::X);
    let revision = doc.revision();
    let invalid = |r: Result<cadget_core::Outcome, CommandError>| {
        matches!(r, Err(CommandError::Invalid(_) | CommandError::NotFound(_)))
    };
    // Already on the ground: the app tells this apart from other failures.
    assert_eq!(
        place(&mut doc, on_ground(vec![a])),
        Err(CommandError::Invalid(
            cadget_core::command::ALREADY_PLACED.into()
        ))
    );
    // Nothing to place.
    assert!(invalid(place(&mut doc, on_ground(vec![]))));
    // The Face to lay down must belong to the selection.
    assert!(invalid(place(
        &mut doc,
        PlaceOnPlane {
            face: Some(other_face),
            ..on_ground(vec![a])
        }
    )));
    // The target Face must not.
    assert!(invalid(place(
        &mut doc,
        PlaceOnPlane {
            onto: Some(other_face),
            ..on_ground(vec![b])
        }
    )));
    // A plane needs a direction.
    assert!(invalid(place(
        &mut doc,
        PlaceOnPlane {
            normal: Some([0.0, 0.0, 0.0]),
            ..on_ground(vec![b])
        }
    )));
    // onto and point/normal exclude each other.
    let a_top = face_facing(&doc, a, DVec3::Z);
    assert!(invalid(place(
        &mut doc,
        PlaceOnPlane {
            onto: Some(a_top),
            normal: Some([0.0, 0.0, 1.0]),
            ..on_ground(vec![b])
        }
    )));
    assert!(invalid(place(&mut doc, on_ground(vec![EntityId(9999)]))));
    assert_eq!(doc.revision(), revision);
}

#[test]
fn the_command_is_offered_to_agents() {
    let spec = Command::specs()
        .into_iter()
        .find(|s| s.name == "place_on_plane")
        .expect("listed");
    assert!(spec.description.contains("ground"));
    let c =
        Command::from_call("place_on_plane", serde_json::json!({"ids": [3], "face": 7})).unwrap();
    assert_eq!(c.name(), "place_on_plane");
}

#[test]
fn back_places_on_the_other_side_of_the_plane() {
    let mut doc = Document::new();
    let plate = block(&mut doc, [0.0, 0.0, 20.0], 40.0, 40.0, 2.0);
    let cup = block(&mut doc, [5.0, 5.0, 40.0], 4.0, 4.0, 6.0);
    let top = face_facing(&doc, plate, DVec3::Z);
    let bottom = face_facing(&doc, plate, -DVec3::Z);
    // On the top Face: from above. Behind the bottom Face: also from above,
    // standing on the plate's lower plane inside it.
    place(
        &mut doc,
        PlaceOnPlane {
            onto: Some(top),
            ..on_ground(vec![cup])
        },
    )
    .unwrap();
    assert_eq!(bounds(&doc, cup).0.z, 22.0);
    place(
        &mut doc,
        PlaceOnPlane {
            onto: Some(bottom),
            back: true,
            ..on_ground(vec![cup])
        },
    )
    .unwrap();
    assert_eq!(bounds(&doc, cup).0.z, 20.0);
    // Under the bottom Face, hanging from it.
    place(
        &mut doc,
        PlaceOnPlane {
            onto: Some(bottom),
            ..on_ground(vec![cup])
        },
    )
    .unwrap();
    assert_eq!(bounds(&doc, cup).1.z, 20.0);
    // Below the ground, with a Face turned up against it.
    let side = face_facing(&doc, cup, DVec3::X);
    place(
        &mut doc,
        PlaceOnPlane {
            face: Some(side),
            back: true,
            ..on_ground(vec![cup])
        },
    )
    .unwrap();
    assert!(close(face_normal(&doc, side), DVec3::Z));
    assert_eq!(bounds(&doc, cup).1.z, 0.0);
}
