//! Cutting Bodies along a plane, and what a section view needs from it.

use cadget_core::boolean::BooleanOp;
use cadget_core::command::{
    Boolean, Cut, DrawRectangle, DrawSphere, ImportKind, ImportMesh, MakeGroup, Pins, PushPull,
    Rotate, SetVisible,
};
use cadget_core::inference::{Constraint, InferenceKind, Query, infer};
use cadget_core::pins::CutMaterial;
use cadget_core::section::{Section, SectionView};
use cadget_core::select::{RectMode, select_in_rect};
use cadget_core::{BodyKind, Command, DVec3, Document, EntityId, FaceMesh, Ray};
use glam::DVec2;
use proptest::prelude::*;

fn add_box(doc: &mut Document, lo: [f64; 3], size: [f64; 3]) -> EntityId {
    let face = doc
        .execute(&Command::DrawRectangle(DrawRectangle {
            corner: lo,
            width: size[0],
            depth: size[1],
            ..Default::default()
        }))
        .unwrap()
        .created[0];
    let pull = PushPull {
        face,
        distance: size[2],
    };
    doc.execute(&Command::PushPull(pull)).unwrap().created[0]
}

fn sphere(doc: &mut Document, center: [f64; 3], radius: f64) -> EntityId {
    let c = DrawSphere {
        center,
        radius,
        segments: Some(24),
    };
    doc.execute(&Command::DrawSphere(c)).unwrap().created[0]
}

fn subtract(doc: &mut Document, target: EntityId, tool: EntityId) {
    doc.execute(&Command::Boolean(Boolean {
        op: BooleanOp::Subtract,
        target,
        tool,
        also: vec![],
        keep_tool: false,
        colors: Default::default(),
    }))
    .unwrap();
}

fn cut_at(point: [f64; 3], normal: [f64; 3]) -> Command {
    Command::Cut(Cut {
        ids: vec![],
        point,
        normal: Some(normal),
        pins: None,
    })
}

fn mesh(doc: &Document, id: EntityId) -> &FaceMesh {
    &doc.scene().body(id).unwrap().mesh
}

/// Closed, and no two Faces back to back along an Edge.
fn assert_solid(m: &FaceMesh, what: &str) {
    assert!(
        m.check_manifold().is_ok(),
        "{what}: {:?}",
        m.check_manifold()
    );
    let mut by_edge = std::collections::HashMap::<(u32, u32), Vec<usize>>::new();
    for (fi, f) in m.faces.iter().enumerate() {
        for l in f.loops() {
            for i in 0..l.len() {
                let (a, b) = (l[i], l[(i + 1) % l.len()]);
                by_edge.entry((a.min(b), a.max(b))).or_default().push(fi);
            }
        }
    }
    for fs in by_edge.values() {
        let n = |i: usize| m.face_normal(&m.faces[fs[i]]);
        // A plane nearly parallel to a Face rightly leaves a sharp wedge; no angle at all is wrong.
        let thin = n(0).dot(n(1)) < 0.0 && n(0).cross(n(1)).length() < 1e-4;
        assert!(!thin, "{what}: Faces back to back");
    }
}

/// Every id in the scene is used once.
fn assert_ids_unique(doc: &Document) {
    let mut seen = std::collections::HashSet::new();
    for b in &doc.scene().bodies {
        assert!(seen.insert(b.id));
        for f in &b.mesh.faces {
            assert!(seen.insert(f.id), "Face id {:?} used twice", f.id);
        }
    }
}

#[test]
fn a_box_becomes_two_closed_boxes() {
    let mut doc = Document::new();
    let b = add_box(&mut doc, [0.0; 3], [10.0, 20.0, 30.0]);
    let bottom_and_top: Vec<EntityId> = mesh(&doc, b).faces[..2].iter().map(|f| f.id).collect();
    let before = doc.scene().clone();
    let out = doc
        .execute(&cut_at([0.0, 0.0, 12.0], [0.0, 0.0, 1.0]))
        .unwrap();
    assert_eq!((out.modified.as_slice(), out.created.len()), (&[b][..], 1));
    let (low, high) = (mesh(&doc, b), mesh(&doc, out.created[0]));
    for (m, volume) in [(low, 2400.0), (high, 3600.0)] {
        assert_solid(m, "half");
        assert!((m.volume() - volume).abs() < 1e-9);
        assert_eq!((m.faces.len(), m.vertices.len()), (6, 8), "no stray points");
    }
    assert!(low.face_index(bottom_and_top[0]).is_some());
    assert!(
        high.face_index(bottom_and_top[1]).is_some(),
        "whole Faces keep their ids"
    );
    assert_ids_unique(&doc);
    assert!(doc.undo());
    assert_eq!(doc.scene(), &before, "one undo step");
}

