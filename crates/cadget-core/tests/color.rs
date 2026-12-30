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
        colors: Default::default(),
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
        ..Default::default()
    });
    let id = doc.execute(&import).unwrap().created[0];
    paint(&mut doc, id, Some(RED));
    let parts = doc.execute(&Command::Separate(Separate { ids: vec![id] }));
    let parts = parts.unwrap().created;
    assert_eq!(parts.len(), 3);
    assert!(parts[1..].iter().all(|p| color(&doc, *p) == Some(RED)));
}

/// The Face of `id` that looks along `normal`.
fn face(doc: &Document, id: EntityId, normal: [f64; 3]) -> EntityId {
    let mesh = &doc.scene().body(id).unwrap().mesh;
    let n = cadget_core::DVec3::from_array(normal);
    let mut faces = mesh.faces.iter();
    let found = faces.find(|f| mesh.face_normal(f).dot(n) > 0.999);
    found.unwrap().id
}

const UP: [f64; 3] = [0.0, 0.0, 1.0];

/// How many Faces have each color of their own.
fn count(doc: &Document, id: EntityId, color: Option<Color>) -> usize {
    let mesh = &doc.scene().body(id).unwrap().mesh;
    mesh.faces.iter().filter(|f| f.color == color).count()
}

fn circle(doc: &mut Document, at: [f64; 3], radius: f64) -> EntityId {
    let draw = Command::DrawCircle(cadget_core::command::DrawCircle {
        center: at,
        radius,
        segments: Some(12),
        ..Default::default()
    });
    doc.execute(&draw).unwrap().created[0]
}

fn boolean(doc: &mut Document, op: BooleanOp, target: EntityId, tool: EntityId) {
    let (also, keep_tool) = (Vec::new(), false);
    let c = Boolean {
        op,
        target,
        tool,
        also,
        keep_tool,
        colors: Default::default(),
    };
    doc.execute(&Command::Boolean(c)).unwrap();
}

#[test]
fn a_pulled_or_pushed_circle_has_walls_of_its_color() {
    for distance in [3.0, -3.0] {
        let mut doc = Document::new();
        let id = cube(&mut doc, 0.0);
        let c = circle(&mut doc, [5.0, 5.0, 10.0], 2.0);
        paint(&mut doc, c, Some(RED));
        assert_eq!((count(&doc, id, Some(RED)), color(&doc, id)), (1, None));
        let pull = PushPull { face: c, distance };
        doc.execute(&Command::PushPull(pull)).unwrap();
        assert_eq!(count(&doc, id, Some(RED)), 13, "{distance}");
        assert_eq!(count(&doc, id, None), 6);
        assert_eq!(
            doc.scene().body(id).unwrap().colors(),
            [None, Some(RED)],
            "what is seen"
        );
    }
}

#[test]
fn what_is_drawn_on_a_colored_face_starts_in_its_color() {
    let mut doc = Document::new();
    let id = cube(&mut doc, 0.0);
    let top = face(&doc, id, UP);
    paint(&mut doc, top, Some(RED));
    circle(&mut doc, [5.0, 5.0, 10.0], 2.0);
    assert_eq!(count(&doc, id, Some(RED)), 2);
}

#[test]
fn a_whole_body_forgets_the_colors_of_its_faces() {
    let mut doc = Document::new();
    let id = cube(&mut doc, 0.0);
    let top = face(&doc, id, UP);
    paint(&mut doc, top, Some(RED));
    assert_eq!(paint(&mut doc, id, Some(BLUE)), [id]);
    assert_eq!(doc.scene().body(id).unwrap().colors(), [Some(BLUE)]);
    // The color of the Body is no color of its own.
    paint(&mut doc, top, Some(BLUE));
    assert_eq!(count(&doc, id, None), 6);
    // All Faces alike are the Body.
    let ids: Vec<EntityId> = {
        let mesh = &doc.scene().body(id).unwrap().mesh;
        mesh.faces.iter().map(|f| f.id).collect()
    };
    let color = Some(RED);
    doc.execute(&Command::SetColor(SetColor { ids, color }))
        .unwrap();
    let body = doc.scene().body(id).unwrap();
    assert!(body.color == Some(RED) && !body.mesh.has_face_colors());
}

