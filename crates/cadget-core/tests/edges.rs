//! chamfer_edges and round_edges.

use std::f64::consts::PI;

use cadget_core::boolean::BooleanOp;
use cadget_core::command::{
    Boolean, ChamferEdges, ConvertBody, DrawCircle, DrawLine, DrawRectangle, PushPull, RoundEdges,
    ScaleFace,
};
use cadget_core::draw::default_circle_segments;
use cadget_core::{BodyKind, Command, CommandError, DVec3, Document, EntityId};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape {
    Chamfer,
    Round,
}
use Shape::*;

fn pull(doc: &mut Document, face: EntityId, distance: f64) -> Option<EntityId> {
    let out = doc.execute(&Command::PushPull(PushPull { face, distance }));
    out.unwrap().created.first().copied()
}

fn block(doc: &mut Document, corner: [f64; 3], size: [f64; 3]) -> EntityId {
    let sketch = Command::DrawRectangle(DrawRectangle {
        corner,
        width: size[0],
        depth: size[1],
        ..Default::default()
    });
    let face = doc.execute(&sketch).unwrap().created[0];
    pull(doc, face, size[2]).unwrap()
}

/// A prism on the ground.
fn prism(doc: &mut Document, outline: &[[f64; 2]], height: f64) -> EntityId {
    let ends = outline.iter().chain(&outline[..1]);
    let line = Command::DrawLine(DrawLine {
        points: ends.map(|[x, y]| [*x, *y, 0.0]).collect(),
    });
    doc.execute(&line).unwrap();
    let face = doc.scene().sketch.last().map(|s| s.id);
    pull(doc, face.unwrap(), height).unwrap()
}

fn cylinder(doc: &mut Document, center: [f64; 3], radius: f64, height: f64) -> EntityId {
    let circle = Command::DrawCircle(DrawCircle {
        center,
        radius,
        normal: None,
        segments: None,
    });
    let face = doc.execute(&circle).unwrap().created[0];
    pull(doc, face, height).unwrap()
}

fn combine(doc: &mut Document, op: BooleanOp, target: EntityId, tool: EntityId) {
    let c = Command::Boolean(Boolean {
        op,
        target,
        tool,
        also: Vec::new(),
        keep_tool: false,
        colors: Default::default(),
    });
    doc.execute(&c).unwrap();
}

fn try_shape(
    doc: &mut Document,
    shape: Shape,
    body: EntityId,
    size: f64,
    points: &[[f64; 3]],
) -> Result<(), CommandError> {
    let points = points.to_vec();
    let faces = Vec::new();
    let c = match shape {
        Chamfer => Command::ChamferEdges(ChamferEdges {
            body,
            size,
            points,
            faces,
        }),
        Round => Command::RoundEdges(RoundEdges {
            body,
            size,
            points,
            faces,
        }),
    };
    doc.execute(&c).map(|_| ())
}

/// Shapes the Edges, checks that the Body is Manifold and gives its volume.
fn shaped(doc: &mut Document, shape: Shape, body: EntityId, size: f64, points: &[[f64; 3]]) -> f64 {
    try_shape(doc, shape, body, size, points).unwrap_or_else(|e| panic!("{shape:?} {size}: {e}"));
    volume(doc, body)
}

fn volume(doc: &Document, id: EntityId) -> f64 {
    let body = doc.scene().body(id).unwrap();
    body.mesh.check_manifold().unwrap();
    let report = body.cached().report();
    assert!(report.is_manifold(), "{:?}", report.describe());
    for f in &body.mesh.faces {
        let (n, pts) = (body.mesh.face_normal(f), body.mesh.face_points(f));
        assert!(pts.iter().all(|p| (*p - pts[0]).dot(n).abs() < 1e-6));
    }
    body.mesh.volume()
}

fn faces(doc: &Document, id: EntityId) -> usize {
    doc.scene().body(id).unwrap().mesh.faces.len()
}

fn face(doc: &Document, id: EntityId, normal: DVec3) -> EntityId {
    let mesh = &doc.scene().body(id).unwrap().mesh;
    let found = |f: &&cadget_core::Face| mesh.face_normal(f).dot(normal) > 1.0 - 1e-9;
    mesh.faces.iter().find(found).unwrap().id
}

fn close(a: f64, b: f64, by: f64) {
    assert!((a - b).abs() < by, "{a} is not {b}");
}

/// The cross-section a rounding of an edge between Faces at right angles
/// takes, with the steps it really has.
fn corner_area(r: f64) -> f64 {
    let steps = (f64::from(default_circle_segments(r)) / 4.0).ceil();
    r * r - steps * r * r * (PI / 2.0 / steps).sin() / 2.0
}

/// How much an eighth of a ball may lack: its flat triangles lie up to
/// 0.02 mm inside.
fn ball_error(r: f64) -> f64 {
    0.02 * PI * r * r / 2.0
}

fn section(shape: Shape, size: f64) -> f64 {
    match shape {
        Chamfer => size * size / 2.0,
        Round => corner_area(size),
    }
}

const BOX: [f64; 3] = [30.0, 20.0, 10.0];
const FRONT: [f64; 3] = [15.0, 0.0, 10.0];
const SIDE: [f64; 3] = [0.0, 10.0, 10.0];
const UPRIGHT: [f64; 3] = [0.0, 0.0, 5.0];

fn the_box(doc: &mut Document) -> EntityId {
    block(doc, [0.0; 3], BOX)
}