#[test]
fn a_plane_on_or_beside_a_body_cuts_nothing() {
    let mut doc = Document::new();
    add_box(&mut doc, [0.0; 3], [10.0, 10.0, 10.0]);
    for z in [0.0, 10.0, 10.0 - 1e-9, 25.0] {
        assert!(
            doc.execute(&cut_at([0.0, 0.0, z], [0.0, 0.0, 1.0]))
                .is_err(),
            "z {z}"
        );
    }
    assert_eq!(doc.scene().bodies.len(), 1);
}

#[test]
fn bad_planes_and_ids_are_refused() {
    let mut doc = Document::new();
    let b = add_box(&mut doc, [0.0; 3], [10.0, 10.0, 10.0]);
    assert!(doc.execute(&cut_at([0.0, 0.0, 5.0], [0.0; 3])).is_err());
    assert!(
        doc.execute(&cut_at([0.0, 0.0, f64::NAN], [0.0, 0.0, 1.0]))
            .is_err()
    );
    let missing = Cut {
        ids: vec![b, EntityId(999)],
        point: [0.0, 0.0, 5.0],
        normal: None,
        pins: None,
    };
    assert!(doc.execute(&Command::Cut(missing)).is_err());
    assert_eq!(doc.scene().bodies.len(), 1);
}

#[test]
fn a_cavity_gives_a_cut_face_with_a_hole() {
    let mut doc = Document::new();
    let b = add_box(&mut doc, [0.0; 3], [20.0, 20.0, 20.0]);
    let tool = sphere(&mut doc, [10.0; 3], 6.0);
    let ball = mesh(&doc, tool).volume();
    subtract(&mut doc, b, tool);
    let out = doc
        .execute(&cut_at([0.0, 0.0, 10.7], [0.0, 0.0, 1.0]))
        .unwrap();
    let mut volume = 0.0;
    for id in [b, out.created[0]] {
        let m = mesh(&doc, id);
        assert_solid(m, "half");
        volume += m.volume();
        let caps: Vec<_> = m.faces.iter().filter(|f| !f.holes.is_empty()).collect();
        assert_eq!(caps.len(), 1);
        assert_eq!(caps[0].holes.len(), 1);
    }
    assert!((volume - (8000.0 - ball)).abs() < 1e-6);
}

#[test]
fn a_plane_along_the_floor_of_a_pocket_leaves_no_thin_walls() {
    // The floor (z = 6) lies on the plane: exactly, and only within rounding once turned.
    for angle in [0.0, 17.0, 45.0, 73.3] {
        for off in [0.0, 1e-9, -1e-7] {
            let mut doc = Document::new();
            let b = add_box(&mut doc, [0.0; 3], [20.0, 20.0, 10.0]);
            let tool = add_box(&mut doc, [5.0, 5.0, 6.0], [10.0, 10.0, 9.0]);
            subtract(&mut doc, b, tool);
            let axis = DVec3::new(1.0, 2.0, 0.5).normalize();
            let turn = Rotate {
                ids: vec![b],
                center: [0.0; 3],
                axis: axis.to_array(),
                angle,
                copy: false,
            };
            if angle != 0.0 {
                doc.execute(&Command::Rotate(turn)).unwrap();
            }
            let q = glam::DQuat::from_axis_angle(axis, f64::to_radians(angle));
            let plane = cut_at(
                (q * DVec3::new(0.0, 0.0, 6.0 + off)).to_array(),
                (q * DVec3::Z).to_array(),
            );
            let out = doc.execute(&plane).unwrap();
            let (low, high) = (mesh(&doc, b), mesh(&doc, out.created[0]));
            let what = format!("{angle}° {off}");
            assert_solid(low, &what);
            assert_solid(high, &what);
            assert!((low.volume() - 2400.0).abs() < 1e-3, "{what}");
            assert!((high.volume() - 1200.0).abs() < 1e-3, "{what}");
            assert_ids_unique(&doc);
        }
    }
}

