//! Importing triangle meshes (STL): clean-up, Editable vs. Mesh Bodies,
//! repair and conversion.

use cadget_core::boolean::BooleanOp;
use cadget_core::command::{
    Boolean, ConvertBody, DrawRectangle, ImportKind, ImportMesh, PushPull, Repair,
};
use cadget_core::{BodyKind, Command, CommandError, DVec3, Document, EntityId};

/// The 12 triangles of the box `min`..`min + size`, outward, as an
/// unshared triangle soup (like STL), with float32 rounding noise.
fn box_soup(min: [f64; 3], size: [f64; 3]) -> (Vec<[f64; 3]>, Vec<[u32; 3]>) {
    let corner = |i: usize| {
        let p = [
            min[0] + if i & 1 == 1 { size[0] } else { 0.0 },
            min[1] + if i & 2 == 2 { size[1] } else { 0.0 },
            min[2] + if i & 4 == 4 { size[2] } else { 0.0 },
        ];
        p.map(|c| c as f32 as f64)
    };
    // Quads counter-clockwise seen from outside.
    let quads = [
        [0, 2, 3, 1], // bottom
        [4, 5, 7, 6], // top
        [0, 1, 5, 4], // front (y = min)
        [2, 6, 7, 3], // back
        [0, 4, 6, 2], // left
        [1, 3, 7, 5], // right
    ];
    let mut vertices = Vec::new();
    let mut triangles = Vec::new();
    for q in quads {
        for t in [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] {
            let base = vertices.len() as u32;
            vertices.extend(t.map(corner));
            triangles.push([base, base + 1, base + 2]);
        }
    }
    (vertices, triangles)
}

/// An icosphere of radius `r` subdivided `n` times (organic, closed).
fn sphere(r: f64, n: u32) -> (Vec<[f64; 3]>, Vec<[u32; 3]>) {
    let t = (1.0 + 5f64.sqrt()) / 2.0;
    let mut v: Vec<DVec3> = [
        [-1.0, t, 0.0],
        [1.0, t, 0.0],
        [-1.0, -t, 0.0],
        [1.0, -t, 0.0],
        [0.0, -1.0, t],
        [0.0, 1.0, t],
        [0.0, -1.0, -t],
        [0.0, 1.0, -t],
        [t, 0.0, -1.0],
        [t, 0.0, 1.0],
        [-t, 0.0, -1.0],
        [-t, 0.0, 1.0],
    ]
    .map(|p| DVec3::from_array(p).normalize())
    .to_vec();
    let mut f: Vec<[u32; 3]> = vec![
        [0, 11, 5],
        [0, 5, 1],
        [0, 1, 7],
        [0, 7, 10],
        [0, 10, 11],
        [1, 5, 9],
        [5, 11, 4],
        [11, 10, 2],
        [10, 7, 6],
        [7, 1, 8],
        [3, 9, 4],
        [3, 4, 2],
        [3, 2, 6],
        [3, 6, 8],
        [3, 8, 9],
        [4, 9, 5],
        [2, 4, 11],
        [6, 2, 10],
        [8, 6, 7],
        [9, 8, 1],
    ];
    for _ in 0..n {
        let mut mid = std::collections::HashMap::new();
        let mut m = |a: u32, b: u32, v: &mut Vec<DVec3>| {
            *mid.entry((a.min(b), a.max(b))).or_insert_with(|| {
                v.push(((v[a as usize] + v[b as usize]) / 2.0).normalize());
                v.len() as u32 - 1
            })
        };
        f = f
            .iter()
            .flat_map(|&[a, b, c]| {
                let (ab, bc, ca) = (m(a, b, &mut v), m(b, c, &mut v), m(c, a, &mut v));
                [[a, ab, ca], [b, bc, ab], [c, ca, bc], [ab, bc, ca]]
            })
            .collect();
    }
    (v.iter().map(|p| (*p * r).to_array()).collect(), f)
}

fn import(
    doc: &mut Document,
    (vertices, triangles): (Vec<[f64; 3]>, Vec<[u32; 3]>),
    keep_position: bool,
    kind: ImportKind,
) -> Result<EntityId, CommandError> {
    doc.execute(&Command::ImportMesh(ImportMesh {
        name: Some("part".into()),
        vertices,
        triangles,
        keep_position,
        kind,
        separate: false,
        ..Default::default()
    }))
    .map(|o| o.created[0])
}

