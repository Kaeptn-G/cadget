//! How the app copes with a large mesh: a sphere of 1.3 million triangles.
//! Run with
//! `cargo test --release -p cadget-app bench -- --ignored --nocapture`.

use std::time::Instant;

use cadget_core::command::{DrawCircle, ImportKind, ImportMesh, Move, PushPull};
use cadget_core::inference::{Constraint, Query, hovered_circle_centers, infer};
use cadget_core::sight::Eye;
use cadget_core::{Command, DVec3, Document, Ray};
use cadget_render::{BodyCache, Highlight, Palette, body_draws, body_geometry};
use glam::DVec2;

/// An icosphere of radius `r`, subdivided `n` times: 20·4ⁿ triangles.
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

fn time<T>(label: &str, f: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let out = f();
    eprintln!(
        "{label:<44} {:>9.1} ms",
        start.elapsed().as_secs_f64() * 1e3
    );
    out
}

#[test]
#[ignore = "benchmark; run in release with --ignored --nocapture"]
fn a_million_triangles() {
    let (vertices, triangles) = sphere(50.0, 8);
    eprintln!("{} triangles", triangles.len());
    let mut doc = Document::new();
    let id = time("import (auto: becomes a Mesh Body)", || {
        doc.execute(&Command::ImportMesh(ImportMesh {
            name: None,
            vertices,
            triangles,
            keep_position: false,
            kind: ImportKind::Auto,
            separate: false,
            ..Default::default()
        }))
        .unwrap()
        .created[0]
    });
    let scene = doc.scene().clone();
    let ray = Ray {
        origin: DVec3::new(3.0, 4.0, 500.0),
        dir: DVec3::NEG_Z,
    };
    time("pick (cold: builds the BVH)", || scene.pick(&ray).unwrap());
    time("pick (warm)", || scene.pick(&ray).unwrap());
    let to_screen = |p: DVec3| Some(DVec2::new(p.x, -p.y) * 10.0);
    let q = Query {
        ray,
        cursor: DVec2::new(30.0, -40.0),
        to_screen: &to_screen,
        radius_px: 8.0,
        start: None,
        constraint: Constraint::None,
        snap: true,
        exclude: &[],
        section: None,
        cut: None,
        eye: Some(Eye::Towards(DVec3::Z)),
    };
    time("inference", || infer(&scene, &q).unwrap());
    let mut cache = BodyCache::default();
    let build = |b: &cadget_core::Body| body_geometry(b, &Palette::light()).indices.len();
    let body = scene.body(id).unwrap();
    time("triangles (cold)", || body.cached().triangles().len());
    time("feature edges (cold)", || {
        body.cached().feature_edges().0.len()
    });
    time("looking for crossings (cold)", || {
        assert_eq!(body.cached().report().crossings, 0)
    });
    time("body geometry (vertices)", || {
        assert_eq!(cache.sync(scene.visible_bodies(), build), 1)
    });
    time("manifold report (cold)", || {
        scene.body(id).unwrap().cached().report()
    });

    // What every frame does once nothing changes.
    let frame = Instant::now();
    let shown = time("frame: scene copy", || doc.scene().clone());
    let draws = time("frame: body draws", || {
        body_draws(&shown, &Highlight::default(), &Palette::light())
    });
    time("frame: body geometry (cached)", || {
        assert_eq!(cache.sync(shown.bodies.iter(), build), 0)
    });
    time("frame: outliner tree", || crate::outliner::tree(&shown));
    eprintln!(
        "{:<44} {:>9.1} ms ({} draws)",
        "frame total",
        frame.elapsed().as_secs_f64() * 1e3,
        draws.len()
    );

    time("move (executed: transforms every vertex)", || {
        doc.execute(&Command::Move(Move {
            ids: vec![id],
            offset: [10.0, 0.0, 0.0],
            copy: false,
        }))
        .unwrap()
    });
    let moved = doc.scene().body(id).unwrap().clone();
    time("after move: feature edges (carried over)", || {
        moved.cached().feature_edges().0.len()
    });
    time("after move: body geometry", || {
        assert_eq!(cache.sync(std::iter::once(&moved), build), 1)
    });
    time("after move: pick (rebuilds the BVH)", || {
        doc.scene().pick(&ray).unwrap()
    });
    time("undo", || assert!(doc.undo()));
}