#[test]
fn only_what_is_asked_for_is_cut_and_parts_stay_in_their_group() {
    let mut doc = Document::new();
    let a = add_box(&mut doc, [0.0; 3], [10.0; 3]);
    let b = add_box(&mut doc, [20.0, 0.0, 0.0], [10.0; 3]);
    let c = add_box(&mut doc, [40.0, 0.0, 0.0], [10.0; 3]);
    let group = MakeGroup {
        ids: vec![a, b],
        name: None,
    };
    let g = doc.execute(&Command::Group(group)).unwrap().created[0];
    let half = |ids| {
        Command::Cut(Cut {
            ids,
            point: [0.0, 0.0, 5.0],
            normal: None,
            pins: None,
        })
    };
    let out = doc.execute(&half(vec![g])).unwrap();
    assert_eq!(out.modified, vec![a, b]);
    let children = &doc.scene().group(g).unwrap().children;
    assert_eq!(children, &[a, out.created[0], b, out.created[1]]);
    assert!((mesh(&doc, c).volume() - 1000.0).abs() < 1e-9);
    // Without ids: every visible Body the plane crosses.
    doc.undo();
    let hide = SetVisible {
        ids: vec![g],
        visible: false,
    };
    doc.execute(&Command::SetVisible(hide)).unwrap();
    assert_eq!(doc.execute(&half(vec![])).unwrap().modified, vec![c]);
}

/// The box 0..10 without its top, as an open Mesh Body.
fn open_box(doc: &mut Document) -> EntityId {
    let corner = |i: u32| [1, 2, 4].map(|bit| if i & bit != 0 { 10.0 } else { 0.0 });
    let quads = [
        [0, 2, 3, 1],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ];
    let import = ImportMesh {
        vertices: (0..8).map(corner).collect(),
        triangles: quads
            .iter()
            .flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]])
            .collect(),
        name: None,
        keep_position: true,
        kind: ImportKind::Mesh,
        separate: false,
        ..Default::default()
    };
    doc.execute(&Command::ImportMesh(import)).unwrap().created[0]
}

#[test]
fn an_open_body_is_cut_but_not_closed() {
    let mut doc = Document::new();
    let b = open_box(&mut doc);
    assert!(
        Section::new(DVec3::Z * 5.0, DVec3::Z)
            .unwrap()
            .faces(doc.scene().body(b).unwrap())
            .is_empty()
    );
    let out = doc
        .execute(&cut_at([0.0, 0.0, 5.0], [0.0, 0.0, 1.0]))
        .unwrap();
    let area = |m: &FaceMesh| -> f64 {
        m.triangles()
            .iter()
            .map(|t| {
                let [p, q, r] = t.v.map(|i| m.vertices[i as usize]);
                (q - p).cross(r - p).length() / 2.0
            })
            .sum()
    };
    let (low, high) = (mesh(&doc, b), mesh(&doc, out.created[0]));
    assert!((area(low) - 300.0).abs() < 1e-9, "floor and lower walls");
    assert!((area(high) - 200.0).abs() < 1e-9, "upper walls only");
}

#[test]
fn a_closed_mesh_body_gives_closed_mesh_bodies() {
    let mut doc = Document::new();
    let b = sphere(&mut doc, [0.0, 0.0, 10.0], 10.0);
    let to = cadget_core::command::ConvertBody {
        id: b,
        to: BodyKind::Mesh,
    };
    doc.execute(&Command::ConvertBody(to)).unwrap();
    let before = mesh(&doc, b).volume();
    let out = doc
        .execute(&cut_at([0.0, 0.0, 9.0], [0.2, 0.1, 1.0]))
        .unwrap();
    let mut volume = 0.0;
    for id in [b, out.created[0]] {
        assert_eq!(doc.scene().body(id).unwrap().kind, BodyKind::Mesh);
        assert_solid(mesh(&doc, id), "half");
        assert!(mesh(&doc, id).faces.iter().all(|f| f.outer.len() == 3));
        volume += mesh(&doc, id).volume();
    }
    assert!((volume - before).abs() < 1e-6);
    assert_ids_unique(&doc);
}

