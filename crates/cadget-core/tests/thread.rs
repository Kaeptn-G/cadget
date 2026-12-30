//! thread: threaded rods and holes.

use cadget_core::boolean::BooleanOp;
use cadget_core::command::{
    Boolean, ConvertBody, DrawCircle, DrawRectangle, PushPull, Rotate, Thread,
};
use cadget_core::{BodyKind, Command, CommandError, DVec3, Document, EntityId};

/// A 40 × 40 plate with its top at z = 0.
fn plate(doc: &mut Document, thickness: f64) -> EntityId {
    let sketch = Command::DrawRectangle(DrawRectangle {
        corner: [-20.0, -20.0, -thickness],
        width: 40.0,
        depth: 40.0,
        ..Default::default()
    });
    let face = doc.execute(&sketch).unwrap().created[0];
    let pull = Command::PushPull(PushPull {
        face,
        distance: thickness,
    });
    doc.execute(&pull).unwrap().created[0]
}

fn hole(body: EntityId, diameter: f64, length: f64) -> Thread {
    Thread {
        diameter,
        length,
        hole_in: Some(body),
        ..Default::default()
    }
}

fn rod(diameter: f64, length: f64) -> Thread {
    Thread {
        diameter,
        length,
        ..Default::default()
    }
}

fn run(doc: &mut Document, c: Thread) -> Result<EntityId, CommandError> {
    let out = doc.execute(&Command::Thread(c))?;
    Ok(*out.created.first().or(out.modified.first()).unwrap())
}

fn volume(doc: &Document, id: EntityId) -> f64 {
    let body = doc.scene().body(id).unwrap();
    body.mesh.check_manifold().unwrap();
    assert!(body.cached().report().is_manifold());
    body.mesh.volume()
}

/// What two Bodies share, in mm³.
fn shared(doc: &Document, a: EntityId, b: EntityId) -> f64 {
    let mut doc = doc.clone();
    let both = Command::Boolean(Boolean {
        op: BooleanOp::Intersect,
        target: a,
        tool: b,
        also: Vec::new(),
        keep_tool: false,
        colors: Default::default(),
    });
    match doc.execute(&both) {
        Ok(_) => volume(&doc, a),
        Err(CommandError::Invalid(e)) if e.contains("empty") || e.contains("no volume") => 0.0,
        Err(e) => panic!("{e}"),
    }
}

/// How many separate rings of Edges bound the Faces lying at `z`.
fn openings(doc: &Document, body: EntityId, z: f64) -> usize {
    let mesh = &doc.scene().body(body).unwrap().mesh;
    (mesh.faces.iter())
        .filter(|f| mesh.face_points(f).iter().all(|p| (p.z - z).abs() < 1e-9))
        .map(|f| f.holes.len())
        .sum()
}

#[test]
fn a_rod_is_an_editable_body_of_its_nominal_size() {
    let mut doc = Document::new();
    let id = run(&mut doc, rod(10.0, 30.0)).unwrap();
    let body = doc.scene().body(id).unwrap();
    assert_eq!(body.kind, BodyKind::Editable);
    assert_eq!(body.name, "Thread M10x1.5");
    let (lo, hi) = body.mesh.bounds();
    assert!(
        (hi - lo).abs_diff_eq(DVec3::new(10.0, 10.0, 30.0), 0.05),
        "{}",
        hi - lo
    );
    assert!(hi.x <= 5.0 + 1e-9);
    // Its flat end can be pulled like any Face.
    let mesh = &body.mesh;
    let end = mesh
        .faces
        .iter()
        .find(|f| mesh.face_normal(f).z > 0.999)
        .unwrap()
        .id;
    let before = volume(&doc, id);
    let pull = PushPull {
        face: end,
        distance: 5.0,
    };
    doc.execute(&Command::PushPull(pull)).unwrap();
    assert!(volume(&doc, id) > before + 200.0);
}

#[test]
fn a_blind_hole_is_one_step_and_leaves_the_floor() {
    let mut doc = Document::new();
    let body = plate(&mut doc, 20.0);
    let before = volume(&doc, body);
    assert_eq!(run(&mut doc, hole(body, 10.0, 12.0)).unwrap(), body);
    assert_eq!(
        (openings(&doc, body, 0.0), openings(&doc, body, -20.0)),
        (1, 0)
    );
    let taken = before - volume(&doc, body);
    let (core, full) = (4.34f64, 5.15f64);
    let cylinder = |r: f64| std::f64::consts::PI * r * r * 12.0;
    assert!(
        taken > cylinder(core) * 0.98 && taken < cylinder(full),
        "{taken}"
    );
    let mesh = &doc.scene().body(body).unwrap().mesh;
    assert!(
        mesh.vertices
            .iter()
            .all(|p| p.z < -19.0 || p.z > -12.0 - 1e-9)
    );
    doc.undo();
    assert_eq!(volume(&doc, body), before);
}