#[test]
#[ignore = "benchmark; run in release with --ignored --nocapture"]
fn repairing_a_million_triangles() {
    use cadget_core::command::{Repair, Separate};
    // A ball that fills the hollow of a larger one, with holes in both: every
    // Edge of the ball is shared by four triangles.
    let (small, faces) = sphere(40.0, 7);
    let (large, _) = sphere(50.0, 7);
    let n = small.len() as u32;
    let turned = faces.iter().map(|&[a, b, c]| [a, c, b]);
    let around = faces.iter().map(|t| t.map(|i| i + n));
    let mut triangles: Vec<[u32; 3]> = faces.iter().copied().chain(turned).chain(around).collect();
    let mut i = 0u32;
    triangles.retain(|_| {
        i += 1;
        !i.is_multiple_of(10_007)
    });
    eprintln!("{} triangles", triangles.len());
    let mesh = ImportMesh {
        name: None,
        vertices: small.into_iter().chain(large).collect(),
        triangles,
        keep_position: true,
        kind: ImportKind::Auto,
        separate: false,
        ..Default::default()
    };
    time("count the parts, before an import asks", || {
        mesh.part_count()
    });
    let mut doc = Document::new();
    let import = Command::ImportMesh(mesh);
    let id = time("import", || doc.execute(&import).unwrap().created[0]);
    time("repair", || {
        doc.execute(&Command::Repair(Repair { id })).unwrap()
    });
    let body = doc.scene().body(id).unwrap();
    assert_eq!(body.cached().report().describe(), None);
    let ids = vec![id];
    let made = time("separate", || {
        doc.execute(&Command::Separate(Separate { ids })).unwrap()
    });
    assert_eq!(made.created.len(), 1 + 2);

    // A mesh with an open end: a hole with a hundred thousand Edges.
    let n = 100_000;
    let at = |i: u32, z: f64| {
        let a = std::f64::consts::TAU * i as f64 / n as f64;
        [a.cos() * 500.0, a.sin() * 500.0, z]
    };
    let cup = ImportMesh {
        name: None,
        vertices: (0..n)
            .flat_map(|i| [at(i, 0.0), at(i, 9.0)])
            .chain([[0.0; 3]])
            .collect(),
        triangles: (0..n)
            .flat_map(|i| {
                let j = (i + 1) % n;
                [
                    [2 * i, 2 * j, 2 * j + 1],
                    [2 * i, 2 * j + 1, 2 * i + 1],
                    [2 * n, 2 * j, 2 * i],
                ]
            })
            .collect(),
        keep_position: true,
        kind: ImportKind::Mesh,
        separate: false,
        ..Default::default()
    };
    let id = doc.execute(&Command::ImportMesh(cup)).unwrap().created[0];
    let body = doc.scene().body(id).unwrap().clone();
    time("look for crossings, 100 000 at one point", || {
        assert_eq!(body.cached().report().crossings, 0)
    });
    time("fill a hole of 100 000 edges", || {
        doc.execute(&Command::Repair(Repair { id })).unwrap()
    });
    let body = doc.scene().body(id).unwrap();
    assert_eq!(body.cached().report().describe(), None);

    // Two balls that overlap.
    let (mut vertices, faces) = sphere(50.0, 7);
    let n = vertices.len() as u32;
    vertices.extend(
        vertices
            .clone()
            .iter()
            .map(|[x, y, z]| [x + 60.0, y + 1.0, *z]),
    );
    let both = ImportMesh {
        name: None,
        vertices,
        triangles: (faces.iter().copied())
            .chain(faces.iter().map(|t| t.map(|i| i + n)))
            .collect(),
        keep_position: true,
        kind: ImportKind::Auto,
        separate: false,
        ..Default::default()
    };
    let id = doc.execute(&Command::ImportMesh(both)).unwrap().created[0];
    let body = doc.scene().body(id).unwrap().clone();
    time("look for crossings, two balls", || {
        assert_eq!(body.cached().report().crossings, 1)
    });
    time("unite two balls", || {
        doc.execute(&Command::Repair(Repair { id })).unwrap()
    });
    let body = doc.scene().body(id).unwrap();
    assert_eq!(body.cached().report().describe(), None);
}

