//! Repair of meshes that are not Manifold, and taking apart files with
//! several parts.

use std::collections::HashMap;

use cadget_core::boolean::BooleanOp;
use cadget_core::command::{
    Boolean, ConvertBody, Cut, ImportKind, ImportMesh, MakeGroup, Move, Repair, Separate,
};
use cadget_core::import::TriMesh;
use cadget_core::{Body, BodyKind, Command, CommandError, DVec3, Document, EntityId};

fn v(x: f64, y: f64, z: f64) -> DVec3 {
    DVec3::new(x, y, z)
}

/// Triangles without shared vertices, like STL.
#[derive(Clone, Default)]
struct Soup(Vec<[DVec3; 3]>);

impl Soup {
    /// A flat rectangle from `o` along `a` and `b` in `n` × `m` cells, facing a × b.
    fn sheet(o: DVec3, a: DVec3, b: DVec3, n: usize, m: usize) -> Self {
        let p = |i: usize, j: usize| o + a * i as f64 / n as f64 + b * j as f64 / m as f64;
        let cells = (0..n).flat_map(|i| (0..m).map(move |j| (i, j)));
        Soup(
            cells
                .flat_map(|(i, j)| {
                    let [q, r, s, t] = [p(i, j), p(i + 1, j), p(i + 1, j + 1), p(i, j + 1)];
                    [[q, r, s], [q, s, t]]
                })
                .collect(),
        )
    }

    /// The six sides of a box in `n` × `n` cells each: bottom, top, front,
    /// back, left, right.
    fn sides(o: DVec3, size: DVec3, n: usize) -> [Soup; 6] {
        let (x, y, z) = (DVec3::X * size.x, DVec3::Y * size.y, DVec3::Z * size.z);
        [
            Self::sheet(o, y, x, n, n),
            Self::sheet(o + z, x, y, n, n),
            Self::sheet(o, x, z, n, n),
            Self::sheet(o + y, z, x, n, n),
            Self::sheet(o, z, y, n, n),
            Self::sheet(o + x, y, z, n, n),
        ]
    }

    fn cuboid(o: DVec3, size: DVec3, n: usize) -> Self {
        Self::join(Self::sides(o, size, n))
    }

    fn join(all: impl IntoIterator<Item = Soup>) -> Self {
        Soup(all.into_iter().flat_map(|s| s.0).collect())
    }

    /// The other way round.
    fn turned(mut self) -> Self {
        self.0.iter_mut().for_each(|t| t.swap(1, 2));
        self
    }

    /// A ball of `rows` × 2·`rows` quads.
    fn ball(center: DVec3, r: f64, rows: usize) -> Self {
        let step = std::f64::consts::PI / rows as f64;
        let p = |i: usize, j: usize| {
            let (a, b) = (step * i as f64, step * (j % (2 * rows)) as f64);
            // Both poles are one point.
            let flat = if i.is_multiple_of(rows) { 0.0 } else { a.sin() };
            center + v(flat * b.cos(), flat * b.sin(), a.cos()) * r
        };
        let mut out = Vec::new();
        for i in 0..rows {
            for j in 0..2 * rows {
                let [a, b, c, d] = [p(i, j), p(i + 1, j), p(i + 1, j + 1), p(i, j + 1)];
                if i + 1 < rows {
                    out.push([a, b, c]);
                }
                if i > 0 {
                    out.push([a, c, d]);
                }
            }
        }
        Soup(out)
    }

    /// The walls around a round pocket or disc in `n` steps, facing out.
    fn walls(center: DVec3, r: f64, height: f64, n: usize) -> Self {
        let p = ring(center, r, n);
        let up = DVec3::Z * height;
        Soup(
            (0..n)
                .flat_map(|i| {
                    let (a, b) = (p[i], p[(i + 1) % n]);
                    [[a, b, b + up], [a, b + up, a + up]]
                })
                .collect(),
        )
    }

