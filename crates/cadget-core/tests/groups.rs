//! Groups: named, nestable collections of Bodies and Groups.

use cadget_core::command::{
    Boolean, Delete, DrawRectangle, MakeGroup, Move, PushPull, Rename, Rotate, Scale, SetGroup,
    SetVisible, Ungroup,
};
use cadget_core::{Command, CommandError, DVec3, Document, EntityId, Ray, Scene};

/// A 10 × 10 × 10 box with its corner at (x, 0, 0).
fn cube(doc: &mut Document, x: f64) -> EntityId {
    let s = doc
        .execute(&Command::DrawRectangle(DrawRectangle {
            corner: [x, 0.0, 0.0],
            width: 10.0,
            depth: 10.0,
            ..Default::default()
        }))
        .unwrap()
        .created[0];
    doc.execute(&Command::PushPull(PushPull {
        face: s,
        distance: 10.0,
    }))
    .unwrap()
    .created[0]
}

fn group(doc: &mut Document, ids: &[EntityId]) -> Result<EntityId, CommandError> {
    doc.execute(&Command::Group(MakeGroup {
        ids: ids.to_vec(),
        name: None,
    }))
    .map(|o| o.created[0])
}

fn invalid(r: Result<impl std::fmt::Debug, CommandError>) -> bool {
    matches!(r, Err(CommandError::Invalid(_) | CommandError::NotFound(_)))
}

/// Three cubes at x = 0, 20, 40; the first two in group `inner`, which
/// lies in group `outer` together with the third.
struct Setup {
    doc: Document,
    a: EntityId,
    b: EntityId,
    c: EntityId,
    inner: EntityId,
    outer: EntityId,
}

fn setup() -> Setup {
    let mut doc = Document::new();
    let (a, b, c) = (
        cube(&mut doc, 0.0),
        cube(&mut doc, 20.0),
        cube(&mut doc, 40.0),
    );
    let inner = group(&mut doc, &[a, b]).unwrap();
    let outer = group(&mut doc, &[inner, c]).unwrap();
    Setup {
        doc,
        a,
        b,
        c,
        inner,
        outer,
    }
}

#[test]
fn groups_nest_and_are_listed() {
    let Setup {
        mut doc,
        a,
        b,
        c,
        inner,
        outer,
    } = setup();
    let s = doc.scene();
    assert_eq!(s.group(inner).unwrap().children, vec![a, b]);
    assert_eq!(s.group(outer).unwrap().children, vec![inner, c]);
    assert_eq!(s.group(inner).unwrap().name, "Group 1");
    assert_eq!(s.parent(a), Some(inner));
    assert_eq!(s.parent(inner), Some(outer));
    assert_eq!(s.parent(outer), None);
    assert_eq!(s.bodies_in(&[outer]), vec![a, b, c]);
    assert!(s.contains(outer));

    let summary = s.summary();
    assert_eq!(summary["groups"][0]["id"], inner.0);
    assert_eq!(
        summary["groups"][0]["children"],
        serde_json::json!([a.0, b.0])
    );
    assert_eq!(summary["groups"][1]["name"], "Group 2");
    assert_eq!(summary["bodies"][0]["group"], inner.0);
    assert!(summary["bodies"][0].get("hidden").is_none());

    let json = serde_json::to_string(s).unwrap();
    assert_eq!(&serde_json::from_str::<Scene>(&json).unwrap(), s);

    assert!(doc.undo());
    assert!(doc.scene().group(outer).is_none());
    assert_eq!(doc.scene().parent(inner), None);
}