/// Many Edges behind a large mesh, all within the capture radius: each is
/// tested for being visible, and none is.
#[test]
#[ignore = "benchmark; run in release with --ignored --nocapture"]
fn hidden_edges_behind_a_million_triangles() {
    let (vertices, triangles) = sphere(50.0, 8);
    let mut doc = Document::new();
    for i in 0..20 {
        let circle = DrawCircle {
            center: [25.0, 5.0, -10.0 - i as f64],
            radius: 10.0,
            segments: Some(200),
            ..Default::default()
        };
        let face = doc.execute(&Command::DrawCircle(circle)).unwrap().created[0];
        let distance = 0.5;
        doc.execute(&Command::PushPull(PushPull { face, distance }))
            .unwrap();
    }
    doc.execute(&Command::ImportMesh(ImportMesh {
        name: None,
        vertices,
        triangles,
        keep_position: true,
        kind: ImportKind::Auto,
        separate: false,
        ..Default::default()
    }))
    .unwrap();
    let scene = doc.scene();
    let ray = Ray {
        origin: DVec3::new(25.3, 5.4, 500.0),
        dir: DVec3::NEG_Z,
    };
    scene.pick(&ray).unwrap();
    for px_per_mm in [10.0, 2.0, 0.8] {
        let to_screen = |p: DVec3| Some(DVec2::new(p.x, -p.y) * px_per_mm);
        for eye in [None, Some(Eye::Towards(DVec3::Z))] {
            let q = Query {
                ray,
                cursor: DVec2::new(25.3, -5.4) * px_per_mm,
                to_screen: &to_screen,
                radius_px: 10.0,
                start: None,
                constraint: Constraint::None,
                snap: true,
                exclude: &[],
                section: None,
                cut: None,
                eye,
            };
            let label = format!("{px_per_mm} px/mm, hides: {}", eye.is_some());
            time(&label, || infer(scene, &q).unwrap());
            time("  centers", || hovered_circle_centers(scene, &q));
        }
    }
}

#[test]
#[ignore = "benchmark; run in release with --ignored --nocapture"]
fn threads_under_the_cursor() {
    use cadget_core::command::Thread;
    for (diameter, length) in [(10.0, 30.0), (20.0, 100.0)] {
        let mut doc = Document::new();
        let rod = Command::Thread(Thread {
            diameter,
            length,
            ..Default::default()
        });
        eprintln!("M{diameter} x {length}");
        let id = time("make the rod", || doc.execute(&rod).unwrap().created[0]);
        let scene = doc.scene();
        let body = scene.body(id).unwrap();
        time("triangles, edges, BVH", || body.cached().warm());
        time("render geometry", || body_geometry(body, &Palette::light()));
        let ray = Ray {
            origin: DVec3::new(0.3, -500.0, length / 2.0),
            dir: DVec3::Y,
        };
        scene.pick(&ray).unwrap();
        let to_screen = |p: DVec3| Some(DVec2::new(p.x, -p.z) * 8.0);
        let q = Query {
            ray,
            cursor: DVec2::new(0.3, -length / 2.0) * 8.0,
            to_screen: &to_screen,
            radius_px: 10.0,
            start: None,
            constraint: Constraint::None,
            snap: true,
            exclude: &[],
            section: None,
            cut: None,
            eye: Some(Eye::Towards(DVec3::NEG_Y)),
        };
        time("inference (first)", || infer(scene, &q).unwrap());
        time("inference", || infer(scene, &q).unwrap());
        time("centers", || hovered_circle_centers(scene, &q));
    }
}