#[test]
fn section_faces_fill_the_cut_material() {
    let mut doc = Document::new();
    let b = add_box(&mut doc, [0.0; 3], [20.0, 20.0, 20.0]);
    let tool = add_box(&mut doc, [5.0; 3], [10.0; 3]);
    subtract(&mut doc, b, tool);
    let s = Section::new(DVec3::Z * 10.0, DVec3::Z).unwrap();
    let faces = s.faces(doc.scene().body(b).unwrap());
    assert_eq!(faces.len(), 1);
    assert_eq!(faces[0].holes.len(), 1);
    let normal = cadget_core::mesh::polygon_normal(&faces[0].outline);
    assert!(normal.dot(DVec3::Z) > 0.999, "faces the hidden side");
}

#[test]
fn picking_sees_only_what_the_section_shows() {
    let mut doc = Document::new();
    let b = add_box(&mut doc, [0.0; 3], [20.0, 20.0, 20.0]);
    let tool = add_box(&mut doc, [5.0; 3], [10.0; 3]);
    subtract(&mut doc, b, tool);
    let scene = doc.scene();
    let down = |x: f64| Ray {
        origin: DVec3::new(x, 10.0, 100.0),
        dir: DVec3::NEG_Z,
    };
    let s = SectionView::from(Section::new(DVec3::Z * 12.0, DVec3::Z).unwrap());
    // Through the opening onto the cavity's floor; without the section onto the top.
    assert!((scene.pick(&down(10.0)).unwrap().point.z - 20.0).abs() < 1e-9);
    let hit = scene.pick_visible(&down(10.0), &[], Some(&s)).unwrap();
    assert!((hit.point.z - 5.0).abs() < 1e-9);
    assert!((hit.distance - 95.0).abs() < 1e-9, "measured from the eye");
    assert_eq!(scene.section_hit(&down(10.0), &[], &s), None);
    // The cut material itself is no Face, but hides what is behind it.
    assert!(scene.pick_visible(&down(2.0), &[], Some(&s)).is_none());
    let (body, at) = scene.section_hit(&down(2.0), &[], &s).unwrap();
    assert_eq!(body, b);
    assert!((at.z - 12.0).abs() < 1e-9);
    assert_eq!(scene.section_hit(&down(2.0), &[b], &s), None);
    // From below, the hidden part is not there to be hit.
    let up = Ray {
        origin: DVec3::new(30.0, 10.0, 15.0),
        dir: DVec3::NEG_X,
    };
    assert!(scene.pick(&up).is_some());
    assert!(scene.pick_visible(&up, &[], Some(&s)).is_none());
}

#[test]
fn where_bodies_overlap_the_inner_one_is_hit() {
    let ray = |x: f64| Ray {
        origin: DVec3::new(x, 11.0, 100.0),
        dir: DVec3::NEG_Z,
    };
    let s = SectionView::from(Section::new(DVec3::Z * 10.0, DVec3::Z).unwrap());
    for inner_first in [true, false] {
        let mut doc = Document::new();
        let boxes = [([5.0; 3], [10.0; 3]), ([0.0; 3], [20.0; 3])];
        let mut ids = [EntityId(0); 2];
        for k in if inner_first { [0, 1] } else { [1, 0] } {
            ids[k] = add_box(&mut doc, boxes[k].0, boxes[k].1);
        }
        let scene = doc.scene();
        let hit = |x| scene.section_hit(&ray(x), &[], &s).unwrap().0;
        assert_eq!((hit(10.0), hit(2.0)), (ids[0], ids[1]));
        let cut = CutMaterial::new(s.plane, scene.visible_bodies());
        assert_eq!(cut.bodies[0].id, ids[0]);
    }
}

