//! Colors of Bodies.

use cadget_core::boolean::BooleanOp;
use cadget_core::command::{
    Boolean, Cut, DrawRectangle, ImportMesh, MakeGroup, Move, PushPull, Separate, SetColor,
};
use cadget_core::{Color, Command, CommandError, Document, EntityId};

const RED: Color = Color([217, 43, 43]);
const BLUE: Color = Color([43, 111, 217]);

/// A 10 × 10 × 10 box with its corner at (x, 0, 0).
fn cube(doc: &mut Document, x: f64) -> EntityId {
    let draw = Command::DrawRectangle(DrawRectangle {
        corner: [x, 0.0, 0.0],
        width: 10.0,
        depth: 10.0,
        ..Default::default()
    });
    let face = doc.execute(&draw).unwrap().created[0];
    let pull = PushPull {
        face,
        distance: 10.0,
    };
    doc.execute(&Command::PushPull(pull)).unwrap().created[0]
}

fn paint(doc: &mut Document, id: EntityId, color: Option<Color>) -> Vec<EntityId> {
    let ids = vec![id];
    let set = Command::SetColor(SetColor { ids, color });
    doc.execute(&set).unwrap().modified
}

fn color(doc: &Document, id: EntityId) -> Option<Color> {
    doc.scene().body(id).unwrap().color
}

#[test]
fn a_group_passes_its_color_on_and_undo_takes_it_back() {
    let mut doc = Document::new();
    let ids = [0.0, 20.0, 40.0].map(|x| cube(&mut doc, x));
    let group = |doc: &mut Document, ids| {
        let name = None;
        let made = doc.execute(&Command::Group(MakeGroup { ids, name }));
        made.unwrap().created[0]
    };
    let inner = group(&mut doc, vec![ids[1]]);
    let outer = group(&mut doc, vec![ids[0], inner]);
    paint(&mut doc, ids[0], Some(BLUE));
    assert_eq!(paint(&mut doc, outer, Some(RED)), ids[..2]);
    assert_eq!(ids.map(|i| color(&doc, i)), [Some(RED), Some(RED), None]);
    assert_eq!(doc.scene().summary()["bodies"][0]["color"], "#D92B2B");
    doc.undo();
    assert_eq!(ids.map(|i| color(&doc, i)), [Some(BLUE), None, None]);
    paint(&mut doc, ids[0], None);
    assert_eq!(color(&doc, ids[0]), None);
}

#[test]
fn only_bodies_and_groups_take_a_color() {
    let mut doc = Document::new();
    cube(&mut doc, 0.0);
    for ids in [vec![], vec![EntityId(999)]] {
        let set = Command::SetColor(SetColor { ids, color: None });
        let refused = doc.execute(&set);
        assert!(matches!(
            refused,
            Err(CommandError::Invalid(_) | CommandError::NotFound(_))
        ));
    }
    let bad = serde_json::json!({ "ids": [1], "color": "red" });
    assert!(Command::from_call("set_color", bad).is_err());
}

#[test]
fn what_is_made_of_a_body_keeps_its_color() {
    let mut doc = Document::new();
    let (a, b) = (cube(&mut doc, 0.0), cube(&mut doc, 5.0));
    paint(&mut doc, a, Some(RED));
    paint(&mut doc, b, Some(BLUE));
    let copy = Command::Move(Move {
        ids: vec![b],
        offset: [0.0, 50.0, 0.0],
        copy: true,
    });
    let copy = doc.execute(&copy).unwrap().created[0];
    assert_eq!(color(&doc, copy), Some(BLUE));
    let cut = Command::Cut(Cut {
        ids: vec![copy],
        point: [0.0, 0.0, 5.0],
        ..Default::default()
    });
    let part = doc.execute(&cut).unwrap().created[0];
    assert_eq!(color(&doc, part), Some(BLUE));
    let subtract = Command::Boolean(Boolean {
        op: BooleanOp::Subtract,
        target: a,
        tool: b,
        also: Vec::new(),
        keep_tool: false,
    });
    doc.execute(&subtract).unwrap();
    assert_eq!(color(&doc, a), Some(RED));
}

#[test]
fn separated_parts_keep_the_color() {
    let mut doc = Document::new();
    let ids = [0.0, 20.0].map(|x| cube(&mut doc, x));
    let mut both = (Vec::new(), Vec::new());
    for id in ids {
        let mesh = &doc.scene().body(id).unwrap().mesh;
        let first = both.0.len() as u32;
        both.0.extend(mesh.vertices.iter().map(|v| v.to_array()));
        both.1
            .extend(mesh.triangles().iter().map(|t| t.v.map(|i| i + first)));
    }
    let import = Command::ImportMesh(ImportMesh {
        name: None,
        vertices: both.0,
        triangles: both.1,
        keep_position: true,
        kind: Default::default(),
        separate: false,
    });
    let id = doc.execute(&import).unwrap().created[0];
    paint(&mut doc, id, Some(RED));
    let parts = doc.execute(&Command::Separate(Separate { ids: vec![id] }));
    let parts = parts.unwrap().created;
    assert_eq!(parts.len(), 3);
    assert!(parts[1..].iter().all(|p| color(&doc, *p) == Some(RED)));
}