#[test]
fn a_single_edge_runs_through_to_the_end_faces() {
    for shape in [Chamfer, Round] {
        let mut doc = Document::new();
        let b = the_box(&mut doc);
        let v = shaped(&mut doc, shape, b, 2.0, &[FRONT]);
        close(v, 6000.0 - section(shape, 2.0) * 30.0, 1e-9);
        if shape == Chamfer {
            assert_eq!(faces(&doc, b), 7);
        }
        assert!(doc.undo());
        close(volume(&doc, b), 6000.0, 1e-9);
    }
}

#[test]
fn two_edges_meet_in_a_mitre() {
    let mut doc = Document::new();
    let b = the_box(&mut doc);
    let v = shaped(&mut doc, Chamfer, b, 3.0, &[FRONT, SIDE]);
    close(v, 6000.0 - 4.5 * 50.0 + 27.0 / 3.0, 1e-9);
    assert_eq!(faces(&doc, b), 8);

    let mut doc = Document::new();
    let b = the_box(&mut doc);
    let v = shaped(&mut doc, Round, b, 3.0, &[FRONT, SIDE]);
    // Both strips take the same square at each height: the integral of
    // (r - sqrt(r² - z²))² over the radius.
    let both = 27.0 * (5.0 / 3.0 - PI / 2.0);
    close(v, 6000.0 - corner_area(3.0) * 50.0 + both, 0.1);
}

#[test]
fn three_edges_at_a_corner_give_a_triangle_or_a_piece_of_a_sphere() {
    let mut doc = Document::new();
    let b = the_box(&mut doc);
    let v = shaped(&mut doc, Chamfer, b, 3.0, &[FRONT, SIDE, UPRIGHT]);
    // In the 3 mm cube at the corner a sixth is left.
    close(
        v,
        6000.0 - 4.5 * (27.0 + 17.0 + 7.0) - 27.0 * 5.0 / 6.0,
        1e-9,
    );
    assert_eq!(faces(&doc, b), 6 + 3 + 1);
    let mesh = &doc.scene().body(b).unwrap().mesh;
    let triangle = mesh.faces.last().unwrap();
    let mut corners = mesh.face_points(triangle);
    corners.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    for (p, q) in corners
        .iter()
        .zip([[0.0, 3.0, 7.0], [3.0, 0.0, 7.0], [3.0, 3.0, 10.0]])
    {
        assert!(p.abs_diff_eq(DVec3::from_array(q), 1e-9), "{p}");
    }

    let mut doc = Document::new();
    let b = the_box(&mut doc);
    let v = shaped(&mut doc, Round, b, 3.0, &[FRONT, SIDE, UPRIGHT]);
    let corner = 27.0 * (1.0 - PI / 6.0);
    close(
        v,
        6000.0 - corner_area(3.0) * 51.0 - corner,
        ball_error(3.0),
    );
    // Every point of the corner is on the ball.
    let mesh = &doc.scene().body(b).unwrap().mesh;
    let center = DVec3::new(3.0, 3.0, 7.0);
    let mut on_ball = 0;
    for p in &mesh.vertices {
        if p.x < 3.0 - 1e-9 && p.y < 3.0 - 1e-9 && p.z > 7.0 + 1e-9 {
            close(p.distance(center), 3.0, 1e-9);
            on_ball += 1;
        }
    }
    assert!(on_ball > 20);
}

#[test]
fn all_edges_of_a_box() {
    let [l, w, h] = BOX;
    let d = 2.0;
    for (shape, corner) in [(Chamfer, 1.0 / 6.0), (Round, PI / 6.0)] {
        let mut doc = Document::new();
        let b = the_box(&mut doc);
        let v = shaped(&mut doc, shape, b, d, &[]);
        let inner = (l - 2.0 * d) + (w - 2.0 * d) + (h - 2.0 * d);
        let gone = section(shape, d) * 4.0 * inner + 8.0 * d.powi(3) * (1.0 - corner);
        close(
            v,
            l * w * h - gone,
            if shape == Chamfer {
                1e-9
            } else {
                8.0 * ball_error(d)
            },
        );
        if shape == Chamfer {
            assert_eq!(faces(&doc, b), 6 + 12 + 8);
        }
    }
}

/// A pyramid with a rectangular base, whose four Faces meet at the tip.
fn pyramid(doc: &mut Document, size: [f64; 3], tip: Option<[f64; 3]>) -> EntityId {
    let b = block(doc, [-size[0] / 2.0, -size[1] / 2.0, 0.0], size);
    let top = face(doc, b, DVec3::Z);
    let c = Command::ScaleFace(ScaleFace {
        face: top,
        factor: 0.0,
        center: tip,
    });
    doc.execute(&c).unwrap();
    b
}

