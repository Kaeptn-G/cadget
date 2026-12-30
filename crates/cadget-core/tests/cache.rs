//! Per-mesh caches: derived data follows the mesh, never a stale copy.

use std::sync::Arc;

use cadget_core::command::{DrawRectangle, ImportKind, ImportMesh, Move, PushPull, Rotate, Scale};
use cadget_core::{Command, DVec3, Document, EntityId, Ray};

fn cube(doc: &mut Document) -> EntityId {
    let s = doc
        .execute(&Command::DrawRectangle(DrawRectangle {
            corner: [0.0; 3],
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

#[test]
fn cached_data_matches_the_mesh_and_follows_changes() {
    let mut doc = Document::new();
    let id = cube(&mut doc);
    let body = doc.scene().body(id).unwrap().clone();
    let c = body.cached();
    assert_eq!(c.triangles().len(), 12);
    assert_eq!(c.triangles(), body.mesh.triangles().as_slice());
    assert!(c.report().is_manifold());
    assert!((c.volume() - 1000.0).abs() < 1e-9);
    assert_eq!(c.loops().len(), 6);
    let same = doc.scene().body(id).unwrap().cached();
    assert!(
        std::ptr::eq(c.triangles(), same.triangles()),
        "shared, not rebuilt"
    );

    doc.execute(&Command::Move(Move {
        ids: vec![id],
        offset: [5.0, 0.0, 0.0],
        copy: false,
    }))
    .unwrap();
    let moved = doc.scene().body(id).unwrap();
    assert!(!Arc::ptr_eq(&moved.mesh, &body.mesh));
    assert_eq!(
        moved.cached().loops()[0].1[0].x,
        body.cached().loops()[0].1[0].x + 5.0
    );
}

#[test]
fn transforms_that_keep_angles_carry_the_edge_analysis_over() {
    let mut doc = Document::new();
    let id = cube(&mut doc);
    let shared = |doc: &Document, a: EntityId, b: &cadget_core::Body| {
        let x = doc.scene().body(a).unwrap().cached();
        std::ptr::eq(x.feature_edges().0, b.cached().feature_edges().0)
    };
    let commands = [
        (
            Command::Move(Move {
                ids: vec![id],
                offset: [5.0, 0.0, 0.0],
                copy: false,
            }),
            true,
        ),
        (
            Command::Rotate(Rotate {
                ids: vec![id],
                center: [0.0; 3],
                axis: [1.0, 2.0, 3.0],
                angle: 33.0,
                copy: true,
            }),
            true,
        ),
        (
            Command::Scale(Scale {
                ids: vec![id],
                center: [0.0; 3],
                factors: [-2.0, 2.0, 2.0],
                copy: false,
            }),
            true,
        ),
        (
            Command::Scale(Scale {
                ids: vec![id],
                center: [0.0; 3],
                factors: [1.0, 1.0, 3.0],
                copy: false,
            }),
            false,
        ),
    ];
    for (cmd, carried) in commands {
        let before = doc.scene().body(id).unwrap().clone();
        before.cached().feature_edges();
        let out = doc.execute(&cmd).unwrap();
        let after = out.created.first().copied().unwrap_or(id);
        assert_eq!(shared(&doc, after, &before), carried, "{cmd:?}");
        let fresh = doc.scene().body(after).unwrap().mesh.edge_analysis(30.0);
        let c = doc.scene().body(after).unwrap().cached();
        assert_eq!(c.report(), fresh.report);
        assert_eq!(c.feature_edges().0.len(), fresh.sharp.len());
    }
}

#[test]
fn bvh_picking_agrees_with_brute_force() {
    let mut doc = Document::new();
    let id = cube(&mut doc);
    let s = doc.scene();
    let body = s.body(id).unwrap();
    for (x, y) in [(5.0, 5.0), (0.5, 9.5), (-1.0, 5.0), (10.5, 3.0)] {
        let ray = Ray {
            origin: DVec3::new(x, y, 50.0),
            dir: DVec3::new(0.01, -0.02, -1.0),
        };
        let hit = s.pick(&ray);
        let brute = body.mesh.triangles().iter().any(|t| {
            let [a, b, c] = t.v.map(|i| body.mesh.vertices[i as usize]);
            // Ray against triangle, the textbook way.
            let (e1, e2) = (b - a, c - a);
            let p = ray.dir.cross(e2);
            let det = e1.dot(p);
            let s0 = ray.origin - a;
            let u = s0.dot(p) / det;
            let q = s0.cross(e1);
            let v = ray.dir.dot(q) / det;
            det.abs() > 1e-14 && (0.0..=1.0).contains(&u) && v >= 0.0 && u + v <= 1.0
        });
        assert_eq!(hit.is_some(), brute, "({x}, {y})");
        if let Some(h) = hit {
            assert!((h.point.z - 10.0).abs() < 1e-9, "top face is nearest");
        }
    }
}

#[test]
fn warming_fills_the_cache_in_the_background() {
    let mut doc = Document::new();
    let id = cube(&mut doc);
    let body = doc.scene().body(id).unwrap().clone();
    assert!(!body.cached().is_warm());
    let thread = cadget_core::cache::warm_in_background(vec![body.clone()]);
    thread.expect("a cold Body").join().unwrap();
    assert!(body.cached().is_warm());
    assert!(cadget_core::cache::warm_in_background(vec![body.clone()]).is_none());
    // A copy of the scene shares the mesh, and so the warm cache.
    assert!(doc.scene().clone().body(id).unwrap().cached().is_warm());
}

#[test]
fn documents_copy_with_their_history() {
    let mut doc = Document::new();
    cube(&mut doc);
    let mut copy = doc.clone();
    assert_eq!(copy.revision(), doc.revision());
    assert!(copy.undo());
    assert_eq!(copy.scene().bodies.len(), 0);
    assert_eq!(doc.scene().bodies.len(), 1);
}

/// Two waves that cross, of `n` × `n` cells each.
fn waves(doc: &mut Document, n: u32) -> EntityId {
    let mut vertices = Vec::new();
    let mut triangles = Vec::new();
    for side in [1.0, -1.0] {
        let first = vertices.len() as u32;
        for i in 0..=n {
            for j in 0..=n {
                let (x, y) = (f64::from(i), f64::from(j) + 0.3 * side);
                vertices.push([x, y, side * (x * 0.31 + 0.1).sin()]);
            }
        }
        for i in 0..n {
            for j in 0..n {
                let at = |i: u32, j: u32| first + i * (n + 1) + j;
                let (a, b, c, d) = (at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1));
                triangles.extend([[a, b, c], [a, c, d]]);
            }
        }
    }
    let import = ImportMesh {
        name: None,
        vertices,
        triangles,
        keep_position: true,
        kind: ImportKind::Mesh,
        separate: false,
        ..Default::default()
    };
    doc.execute(&Command::ImportMesh(import)).unwrap().created[0]
}

#[test]
fn a_large_mesh_is_looked_through_for_crossings_on_another_thread() {
    let mut doc = Document::new();
    let id = waves(&mut doc, 80);
    let body = doc.scene().body(id).unwrap().clone();
    assert!(body.cached().report_so_far().is_none(), "not known yet");
    assert!(!body.cached().is_closed(), "known at once");
    let found = body.cached().report();
    assert_eq!(body.cached().report_so_far(), Some(found));
    assert_eq!(found.crossings, 7);
    let cached = body.cached();
    let lines = cached.crossing_lines();
    assert!(lines.iter().flatten().all(|p| p.z.abs() < 1e-6));

    // A small one is looked through at once.
    let small = waves(&mut doc, 20);
    let small = doc.scene().body(small).unwrap().clone();
    assert_eq!(small.cached().report_so_far().unwrap().crossings, 2);

    // Moved, the lines are elsewhere: they are looked for again.
    let offset = [0.0, 0.0, 7.0];
    let ids = vec![id];
    let copy = false;
    doc.execute(&Command::Move(Move { ids, offset, copy }))
        .unwrap();
    let moved = doc.scene().body(id).unwrap();
    assert!(moved.cached().crossing_lines().is_empty());
    assert_eq!(moved.cached().report(), found);
    let cached = moved.cached();
    let lines = cached.crossing_lines();
    assert!(lines.iter().flatten().all(|p| (p.z - 7.0).abs() < 1e-6));

    // That there are none carries over.
    let id = cube(&mut doc);
    doc.scene().body(id).unwrap().cached().warm();
    let (ids, offset) = (vec![id], [1.0, 2.0, 3.0]);
    doc.execute(&Command::Move(Move { ids, offset, copy }))
        .unwrap();
    let moved = doc.scene().body(id).unwrap().cached();
    moved.pick(&Ray {
        origin: DVec3::ZERO,
        dir: DVec3::X,
    });
    assert!(moved.is_warm());
}