#[test]
fn holes_as_deep_as_the_body_or_deeper_go_through() {
    for depth in [10.0, 10.5, 14.0, 40.0, -10.0] {
        let mut doc = Document::new();
        let body = plate(&mut doc, 10.0);
        run(&mut doc, hole(body, 10.0, depth)).unwrap();
        volume(&doc, body);
        assert_eq!(
            (openings(&doc, body, 0.0), openings(&doc, body, -10.0)),
            (1, 1)
        );
        // The groove is there at full width on both sides.
        let mesh = &doc.scene().body(body).unwrap().mesh;
        let widest = (mesh.vertices.iter())
            .filter(|p| (p.z + 10.0).abs() < 1e-9 && p.truncate().length() < 10.0)
            .map(|p| p.truncate().length())
            .fold(0.0, f64::max);
        assert!((widest - 5.15).abs() < 0.02, "{depth}: {widest}");
        let (lo, hi) = mesh.bounds();
        assert_eq!((lo.z, hi.z), (-10.0, 0.0));
    }
}

/// A long rod turned and moved along as one turns it.
#[test]
fn a_rod_turns_through_the_hole_of_its_size_without_touching() {
    for (diameter, pitch, turns) in [
        (3.0, 0.35, &[0.3][..]),
        (6.0, 1.0, &[0.77]),
        (10.0, 1.5, &[0.01, 0.3]),
        (20.0, 2.5, &[0.6]),
    ] {
        let mut doc = Document::new();
        let body = plate(&mut doc, 4.0 * pitch);
        let mut cut = hole(body, diameter, 4.0 * pitch);
        cut.pitch = Some(pitch);
        run(&mut doc, cut).unwrap();
        let mut screw = rod(diameter, 10.0 * pitch);
        screw.pitch = Some(pitch);
        for turn in turns {
            let mut doc = doc.clone();
            screw.center[2] = (turn - 7.0) * pitch;
            let screw = run(&mut doc, screw.clone()).unwrap();
            // Pulled without turning, it holds.
            assert!(shared(&doc, body, screw) > 0.0 || *turn < 0.1);
            let turned = Rotate {
                ids: vec![screw],
                center: [0.0; 3],
                axis: [0.0, 0.0, 1.0],
                angle: 360.0 * turn,
                copy: false,
            };
            doc.execute(&Command::Rotate(turned)).unwrap();
            let hit = shared(&doc, body, screw);
            assert_eq!(hit, 0.0, "M{diameter}x{pitch} at {turn}");
        }
    }
}

#[test]
fn without_clearance_the_hole_is_as_wide_as_the_rod() {
    let mut doc = Document::new();
    let body = plate(&mut doc, 9.0);
    let mut cut = hole(body, 10.0, 9.0);
    cut.clearance = Some(0.0);
    run(&mut doc, cut).unwrap();
    let mut screw = rod(10.0, 30.0);
    screw.center[2] = -21.0;
    let screw = run(&mut doc, screw).unwrap();
    assert!(shared(&doc, body, screw) < 1e-6);
}

#[test]
fn threads_stand_on_slanted_faces() {
    let mut doc = Document::new();
    let body = plate(&mut doc, 10.0);
    let tilt = Rotate {
        ids: vec![body],
        center: [0.0; 3],
        axis: [1.0, 2.0, 0.5],
        angle: 37.0,
        copy: false,
    };
    doc.execute(&Command::Rotate(tilt)).unwrap();
    let mesh = &doc.scene().body(body).unwrap().mesh;
    let top = mesh
        .faces
        .iter()
        .find(|f| mesh.face_normal(f).z > 0.7)
        .unwrap();
    let normal = Some(mesh.face_normal(top).to_array());
    let before = volume(&doc, body);
    let id = run(
        &mut doc,
        Thread {
            normal,
            ..rod(8.0, 15.0)
        },
    )
    .unwrap();
    volume(&doc, id);
    assert!(shared(&doc, body, id) < 1e-3, "it stands on the face");
    for depth in [6.0, 10.0] {
        let mut doc = doc.clone();
        let cut = Thread {
            normal,
            ..hole(body, 8.0, depth)
        };
        run(&mut doc, cut).unwrap();
        assert!(volume(&doc, body) < before - 200.0);
    }
}