#[test]
fn a_box_soup_becomes_an_editable_body_on_the_ground() {
    let mut doc = Document::new();
    let id = import(
        &mut doc,
        box_soup([3.0, 4.0, 5.0], [10.0, 20.0, 30.0]),
        false,
        ImportKind::Auto,
    )
    .unwrap();
    let b = doc.scene().body(id).unwrap();
    assert_eq!(b.name, "part");
    assert_eq!(b.kind, BodyKind::Editable);
    assert_eq!(b.mesh.faces.len(), 6);
    assert!(b.mesh.check_manifold().is_ok());
    assert!((b.mesh.volume() - 6000.0).abs() < 1e-6);
    let (lo, hi) = b.mesh.bounds();
    assert_eq!(lo.to_array(), [-5.0, -10.0, 0.0], "float32 noise is gone");
    assert_eq!(hi.to_array(), [5.0, 10.0, 30.0]);

    let kept = import(
        &mut doc,
        box_soup([3.0, 4.0, 5.0], [10.0, 20.0, 30.0]),
        true,
        ImportKind::Auto,
    )
    .unwrap();
    assert_eq!(
        doc.scene().body(kept).unwrap().mesh.bounds().0.to_array(),
        [3.0, 4.0, 5.0]
    );
}

#[test]
fn clean_up_fixes_orientation_and_drops_bad_triangles() {
    let (v, mut t) = box_soup([0.0; 3], [10.0; 3]);
    t.iter_mut().for_each(|x| x.swap(1, 2)); // inside out
    t[3].swap(1, 2); // one triangle the other way round
    t.push(t[0]); // duplicate
    let n = v.len() as u32;
    let mut v = v;
    v.extend([[0.0, 0.0, 0.0], [5.0, 0.0, 0.0], [10.0, 0.0, 0.0]]);
    t.push([n, n + 1, n + 2]); // zero area
    let mut doc = Document::new();
    let id = import(&mut doc, (v, t), true, ImportKind::Auto).unwrap();
    let b = doc.scene().body(id).unwrap();
    assert!(b.mesh.check_manifold().is_ok());
    assert!((b.mesh.volume() - 1000.0).abs() < 1e-6);
    assert_eq!(b.mesh.faces.len(), 6);
}

#[test]
fn organic_shapes_become_mesh_bodies() {
    let mut doc = Document::new();
    let id = import(&mut doc, sphere(10.0, 2), false, ImportKind::Auto).unwrap();
    let b = doc.scene().body(id).unwrap();
    assert_eq!(b.kind, BodyKind::Mesh);
    assert_eq!(b.mesh.faces.len(), 320);
    assert!(
        b.mesh
            .faces
            .iter()
            .all(|f| f.outer.len() == 3 && f.holes.is_empty())
    );
    assert!(b.mesh.check_manifold().is_ok());
    assert!(b.mesh.bounds().0.z.abs() < 1e-9);

    let s = doc.scene().summary();
    assert_eq!(s["bodies"][0]["kind"], "mesh");
    assert_eq!(s["bodies"][0]["triangles"], 320);
    assert!(s["bodies"][0].get("faces").is_none());

    // A box asked to be a Mesh Body stays one.
    let m = import(
        &mut doc,
        box_soup([0.0; 3], [1.0; 3]),
        false,
        ImportKind::Mesh,
    )
    .unwrap();
    assert_eq!(doc.scene().body(m).unwrap().kind, BodyKind::Mesh);
}

#[test]
fn mesh_bodies_cannot_be_pushed_or_drawn_on() {
    let mut doc = Document::new();
    let id = import(
        &mut doc,
        box_soup([0.0; 3], [10.0; 3]),
        false,
        ImportKind::Mesh,
    )
    .unwrap();
    let face = doc.scene().body(id).unwrap().mesh.faces[0].id;
    assert!(matches!(
        doc.execute(&Command::PushPull(PushPull {
            face,
            distance: 1.0
        })),
        Err(CommandError::Invalid(_))
    ));
    // A rectangle on its top stays a loose Sketch Face.
    let r = doc
        .execute(&Command::DrawRectangle(DrawRectangle {
            corner: [-2.0, -2.0, 10.0],
            width: 4.0,
            depth: 4.0,
            ..Default::default()
        }))
        .unwrap();
    assert!(doc.scene().sketch.iter().any(|s| s.id == r.created[0]));
    assert_eq!(doc.scene().body(id).unwrap().mesh.faces.len(), 12);
}