#[test]
fn a_body_that_starts_at_the_plane_does_not_hide_what_is_below() {
    let mut doc = Document::new();
    let low = add_box(&mut doc, [0.0; 3], [10.0, 10.0, 10.0]);
    add_box(&mut doc, [0.0, 0.0, 15.0], [10.0, 10.0, 10.0]);
    let scene = doc.scene();
    let s = SectionView::from(Section::new(DVec3::Z * 15.0, DVec3::Z).unwrap());
    let down = Ray {
        origin: DVec3::new(5.0, 4.0, 100.0),
        dir: DVec3::NEG_Z,
    };
    assert_eq!(scene.section_hit(&down, &[], &s), None);
    let hit = scene.pick_visible(&down, &[], Some(&s)).unwrap();
    assert_eq!(hit.body, Some(low));
    assert!((hit.point.z - 10.0).abs() < 1e-9 && (hit.distance - 90.0).abs() < 1e-9);
    // A Face on the plane with its material below is still hit.
    let s = SectionView::from(Section::new(DVec3::Z * 10.0, DVec3::Z).unwrap());
    let hit = scene.pick_visible(&down, &[], Some(&s)).unwrap();
    assert!((hit.point.z - 10.0).abs() < 1e-9);
}

#[test]
fn rectangle_selection_and_snapping_see_only_what_the_section_shows() {
    let mut doc = Document::new();
    let low = add_box(&mut doc, [0.0; 3], [10.0, 10.0, 10.0]);
    let high = add_box(&mut doc, [20.0, 0.0, 30.0], [10.0, 10.0, 10.0]);
    let scene = doc.scene();
    let s = SectionView::from(Section::new(DVec3::Z * 5.0, DVec3::Z).unwrap());
    // Seen from the front: x to the right, z up.
    let front = |p: DVec3| Some(DVec2::new(p.x, p.z));
    let select = |max: [f64; 2], section| {
        let (min, max) = (DVec2::splat(-1.0), DVec2::from_array(max));
        select_in_rect(scene, &front, min, max, RectMode::Window, section)
    };
    assert_eq!(select([50.0, 50.0], None), vec![low, high]);
    assert_eq!(select([50.0, 50.0], Some(&s)), vec![low]);
    // The shown half of the lower box is entirely inside.
    assert_eq!(select([50.0, 6.0], None), vec![]);
    assert_eq!(select([50.0, 6.0], Some(&s)), vec![low]);

    let above = |p: DVec3| Some(DVec2::new(p.x, p.y));
    let at = |x: f64, y: f64, section| {
        let q = Query {
            ray: Ray {
                origin: DVec3::new(x, y, 100.0),
                dir: DVec3::NEG_Z,
            },
            cursor: DVec2::new(x, y),
            to_screen: &above,
            radius_px: 0.5,
            start: None,
            constraint: Constraint::None,
            snap: true,
            exclude: &[],
            section,
            cut: None,
            eye: Some(cadget_core::sight::Eye::Towards(DVec3::Z)),
        };
        infer(scene, &q).unwrap()
    };
    // The nearest corner is the hidden top one, then the one on the ground.
    assert_eq!(at(10.0, 10.0, None).point, DVec3::splat(10.0));
    assert_eq!(at(10.0, 10.0, Some(&s)).point, DVec3::new(10.0, 10.0, 0.0));
    // On cut material the point lies on the plane, not on the ground below.
    let i = at(4.0, 3.0, Some(&s));
    assert_eq!(i.kind, InferenceKind::OnPlane);
    assert!((i.point.z - 5.0).abs() < 1e-9);
    // Nothing is left of the box in the air.
    assert_eq!(at(24.0, 3.0, Some(&s)).kind, InferenceKind::Ground);
}

fn cut_with_pins(z: f64, at: &[[f64; 3]]) -> Command {
    Command::Cut(Cut {
        ids: vec![],
        point: [0.0, 0.0, z],
        normal: None,
        pins: Some(Pins {
            at: at.to_vec(),
            ..Default::default()
        }),
    })
}