#[test]
fn a_hole_through_one_wall_leaves_the_next_alone() {
    let mut doc = Document::new();
    let near = plate(&mut doc, 5.0);
    // A second wall 1 mm below, joined at the side.
    for (corner, size, height) in [
        ([-20.0, -20.0, -11.0], [40.0, 40.0], 5.0),
        ([15.0, -20.0, -7.0], [5.0, 40.0], 3.0),
    ] {
        let sketch = DrawRectangle {
            corner,
            width: size[0],
            depth: size[1],
            ..Default::default()
        };
        let face = doc
            .execute(&Command::DrawRectangle(sketch))
            .unwrap()
            .created[0];
        let pull = PushPull {
            face,
            distance: height,
        };
        let tool = doc.execute(&Command::PushPull(pull)).unwrap().created[0];
        let join = Boolean {
            op: BooleanOp::Union,
            target: near,
            tool,
            also: Vec::new(),
            keep_tool: false,
            colors: Default::default(),
        };
        doc.execute(&Command::Boolean(join)).unwrap();
    }
    run(&mut doc, hole(near, 8.0, 5.0)).unwrap();
    volume(&doc, near);
    assert_eq!(openings(&doc, near, -5.0), 1);
    assert_eq!(openings(&doc, near, -6.0), 0);
}

#[test]
fn a_mesh_body_stays_one_and_other_bodies_keep_their_shape() {
    let mut doc = Document::new();
    let body = plate(&mut doc, 8.0);
    let to = BodyKind::Mesh;
    doc.execute(&Command::ConvertBody(ConvertBody { id: body, to }))
        .unwrap();
    run(&mut doc, hole(body, 6.0, 8.0)).unwrap();
    assert_eq!(doc.scene().body(body).unwrap().kind, BodyKind::Mesh);
    volume(&doc, body);
}

#[test]
fn a_thread_can_be_joined_to_a_head() {
    let mut doc = Document::new();
    let head = DrawCircle {
        center: [0.0, 0.0, -5.0],
        radius: 8.0,
        segments: Some(6),
        ..Default::default()
    };
    let face = doc.execute(&Command::DrawCircle(head)).unwrap().created[0];
    let pull = PushPull {
        face,
        distance: 5.0,
    };
    let head = doc.execute(&Command::PushPull(pull)).unwrap().created[0];
    let tool = run(&mut doc, rod(8.0, 20.0)).unwrap();
    let sum = volume(&doc, head) + volume(&doc, tool);
    let join = Boolean {
        op: BooleanOp::Union,
        target: head,
        tool,
        also: Vec::new(),
        keep_tool: false,
        colors: Default::default(),
    };
    doc.execute(&Command::Boolean(join)).unwrap();
    assert!((volume(&doc, head) - sum).abs() < 1e-3);
}

#[test]
fn what_cannot_be_made_changes_nothing_and_says_why() {
    let mut doc = Document::new();
    let body = plate(&mut doc, 10.0);
    let revision = doc.revision();
    let mut why = |c: Thread| match run(&mut doc, c) {
        Err(CommandError::Invalid(e)) => e,
        r => panic!("{r:?}"),
    };
    assert!(why(rod(7.0, 20.0)).contains("give a pitch"));
    let steep = Thread {
        pitch: Some(5.0),
        ..rod(10.0, 20.0)
    };
    assert!(why(steep).contains("needs a pitch"));
    assert!(why(rod(10.0, 1.0)).contains("at least 3.00 mm"));
    for z in [5.0, -5.0, -10.0] {
        let mut off = hole(body, 5.0, 5.0);
        off.center[2] = z;
        assert!(why(off).contains("start on a face"), "{z}");
    }
    assert_eq!(doc.revision(), revision);
    let nobody = run(&mut doc, hole(EntityId(999), 5.0, 5.0));
    assert_eq!(nobody, Err(CommandError::NotFound(EntityId(999))));
}

#[test]
fn a_call_needs_only_diameter_length_and_center() {
    let c = Command::from_call(
        "thread",
        serde_json::json!({"center": [0, 0, 0], "diameter": 6, "length": 12}),
    )
    .unwrap();
    assert_eq!(c.name(), "thread");
    assert!(Document::new().execute(&c).is_ok());
}

/// `cargo test --release -p cadget-core --test thread -- --ignored --nocapture`
#[test]
#[ignore = "prints timings"]
fn timings() {
    for (diameter, length) in [(10.0, 30.0), (20.0, 100.0)] {
        let mut doc = Document::new();
        let start = std::time::Instant::now();
        let id = run(&mut doc, rod(diameter, length)).unwrap();
        let made = start.elapsed();
        let triangles = doc.scene().body(id).unwrap().mesh.triangles().len();
        println!("rod M{diameter} x {length}: {made:.1?}, {triangles} triangles");
        let mut doc = Document::new();
        let body = plate(&mut doc, length);
        let start = std::time::Instant::now();
        let c = hole(body, diameter, length);
        cadget_core::document::preview_thread(&mut doc.scene().clone(), &c).unwrap();
        println!("  preview of the hole: {:.1?}", start.elapsed());
        let start = std::time::Instant::now();
        run(&mut doc, c).unwrap();
        println!("  hole through: {:.1?}", start.elapsed());
    }
}