    /// A disc facing up, all triangles from its middle, or from its first
    /// point.
    fn disc(center: DVec3, r: f64, n: usize, from_middle: bool) -> Self {
        let p = ring(center, r, n);
        Soup(match from_middle {
            true => (0..n).map(|i| [center, p[i], p[(i + 1) % n]]).collect(),
            false => (1..n - 1).map(|i| [p[0], p[i], p[i + 1]]).collect(),
        })
    }

    /// The area between two circles in one plane, facing up.
    fn annulus(center: DVec3, r: f64, outer: f64, n: usize) -> Self {
        let (p, q) = (ring(center, r, n), ring(center, outer, n));
        Soup(
            (0..n)
                .flat_map(|i| {
                    let j = (i + 1) % n;
                    [[p[i], q[i], q[j]], [p[i], q[j], p[j]]]
                })
                .collect(),
        )
    }

    fn command(&self, separate: bool) -> Command {
        let vertices = self.0.iter().flatten().map(|p| p.to_array()).collect();
        let n = self.0.len() as u32;
        Command::ImportMesh(ImportMesh {
            name: Some("file".into()),
            vertices,
            triangles: (0..n).map(|i| [3 * i, 3 * i + 1, 3 * i + 2]).collect(),
            keep_position: true,
            kind: ImportKind::Auto,
            separate,
        })
    }
}

fn ring(center: DVec3, r: f64, n: usize) -> Vec<DVec3> {
    (0..n)
        .map(|i| {
            let a = std::f64::consts::TAU * i as f64 / n as f64;
            center + v(a.cos(), a.sin(), 0.0) * r
        })
        .collect()
}

fn area(n: usize, r: f64) -> f64 {
    let n = n as f64;
    0.5 * n * r * r * (std::f64::consts::TAU / n).sin()
}

fn import(soup: &Soup) -> (Document, EntityId) {
    let mut doc = Document::new();
    let id = doc.execute(&soup.command(false)).unwrap().created[0];
    (doc, id)
}

fn body(doc: &Document, id: EntityId) -> &Body {
    doc.scene().body(id).unwrap()
}

#[track_caller]
fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-3 * b.abs().max(1.0), "{a} is not {b}");
}

/// Repairs `soup` and checks that it is Manifold then, with `volume`.
#[track_caller]
fn mended(soup: &Soup, volume: f64) -> (Document, EntityId) {
    let (mut doc, id) = import(soup);
    assert!(body(&doc, id).mesh.check_manifold().is_err(), "is broken");
    doc.execute(&Command::Repair(Repair { id })).unwrap();
    let b = body(&doc, id);
    assert_eq!(b.cached().report().describe(), None);
    close(b.mesh.volume(), volume);
    (doc, id)
}

/// Repairs `soup` and returns how many places are left.
fn left(soup: &Soup) -> (usize, usize) {
    let (mut doc, id) = import(soup);
    doc.execute(&Command::Repair(Repair { id })).unwrap();
    let b = body(&doc, id);
    (b.cached().problem_places().len(), b.mesh.faces.len())
}

fn separate(doc: &mut Document, id: EntityId) -> Vec<EntityId> {
    let cmd = Command::Separate(Separate { ids: vec![id] });
    doc.execute(&cmd).unwrap().created
}

fn volumes(doc: &Document, ids: &[EntityId]) -> Vec<f64> {
    let round = |v: f64| (v * 100.0).round() / 100.0;
    let volume = |id: &EntityId| round(body(doc, *id).mesh.volume());
    ids.iter().map(volume).collect()
}