#[test]
fn a_union_keeps_what_is_seen_and_flush_faces_stay_apart() {
    // Colors of target and tool, and what the Body has then.
    for (colors, seen) in [
        ([Some(RED), Some(BLUE)], vec![Some(BLUE), Some(RED)]),
        ([Some(RED), None], vec![None, Some(RED)]),
        ([None, Some(BLUE)], vec![None, Some(BLUE)]),
        ([Some(RED), Some(RED)], vec![Some(RED)]),
    ] {
        let mut doc = Document::new();
        let ids = [0.0, 10.0].map(|x| cube(&mut doc, x));
        for (id, c) in ids.iter().zip(colors) {
            paint(&mut doc, *id, c);
        }
        boolean(&mut doc, BooleanOp::Union, ids[0], ids[1]);
        let body = doc.scene().body(ids[0]).unwrap();
        assert_eq!(body.colors(), seen);
        let one_color = seen.len() == 1;
        assert_eq!(body.mesh.faces.len(), if one_color { 6 } else { 10 });
    }
}

#[test]
fn a_hole_has_the_color_of_the_target() {
    let mut doc = Document::new();
    let (a, b) = (cube(&mut doc, 0.0), cube(&mut doc, 5.0));
    paint(&mut doc, a, Some(RED));
    let side = face(&doc, b, [-1.0, 0.0, 0.0]);
    paint(&mut doc, side, Some(BLUE));
    boolean(&mut doc, BooleanOp::Subtract, a, b);
    assert_eq!(doc.scene().body(a).unwrap().colors(), [Some(RED)]);
}

#[test]
fn colors_survive_conversion_and_rounding() {
    use cadget_core::command::{ConvertBody, RoundEdges};
    let mut doc = Document::new();
    let id = cube(&mut doc, 0.0);
    circle(&mut doc, [5.0, 5.0, 10.0], 2.0);
    let top = face(&doc, id, UP);
    let faces: Vec<EntityId> = {
        let mesh = &doc.scene().body(id).unwrap().mesh;
        let up = |f: &&cadget_core::Face| mesh.face_normal(f).z > 0.9;
        mesh.faces.iter().filter(up).map(|f| f.id).collect()
    };
    let circle = *faces.iter().find(|f| **f != top).unwrap();
    paint(&mut doc, circle, Some(RED));
    for to in [cadget_core::BodyKind::Mesh, cadget_core::BodyKind::Editable] {
        doc.execute(&Command::ConvertBody(ConvertBody { id, to }))
            .unwrap();
        assert_eq!(doc.scene().body(id).unwrap().colors(), [None, Some(RED)]);
    }
    assert_eq!(count(&doc, id, Some(RED)), 1, "not merged with the top");
    // An Edge between two Faces of one color.
    let sides = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].map(|n| face(&doc, id, n));
    let set = SetColor {
        ids: sides.to_vec(),
        color: Some(BLUE),
    };
    doc.execute(&Command::SetColor(set)).unwrap();
    let round = RoundEdges {
        body: id,
        size: 1.0,
        points: vec![[10.0, 10.0, 5.0], [0.0, 0.0, 5.0]],
        ..Default::default()
    };
    doc.execute(&Command::RoundEdges(round)).unwrap();
    let blue = count(&doc, id, Some(BLUE));
    assert!(blue > 2 && count(&doc, id, None) > blue, "{blue}");
}

