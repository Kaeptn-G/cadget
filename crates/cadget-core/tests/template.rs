//! Templates: outlines that come with Cadget, and saved parts of a scene.

use std::sync::Arc;

use cadget_core::command::{
    AddGuide, DrawCircle, DrawLine, DrawOutline, DrawRectangle, MakeGroup, Move, PlaceTemplate,
    PushPull, Rotate, SetVisible,
};
use cadget_core::outline::Outline;
use cadget_core::{Command, CommandError, DVec3, Document, EntityId, Outcome, Scene, template_of};

fn run(doc: &mut Document, c: Command) -> Outcome {
    let name = c.name();
    doc.execute(&c).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn pull(doc: &mut Document, face: EntityId, distance: f64) -> Outcome {
    run(doc, Command::PushPull(PushPull { face, distance }))
}

/// A box around x = y = 0, from the ground up.
fn boxed(doc: &mut Document, [x, y, z]: [f64; 3]) -> EntityId {
    let c = DrawRectangle {
        corner: [-x / 2.0, -y / 2.0, 0.0],
        width: x,
        depth: y,
        ..Default::default()
    };
    let face = run(doc, Command::DrawRectangle(c)).created[0];
    pull(doc, face, z).created[0]
}

fn outline(outline: Outline, center: DVec3, normal: DVec3) -> Command {
    Command::DrawOutline(DrawOutline {
        outline,
        center: center.to_array(),
        normal: Some(normal.to_array()),
        x_axis: None,
    })
}

fn volume(doc: &Document, body: EntityId) -> f64 {
    let mesh = &doc.scene().body(body).unwrap().mesh;
    mesh.check_manifold().unwrap();
    mesh.volume()
}

fn area(o: Outline) -> f64 {
    let p = o.points().unwrap();
    cadget_core::triangulate::signed_area2(&p) / 2.0
}

/// The Face of `body` that looks most into the direction `n`, and its middle.
fn face_towards(doc: &Document, body: EntityId, n: DVec3) -> (DVec3, DVec3) {
    let mesh = &doc.scene().body(body).unwrap().mesh;
    let along = |f: &cadget_core::Face| mesh.face_normal(f).dot(n);
    let faces = mesh.faces.iter();
    let f = faces
        .max_by(|a, b| along(a).total_cmp(&along(b)))
        .expect("faces");
    let points = mesh.face_points(f);
    let middle = points.iter().sum::<DVec3>() / points.len() as f64;
    (middle, mesh.face_normal(f))
}

#[test]
fn an_outline_on_the_ground_is_a_sketch_face() {
    for o in Outline::ALL {
        let mut doc = Document::new();
        let face = run(&mut doc, outline(o, DVec3::ZERO, DVec3::Z)).created[0];
        assert_eq!(doc.scene().sketch.len(), 1);
        let body = pull(&mut doc, face, 5.0).created[0];
        let (is, should) = (volume(&doc, body), area(o) * 5.0);
        assert!((is - should).abs() < 1e-6 * should, "{o:?}: {is} {should}");
    }
}

#[test]
fn an_outline_on_a_face_makes_a_pocket_or_a_peg_also_on_slanted_faces() {
    for o in Outline::ALL {
        for (axis, angle) in [([1.0, 0.0, 0.0], 0.0), ([0.3, 1.0, 0.2], 37.0)] {
            for distance in [-3.0, 3.0] {
                let mut doc = Document::new();
                let body = boxed(&mut doc, [80.0, 80.0, 10.0]);
                if angle != 0.0 {
                    let turn = Rotate {
                        ids: vec![body],
                        center: [5.0, 0.0, 0.0],
                        axis,
                        angle,
                        copy: false,
                    };
                    run(&mut doc, Command::Rotate(turn));
                }
                let full = volume(&doc, body);
                let (middle, n) = face_towards(&doc, body, DVec3::Z);
                let made = run(&mut doc, outline(o, middle, n));
                assert_eq!(made.modified, [body], "{o:?} at {angle}°");
                assert_eq!(made.created.len(), 1, "{o:?} at {angle}°");
                assert!(doc.scene().sketch.is_empty() && doc.scene().edges.is_empty());
                pull(&mut doc, made.created[0], distance);
                let (is, should) = (volume(&doc, body), full + area(o) * distance);
                assert!((is - should).abs() < 1e-4, "{o:?}: {is} {should}");
            }
        }
    }
}

#[test]
fn an_outline_across_the_edge_of_a_face_splits_it_like_a_circle() {
    for o in Outline::ALL {
        for (normal, corner) in [(DVec3::Z, [20.0, 3.0, 10.0]), (DVec3::X, [20.0, 3.0, 0.0])] {
            let mut doc = Document::new();
            let body = boxed(&mut doc, [40.0, 40.0, 10.0]);
            let made = run(&mut doc, outline(o, DVec3::from_array(corner), normal));
            assert!(made.modified.contains(&body), "{o:?}");
            let scene = doc.scene();
            assert!(!scene.edges.is_empty(), "the part outside: {o:?}");
            let mesh = &scene.body(body).unwrap().mesh;
            mesh.check_manifold().unwrap();
            assert!(mesh.faces.len() > 6, "{o:?}");
            let inner = *(made.created.iter())
                .find(|id| mesh.face_index(**id).is_some())
                .unwrap();
            pull(&mut doc, inner, 2.0);
            assert!(volume(&doc, body) > 16000.0);
        }
    }
}

#[test]
fn the_tip_of_a_teardrop_points_up_on_walls() {
    for n in [DVec3::X, DVec3::NEG_Y, DVec3::new(1.0, 2.0, 0.0)] {
        let mut doc = Document::new();
        run(&mut doc, outline(Outline::ALL[3], DVec3::ZERO, n));
        let points = &doc.scene().sketch[0].outline;
        let top = points.iter().map(|p| p.z).fold(f64::MIN, f64::max);
        assert!((top - 2.5 * 2f64.sqrt()).abs() < 1e-9);
    }
}

#[test]
fn impossible_sizes_change_nothing() {
    let mut doc = Document::new();
    let slot = Outline::Slot {
        width: 5.0,
        length: 1.0,
    };
    let e = (doc.execute(&outline(slot, DVec3::ZERO, DVec3::Z))).unwrap_err();
    assert!(matches!(e, CommandError::Invalid(m) if m.contains("at least the width")));
    assert!(!doc.can_undo());
}

fn place(doc: &mut Document, content: &Scene, point: [f64; 3], normal: DVec3) -> Outcome {
    let c = PlaceTemplate {
        name: "part".into(),
        point,
        normal: Some(normal.to_array()),
        x_axis: None,
        content: Some(Arc::new(content.clone())),
    };
    run(doc, Command::PlaceTemplate(c))
}

#[test]
fn a_group_keeps_its_tree_and_names_and_gets_new_ids() {
    let mut doc = Document::new();
    let a = boxed(&mut doc, [10.0, 10.0, 4.0]);
    let b = boxed(&mut doc, [6.0, 6.0, 9.0]);
    let other = boxed(&mut doc, [1.0, 1.0, 1.0]);
    let group = |ids, name: &str| {
        let name = Some(name.into());
        Command::Group(MakeGroup { ids, name })
    };
    let inner = run(&mut doc, group(vec![b], "inner")).created[0];
    let outer = run(&mut doc, group(vec![a, inner], "clip")).created[0];
    let up = Move {
        ids: vec![outer],
        offset: [70.0, 3.0, 12.0],
        copy: false,
    };
    run(&mut doc, Command::Move(up));
    let hide = SetVisible {
        ids: vec![outer],
        visible: false,
    };
    run(&mut doc, Command::SetVisible(hide));
    let content = template_of(doc.scene(), &[outer]).unwrap();
    assert!(content.body(other).is_none() && content.bodies.len() == 2);

    let made = place(&mut doc, &content, [0.0, 0.0, 1.0], DVec3::Z);
    let scene = doc.scene();
    assert_eq!(made.created.len(), 1);
    let clip = scene.group(made.created[0]).unwrap();
    assert!(clip.name == "clip" && clip.id != outer && scene.is_visible(clip.id));
    assert_eq!(scene.bodies_in(&[clip.id]).len(), 2);
    let (lo, hi) = cadget_core::measure::bounds(scene, &[clip.id]).unwrap();
    assert_eq!(lo, DVec3::new(-5.0, -5.0, 1.0));
    assert_eq!(hi, DVec3::new(5.0, 5.0, 10.0));
    // One undo step.
    assert!(doc.undo());
    assert_eq!(doc.scene().groups.len(), 2);
}

#[test]
fn a_body_stands_on_a_wall_with_its_underside() {
    let mut doc = Document::new();
    let body = boxed(&mut doc, [4.0, 6.0, 20.0]);
    let content = template_of(doc.scene(), &[body]).unwrap();
    let mut doc = Document::new();
    let id = place(&mut doc, &content, [30.0, 0.0, 8.0], DVec3::X).created[0];
    let (lo, hi) = cadget_core::measure::bounds(doc.scene(), &[id]).unwrap();
    assert!(lo.abs_diff_eq(DVec3::new(30.0, -2.0, 5.0), 1e-9));
    assert!(hi.abs_diff_eq(DVec3::new(50.0, 2.0, 11.0), 1e-9));
    assert!((volume(&doc, id) - 480.0).abs() < 1e-9);
}

/// A plate with a hole, drawn on a wall, that lies flat elsewhere.
fn ring_on_a_wall() -> Scene {
    let mut doc = Document::new();
    let normal = Some([0.0, 1.0, 0.0]);
    let square = DrawRectangle {
        corner: [5.0, 7.0, 5.0],
        width: 10.0,
        depth: 10.0,
        normal,
        x_axis: None,
    };
    run(&mut doc, Command::DrawRectangle(square));
    let points = [[2.0, 7.0, 8.0], [-2.0, 7.0, 8.0], [-2.0, 7.0, 12.0]];
    let mut points = points.to_vec();
    points.push(points[0]);
    run(&mut doc, Command::DrawLine(DrawLine { points }));
    let ring = doc.scene().sketch.iter().find(|s| !s.holes.is_empty());
    let id = ring.expect("a face with a hole").id;
    template_of(doc.scene(), &[id]).unwrap()
}

#[test]
fn a_flat_drawing_lies_down_and_divides_the_face_below() {
    let content = ring_on_a_wall();
    assert!(content.sketch[0].normal.abs_diff_eq(DVec3::Z, 1e-12));
    let points = || content.sketch[0].loops().flatten();
    assert!(points().all(|p| p.z.abs() < 1e-9 && p.abs().max_element() < 5.0 + 1e-9));
    // Again, as from its file: nothing changes.
    let ids = [content.sketch[0].id];
    assert_eq!(template_of(&content, &ids).unwrap(), content);

    let mut doc = Document::new();
    let made = place(&mut doc, &content, [0.0; 3], DVec3::Z);
    assert_eq!(doc.scene().sketch[0].holes.len(), 1);
    let ring = pull(&mut doc, made.created[0], 2.0).created[0];
    assert!((volume(&doc, ring) - 184.0).abs() < 1e-9);

    for at in [[0.0, 0.0, 10.0], [20.0, 0.0, 10.0]] {
        let mut doc = Document::new();
        let body = boxed(&mut doc, [40.0, 40.0, 10.0]);
        let made = place(&mut doc, &content, at, DVec3::Z);
        assert!(made.modified == [body] && doc.scene().sketch.is_empty());
        volume(&doc, body); // manifold
        if at[0] == 0.0 {
            // The ring, and what is in its hole.
            assert_eq!(made.created.len(), 2);
            pull(&mut doc, made.created[0], 1.0);
            assert!((volume(&doc, body) - 16092.0).abs() < 1e-6);
        }
    }
}

#[test]
fn drawings_seen_from_behind_turn_their_front_up() {
    let mut doc = Document::new();
    let c = DrawCircle {
        center: [3.0, 0.0, 9.0],
        radius: 4.0,
        normal: Some([0.0, 0.0, -1.0]),
        segments: None,
    };
    let id = run(&mut doc, Command::DrawCircle(c)).created[0];
    let content = template_of(doc.scene(), &[id]).unwrap();
    let mut doc = Document::new();
    let body = boxed(&mut doc, [20.0, 20.0, 5.0]);
    let made = place(&mut doc, &content, [0.0, 0.0, 5.0], DVec3::Z);
    assert_eq!(made.modified, [body]);
    pull(&mut doc, made.created[0], -5.0);
    assert!(volume(&doc, body) < 1760.0);
}

#[test]
fn nothing_with_a_size_and_broken_content_are_refused() {
    let mut doc = Document::new();
    let guide = AddGuide {
        point: [1.0; 3],
        direction: None,
    };
    let guide = run(&mut doc, Command::AddGuide(guide)).created[0];
    assert!(template_of(doc.scene(), &[guide]).is_none());
    assert!(template_of(doc.scene(), &[]).is_none());

    let bad: Scene = serde_json::from_value(serde_json::json!({
        "next_id": 1,
        "sketch": [{ "id": 9, "outline": [], "normal": [0.0, 0.0, 1.0] }],
        "bodies": [],
    }))
    .unwrap();
    for (content, why) in [
        (None, "is not there"),
        (Some(bad), "is broken"),
        (Some(Scene::default()), "is empty"),
    ] {
        let c = PlaceTemplate {
            name: "x".into(),
            content: content.map(Arc::new),
            ..Default::default()
        };
        let e = doc.execute(&Command::PlaceTemplate(c)).unwrap_err();
        assert!(e.to_string().contains(why), "{e}");
    }
}