/// A round box with a floor 2 mm thick, and an inlay 0.4 mm deep in the
/// floor's underside. Both have the walls and the ceiling of the pocket, the
/// ceiling divided alike or not.
fn with_inlay(n: usize, alike: bool) -> (Soup, f64, f64) {
    let o = DVec3::ZERO;
    let top = o + DVec3::Z * 0.4;
    let base = Soup::join([
        Soup::annulus(o, 5.0, 10.0, n).turned(),
        Soup::walls(o, 5.0, 0.4, n).turned(),
        Soup::disc(top, 5.0, n, true).turned(),
        Soup::walls(o, 10.0, 2.0, n),
        Soup::disc(o + DVec3::Z * 2.0, 10.0, n, true),
    ]);
    let inlay = Soup::join([
        Soup::disc(o, 5.0, n, true).turned(),
        Soup::walls(o, 5.0, 0.4, n),
        Soup::disc(top, 5.0, n, alike),
    ]);
    let small = area(n, 5.0) * 0.4;
    let large = area(n, 10.0) * 2.0 - small;
    (Soup::join([base, inlay]), large, small)
}

#[test]
fn an_inlay_is_kept_apart_from_its_box() {
    for alike in [true, false] {
        let (soup, large, small) = with_inlay(400, alike);
        let (doc, id) = import(&soup);
        let before = body(&doc, id).mesh.manifold_report();
        assert_eq!(before.open_edges, 0);
        assert!(before.overshared_edges >= 800, "{before:?}");
        let (mut doc, id) = mended(&soup, large + small);
        assert_eq!(body(&doc, id).mesh.faces.len(), soup.0.len());

        let made = separate(&mut doc, id);
        assert_eq!(volumes(&doc, &made[1..]), volumes_of([large, small]));
    }
}

fn volumes_of<const N: usize>(v: [f64; N]) -> Vec<f64> {
    v.map(|v| (v * 100.0).round() / 100.0).to_vec()
}

#[test]
fn a_repaired_body_with_touching_parts_goes_on_working() {
    let (soup, large, small) = with_inlay(48, true);
    let (mut doc, id) = mended(&soup, large + small);
    let repaired = body(&doc, id).mesh.clone();
    // Repairing it again changes nothing.
    doc.execute(&Command::Repair(Repair { id })).unwrap();
    assert!(std::sync::Arc::ptr_eq(&repaired, &body(&doc, id).mesh));

    doc.execute(&Command::Move(Move {
        ids: vec![id],
        offset: [1.0 / 3.0, 7.7, 0.1],
        copy: false,
    }))
    .unwrap();
    assert!(body(&doc, id).mesh.check_manifold().is_ok());

    // Through a project file.
    let text = serde_json::to_string(doc.scene()).unwrap();
    let mut doc = Document::from_scene(serde_json::from_str(&text).unwrap());
    assert!(body(&doc, id).mesh.check_manifold().is_ok());

    // As an Editable Body the flat sides are Faces again.
    let to = BodyKind::Editable;
    doc.execute(&Command::ConvertBody(ConvertBody { id, to }))
        .unwrap();
    assert_eq!(body(&doc, id).mesh.faces.len(), 3 + 96 + 2 + 48);
    close(body(&doc, id).mesh.volume(), large + small);

    // A cut through both, and a boolean.
    let mut cut = doc.clone();
    let parts = cut
        .execute(&Command::Cut(Cut {
            ids: vec![id],
            point: [1.0 / 3.0, 7.7, 0.0],
            normal: Some([1.0, 0.2, 0.0]),
            pins: None,
        }))
        .unwrap();
    let both = volumes(&cut, &[id, parts.created[0]]);
    close(both.iter().sum(), large + small);

    let block = Soup::cuboid(v(0.0, 0.0, -1.0), v(50.0, 50.0, 10.0), 1);
    let tool = doc.execute(&block.command(false)).unwrap().created[0];
    doc.execute(&Command::Boolean(Boolean {
        op: BooleanOp::Subtract,
        target: id,
        tool,
        also: vec![],
        keep_tool: false,
    }))
    .unwrap();
    assert!(body(&doc, id).mesh.check_manifold().is_ok());
}