#[test]
fn a_boolean_can_give_all_of_it_one_color() {
    use cadget_core::boolean::BooleanColors;
    let ops = [BooleanOp::Union, BooleanOp::Subtract, BooleanOp::Intersect];
    for op in ops {
        for (colors, all) in [(BooleanColors::Target, RED), (BooleanColors::Tool, BLUE)] {
            let mut doc = Document::new();
            let (a, b) = (cube(&mut doc, 0.0), cube(&mut doc, 5.0));
            let face = doc.scene().body(a).unwrap().mesh.faces[0].id;
            paint(&mut doc, a, Some(RED));
            paint(&mut doc, b, Some(BLUE));
            paint(&mut doc, face, Some(BLUE));
            let c = Boolean {
                op,
                target: a,
                tool: b,
                also: Vec::new(),
                keep_tool: false,
                colors,
            };
            doc.execute(&Command::Boolean(c)).unwrap();
            let body = doc.scene().body(a).unwrap();
            assert_eq!(body.color, Some(all), "{op:?}");
            assert!(!body.mesh.has_face_colors(), "{op:?}");
            // Nothing keeps flush Faces apart.
            assert_eq!(body.mesh.faces.len(), 6, "{op:?}");
        }
    }
}

#[test]
fn a_body_that_ends_up_in_one_color_has_it_as_its_own() {
    // The smaller Body is inside the other: only the colors of one are left.
    for (scale, seen) in [(0.5, RED), (2.0, BLUE)] {
        let mut doc = Document::new();
        let (a, b) = (cube(&mut doc, 0.0), cube(&mut doc, 0.0));
        let resize = Command::Scale(cadget_core::command::Scale {
            ids: vec![b],
            center: [5.0; 3],
            factors: [scale; 3],
            copy: false,
        });
        doc.execute(&resize).unwrap();
        paint(&mut doc, a, Some(RED));
        paint(&mut doc, b, Some(BLUE));
        boolean(&mut doc, BooleanOp::Union, a, b);
        let body = doc.scene().body(a).unwrap();
        assert_eq!(body.color, Some(seen));
        assert!(!body.mesh.has_face_colors());
    }
}

#[test]
fn a_rounded_corner_goes_by_the_edges_that_meet_there() {
    use cadget_core::command::RoundEdges;
    let rounded = |points: Vec<[f64; 3]>| {
        let mut doc = Document::new();
        let id = cube(&mut doc, 0.0);
        let at_corner = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], UP].map(|n| face(&doc, id, n));
        let set = SetColor {
            ids: at_corner.to_vec(),
            color: Some(RED),
        };
        doc.execute(&Command::SetColor(set)).unwrap();
        let round = RoundEdges {
            body: id,
            size: 1.0,
            points,
            ..Default::default()
        };
        doc.execute(&Command::RoundEdges(round)).unwrap();
        count(&doc, id, Some(RED))
    };
    let corner = vec![[10.0, 10.0, 5.0], [10.0, 5.0, 10.0], [5.0, 10.0, 10.0]];
    let mut and_another = corner.clone();
    and_another.push([0.0, 0.0, 5.0]);
    assert_eq!(rounded(corner), rounded(and_another));
}

#[test]
fn an_imported_mesh_brings_its_colors() {
    let mut from = Document::new();
    let id = cube(&mut from, 0.0);
    let mesh = &from.scene().body(id).unwrap().mesh;
    let triangles: Vec<[u32; 3]> = mesh.triangles().iter().map(|t| t.v).collect();
    let up = |t: &[u32; 3]| t.iter().all(|i| mesh.vertices[*i as usize].z == 10.0);
    let mut import = ImportMesh {
        vertices: mesh.vertices.iter().map(|v| v.to_array()).collect(),
        colors: triangles.iter().map(|t| up(t).then_some(BLUE)).collect(),
        triangles,
        color: Some(RED),
        ..Default::default()
    };
    let mut doc = Document::new();
    let id = doc
        .execute(&Command::ImportMesh(import.clone()))
        .unwrap()
        .created[0];
    let body = doc.scene().body(id).unwrap();
    assert_eq!((body.color, body.mesh.faces.len()), (Some(RED), 6));
    assert_eq!(count(&doc, id, Some(BLUE)), 1);
    import.colors.pop();
    let e = doc.execute(&Command::ImportMesh(import)).unwrap_err();
    assert!(e.to_string().contains("one entry for each triangle"));
}