#[test]
fn group_rejects_bad_ids() {
    let Setup {
        mut doc, a, inner, ..
    } = setup();
    let sketch = doc
        .execute(&Command::DrawRectangle(DrawRectangle {
            corner: [0.0, 50.0, 0.0],
            width: 1.0,
            depth: 1.0,
            ..Default::default()
        }))
        .unwrap()
        .created[0];
    assert!(invalid(group(&mut doc, &[])));
    assert!(
        invalid(group(&mut doc, &[sketch])),
        "only Bodies and Groups"
    );
    assert!(invalid(group(&mut doc, &[EntityId(999)])));
    assert!(invalid(group(&mut doc, &[a, a])));
    assert!(invalid(group(&mut doc, &[a, inner])), "a lies inside inner");
    assert!(invalid(doc.execute(&Command::Group(MakeGroup {
        ids: vec![a],
        name: Some("  ".into()),
    }))));
}

#[test]
fn a_group_of_members_of_one_group_stays_inside_it() {
    let Setup {
        mut doc,
        a,
        b,
        inner,
        ..
    } = setup();
    let g = doc
        .execute(&Command::Group(MakeGroup {
            ids: vec![b],
            name: Some("Lid".into()),
        }))
        .unwrap()
        .created[0];
    let s = doc.scene();
    assert_eq!(s.group(g).unwrap().name, "Lid");
    assert_eq!(s.parent(g), Some(inner));
    assert_eq!(s.group(inner).unwrap().children, vec![a, g]);
}

#[test]
fn ungroup_hands_children_to_the_parent() {
    let Setup {
        mut doc,
        a,
        b,
        c,
        inner,
        outer,
    } = setup();
    doc.execute(&Command::Ungroup(Ungroup { id: inner }))
        .unwrap();
    let s = doc.scene();
    assert!(s.group(inner).is_none());
    assert_eq!(s.group(outer).unwrap().children, vec![a, b, c]);
    assert!(invalid(doc.execute(&Command::Ungroup(Ungroup { id: a }))));
}

#[test]
fn rename_bodies_and_groups() {
    let Setup {
        mut doc, a, inner, ..
    } = setup();
    for (id, name) in [(a, "Base"), (inner, "Parts")] {
        doc.execute(&Command::Rename(Rename {
            id,
            name: format!("  {name} "),
        }))
        .unwrap();
    }
    assert_eq!(doc.scene().body(a).unwrap().name, "Base");
    assert_eq!(doc.scene().group(inner).unwrap().name, "Parts");
    assert!(invalid(doc.execute(&Command::Rename(Rename {
        id: a,
        name: "".into(),
    }))));
}

#[test]
fn set_group_moves_entries_between_groups_without_cycles() {
    let Setup {
        mut doc,
        a,
        b,
        c,
        inner,
        outer,
    } = setup();
    let set = |doc: &mut Document, ids: Vec<EntityId>, group| {
        doc.execute(&Command::SetGroup(SetGroup { ids, group }))
    };
    set(&mut doc, vec![c], Some(inner)).unwrap();
    assert_eq!(doc.scene().group(inner).unwrap().children, vec![a, b, c]);
    set(&mut doc, vec![a], None).unwrap();
    assert_eq!(doc.scene().parent(a), None);
    assert!(invalid(set(&mut doc, vec![outer], Some(inner))), "cycle");
    assert!(invalid(set(&mut doc, vec![inner], Some(inner))), "itself");
    assert!(invalid(set(&mut doc, vec![b], Some(b))), "not a group");
}

#[test]
fn hidden_bodies_are_not_picked_or_exported_and_groups_hide_their_members() {
    let Setup {
        mut doc,
        a,
        c,
        inner,
        ..
    } = setup();
    let down_on = |x: f64| Ray {
        origin: DVec3::new(x, 5.0, 100.0),
        dir: DVec3::NEG_Z,
    };
    assert_eq!(doc.scene().pick(&down_on(5.0)).unwrap().body, Some(a));
    doc.execute(&Command::SetVisible(SetVisible {
        ids: vec![inner, c],
        visible: false,
    }))
    .unwrap();
    let s = doc.scene();
    assert!(!s.is_visible(a) && !s.is_visible(inner) && !s.is_visible(c));
    assert!(s.pick(&down_on(5.0)).is_none());
    assert!(s.pick(&down_on(45.0)).is_none());
    assert_eq!(s.summary()["bodies"][2]["hidden"], true);
    assert_eq!(s.summary()["groups"][0]["hidden"], true);

    doc.execute(&Command::SetVisible(SetVisible {
        ids: vec![inner],
        visible: true,
    }))
    .unwrap();
    assert!(doc.scene().is_visible(a));
    assert!(!doc.scene().is_visible(c));
}