#[test]
fn pins_get_holes_in_both_parts_and_bodies_beside_the_model() {
    let mut doc = Document::new();
    let b = add_box(&mut doc, [0.0; 3], [40.0, 30.0, 20.0]);
    let before = doc.scene().clone();
    let out = doc
        .execute(&cut_with_pins(
            10.0,
            &[[10.0, 15.0, 10.0], [30.0, 15.0, 3.0]],
        ))
        .unwrap();
    assert_eq!(out.modified, vec![b]);
    let [upper, pin1, pin2] = out.created[..] else {
        panic!("{out:?}")
    };
    // A 5.2 mm hole, 8.2 mm deep, twice in each part.
    let hole = std::f64::consts::PI * 2.6 * 2.6 * 8.2;
    for id in [b, upper] {
        let m = mesh(&doc, id);
        assert_solid(m, "part");
        let taken = 12000.0 - m.volume();
        assert!((taken / (2.0 * hole) - 1.0).abs() < 0.02, "{taken}");
    }
    for (id, name) in [(pin1, "Pin 1"), (pin2, "Pin 2")] {
        assert_eq!(doc.scene().body(id).unwrap().name, name);
        let m = mesh(&doc, id);
        assert_solid(m, name);
        assert!(m.volume() > 0.0);
        let (lo, hi) = m.bounds();
        assert!(lo.z.abs() < 1e-9 && lo.x > 40.0);
        assert!((hi.x - lo.x - 16.0).abs() < 1e-9, "twice 8 mm long");
        assert!(hi.y - lo.y <= 5.0 + 1e-9 && hi.y - lo.y > 4.9);
    }
    assert!(mesh(&doc, pin1).bounds().1.y < mesh(&doc, pin2).bounds().0.y);
    assert_ids_unique(&doc);
    assert!(doc.undo());
    assert_eq!(doc.scene().bodies.len(), before.bodies.len());
}

#[test]
fn pins_that_do_not_fit_are_refused_and_change_nothing() {
    let mut doc = Document::new();
    add_box(&mut doc, [0.0; 3], [40.0, 30.0, 20.0]);
    let tool = add_box(&mut doc, [18.0, 13.0, 2.0], [4.0, 4.0, 3.0]);
    let b = doc.scene().bodies[0].id;
    subtract(&mut doc, b, tool);
    let volume = mesh(&doc, b).volume();
    let mut refused = |z: f64, at: &[[f64; 3]], why: &str| {
        let e = doc.execute(&cut_with_pins(z, at)).unwrap_err().to_string();
        assert!(e.contains(why), "{e}");
        assert_eq!(doc.scene().bodies.len(), 1);
        assert_eq!(mesh(&doc, b).volume(), volume);
    };
    refused(10.0, &[[50.0, 15.0, 10.0]], "cut material");
    refused(10.0, &[[2.9, 15.0, 10.0]], "edge");
    refused(
        10.0,
        &[[10.0, 15.0, 10.0], [14.0, 15.0, 10.0]],
        "another pin",
    );
    refused(6.0, &[[8.0, 15.0, 6.0]], "not enough material");
    // The cavity below, narrower than the pin.
    refused(10.0, &[[20.0, 15.0, 10.0]], "not enough material");
    doc.execute(&cut_with_pins(10.0, &[[3.0, 15.0, 10.0]]))
        .unwrap();
}

#[test]
fn pins_fit_mesh_bodies_and_slanted_cuts() {
    let mut doc = Document::new();
    let ball = sphere(&mut doc, [0.0, 0.0, 20.0], 20.0);
    let convert = cadget_core::command::ConvertBody {
        id: ball,
        to: BodyKind::Mesh,
    };
    doc.execute(&Command::ConvertBody(convert)).unwrap();
    let volume = mesh(&doc, ball).volume();
    let n = DVec3::new(1.0, 2.0, 3.0).normalize();
    let out = doc
        .execute(&Command::Cut(Cut {
            ids: vec![],
            point: [0.0, 0.0, 20.0],
            normal: Some(n.to_array()),
            pins: Some(Pins {
                at: vec![[0.0, 0.0, 20.0]],
                diameter: Some(6.0),
                depth: Some(5.0),
                clearance: Some(0.0),
            }),
        }))
        .unwrap();
    let (a, b) = (mesh(&doc, ball), mesh(&doc, out.created[0]));
    assert_solid(a, "lower");
    assert_solid(b, "upper");
    let hole = std::f64::consts::PI * 9.0 * 10.0;
    let taken = volume - a.volume() - b.volume();
    assert!((taken / hole - 1.0).abs() < 0.02, "{taken}");
}