#[test]
fn four_faces_at_a_corner() {
    // Square: one ball touches all four Faces. Long: it rolls along a line.
    // With the tip to one side nothing is symmetrical.
    for (size, tip) in [
        ([20.0, 20.0, 15.0], None),
        ([40.0, 20.0, 15.0], None),
        ([20.0, 40.0, 15.0], None),
        ([20.0, 24.0, 15.0], Some([3.0, 2.0, 15.0])),
    ] {
        for shape in [Chamfer, Round] {
            for all in [false, true] {
                let mut doc = Document::new();
                let b = pyramid(&mut doc, size, tip);
                let before = volume(&doc, b);
                let [x, y] = [size[0] / 2.0, size[1] / 2.0];
                let t = tip.unwrap_or([0.0, 0.0, size[2]]);
                let ridges = [[x, y], [-x, y], [-x, -y], [x, -y]]
                    .map(|[x, y]| [(x + t[0]) / 2.0, (y + t[1]) / 2.0, t[2] / 2.0]);
                let points: &[[f64; 3]] = if all { &[] } else { &ridges };
                let v = shaped(&mut doc, shape, b, 1.0, points);
                assert!(v < before && v > before * 0.9, "{size:?} {shape:?} {v}");
                let one = &ridges[..1];
                doc.undo();
                let v1 = shaped(&mut doc, shape, b, 1.0, one);
                assert!(v1 < before && v1 > v, "{size:?} {shape:?}: {v1}");
            }
        }
    }
}

#[test]
fn edges_that_are_not_square() {
    // A regular triangle: 60° at every upright edge.
    let h = 20.0 * 0.75_f64.sqrt();
    let outline = [[0.0, 0.0], [20.0, 0.0], [10.0, h]];
    let area = 10.0 * h;
    let mut doc = Document::new();
    let b = prism(&mut doc, &outline, 10.0);
    let v = shaped(&mut doc, Chamfer, b, 2.0, &[[0.0, 0.0, 5.0]]);
    close(
        v,
        area * 10.0 - 2.0 * 2.0 * 0.75_f64.sqrt() / 2.0 * 10.0,
        1e-9,
    );

    let mut doc = Document::new();
    let b = prism(&mut doc, &outline, 10.0);
    let v = shaped(&mut doc, Round, b, 2.0, &[[0.0, 0.0, 5.0]]);
    // Two right triangles from the corner to the center, less a third of a circle.
    let gone = 2.0 * 2.0 * 3.0_f64.sqrt() - PI * 4.0 / 3.0;
    close(v, (area - gone) * 10.0, 0.4);

    for shape in [Chamfer, Round] {
        let mut doc = Document::new();
        let b = prism(&mut doc, &outline, 10.0);
        let all = shaped(&mut doc, shape, b, 1.5, &[]);
        assert!(all < area * 10.0 && all > area * 8.0);
        // Two that meet at different angles, the third stays.
        let mut doc = Document::new();
        let b = prism(&mut doc, &outline, 10.0);
        shaped(
            &mut doc,
            shape,
            b,
            1.5,
            &[[0.0, 0.0, 5.0], [10.0, 0.0, 10.0]],
        );
    }
}

#[test]
fn a_mitre_where_the_walls_lean_differently() {
    // The top of this block meets its sides at four different angles.
    let mut doc = Document::new();
    let b = the_box(&mut doc);
    let c = Command::ScaleFace(ScaleFace {
        face: face(&doc, b, DVec3::Z),
        factor: 0.6,
        center: Some([20.0, 4.0, 10.0]),
    });
    doc.execute(&c).unwrap();
    let before = volume(&doc, b);
    for shape in [Chamfer, Round] {
        for size in [0.5, 1.0, 2.0, 3.0] {
            let c = |points: Vec<[f64; 3]>, faces| match shape {
                Chamfer => Command::ChamferEdges(ChamferEdges {
                    body: b,
                    size,
                    points,
                    faces,
                }),
                Round => Command::RoundEdges(RoundEdges {
                    body: b,
                    size,
                    points,
                    faces,
                }),
            };
            let top = face(&doc, b, DVec3::Z);
            doc.execute(&c(Vec::new(), vec![top])).unwrap();
            let v = volume(&doc, b);
            assert!(v < before && v > before * 0.8, "{shape:?} {size}: {v}");
            doc.undo();
        }
        shaped(&mut doc, shape, b, 1.0, &[]);
        doc.undo();
    }
}

const L: [[f64; 2]; 6] = [
    [0.0, 0.0],
    [30.0, 0.0],
    [30.0, 10.0],
    [10.0, 10.0],
    [10.0, 30.0],
    [0.0, 30.0],
];

#[test]
fn an_inner_edge_gains_material() {
    for shape in [Chamfer, Round] {
        let mut doc = Document::new();
        let b = prism(&mut doc, &L, 10.0);
        close(volume(&doc, b), 5000.0, 1e-9);
        let v = shaped(&mut doc, shape, b, 3.0, &[[10.0, 10.0, 5.0]]);
        close(v, 5000.0 + section(shape, 3.0) * 10.0, 1e-9);
    }
}

#[test]
fn the_rim_of_an_l_turns_its_inner_corner() {
    for shape in [Chamfer, Round] {
        let mut doc = Document::new();
        let b = prism(&mut doc, &L, 10.0);
        let v = shaped(
            &mut doc,
            shape,
            b,
            2.0,
            &[[20.0, 10.0, 10.0], [10.0, 20.0, 10.0]],
        );
        // The mitre of the inner corner adds what an outer one takes away.
        let both = match shape {
            Chamfer => 8.0 / 3.0,
            Round => 8.0 * (5.0 / 3.0 - PI / 2.0),
        };
        let by = if shape == Chamfer { 1e-9 } else { 0.05 };
        close(v, 5000.0 - section(shape, 2.0) * 40.0 - both, by);
        // The whole rim, then all edges, the upright inner one, too.
        doc.undo();
        let rim = L.iter().zip(L.iter().cycle().skip(1));
        let rim: Vec<[f64; 3]> = rim
            .map(|(a, b)| [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0, 10.0])
            .collect();
        shaped(&mut doc, shape, b, 2.0, &rim);
        doc.undo();
        let v = shaped(&mut doc, shape, b, 2.0, &[]);
        assert!(v < 5000.0 && v > 4400.0, "{v}");
    }
}