#[test]
fn transforming_a_group_transforms_its_bodies() {
    let Setup {
        mut doc,
        a,
        c,
        inner,
        outer,
        ..
    } = setup();
    let min_x = |doc: &Document, id| doc.scene().body(id).unwrap().mesh.bounds().0.x;
    doc.execute(&Command::Move(Move {
        ids: vec![outer],
        offset: [1.0, 0.0, 0.0],
        copy: false,
    }))
    .unwrap();
    assert_eq!(min_x(&doc, a), 1.0);
    assert_eq!(min_x(&doc, c), 41.0);
    doc.execute(&Command::Rotate(Rotate {
        ids: vec![inner],
        center: [0.0; 3],
        axis: [0.0, 0.0, 1.0],
        angle: 180.0,
        copy: false,
    }))
    .unwrap();
    assert_eq!(min_x(&doc, a), -11.0);
    doc.execute(&Command::Scale(Scale {
        ids: vec![inner],
        center: [0.0; 3],
        factors: [2.0, 1.0, 1.0],
        copy: false,
    }))
    .unwrap();
    assert_eq!(min_x(&doc, a), -22.0);
    assert!(invalid(doc.execute(&Command::Move(Move {
        ids: vec![outer, a],
        offset: [1.0, 0.0, 0.0],
        copy: false,
    }))));
}

#[test]
fn copying_a_group_copies_its_tree() {
    let Setup {
        mut doc,
        inner,
        outer,
        ..
    } = setup();
    let out = doc
        .execute(&Command::Move(Move {
            ids: vec![outer],
            offset: [0.0, 50.0, 0.0],
            copy: true,
        }))
        .unwrap();
    let s = doc.scene();
    let copy = s.group(out.created[0]).unwrap();
    assert_eq!(copy.name, "Group 2 copy");
    assert_eq!(s.parent(copy.id), None);
    assert_eq!(s.bodies.len(), 6);
    let inner_copy = s.group(copy.children[0]).unwrap();
    assert_ne!(inner_copy.id, inner);
    assert_eq!(inner_copy.children.len(), 2);
    for id in s.bodies_in(&[copy.id]) {
        assert_eq!(s.body(id).unwrap().mesh.bounds().0.y, 50.0);
    }
}

#[test]
fn deleting_empties_and_removes_groups() {
    let Setup {
        mut doc,
        a,
        b,
        c,
        inner,
        outer,
    } = setup();
    doc.execute(&Command::Delete(Delete { id: inner })).unwrap();
    let s = doc.scene();
    assert!(s.body(a).is_none() && s.body(b).is_none());
    assert_eq!(s.group(outer).unwrap().children, vec![c]);

    // A Boolean consumes its tool Body; the Group left empty goes too.
    let mut doc = Document::new();
    let (x, y) = (cube(&mut doc, 0.0), cube(&mut doc, 5.0));
    let g = group(&mut doc, &[y]).unwrap();
    doc.execute(&Command::Boolean(Boolean {
        op: cadget_core::boolean::BooleanOp::Union,
        target: x,
        tool: y,
        also: vec![],
        keep_tool: false,
        colors: Default::default(),
    }))
    .unwrap();
    assert!(doc.scene().group(g).is_none());
}

#[test]
fn bounds_of_a_group_cover_its_bodies() {
    let Setup { doc, outer, .. } = setup();
    let (lo, hi) = cadget_core::measure::bounds(doc.scene(), &[outer]).unwrap();
    assert_eq!((lo.x, hi.x), (0.0, 50.0));
}