#[test]
fn boxes_touching_at_a_side_an_edge_or_a_strip_come_apart() {
    let one = Soup::cuboid(DVec3::ZERO, DVec3::splat(10.0), 2);
    for at in [v(10.0, 0.0, 0.0), v(10.0, 10.0, 0.0), v(10.0, 5.0, 5.0)] {
        let two = Soup::cuboid(at, DVec3::splat(10.0), 2);
        let (mut doc, id) = mended(&Soup::join([one.clone(), two.clone()]), 2000.0);
        let made = separate(&mut doc, id);
        assert_eq!(volumes(&doc, &made[1..]), [1000.0, 1000.0], "{at}");
        // Without a repair before.
        let (mut doc, id) = import(&Soup::join([one.clone(), two]));
        let made = separate(&mut doc, id);
        assert_eq!(volumes(&doc, &made[1..]), [1000.0, 1000.0], "{at}");
        assert!(
            made[1..]
                .iter()
                .all(|b| body(&doc, *b).kind == BodyKind::Editable)
        );
    }
}

#[test]
fn eight_boxes_around_a_corner_come_apart() {
    let all = (0..8).map(|i| {
        let at = v((i & 1) as f64, (i >> 1 & 1) as f64, (i >> 2) as f64) * 5.0;
        Soup::cuboid(at, DVec3::splat(5.0), 1)
    });
    let (mut doc, id) = mended(&Soup::join(all), 1000.0);
    let made = separate(&mut doc, id);
    assert_eq!(volumes(&doc, &made[1..]), [125.0; 8]);
}

#[test]
fn walls_inside_and_fins_are_dropped() {
    let cube = Soup::sides(DVec3::ZERO, DVec3::splat(10.0), 2);
    // Both ways round: nothing says how a wall in the solid must face.
    for wall in [false, true] {
        let mut wall_at = Soup::sheet(v(5.0, 0.0, 0.0), DVec3::Y * 10.0, DVec3::Z * 10.0, 2, 2);
        if wall {
            wall_at = wall_at.turned();
        }
        let soup = Soup::join(cube.iter().cloned().chain([wall_at]));
        let (doc, id) = mended(&soup, 1000.0);
        assert_eq!(body(&doc, id).mesh.faces.len(), 48);
    }
    // Walls that cross each other.
    let cross = [
        Soup::sheet(v(5.0, 0.0, 0.0), DVec3::Y * 10.0, DVec3::Z * 10.0, 2, 2),
        Soup::sheet(v(0.0, 5.0, 0.0), DVec3::X * 10.0, DVec3::Z * 10.0, 2, 2),
    ];
    mended(&Soup::join(cube.iter().cloned().chain(cross)), 1000.0);
    // Fins outside and inside, on the lines of the grid, and a brim.
    let fin = Soup::sheet(v(5.0, 0.0, 10.0), DVec3::Y * 10.0, DVec3::Z * 3.0, 2, 1);
    let inner = Soup::sheet(v(5.0, 0.0, 10.0), DVec3::Y * 10.0, DVec3::Z * -3.0, 2, 1);
    let twice = Soup::join([fin.clone(), fin.clone().turned()]);
    for extra in [fin, inner, twice] {
        let soup = Soup::join(cube.iter().cloned().chain([extra]));
        let (doc, id) = mended(&soup, 1000.0);
        assert_eq!(body(&doc, id).mesh.faces.len(), 48);
    }
}

#[test]
fn a_loose_wall_inside_is_dropped() {
    let cube = Soup::cuboid(DVec3::ZERO, DVec3::splat(10.0), 2);
    let loose = Soup::sheet(v(4.0, 1.0, 1.0), DVec3::Y * 8.0, DVec3::Z * 8.0, 1, 1);
    let (doc, id) = mended(&Soup::join([cube, loose]), 1000.0);
    assert_eq!(body(&doc, id).mesh.faces.len(), 48);
}