#[test]
fn a_block_on_a_plate_with_its_foot_and_everything() {
    let foot = [
        [20.0, 10.0, 5.0],
        [30.0, 20.0, 5.0],
        [20.0, 30.0, 5.0],
        [10.0, 20.0, 5.0],
    ];
    let make = |doc: &mut Document| {
        let top = block(doc, [10.0, 10.0, 5.0], [20.0, 20.0, 10.0]);
        let b = block(doc, [0.0; 3], [40.0, 40.0, 5.0]);
        combine(doc, BooleanOp::Union, b, top);
        b
    };
    for shape in [Chamfer, Round] {
        let mut doc = Document::new();
        let b = make(&mut doc);
        let v = shaped(&mut doc, shape, b, 2.0, &foot);
        let corner = match shape {
            Chamfer => 8.0 / 3.0,
            Round => 8.0 * (5.0 / 3.0 - PI / 2.0),
        };
        let by = if shape == Chamfer { 1e-9 } else { 0.2 };
        close(v, 12000.0 + section(shape, 2.0) * 80.0 + 4.0 * corner, by);
        doc.undo();
        shaped(&mut doc, shape, b, 2.0, &[]);
    }
}

#[test]
fn the_inside_of_a_pocket() {
    for shape in [Chamfer, Round] {
        let mut doc = Document::new();
        let b = block(&mut doc, [0.0; 3], [40.0, 30.0, 20.0]);
        let hole = block(&mut doc, [10.0, 5.0, 10.0], [20.0, 20.0, 15.0]);
        combine(&mut doc, BooleanOp::Subtract, b, hole);
        let empty = 24000.0 - 4000.0;
        let floor = [
            [20.0, 5.0, 10.0],
            [30.0, 15.0, 10.0],
            [20.0, 25.0, 10.0],
            [10.0, 15.0, 10.0],
        ];
        let uprights = [
            [10.0, 5.0, 15.0],
            [30.0, 5.0, 15.0],
            [30.0, 25.0, 15.0],
            [10.0, 25.0, 15.0],
        ];
        let inside = [floor, uprights].concat();
        let v = shaped(&mut doc, shape, b, 2.0, &inside);
        let corner = match shape {
            Chamfer => 1.0 - 1.0 / 6.0,
            Round => 1.0 - PI / 6.0,
        };
        let more = section(shape, 2.0) * (4.0 * 16.0 + 4.0 * 8.0) + 4.0 * 8.0 * corner;
        let by = if shape == Chamfer {
            1e-9
        } else {
            4.0 * ball_error(2.0)
        };
        close(v, empty + more, by);
        doc.undo();
        let v = shaped(&mut doc, shape, b, 1.0, &[]);
        assert!((v - empty).abs() < 300.0);
    }
}

/// Volume of a body of revolution under straight pieces (radius, height).
fn turned(profile: &[[f64; 2]], sides: f64) -> f64 {
    // The area of a regular polygon by its circumradius.
    let area = sides * (2.0 * PI / sides).sin() / 2.0;
    let cone = |w: &[[f64; 2]]| {
        let ([r, z], [s, y]) = (w[0], w[1]);
        (y - z) * (r * r + r * s + s * s) / 3.0
    };
    profile.windows(2).map(cone).sum::<f64>() * area
}

#[test]
fn a_cylinder_rim_is_one_edge() {
    let mut doc = Document::new();
    let b = cylinder(&mut doc, [0.0; 3], 10.0, 20.0);
    let sides = f64::from(default_circle_segments(10.0));
    let v = shaped(&mut doc, Chamfer, b, 2.0, &[[10.0, 0.0, 20.0]]);
    // 2 mm in from the flat sides is a little more at the corners.
    let r = 10.0 - 2.0 / (PI / sides).cos();
    close(
        v,
        turned(&[[10.0, 0.0], [10.0, 18.0], [r, 20.0]], sides),
        1e-6,
    );
    assert_eq!(faces(&doc, b), 2 + 2 * sides as usize);
    doc.undo();
    let v = shaped(&mut doc, Round, b, 3.0, &[[10.0, 0.0, 20.0]]);
    // By Pappus: the cut section times the way of its middle.
    let area = 9.0 * (1.0 - PI / 4.0);
    let middle = 10.0 - (10.0 - 3.0 * PI) / (4.0 - PI);
    let gone = area * 2.0 * PI * middle;
    let whole = turned(&[[10.0, 0.0], [10.0, 20.0]], sides);
    assert!((whole - v - gone).abs() < 4.0, "{} {gone}", whole - v);
    doc.undo();
    shaped(&mut doc, Round, b, 3.0, &[]);
}