/// Two boxes side by side and one on the first, with only the first cut open.
#[test]
fn a_section_can_open_only_some_bodies() {
    let mut doc = Document::new();
    let opened = add_box(&mut doc, [0.0; 3], [20.0, 20.0, 20.0]);
    let whole = add_box(&mut doc, [40.0, 0.0, 0.0], [20.0, 20.0, 20.0]);
    let above = add_box(&mut doc, [10.0, 0.0, 30.0], [10.0, 20.0, 5.0]);
    let scene = doc.scene();
    let s = SectionView {
        plane: Section::new(DVec3::Z * 10.0, DVec3::Z).unwrap(),
        bodies: Some(vec![opened]),
    };
    let ray = |x: f64| Ray {
        origin: DVec3::new(x, 9.0, 100.0),
        dir: DVec3::NEG_Z,
    };
    let (body, at) = scene.section_hit(&ray(4.0), &[], &s).unwrap();
    assert!(body == opened && (at.z - 10.0).abs() < 1e-9);
    assert!(scene.pick_visible(&ray(4.0), &[], Some(&s)).is_none());
    for (x, body, z) in [(47.0, whole, 20.0), (14.0, above, 35.0)] {
        assert_eq!(scene.section_hit(&ray(x), &[], &s), None);
        let hit = scene.pick_visible(&ray(x), &[], Some(&s)).unwrap();
        assert!(hit.body == Some(body) && (hit.point.z - z).abs() < 1e-9);
        assert!((hit.distance - (100.0 - z)).abs() < 1e-9);
    }
    // What stays whole hides and attracts as ever; what is hidden does neither.
    let to_screen = |p: DVec3| Some(DVec2::new(p.x, p.y));
    let eye = Some(cadget_core::sight::Eye::Towards(DVec3::Z));
    let sight = cadget_core::sight::Sight::new(scene, eye, &to_screen, &[], Some(&s));
    for (p, seen) in [
        ([4.0, 9.0, 10.0], true),
        ([4.0, 9.0, 5.0], false),
        ([14.0, 9.0, 10.0], false),
        ([47.0, 9.0, 15.0], false),
        ([47.0, 9.0, 20.0], true),
    ] {
        assert_eq!(sight.sees(DVec3::from_array(p)), seen, "{p:?}");
    }
    let at = |x: f64| {
        let q = Query {
            ray: Ray {
                origin: DVec3::new(x, 0.0, 100.0),
                dir: DVec3::NEG_Z,
            },
            cursor: DVec2::new(x, 0.0),
            to_screen: &to_screen,
            radius_px: 0.5,
            start: None,
            constraint: Constraint::None,
            snap: true,
            exclude: &[],
            section: Some(&s),
            cut: None,
            eye,
        };
        infer(scene, &q).unwrap()
    };
    assert_eq!(at(60.0).point, DVec3::new(60.0, 0.0, 20.0));
    assert!(at(0.0).point.z < 20.0, "the corner there is hidden");
    let front = |p: DVec3| Some(DVec2::new(p.x, p.z));
    let (min, max) = (DVec2::splat(-1.0), DVec2::new(70.0, 12.0));
    let inside = select_in_rect(scene, &front, min, max, RectMode::Window, Some(&s));
    assert_eq!(inside, [opened]);
}