#[test]
fn a_side_that_is_there_twice_is_dropped_once() {
    let mut sides = Soup::sides(DVec3::ZERO, DVec3::splat(10.0), 1).to_vec();
    // The same top with the other diagonal.
    let (a, b) = (v(0.0, 0.0, 10.0), v(10.0, 10.0, 10.0));
    let (c, d) = (v(10.0, 0.0, 10.0), v(0.0, 10.0, 10.0));
    sides.push(Soup(vec![[c, b, d], [c, d, a]]));
    let (doc, id) = mended(&Soup::join(sides), 1000.0);
    assert_eq!(body(&doc, id).mesh.faces.len(), 12);
}

#[test]
fn missing_sides_come_back() {
    let sides = Soup::sides(DVec3::ZERO, DVec3::splat(10.0), 3);
    for k in 0..6 {
        let some = sides.iter().enumerate().filter(|(i, _)| *i != k);
        mended(&Soup::join(some.map(|(_, s)| s.clone())), 1000.0);
    }
}

#[test]
fn a_missing_ring_between_two_circles_is_filled_as_a_ring() {
    let n = 500;
    let (o, top) = (DVec3::ZERO, DVec3::Z * 8.0);
    let tube = [
        Soup::walls(o, 10.0, 8.0, n),
        Soup::walls(o, 6.0, 8.0, n).turned(),
    ];
    let volume = (area(n, 10.0) - area(n, 6.0)) * 8.0;
    mended(&Soup::join(tube.clone()), volume);
    let one = tube.into_iter().chain([Soup::annulus(top, 6.0, 10.0, n)]);
    mended(&Soup::join(one), volume);
}

#[test]
fn holes_with_thousands_of_edges_are_filled_fast() {
    let n = 5000;
    let o = DVec3::ZERO;
    let cup = Soup::join([
        Soup::walls(o, 50.0, 10.0, n),
        Soup::disc(o, 50.0, n, true).turned(),
    ]);
    let start = std::time::Instant::now();
    mended(&cup, area(n, 50.0) * 10.0);
    // The straight sides of a box, many points on each.
    let mut sides = Soup::sides(o, DVec3::splat(10.0), 1);
    sides[1] = Soup::default();
    for (i, a, b) in [(2, 0.0, 0.0), (3, 10.0, 0.0)] {
        // Front and back get their upper edge in many pieces.
        let m = 2000;
        let p = |k: usize| v(10.0 * k as f64 / m as f64, a, 10.0);
        let mut fan: Vec<[DVec3; 3]> = (0..m).map(|k| [v(b, a, 0.0), p(k + 1), p(k)]).collect();
        fan.push([v(0.0, a, 0.0), v(10.0, a, 0.0), v(10.0, a, 10.0)]);
        sides[i] = if a == 0.0 {
            Soup(fan)
        } else {
            Soup(fan).turned()
        };
    }
    mended(&Soup::join(sides), 1000.0);
    assert!(start.elapsed().as_secs() < 30);
}

#[test]
fn a_hole_around_a_corner_is_filled_without_overlaps() {
    // A piece of a tube's wall is missing over three quarters of the way round.
    let n = 40;
    let o = DVec3::ZERO;
    let wall = |z: f64| Soup::walls(o + DVec3::Z * z, 10.0, 3.0, n);
    let mut middle = wall(3.0);
    middle.0.drain(..2 * 30);
    let soup = Soup::join([
        Soup::disc(o, 10.0, n, true).turned(),
        wall(0.0),
        middle,
        wall(6.0),
        Soup::disc(DVec3::Z * 9.0, 10.0, n, true),
    ]);
    let (mut doc, id) = import(&soup);
    doc.execute(&Command::Repair(Repair { id })).unwrap();
    let b = body(&doc, id);
    let volume = b.mesh.volume();
    let whole = area(n, 10.0) * 9.0;
    // Filled along the wall, or left open; never a mess.
    if b.mesh.check_manifold().is_ok() {
        assert!(
            volume > 0.6 * whole && volume < 1.05 * whole,
            "{volume} of {whole}"
        );
    } else {
        assert_eq!(b.cached().problem_places().len(), 1);
    }
}