#[test]
fn the_rim_of_a_hole_is_one_edge() {
    let mut doc = Document::new();
    let b = block(&mut doc, [-20.0, -20.0, 0.0], [40.0, 40.0, 10.0]);
    let pin = cylinder(&mut doc, [0.0, 0.0, -5.0], 5.0, 20.0);
    combine(&mut doc, BooleanOp::Subtract, b, pin);
    let before = volume(&doc, b);
    let sides = f64::from(default_circle_segments(5.0));
    let v = shaped(&mut doc, Chamfer, b, 2.0, &[[5.0, 0.0, 10.0]]);
    let r = 5.0 + 2.0 / (PI / sides).cos();
    let gone = turned(&[[5.0, 8.0], [r, 10.0]], sides) - turned(&[[5.0, 8.0], [5.0, 10.0]], sides);
    close(v, before - gone, 1e-6);
    doc.undo();
    for shape in [Chamfer, Round] {
        shaped(
            &mut doc,
            shape,
            b,
            2.0,
            &[[5.0, 0.0, 10.0], [-5.0, 0.0, 0.0]],
        );
        doc.undo();
        shaped(&mut doc, shape, b, 2.0, &[]);
        doc.undo();
    }
}

#[test]
fn a_blind_hole_with_a_round_floor() {
    let mut doc = Document::new();
    let b = block(&mut doc, [-20.0, -20.0, 0.0], [40.0, 40.0, 10.0]);
    let pin = cylinder(&mut doc, [0.0, 0.0, 4.0], 6.0, 20.0);
    combine(&mut doc, BooleanOp::Subtract, b, pin);
    let before = volume(&doc, b);
    for shape in [Chamfer, Round] {
        let v = shaped(&mut doc, shape, b, 2.0, &[[6.0, 0.0, 4.0]]);
        assert!(v > before);
        doc.undo();
    }
}

#[test]
fn a_rim_goes_around_rounded_corners() {
    let mut doc = Document::new();
    let b = the_box(&mut doc);
    let uprights = [
        [0.0, 0.0, 5.0],
        [30.0, 0.0, 5.0],
        [30.0, 20.0, 5.0],
        [0.0, 20.0, 5.0],
    ];
    shaped(&mut doc, Round, b, 4.0, &uprights);
    let count = faces(&doc, b);
    for shape in [Chamfer, Round] {
        let v = shaped(&mut doc, shape, b, 2.0, &[FRONT]);
        assert!(v < 6000.0);
        assert!(faces(&doc, b) >= count + 4 + 4 * 6, "the whole rim");
        doc.undo();
    }
}

#[test]
fn a_line_across_the_rim_does_not_matter() {
    for (x0, x1) in [(12.0, 12.0), (12.0, 15.0)] {
        for shape in [Chamfer, Round] {
            let mut doc = Document::new();
            let b = the_box(&mut doc);
            let line = Command::DrawLine(DrawLine {
                points: vec![[x0, 0.0, 10.0], [x1, 20.0, 10.0]],
            });
            doc.execute(&line).unwrap();
            assert_eq!(faces(&doc, b), 7, "the top is split");
            let v = shaped(&mut doc, shape, b, 2.0, &[[5.0, 0.0, 10.0]]);
            close(v, 6000.0 - section(shape, 2.0) * 30.0, 1e-9);
        }
    }
}

#[test]
fn too_large_is_refused_and_changes_nothing() {
    let mut doc = Document::new();
    let b = the_box(&mut doc);
    let rod = cylinder(&mut doc, [50.0, 0.0, 0.0], 5.0, 20.0);
    let before = doc.scene().clone();
    let rim: &[[f64; 3]] = &[[55.0, 0.0, 20.0]];
    for shape in [Chamfer, Round] {
        for (body, size, points) in [
            (b, 10.0, &[FRONT][..]),
            (b, 25.0, &[FRONT]),
            (b, 5.0, &[]),
            (b, 6.0, &[]),
            (b, 60.0, &[]),
            (rod, 5.0, rim),
            (rod, 7.0, rim),
            (rod, 12.0, rim),
            (b, 0.0, &[]),
            (b, -1.0, &[]),
            (b, f64::NAN, &[]),
        ] {
            let e = try_shape(&mut doc, shape, body, size, points).unwrap_err();
            assert!(matches!(e, CommandError::Invalid(_)), "{e}");
            assert_eq!(*doc.scene(), before, "{shape:?} {size}");
        }
        let v = shaped(&mut doc, shape, b, 9.9, &[FRONT]);
        assert!(v < 6000.0);
        doc.undo();
        shaped(&mut doc, shape, b, 4.9, &[]);
        doc.undo();
        shaped(&mut doc, shape, rod, 4.9, rim);
        doc.undo();
    }
}

#[test]
fn a_strip_does_not_run_into_a_hole_nearby() {
    let mut doc = Document::new();
    let b = block(&mut doc, [-20.0, -20.0, 0.0], [40.0, 40.0, 10.0]);
    let pin = cylinder(&mut doc, [0.0, -15.0, -5.0], 3.0, 20.0);
    combine(&mut doc, BooleanOp::Subtract, b, pin);
    for shape in [Chamfer, Round] {
        shaped(&mut doc, shape, b, 1.9, &[[-10.0, -20.0, 10.0]]);
        doc.undo();
        assert!(try_shape(&mut doc, shape, b, 2.5, &[[-10.0, -20.0, 10.0]]).is_err());
    }
    // Nor into something inside the body that touches no picked edge.
    let mut doc = Document::new();
    let b = block(&mut doc, [0.0; 3], [20.0; 3]);
    let hollow = block(&mut doc, [1.0; 3], [18.0; 3]);
    combine(&mut doc, BooleanOp::Subtract, b, hollow);
    for shape in [Chamfer, Round] {
        assert!(try_shape(&mut doc, shape, b, 6.0, &[[10.0, 0.0, 20.0]]).is_err());
        shaped(&mut doc, shape, b, 1.5, &[[10.0, 0.0, 20.0]]);
        doc.undo();
    }
}

