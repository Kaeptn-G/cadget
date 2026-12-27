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