#[test]
fn the_outline_of_cut_material_can_be_snapped_to() {
    let mut doc = Document::new();
    let b = add_box(&mut doc, [0.0; 3], [40.0, 30.0, 20.0]);
    let circle = doc
        .execute(&Command::DrawCircle(cadget_core::command::DrawCircle {
            center: [10.0, 10.0, 20.0],
            radius: 4.0,
            normal: None,
            segments: None,
        }))
        .unwrap()
        .created[0];
    doc.execute(&Command::PushPull(PushPull {
        face: circle,
        distance: -20.0,
    }))
    .unwrap();
    let scene = doc.scene();
    let s = SectionView::from(Section::new(DVec3::Z * 7.0, DVec3::Z).unwrap());
    let cut = CutMaterial::new(s.plane, scene.visible_bodies());
    assert_eq!(cut.bodies[0].faces[0].outline.len(), 4, "only the corners");
    // Tilted a little, so that points above each other are apart on screen.
    let view = |p: DVec3| Some(DVec2::new(p.x, p.y + 0.3 * p.z));
    let dir = DVec3::new(0.0, 0.3, -1.0).normalize();
    let at = |p: DVec3, exclude: &[EntityId]| {
        let q = Query {
            ray: Ray {
                origin: p - dir * 100.0,
                dir,
            },
            cursor: view(p).unwrap(),
            to_screen: &view,
            radius_px: 0.5,
            start: None,
            constraint: Constraint::None,
            snap: true,
            exclude,
            section: Some(&s),
            cut: Some(&cut),
            eye: Some(cadget_core::sight::Eye::Towards(-dir)),
        };
        infer(scene, &q).unwrap()
    };
    for (p, kind) in [
        (DVec3::new(40.0, 30.0, 7.0), InferenceKind::Endpoint),
        (DVec3::new(20.0, 0.0, 7.0), InferenceKind::Midpoint),
        (DVec3::new(10.0, 10.0, 7.0), InferenceKind::Center),
        (DVec3::new(33.0, 0.0, 7.0), InferenceKind::OnEdge),
    ] {
        let i = at(p, &[]);
        assert_eq!(i.kind, kind);
        assert!(i.point.abs_diff_eq(p, 1e-6), "{:?} for {p}", i.point);
    }
    assert_ne!(
        at(DVec3::new(40.0, 30.0, 7.0), &[b]).kind,
        InferenceKind::Endpoint
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]

    /// Any plane through a turned box with a pocket and a ball-shaped cavity gives closed parts
    /// that add up, and the cut Faces of the section match.
    #[test]
    fn cut_parts_are_closed_and_add_up(
        axis in (-1.0..1.0f64, -1.0..1.0f64, 0.1..1.0f64),
        angle in prop_oneof![Just(0.0), -170.0..170.0f64],
        n in prop_oneof![
            Just((0.0, 0.0, 1.0)), Just((1.0, 0.0, 0.0)),
            (-1.0..1.0f64, -1.0..1.0f64, 0.1..1.0f64),
        ],
        at in (1.0..19.0f64, 1.0..19.0f64, 1.0..14.0f64),
        // Planes through corners and along Faces of the part, too.
        grid in proptest::bool::ANY,
    ) {
        let mut doc = Document::new();
        let b = add_box(&mut doc, [0.0; 3], [20.0, 20.0, 15.0]);
        let pocket = add_box(&mut doc, [3.0, 3.0, 10.0], [6.0, 20.0, 9.0]);
        subtract(&mut doc, b, pocket);
        let ball = sphere(&mut doc, [14.0, 10.0, 7.0], 4.0);
        subtract(&mut doc, b, ball);
        let axis = DVec3::from(axis).normalize();
        if angle != 0.0 {
            doc.execute(&Command::Rotate(Rotate {
                ids: vec![b], center: [0.0; 3], axis: axis.to_array(), angle, copy: false,
            })).unwrap();
        }
        let q = glam::DQuat::from_axis_angle(axis, f64::to_radians(if angle == 0.0 { 0.0 } else { angle }));
        let at = DVec3::from(at);
        let at = if grid { at.round() } else { at };
        let (p, n) = (q * at, (q * DVec3::from(n)).normalize());
        let before = mesh(&doc, b).volume();
        let s = Section::new(p, n).unwrap();
        let shown = s.faces(doc.scene().body(b).unwrap()).len();
        let out = doc.execute(&cut_at(p.to_array(), n.to_array())).unwrap();
        prop_assert!(shown > 0);
        let mut volume = 0.0;
        for (id, side) in [(b, -1.0), (out.created[0], 1.0)] {
            let m = mesh(&doc, id);
            assert_solid(m, "part");
            volume += m.volume();
            for v in &m.vertices {
                prop_assert!((*v - p).dot(n) * side > -2e-5, "on its side");
            }
        }
        prop_assert!((volume - before).abs() < 1e-2, "{volume} not {before}");
        assert_ids_unique(&doc);
    }
}