#[test]
fn what_cannot_be_named_is_refused() {
    let mut doc = Document::new();
    let b = the_box(&mut doc);
    let e = try_shape(&mut doc, Round, b, 1.0, &[[15.0, 10.0, 10.0]]).unwrap_err();
    assert!(e.to_string().contains("no sharp edge at 15, 10, 10"), "{e}");
    let c = Command::RoundEdges(RoundEdges {
        body: b,
        size: 1.0,
        points: Vec::new(),
        faces: vec![EntityId(9999)],
    });
    assert!(matches!(doc.execute(&c), Err(CommandError::NotFound(_))));
    let mesh = Command::ConvertBody(ConvertBody {
        id: b,
        to: BodyKind::Mesh,
    });
    doc.execute(&mesh).unwrap();
    let e = try_shape(&mut doc, Round, b, 1.0, &[]).unwrap_err();
    assert!(e.to_string().contains("convert_body"), "{e}");
}

/// A rod whose side is cut flat at `x`.
fn d_rod(doc: &mut Document, radius: f64, x: f64) -> EntityId {
    let rod = cylinder(doc, [0.0; 3], radius, 20.0);
    let off = block(doc, [x, -50.0, -5.0], [50.0, 100.0, 40.0]);
    combine(doc, BooleanOp::Subtract, rod, off);
    rod
}

#[test]
fn a_rim_whose_mitre_swallows_a_piece_of_the_arc() {
    for x in [-1.0, 0.77, 1.5, 3.1] {
        for size in [0.3, 1.0, 1.5] {
            let mut doc = Document::new();
            let b = d_rod(&mut doc, 5.0, x);
            let before = volume(&doc, b);
            for shape in [Chamfer, Round] {
                let v = shaped(
                    &mut doc,
                    shape,
                    b,
                    size,
                    &[[-5.0, 0.0, 20.0], [x, 0.0, 20.0]],
                );
                let mesh = &doc.scene().body(b).unwrap().mesh;
                let chord = 2.0 * (25.0 - x * x).sqrt();
                let round = 5.0 * (2.0 * PI - 2.0 * (x / 5.0).acos());
                let most = section(shape, size) * (chord + round);
                assert!(
                    v < before && v > before - most - 0.5,
                    "{x} {size} {shape:?}"
                );
                assert!(mesh.vertices.iter().all(|p| p.x < x + 1e-9));
                doc.undo();
            }
        }
    }
}

#[test]
fn rounding_a_rim_after_the_uprights_gives_the_same_corners() {
    let uprights = [
        [0.0, 0.0, 5.0],
        [30.0, 0.0, 5.0],
        [30.0, 20.0, 5.0],
        [0.0, 20.0, 5.0],
    ];
    for size in [2.0, 3.0] {
        let mut doc = Document::new();
        let b = the_box(&mut doc);
        shaped(&mut doc, Round, b, 2.0, &uprights);
        let rounded = volume(&doc, b);
        let v = shaped(&mut doc, Round, b, size, &[FRONT]);
        assert!(v < rounded);
        if size == 2.0 {
            let gone = corner_area(2.0) * (2.0 * (26.0 + 16.0) + 4.0 * 8.0);
            let corners = 4.0 * 8.0 * (1.0 - PI / 6.0);
            close(v, 6000.0 - gone - corners, 0.6);
        }
    }
}

#[test]
fn an_outer_and_an_inner_edge_need_the_third() {
    let mut doc = Document::new();
    let b = prism(&mut doc, &L, 10.0);
    let (rim, inner) = ([20.0, 10.0, 10.0], [10.0, 10.0, 5.0]);
    let e = try_shape(&mut doc, Round, b, 1.0, &[rim, inner]).unwrap_err();
    assert!(e.to_string().contains("pick the third edge"), "{e}");
    let other = [10.0, 20.0, 10.0];
    let v = shaped(&mut doc, Round, b, 1.0, &[rim, inner, other]);
    assert!(v < 5000.0);
}

#[test]
fn faces_name_their_edges() {
    let mut doc = Document::new();
    let b = the_box(&mut doc);
    let top = face(&doc, b, DVec3::Z);
    let c = Command::ChamferEdges(ChamferEdges {
        body: b,
        size: 1.0,
        points: vec![UPRIGHT],
        faces: vec![top],
    });
    doc.execute(&c).unwrap();
    // Four strips around the top, one upright and the triangle between them.
    assert_eq!(faces(&doc, b), 6 + 5 + 1);
    volume(&doc, b);
}

#[test]
fn what_a_mitre_left_sharp_can_be_done_later() {
    let floor = [
        [15.0, 0.0, 0.0],
        [30.0, 10.0, 0.0],
        [15.0, 20.0, 0.0],
        [0.0, 10.0, 0.0],
    ];
    for first in [Chamfer, Round] {
        for shape in [Chamfer, Round] {
            let mut doc = Document::new();
            let b = the_box(&mut doc);
            let before = shaped(&mut doc, first, b, 2.0, &floor);
            // Beside a rounding the strips are narrow, and more would swallow some.
            let sizes: &[f64] = if first == Chamfer {
                &[0.2, 0.5]
            } else {
                &[0.2]
            };
            for &size in sizes {
                let v = shaped(&mut doc, shape, b, size, &[UPRIGHT]);
                assert!(v < before, "{first:?} {shape:?}");
                doc.undo();
            }
        }
    }
}