#[test]
fn open_meshes_are_repaired_and_converted() {
    let (v, mut t) = box_soup([0.0; 3], [10.0; 3]);
    t.drain(2..4); // no top
    let mut doc = Document::new();
    let id = import(&mut doc, (v.clone(), t.clone()), true, ImportKind::Auto).unwrap();
    let b = doc.scene().body(id).unwrap();
    assert_eq!(b.kind, BodyKind::Mesh, "open meshes cannot be Editable");
    let report = b.mesh.manifold_report();
    assert_eq!((report.open_edges, report.overshared_edges), (4, 0));
    assert!(matches!(
        import(&mut doc, (v, t), true, ImportKind::Editable),
        Err(CommandError::Invalid(_))
    ));
    let to_editable = |doc: &mut Document| {
        doc.execute(&Command::ConvertBody(ConvertBody {
            id,
            to: BodyKind::Editable,
        }))
    };
    assert!(matches!(
        to_editable(&mut doc),
        Err(CommandError::Invalid(_))
    ));

    doc.execute(&Command::Repair(Repair { id })).unwrap();
    let b = doc.scene().body(id).unwrap();
    assert!(b.mesh.check_manifold().is_ok());
    assert!((b.mesh.volume() - 1000.0).abs() < 1e-6);

    to_editable(&mut doc).unwrap();
    let b = doc.scene().body(id).unwrap();
    assert_eq!((b.kind, b.mesh.faces.len()), (BodyKind::Editable, 6));

    doc.execute(&Command::ConvertBody(ConvertBody {
        id,
        to: BodyKind::Mesh,
    }))
    .unwrap();
    let b = doc.scene().body(id).unwrap();
    assert_eq!((b.kind, b.mesh.faces.len()), (BodyKind::Mesh, 12));
    assert!((b.mesh.volume() - 1000.0).abs() < 1e-6);
}

#[test]
fn booleans_keep_the_target_kind() {
    let mut doc = Document::new();
    let mesh = import(
        &mut doc,
        box_soup([0.0; 3], [10.0; 3]),
        true,
        ImportKind::Mesh,
    )
    .unwrap();
    let cutter = import(
        &mut doc,
        box_soup([5.0, 5.0, 5.0], [10.0; 3]),
        true,
        ImportKind::Auto,
    )
    .unwrap();
    doc.execute(&Command::Boolean(Boolean {
        op: BooleanOp::Subtract,
        target: mesh,
        tool: cutter,
        also: vec![],
        keep_tool: false,
        colors: Default::default(),
    }))
    .unwrap();
    let b = doc.scene().body(mesh).unwrap();
    assert_eq!(b.kind, BodyKind::Mesh);
    assert!(b.mesh.faces.iter().all(|f| f.outer.len() == 3));
    assert!((b.mesh.volume() - 875.0).abs() < 1e-6);
}

#[test]
fn import_rejects_bad_input() {
    let mut doc = Document::new();
    for (v, t) in [
        (vec![], vec![]),
        (vec![[0.0; 3]; 3], vec![[0, 1, 5]]),
        (
            vec![[f64::NAN, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            vec![[0, 1, 2]],
        ),
    ] {
        assert!(matches!(
            import(&mut doc, (v, t), false, ImportKind::Auto),
            Err(CommandError::Invalid(_))
        ));
    }
}

#[test]
fn mesh_bodies_show_sharp_edges_and_problem_edges() {
    let mut doc = Document::new();
    let id = import(
        &mut doc,
        box_soup([0.0; 3], [10.0; 3]),
        true,
        ImportKind::Mesh,
    )
    .unwrap();
    let (sharp, problems) = doc.scene().body(id).unwrap().mesh.feature_edges(30.0);
    assert_eq!((sharp.len(), problems.len()), (12, 0), "no diagonals");

    let (v, mut t) = box_soup([0.0; 3], [10.0; 3]);
    t.drain(2..4);
    let open = import(&mut doc, (v, t), true, ImportKind::Auto).unwrap();
    let (sharp, problems) = doc.scene().body(open).unwrap().mesh.feature_edges(30.0);
    assert_eq!((sharp.len(), problems.len()), (8, 4));
    let s = doc.scene().summary();
    assert_eq!(s["bodies"][1]["manifold_issue"], "4 open edges");
}