#[test]
fn a_crack_where_one_side_has_a_point_more_closes() {
    let mut sides = Soup::sides(DVec3::ZERO, DVec3::splat(10.0), 1);
    // The top meets the front with a point in the middle of the edge.
    let p = |x: f64, y: f64| v(x, y, 10.0);
    sides[1] = Soup(vec![
        [p(0.0, 0.0), p(5.0, 0.0), p(0.0, 10.0)],
        [p(5.0, 0.0), p(10.0, 10.0), p(0.0, 10.0)],
        [p(5.0, 0.0), p(10.0, 0.0), p(10.0, 10.0)],
    ]);
    mended(&Soup::join(sides), 1000.0);
}

#[test]
fn what_would_be_a_guess_stays_and_is_counted() {
    // A single sheet has no inside.
    let sheet = Soup::sheet(DVec3::ZERO, DVec3::X * 10.0, DVec3::Y * 10.0, 3, 3);
    assert_eq!(left(&sheet), (1, 18));
    // Beside a box it stays as well: two sheets are two places.
    let cube = Soup::cuboid(v(20.0, 0.0, 0.0), DVec3::splat(10.0), 1);
    let other = Soup::sheet(v(0.0, 20.0, 0.0), DVec3::X * 10.0, DVec3::Y * 10.0, 1, 1);
    let soup = Soup::join([sheet, cube.clone(), other]);
    assert_eq!(left(&soup), (2, 18 + 12 + 2));
    // The agent hears where.
    let (doc, _) = import(&soup);
    let places = &doc.scene().summary()["bodies"][0]["problem_places"];
    assert_eq!(places["count"], 2);
    assert_eq!(
        places["largest"][0]["max"],
        serde_json::json!([10.0, 10.0, 0.0])
    );
}

#[test]
fn a_manifold_body_stays_as_it_is() {
    let two = Soup::join([
        Soup::ball(DVec3::ZERO, 10.0, 12),
        Soup::ball(v(5.0, 0.0, 0.0), 10.0, 12), // overlapping, which is fine
    ]);
    let (mut doc, id) = import(&two);
    let before = body(&doc, id).mesh.clone();
    doc.execute(&Command::Repair(Repair { id })).unwrap();
    assert!(std::sync::Arc::ptr_eq(&before, &body(&doc, id).mesh));
}

#[test]
fn a_ring_that_touches_itself_becomes_manifold() {
    // Four boxes around a square hole share only edges with the next one but
    // one; as one Body with the inner sides left out it is a ring whose
    // corners meet: here two boxes joined by a third, touching along an edge.
    let cells = [(0, 0), (1, 1), (1, 2), (0, 2), (-1, 2), (-1, 1), (-1, 0)];
    let has = |x: i32, y: i32| cells.contains(&(x, y));
    let mut soup = Soup::default();
    for (x, y) in cells {
        let sides = Soup::sides(v(x as f64, y as f64, 0.0) * 10.0, DVec3::splat(10.0), 1);
        let shown = [
            true,
            true,
            !has(x, y - 1),
            !has(x, y + 1),
            !has(x - 1, y),
            !has(x + 1, y),
        ];
        let keep = sides.into_iter().zip(shown).filter(|(_, s)| *s);
        soup.0.extend(keep.flat_map(|(s, _)| s.0));
    }
    let (mut doc, id) = mended(&soup, 7000.0);
    let cmd = Command::Separate(Separate { ids: vec![id] });
    assert!(doc.execute(&cmd).is_err(), "it is one part");
}

/// A box with a hollow, in which a smaller box lies loose.
fn rattle() -> Soup {
    Soup::join([
        Soup::cuboid(DVec3::ZERO, DVec3::splat(20.0), 1),
        Soup::cuboid(DVec3::splat(5.0), DVec3::splat(10.0), 1).turned(),
        Soup::cuboid(DVec3::splat(7.0), DVec3::splat(2.0), 1),
        Soup::cuboid(v(30.0, 0.0, 0.0), DVec3::splat(3.0), 1),
    ])
}