/// A block behind a wall at `y`, which leans over by `lean` per mm of height
/// from `z` on. Its other sides are far away.
fn wall(doc: &mut Document, y: f64, z: f64, lean: f64) -> EntityId {
    let at = |to: f64| y + lean * (to - z);
    let outline = [
        [at(-4.0), -4.0],
        [70.0, -4.0],
        [70.0, 25.0],
        [at(25.0), 25.0],
        [at(-4.0), -4.0],
    ];
    let line = Command::DrawLine(DrawLine {
        points: outline.map(|[y, z]| [-60.0, y, z]).to_vec(),
    });
    doc.execute(&line).unwrap();
    let face = doc.scene().sketch.last().unwrap().id;
    let b = pull(doc, face, 120.0).unwrap();
    if (doc.scene().body(b).unwrap().mesh.vertices.iter()).any(|p| p.x < -61.0) {
        doc.undo();
        return pull(doc, face, -120.0).unwrap();
    }
    b
}

/// What stands at the wall: the rim of a rod, the foot of one on a plate, or
/// the rim of a hole through a plate.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Around {
    Rim,
    Foot,
    Hole,
}

/// The body with its round edge not yet shaped, 10 mm high, a point on that
/// edge and its height.
fn round_edge(doc: &mut Document, kind: Around, r: f64) -> (EntityId, [f64; 3], f64) {
    let rod = cylinder(doc, [0.0; 3], r, 10.0);
    let (b, z) = match kind {
        Around::Rim => (rod, 10.0),
        Around::Foot => {
            let plate = block(doc, [-80.0, -80.0, -3.0], [160.0, 160.0, 3.0]);
            combine(doc, BooleanOp::Union, plate, rod);
            (plate, 0.0)
        }
        Around::Hole => {
            let plate = block(doc, [-80.0, -80.0, 0.0], [160.0, 160.0, 10.0]);
            combine(doc, BooleanOp::Subtract, plate, rod);
            (plate, 10.0)
        }
    };
    (b, [0.0, -r, z], z)
}

/// Shapes the edge where it ends at walls and compares with the whole edge
/// shaped before the walls came. Gives the volume that changed and by how much
/// it differs.
fn at_walls(
    kind: Around,
    r: f64,
    [y, lean]: [f64; 2],
    shape: Shape,
    size: f64,
) -> Result<[f64; 2], String> {
    let mut doc = Document::new();
    let (b, at, z) = round_edge(&mut doc, kind, r);
    let block = wall(&mut doc, y, z, lean);
    combine(&mut doc, BooleanOp::Union, b, block);
    let before = volume(&doc, b);
    let old = doc.scene().body(b).unwrap().mesh.clone();
    try_shape(&mut doc, shape, b, size, &[at]).map_err(|e| e.to_string())?;
    let v = volume(&doc, b);
    // Only pieces of the round side that lie between the edge and a slanted
    // wall may vanish.
    let mesh = &doc.scene().body(b).unwrap().mesh;
    for f in &old.faces {
        let n = old.face_normal(f);
        assert!(
            mesh.faces.iter().any(|g| g.id == f.id) || (lean != 0.0 && n.z.abs() < 1e-9),
            "{kind:?} {y} {lean} {shape:?} {size}: lost {n}"
        );
    }

    let mut doc = Document::new();
    let (b, at, z) = round_edge(&mut doc, kind, r);
    shaped(&mut doc, shape, b, size, &[at]);
    let block = wall(&mut doc, y, z, lean);
    combine(&mut doc, BooleanOp::Union, b, block);
    Ok([(v - before).abs(), (v - volume(&doc, b)).abs()])
}

#[test]
fn a_round_edge_runs_on_into_a_wall() {
    // Most of these were refused: the last piece of arc is short.
    for k in [0, 7, 16, 25, 48] {
        let y = -8.0 + 16.0 * f64::from(k) / 59.0 + 0.0137;
        for kind in [Around::Rim, Around::Foot] {
            for size in [0.3, 2.0] {
                for shape in [Chamfer, Round] {
                    let what = format!("{kind:?} {y} {shape:?} {size}");
                    let [change, off] = at_walls(kind, 10.0, [y, 0.0], shape, size)
                        .unwrap_or_else(|e| panic!("{what}: {e}"));
                    // The part of the rim inside the wall is not known: where
                    // the strips come out of it, they go straight on.
                    let by = match (kind, y < 0.0) {
                        (Around::Rim, true) | (Around::Foot, false) => 1e-6,
                        _ => 0.01 * change,
                    };
                    assert!(change > 0.0 && off < by, "{what}: {change} {off}");
                }
            }
        }
    }
}

#[test]
fn a_round_edge_runs_on_into_a_slanted_wall() {
    for lean in [-1.0, -0.3, 0.3] {
        for y in [-3.1, 0.84] {
            for size in [0.3, 2.0] {
                for shape in [Chamfer, Round] {
                    for kind in [Around::Rim, Around::Hole] {
                        let what = format!("{kind:?} {y} {lean} {shape:?} {size}");
                        let [change, off] = at_walls(kind, 10.0, [y, lean], shape, size)
                            .unwrap_or_else(|e| panic!("{what}: {e}"));
                        assert!(off < 0.005 * change, "{what}: {change} {off}");
                    }
                }
            }
        }
    }
}

