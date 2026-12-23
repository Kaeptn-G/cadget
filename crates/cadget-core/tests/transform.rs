//! Move, Rotate and Scale as one matrix (used to preview them without
//! changing any mesh).

use cadget_core::command::{DrawRectangle, Move, PushPull, Rotate, Scale, SetVisible};
use cadget_core::{Command, Document, EntityId};

fn cube(doc: &mut Document) -> EntityId {
    let s = doc
        .execute(&Command::DrawRectangle(DrawRectangle {
            corner: [1.0, 2.0, 0.0],
            width: 10.0,
            depth: 6.0,
            ..Default::default()
        }))
        .unwrap()
        .created[0];
    doc.execute(&Command::PushPull(PushPull {
        face: s,
        distance: 4.0,
    }))
    .unwrap()
    .created[0]
}

#[test]
fn the_matrix_of_a_transform_maps_vertices_as_executing_it_does() {
    let mut doc = Document::new();
    let id = cube(&mut doc);
    let commands = [
        Command::Move(Move {
            ids: vec![id],
            offset: [3.0, -2.0, 7.5],
            copy: false,
        }),
        Command::Rotate(Rotate {
            ids: vec![id],
            center: [3.0, 4.0, 5.0],
            axis: [1.0, 1.0, 0.0],
            angle: 37.0,
            copy: true,
        }),
        Command::Scale(Scale {
            ids: vec![id],
            center: [2.0, 0.0, 1.0],
            factors: [2.0, -1.0, 0.5],
            copy: false,
        }),
    ];
    for cmd in commands {
        let t = cmd.transform().expect("Move, Rotate and Scale have one");
        assert_eq!(t.ids, vec![id]);
        assert_eq!(t.copy, matches!(cmd, Command::Rotate(_)));
        let before = doc.scene().body(id).unwrap().mesh.vertices.clone();
        let mut after = Document::from_scene(doc.scene().clone());
        let out = after.execute(&cmd).unwrap();
        let moved = if t.copy { out.created[0] } else { id };
        let got = &after.scene().body(moved).unwrap().mesh.vertices;
        for p in before {
            let q = t.matrix.transform_point3(p);
            assert!(
                got.iter().any(|g| g.distance(q) < 1e-9),
                "{cmd:?}: {p} should go to {q}"
            );
        }
    }
    assert!(
        Command::Move(Move {
            ids: vec![id],
            offset: [1.0, 0.0, 0.0],
            copy: false
        })
        .with_ids(vec![])
        .is_some_and(|c| c.transform().unwrap().ids.is_empty())
    );
    let other = Command::SetVisible(SetVisible {
        ids: vec![id],
        visible: false,
    });
    assert!(other.transform().is_none());
    assert!(other.with_ids(vec![]).is_none());
}