#[test]
fn a_cavity_belongs_to_its_part() {
    // The file may be inside out as a whole.
    for soup in [rattle(), rattle().turned()] {
        let (mut doc, id) = import(&soup);
        assert_eq!(volumes(&doc, &[id]), [8000.0 - 1000.0 + 8.0 + 27.0]);
        let made = separate(&mut doc, id);
        assert_eq!(volumes(&doc, &made[1..]), [7000.0, 8.0, 27.0]);
        let Command::ImportMesh(c) = soup.command(false) else {
            unreachable!()
        };
        assert_eq!(c.part_count(), 3);
    }
}

#[test]
fn a_part_that_fills_a_cavity_exactly_is_kept() {
    let core = Soup::cuboid(DVec3::splat(5.0), DVec3::splat(10.0), 2);
    let outer = Soup::cuboid(DVec3::ZERO, DVec3::splat(20.0), 2);
    let soup = Soup::join([outer, core.clone().turned(), core.clone()]);
    let (mut doc, id) = mended(&soup, 8000.0);
    let made = separate(&mut doc, id);
    assert_eq!(volumes(&doc, &made[1..]), [7000.0, 1000.0]);
    // But a box drawn from both sides is one box.
    let (doc, id) = import(&Soup::join([core.clone(), core.turned()]));
    assert_eq!(volumes(&doc, &[id]), [1000.0]);
}

#[test]
fn an_import_can_be_separated_at_once() {
    let mut doc = Document::new();
    let out = doc.execute(&rattle().command(true)).unwrap();
    let scene = doc.scene();
    let group = scene.group(out.created[0]).unwrap();
    assert_eq!(
        (group.name.as_str(), &group.children[..]),
        ("file", &out.created[1..])
    );
    let names: Vec<&str> = scene.bodies.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(names, ["file 1", "file 2", "file 3"]);
    let (lo, _) = body(&doc, out.created[3]).mesh.bounds();
    assert_eq!(lo, v(30.0, 0.0, 0.0), "it keeps its place");
    assert!(doc.undo() && !doc.can_undo());

    // One part is one Body without a Group.
    let one = Soup::cuboid(DVec3::ZERO, DVec3::ONE, 1).command(true);
    let out = doc.execute(&one).unwrap();
    assert_eq!(out.created.len(), 1);
    assert_eq!(body(&doc, out.created[0]).name, "file");
    assert!(doc.scene().groups.is_empty());
}

#[test]
fn separating_replaces_the_body_in_its_group() {
    let (mut doc, id) = import(&rattle());
    let single = doc
        .execute(&Soup::cuboid(DVec3::ZERO, DVec3::ONE, 1).command(false))
        .unwrap()
        .created[0];
    let ids = vec![id, single];
    let outer = doc
        .execute(&Command::Group(MakeGroup { ids, name: None }))
        .unwrap()
        .created[0];
    let out = doc
        .execute(&Command::Separate(Separate { ids: vec![outer] }))
        .unwrap();
    assert_eq!(out.removed, [id]);
    let made = &out.created;
    let scene = doc.scene();
    assert_eq!(scene.group(outer).unwrap().children, [made[0], single]);
    assert_eq!(scene.group(made[0]).unwrap().children, made[1..]);
    scene.validate().unwrap();

    let again = Command::Separate(Separate { ids: vec![single] });
    let before = doc.scene().clone();
    assert!(matches!(doc.execute(&again), Err(CommandError::Invalid(_))));
    assert_eq!(*doc.scene(), before);
}