#[test]
fn round_edges_of_any_radius_run_on_into_a_wall() {
    for (r, sizes) in [(2.0, [0.2, 0.6]), (5.0, [0.5, 1.5]), (30.0, [1.0, 5.0])] {
        for y in [-0.31, 0.38] {
            for lean in [0.0, 0.3] {
                for size in sizes {
                    for shape in [Chamfer, Round] {
                        let what = format!("{r} {y} {lean} {shape:?} {size}");
                        let [change, off] = at_walls(Around::Rim, r, [y * r, lean], shape, size)
                            .unwrap_or_else(|e| panic!("{what}: {e}"));
                        assert!(off < 0.005 * change, "{what}: {change} {off}");
                    }
                }
            }
        }
    }
}

#[test]
fn half_a_rim_at_a_wall_loses_half() {
    // A wall through the axis halves a rod with an even number of sides.
    let r = 5.0;
    let sides = f64::from(default_circle_segments(r));
    assert_eq!(sides % 2.0, 0.0);
    for turn in [0.01, 0.03, 0.06] {
        let mut doc = Document::new();
        let rod = cylinder(&mut doc, [0.0, 0.0, 2.0], r, 8.0);
        let (s, c) = f64::sin_cos(turn);
        let corners = [[-30.0, 0.0], [30.0, 0.0], [30.0, 30.0], [-30.0, 30.0]];
        let turned_by = corners.map(|[x, y]| [x * c - y * s, x * s + y * c]);
        let b = prism(&mut doc, &turned_by, 20.0);
        combine(&mut doc, BooleanOp::Union, b, rod);
        let before = volume(&doc, b);
        for size in [0.3, 1.0, 2.0] {
            let v = shaped(&mut doc, Chamfer, b, size, &[[0.0, -r, 10.0]]);
            let top = r - size / (PI / sides).cos();
            let whole = [[r, 10.0 - size], [r, 10.0]];
            let cut = [[r, 10.0 - size], [top, 10.0]];
            let gone = turned(&whole, sides) - turned(&cut, sides);
            close(before - v, gone / 2.0, 1e-6);
            doc.undo();
        }
    }
}

#[test]
fn a_rim_between_two_walls() {
    // The rod sticks out on both sides of a gap; each of its rims ends at one
    // wall and at the other.
    for (y, lean) in [(3.3, 0.0), (4.1, 0.3), (2.7, -0.3)] {
        for size in [0.3, 1.0, 2.0] {
            for shape in [Chamfer, Round] {
                let walls = |doc: &mut Document, b: EntityId| {
                    let one = wall(doc, y, 10.0, lean);
                    combine(doc, BooleanOp::Union, b, one);
                    let other = block(doc, [-50.0, -60.0, -5.0], [100.0, 55.1, 28.0]);
                    combine(doc, BooleanOp::Union, b, other);
                };
                let rims = [[9.99, 0.4, 10.0], [-9.99, 0.4, 10.0]];
                let mut doc = Document::new();
                let b = cylinder(&mut doc, [0.0; 3], 10.0, 10.0);
                walls(&mut doc, b);
                let before = volume(&doc, b);
                let v = shaped(&mut doc, shape, b, size, &rims);
                let mut doc = Document::new();
                let b = cylinder(&mut doc, [0.0; 3], 10.0, 10.0);
                shaped(&mut doc, shape, b, size, &rims[..1]);
                walls(&mut doc, b);
                let off = (v - volume(&doc, b)).abs();
                let what = format!("{y} {lean} {shape:?} {size}");
                assert!(v < before && off < 0.02 * (before - v), "{what}: {off}");
            }
        }
    }
}

#[test]
fn a_rim_at_a_wall_can_be_too_large() {
    // The rod stands out of the wall by 2 mm, or by less at the height.
    for (y, lean, good, bad) in [(-8.0, 0.0, 1.9, 2.1), (-7.0, 0.3, 2.9, 3.1)] {
        for shape in [Chamfer, Round] {
            let what = format!("{y} {lean} {shape:?}");
            let fits = at_walls(Around::Rim, 10.0, [y, lean], shape, good);
            assert!(fits.is_ok(), "{what}: {fits:?}");
            for size in [bad, 5.0, 9.0] {
                let e = at_walls(Around::Rim, 10.0, [y, lean], shape, size).unwrap_err();
                assert!(e.contains("too large"), "{what} {size}: {e}");
            }
        }
    }
    let mut doc = Document::new();
    let (b, at, z) = round_edge(&mut doc, Around::Rim, 10.0);
    let block = wall(&mut doc, -8.0, z, 0.0);
    combine(&mut doc, BooleanOp::Union, b, block);
    let before = doc.scene().clone();
    try_shape(&mut doc, Round, b, 3.0, &[at]).unwrap_err();
    assert_eq!(*doc.scene(), before);
}

#[test]
fn a_rounded_block_and_all_edges_at_a_wall() {
    // The upright edges are round, and the wall takes most of one of them.
    for shape in [Chamfer, Round] {
        let mut doc = Document::new();
        let b = the_box(&mut doc);
        shaped(&mut doc, Round, b, 4.0, &[UPRIGHT, [30.0, 0.0, 5.0]]);
        let block = wall(&mut doc, 0.45, 10.0, 0.0);
        combine(&mut doc, BooleanOp::Union, b, block);
        let before = volume(&doc, b);
        let v = shaped(&mut doc, shape, b, 0.4, &[[15.0, 0.0, 10.0]]);
        assert!(v < before, "{shape:?}");
    }
}