#[test]
fn an_editable_body_keeps_its_faces_when_separated() {
    let two = Soup::join([
        Soup::cuboid(DVec3::ZERO, DVec3::splat(10.0), 2),
        Soup::cuboid(v(20.0, 0.0, 0.0), DVec3::splat(5.0), 2),
    ]);
    let (mut doc, id) = import(&two);
    assert_eq!(body(&doc, id).kind, BodyKind::Editable);
    let faces: Vec<EntityId> = body(&doc, id).mesh.faces.iter().map(|f| f.id).collect();
    let made = separate(&mut doc, id);
    let after = made[1..].iter().flat_map(|b| &body(&doc, *b).mesh.faces);
    let mut after: Vec<EntityId> = after.map(|f| f.id).collect();
    after.sort();
    assert_eq!(after.len(), 12);
    assert!(faces.iter().all(|f| after.contains(f)));
}

/// Random blocks of cells, touching in every way: each Edge must end up with
/// two triangles, and nothing may be lost.
#[test]
fn random_heaps_of_boxes_are_repaired() {
    let mut seed = 7u64;
    let mut random = |n: u64| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 33) % n
    };
    for round in 0..200 {
        let mut cells: HashMap<[i32; 3], u64> = HashMap::new();
        for x in 0..3 {
            for y in 0..3 {
                for z in 0..3 {
                    // 0 is empty; cells of one number are one part, if joined.
                    cells.insert([x, y, z], random(4));
                }
            }
        }
        let mut soup = Soup::default();
        let mut count = 0;
        for (&[x, y, z], &part) in cells.iter().filter(|(_, p)| **p > 0) {
            count += 1;
            let at = v(x as f64, y as f64, z as f64) * 4.0;
            let same = |d: [i32; 3]| cells.get(&[x + d[0], y + d[1], z + d[2]]) == Some(&part);
            let dirs = [
                [0, 0, -1],
                [0, 0, 1],
                [0, -1, 0],
                [0, 1, 0],
                [-1, 0, 0],
                [1, 0, 0],
            ];
            for (side, d) in Soup::sides(at, DVec3::splat(4.0), 1).into_iter().zip(dirs) {
                if !same(d) {
                    soup.0.extend(side.0);
                }
            }
        }
        if count == 0 {
            continue;
        }
        let (mut doc, id) = import(&soup);
        doc.execute(&Command::Repair(Repair { id })).unwrap();
        let b = body(&doc, id);
        assert_eq!(b.cached().report().describe(), None, "round {round}");
        close(b.mesh.volume(), 64.0 * count as f64);
    }
}

#[test]
fn a_mesh_alone_can_be_repaired() {
    let mesh = TriMesh {
        vertices: vec![DVec3::ZERO, DVec3::X, DVec3::Y, DVec3::Z],
        triangles: vec![[0, 2, 1], [0, 1, 3], [1, 2, 3]],
    };
    assert!(mesh.repaired().is_closed());
}

/// Holes at random in two balls and in a box with its inlay: all of them
/// are filled, and the shape stays what it was.
#[test]
fn random_holes_are_filled() {
    let mut seed = 3u64;
    let mut random = |n: usize| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 33) as usize % n
    };
    for round in 0..60 {
        let (mut soup, volume) = if round % 2 == 0 {
            let balls = [v(0.0, 0.0, 0.0), v(25.0, 0.0, 0.0)].map(|c| Soup::ball(c, 10.0, 24));
            (Soup::join(balls), f64::NAN)
        } else {
            let (soup, large, small) = with_inlay(60, round % 4 == 1);
            (soup, large + small)
        };
        let volume = if volume.is_nan() {
            let (doc, id) = import(&soup);
            body(&doc, id).mesh.volume()
        } else {
            volume
        };
        for _ in 0..1 + random(4) {
            soup.0.remove(random(soup.0.len()));
        }
        let (mut doc, id) = import(&soup);
        doc.execute(&Command::Repair(Repair { id })).unwrap();
        let b = body(&doc, id);
        assert_eq!(b.cached().report().describe(), None, "round {round}");
        let off = (b.mesh.volume() - volume).abs() / volume;
        assert!(off < 0.01, "round {round}: {off}");
    }
}
