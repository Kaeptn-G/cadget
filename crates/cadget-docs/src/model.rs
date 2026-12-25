//! What the viewer in the browser draws: the steps of a tour as triangles
//! and edges, plus the app's own colours.

use std::collections::HashMap;

use cadget_core::glam::{DMat3, DQuat};
use cadget_core::mesh::polygon_normal;
use cadget_core::pins::PinSize;
use cadget_core::scene::Guide;
use cadget_core::section::Section;
use cadget_core::triangulate::{plane_basis, triangulate_with_holes};
use cadget_core::{Body, Command, DVec3, EntityId, FaceMesh, Scene, SketchFace};
use cadget_render::{Palette, body_geometry};
use serde::Serialize;

use crate::tour::{Shown, Tour};

/// Something to draw. Coordinates are flat lists of x, y, z in mm; each list
/// of triangles has its own colour.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Shape {
    pub points: Vec<f32>,
    /// Indices into `points`, three per triangle.
    pub body: Vec<u32>,
    /// Faces this step made or moved.
    pub changed: Vec<u32>,
    /// Cut material.
    pub section: Vec<u32>,
    pub sketch: Vec<u32>,
    /// Two indices into `points` per edge.
    pub edges: Vec<u32>,
    /// The same for the dashes of a guide.
    pub guides: Vec<u32>,
}

#[derive(Debug, Serialize)]
pub struct StepModel {
    pub title: String,
    pub view: String,
    /// Which `shapes` it starts with.
    pub start: Vec<usize>,
    pub moves: Vec<MoveModel>,
    /// The box around everything it shows.
    pub min: [f32; 3],
    pub max: [f32; 3],
}

/// One thing the reader does (see `tour::Move`) and what it leads to.
#[derive(Debug, Serialize)]
pub struct MoveModel {
    /// The tool's name in the toolbar.
    pub tool: Option<&'static str>,
    pub button: Option<String>,
    pub key: Option<String>,
    pub click: Option<[f64; 3]>,
    /// With Ctrl held.
    pub ctrl: bool,
    /// Which of `shapes` the click selects.
    pub selects: Option<usize>,
    #[serde(rename = "type")]
    pub typed: Option<String>,
    pub say: String,
    pub snap: Option<String>,
    pub shapes: Vec<usize>,
    pub change: Option<Change>,
}

/// How to get from the shapes before to those after a Command.
#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    /// An outline (two points per edge) grows out of `from`.
    Draw { from: [f32; 3], edges: Vec<f32> },
    /// These points of the shape come from where they are minus `by`.
    Stretch {
        shape: usize,
        points: Vec<u32>,
        by: [f32; 3],
    },
    /// The shape was elsewhere: its middle at `from` instead of `to`, turned
    /// by the quaternion `turn` (x, y, z, w) from how it is now.
    Place {
        shape: usize,
        from: [f32; 3],
        to: [f32; 3],
        turn: [f32; 4],
    },
}

#[derive(Debug, Serialize)]
pub struct Model {
    /// Shared by the steps that show the same thing.
    pub shapes: Vec<Shape>,
    pub steps: Vec<StepModel>,
    pub light: Colours,
    pub dark: Colours,
}

/// `#rrggbb` of what the viewer draws.
#[derive(Debug, Serialize)]
pub struct Colours {
    background: String,
    body: String,
    changed: String,
    section: String,
    sketch: String,
    edge: String,
    guide: String,
    grid: String,
    grid_major: String,
    axis_x: String,
    axis_y: String,
}

impl Colours {
    pub fn of(p: &Palette) -> Self {
        let css = |c: [f32; 4]| {
            let [r, g, b] = [c[0], c[1], c[2]].map(|v| (v * 255.0).round() as u8);
            format!("#{r:02x}{g:02x}{b:02x}")
        };
        let t = p.select[3];
        let changed = std::array::from_fn(|i| p.body[i] + (p.select[i] - p.body[i]) * t);
        Colours {
            background: css(p.background),
            body: css(p.body),
            changed: css(changed),
            section: css(p.section),
            sketch: css(p.sketch),
            edge: css(p.edge),
            guide: css(p.guide),
            grid: css(p.grid),
            grid_major: css(p.grid_major),
            axis_x: css(p.axes[0]),
            axis_y: css(p.axes[1]),
        }
    }
}

/// The normal of a Face's plane and its distance from the origin.
type Plane = (DVec3, f64);

/// A Body as the last step left it.
struct Before {
    planes: HashMap<EntityId, Plane>,
    volume: f64,
}

impl Before {
    fn of(b: &Body) -> Self {
        Before {
            planes: planes(&b.mesh),
            volume: b.cached().volume(),
        }
    }
}

fn planes(m: &FaceMesh) -> HashMap<EntityId, Plane> {
    m.faces
        .iter()
        .map(|f| {
            let n = m.face_normal(f);
            (f.id, (n, n.dot(m.vertices[f.outer[0] as usize])))
        })
        .collect()
}

fn same_plane(a: Plane, b: Plane) -> bool {
    a.0.distance(b.0) < 1e-6 && (a.1 - b.1).abs() < 1e-6
}

/// Collects shapes, each only once.
#[derive(Default)]
struct Shapes(Vec<Shape>);

impl Shapes {
    fn add(&mut self, shape: Shape) -> usize {
        self.0.iter().position(|s| *s == shape).unwrap_or_else(|| {
            self.0.push(shape);
            self.0.len() - 1
        })
    }

    /// The shapes of `shown`, with what differs from `before` pointed out,
    /// and for each Body, Sketch Face, loose Edge or guide which one it is.
    fn show(&mut self, shown: &Shown, before: &Scene) -> Vec<(EntityId, usize)> {
        let bodies = shown.scene.visible_bodies().map(|b| {
            let before = before.body(b.id).map(Before::of);
            (b.id, body_shape(b, before.as_ref(), shown.section.as_ref()))
        });
        let sketch = shown.scene.sketch.iter().map(|f| (f.id, sketch_shape(f)));
        let edges = (shown.scene.edges.iter()).map(|e| (e.id, line_shape(&[[e.a, e.b]], false)));
        let guides = (shown.scene.guides.iter()).map(|g| (g.id, line_shape(&dashes(g), true)));
        let all: Vec<_> = bodies.chain(sketch).chain(edges).chain(guides).collect();
        let mut out: Vec<_> = all.into_iter().map(|(id, s)| (id, self.add(s))).collect();
        if let Some(s) = &shown.section {
            // Marks, not things of the model: they have no id of their own.
            let none = EntityId(u64::MAX);
            out.extend((shown.pins.iter()).map(|p| (none, self.add(pin_shape(s, *p)))));
        }
        out
    }
}

fn shape_in(shown: &[(EntityId, usize)], id: EntityId) -> Option<usize> {
    Some(shown.iter().find(|(i, _)| *i == id)?.1)
}

fn only_shapes(shown: &[(EntityId, usize)]) -> Vec<usize> {
    shown.iter().map(|(_, i)| *i).collect()
}

pub fn model(tour: &Tour) -> Model {
    let mut shapes = Shapes::default();
    let mut steps = Vec::new();
    for s in &tour.steps {
        let mut last = shapes.show(&s.start_shown, &s.start);
        let start = only_shapes(&last);
        let (mut lo, mut hi) = (DVec3::INFINITY, DVec3::NEG_INFINITY);
        let mut cover = |scene: &Scene| {
            let bodies = scene.visible_bodies().flat_map(|b| &b.mesh.vertices);
            let edges = scene.edges.iter().flat_map(|e| [&e.a, &e.b]);
            let sketch = scene.sketch.iter().flat_map(|f| &f.outline);
            for p in bodies.chain(sketch).chain(edges) {
                lo = lo.min(*p);
                hi = hi.max(*p);
            }
        };
        cover(&s.start);
        let mut before = &s.start;
        let mut moves = Vec::new();
        for m in &s.moves {
            let now = &m.after.scene;
            let mut change = None;
            if m.command.is_some() || m.what.undo > 0 || m.what.section.is_some() || m.what.pin {
                last = shapes.show(&m.after, before);
                change = m
                    .command
                    .as_ref()
                    .and_then(|c| change_by(c, before, now, &last, &shapes.0));
                cover(now);
                before = now;
            }
            moves.push(MoveModel {
                tool: m.tool.map(|t| t.name),
                button: m.what.button.clone(),
                key: m.what.key.clone(),
                click: m.what.click,
                ctrl: m.what.ctrl,
                selects: m.selects.and_then(|id| shape_in(&last, id)),
                typed: m.what.typed.clone(),
                say: say(m),
                snap: m.what.snap.clone(),
                shapes: only_shapes(&last),
                change,
            });
        }
        if !lo.is_finite() {
            (lo, hi) = (DVec3::splat(-30.0), DVec3::splat(30.0));
        }
        steps.push(StepModel {
            title: s.title.clone(),
            view: s.view.clone(),
            start,
            moves,
            min: lo.as_vec3().to_array(),
            max: hi.as_vec3().to_array(),
        });
    }
    Model {
        shapes: shapes.0,
        steps,
        light: Colours::of(&Palette::light()),
        dark: Colours::of(&Palette::dark()),
    }
}

/// What to tell the reader to do.
pub fn say(m: &crate::tour::Done) -> String {
    match (&m.what.say, m.tool, &m.what.typed) {
        (Some(text), _, _) => text.clone(),
        (None, _, _) if m.what.button.is_some() => {
            format!("Click {}", m.what.button.as_deref().unwrap_or_default())
        }
        (None, Some(t), _) => format!("Press {} for {}", t.key, t.name),
        (None, None, Some(v)) => format!("Type {v}"),
        _ => String::new(),
    }
}

fn change_by(
    command: &Command,
    before: &Scene,
    now: &Scene,
    shown: &[(EntityId, usize)],
    shapes: &[Shape],
) -> Option<Change> {
    let shape_of = |id| shape_in(shown, id);
    let point = |p: DVec3| p.as_vec3().to_array().map(round);
    match command {
        Command::DrawCircle(_) | Command::DrawRectangle(_) => {
            let from = match command {
                Command::DrawCircle(c) => c.center,
                Command::DrawRectangle(c) => c.corner,
                _ => return None,
            };
            // The outline is that of the one Face there was not before.
            let sketch = now.sketch.iter().find(|f| !before.contains(f.id));
            let outline = match sketch {
                Some(f) => f.outline.clone(),
                None => now.bodies.iter().find_map(|b| {
                    let old = before.body(b.id)?;
                    let new = |f: &&cadget_core::Face| old.mesh.face_index(f.id).is_none();
                    Some(b.mesh.loop_points(&b.mesh.faces.iter().find(new)?.outer))
                })?,
            };
            let n = outline.len();
            Some(Change::Draw {
                from: point(DVec3::from_array(from)),
                edges: (0..n)
                    .flat_map(|i| [outline[i], outline[(i + 1) % n]])
                    .flat_map(point)
                    .collect(),
            })
        }
        Command::DrawLine(c) => Some(Change::Draw {
            from: point(DVec3::from_array(c.points[0])),
            edges: (c.points.windows(2).flatten())
                .flat_map(|p| point(DVec3::from_array(*p)))
                .collect(),
        }),
        Command::AddGuide(c) => {
            let guide = now.guides.iter().find(|g| !before.contains(g.id))?;
            Some(Change::Draw {
                from: point(DVec3::from_array(c.point)),
                edges: dashes(guide)
                    .into_iter()
                    .flatten()
                    .flat_map(point)
                    .collect(),
            })
        }
        Command::PushPull(p) => {
            let sketch = before.sketch.iter().find(|f| f.id == p.face);
            let (body, normal, old) = match sketch {
                Some(f) => {
                    let new = now.bodies.iter().find(|b| before.body(b.id).is_none())?;
                    (new, f.normal, f.loops().flatten().copied().collect())
                }
                None => {
                    let old = before.body_of_face(p.face)?;
                    let face = &old.mesh.faces[old.mesh.face_index(p.face)?];
                    let normal = old.mesh.face_normal(face);
                    (now.body(old.id)?, normal, old.mesh.vertices.clone())
                }
            };
            let points = (body.mesh.vertices.iter().enumerate())
                .filter(|(_, v)| !old.iter().any(|o: &DVec3| o.distance(**v) < 1e-6))
                .map(|(i, _)| i as u32)
                .collect();
            Some(Change::Stretch {
                shape: shape_of(body.id)?,
                points,
                by: point(normal * p.distance),
            })
        }
        Command::Move(_) | Command::Rotate(_) | Command::PlaceOnPlane(_) => {
            // One Body, unchanged but for its place, so its vertices correspond.
            // A copy comes from the Body it is a copy of.
            let copied = match command {
                Command::Move(c) if c.copy => c.ids.first(),
                Command::Rotate(c) if c.copy => c.ids.first(),
                _ => None,
            };
            let (new, old) = now.bodies.iter().find_map(|b| {
                let old = before.body(b.id).or_else(|| before.body(*copied?))?;
                (old.mesh.vertices != b.mesh.vertices).then_some((b, old))
            })?;
            let (from, to) = (&old.mesh.vertices, &new.mesh.vertices);
            if from.len() != to.len() {
                return None;
            }
            // Three corners of a Face make axes that turn with the Body.
            let ring = &new.mesh.faces[0].outer;
            let axes = |v: &[DVec3]| {
                let [a, b, c] =
                    [0, ring.len() / 3, 2 * ring.len() / 3].map(|i| v[ring[i] as usize]);
                let x = (b - a).normalize();
                let z = x.cross(c - a).normalize();
                DMat3::from_cols(x, z.cross(x), z)
            };
            let turn = DQuat::from_mat3(&(axes(from) * axes(to).transpose()));
            let middle = |v: &[DVec3]| v.iter().sum::<DVec3>() / v.len() as f64;
            Some(Change::Place {
                shape: shape_of(new.id).filter(|i| shapes[*i].points.len() == to.len() * 3)?,
                from: point(middle(from)),
                to: point(middle(to)),
                turn: turn.as_quat().to_array(),
            })
        }
        _ => None,
    }
}

/// Micrometres are plenty for a picture and keep the page small.
fn round(v: f32) -> f32 {
    (v * 1000.0).round() / 1000.0
}

fn body_shape(b: &Body, before: Option<&Before>, section: Option<&Section>) -> Shape {
    let g = body_geometry(b, &Palette::light());
    let now = planes(&b.mesh);
    // A Body that is new or was only moved needs no pointing out: a move
    // keeps its Faces and its volume.
    let before = before.filter(|o| {
        o.planes.len() != now.len()
            || now.keys().any(|id| !o.planes.contains_key(id))
            || (o.volume - b.cached().volume()).abs() > 1e-6 * o.volume
    });
    let changed = |id: &EntityId| {
        before.is_some_and(|o| o.planes.get(id).is_none_or(|p| !same_plane(*p, now[id])))
    };
    let cut = |id: &EntityId| {
        section.is_some_and(|s| {
            let (n, d) = now[id];
            same_plane((n, d), (s.normal, s.normal.dot(s.point)))
        })
    };
    // Lines come with positions, the very ones of the vertices.
    let index: HashMap<[u32; 3], u32> = (g.positions.iter().zip(0..))
        .map(|(p, i)| (p.map(f32::to_bits), i))
        .collect();
    let mut shape = Shape {
        points: g.positions.iter().flatten().map(|v| round(*v)).collect(),
        edges: g
            .lines
            .iter()
            .map(|v| index[&v.pos.map(f32::to_bits)])
            .collect(),
        ..Shape::default()
    };
    for (id, range) in g.faces.iter() {
        let list = if cut(&id) {
            &mut shape.section
        } else if section.is_none() && changed(&id) {
            &mut shape.changed
        } else {
            &mut shape.body
        };
        list.extend(&g.indices[range.start as usize..range.end as usize]);
    }
    shape
}

/// How far a guide is shown to both sides of its point, and how long its
/// dashes are, in mm.
const GUIDE: (f64, f64) = (80.0, 1.5);

fn dashes(g: &Guide) -> Vec<[DVec3; 2]> {
    let (extent, dash) = GUIDE;
    match g.direction {
        Some(d) => {
            let n = (extent / dash) as i32;
            let start = |k: i32| g.point + d * (f64::from(k) * dash);
            (-n..n)
                .step_by(2)
                .map(|k| [start(k), start(k + 1)])
                .collect()
        }
        None => [DVec3::X, DVec3::Y, DVec3::Z]
            .map(|a| [g.point - a * dash, g.point + a * dash])
            .to_vec(),
    }
}

fn line_shape(lines: &[[DVec3; 2]], guide: bool) -> Shape {
    let points = lines.iter().flatten();
    let all = (0..2 * lines.len() as u32).collect();
    let (edges, guides) = if guide { (vec![], all) } else { (all, vec![]) };
    Shape {
        points: points
            .flat_map(|p| p.as_vec3().to_array().map(round))
            .collect(),
        edges,
        guides,
        ..Shape::default()
    }
}

/// The mark of a pin: where its hole will be, just above the cut.
fn pin_shape(s: &Section, at: DVec3) -> Shape {
    let r = PinSize::default().hole_radius();
    let (u, v) = plane_basis(s.normal);
    let ring = (0..32).map(|i| {
        let a = f64::from(i) * std::f64::consts::TAU / 32.0;
        at + (u * a.cos() + v * a.sin()) * r + s.normal * 0.05
    });
    sketch_shape(&SketchFace {
        id: EntityId(u64::MAX),
        outline: ring.collect(),
        holes: Vec::new(),
        normal: s.normal,
    })
}

fn sketch_shape(f: &SketchFace) -> Shape {
    let flat = |p: &DVec3| p.as_vec3().to_array().map(round);
    let normal = polygon_normal(&f.outline).normalize_or_zero();
    Shape {
        points: f.loops().flatten().flat_map(flat).collect(),
        sketch: triangulate_with_holes(&f.outline, &f.holes, normal)
            .into_iter()
            .flatten()
            .map(|i| i as u32)
            .collect(),
        edges: f
            .loops()
            .scan(0, |start, l| {
                let (first, n) = (*start, l.len() as u32);
                *start += n;
                Some((0..n).flat_map(move |i| [first + i, first + (i + 1) % n]))
            })
            .flatten()
            .collect(),
        ..Shape::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLOCK: &str = r#"# T
## Draw
```cadget
{ "play": [{ "tool": "rectangle", "run": { "command": "draw_rectangle", "corner": [0, 0, 0], "width": 20, "depth": 10 } }] }
```
## Pull twice
```cadget
{ "play": [
  { "tool": "push/pull", "run": { "command": "push_pull", "face": "face@5,5,0", "distance": 4 } },
  { "type": "2", "run": { "command": "push_pull", "face": "face@5,5,4", "distance": 2 } }
] }
```
## Inside
```cadget
{ "play": [{ "tool": "section", "section": { "point": [0, 5, 0], "normal": [0, -1, 0] } }] }
```
## Turn
```cadget
{ "play": [
  { "tool": "rotate" },
  { "type": "90", "run": { "command": "rotate", "ids": ["body@5,5,6"], "center": [0, 0, 0], "axis": [0, 0, 1], "angle": 90 } }
] }
```
"#;

    fn built() -> Model {
        model(&crate::tour::load(BLOCK).unwrap())
    }

    #[test]
    fn moves_point_out_what_they_changed() {
        let m = built();
        let shape = |step: usize, i: usize| &m.shapes[m.steps[step].moves[i].shapes[0]];
        assert!(m.steps[0].start.is_empty());
        assert_eq!(shape(0, 0).sketch.len(), 6);
        // New as a whole: nothing to point out.
        let sizes = |s: &Shape| (s.body.len(), s.changed.len(), s.section.len());
        assert_eq!(sizes(shape(1, 0)), (36, 0, 0));
        // Only the top moved.
        assert_eq!(sizes(shape(1, 1)), (30, 6, 0));
        assert_eq!(shape(1, 1).edges.len(), 12 * 2);
        assert_eq!(sizes(shape(2, 0)).2, 6);
        // The next step starts whole, with nothing pointed out.
        assert_eq!(sizes(&m.shapes[m.steps[3].start[0]]), (36, 0, 0));
        // Choosing a tool changes nothing; a turn moves the Body as a whole.
        assert_eq!(m.steps[3].moves[0].shapes, m.steps[3].start);
        assert_eq!(sizes(shape(3, 1)), (36, 0, 0));
    }

    #[test]
    fn copies_guides_and_loose_edges_are_shown() {
        let more = r#"## More
```cadget
{ "play": [
  { "tool": "move", "run": { "command": "move", "ids": ["body@-5,5,6"], "offset": [30, 0, 0], "copy": true } },
  { "tool": "tape measure", "run": { "command": "add_guide", "point": [0, 0, 0], "direction": [1, 0, 0] } },
  { "tool": "line", "run": { "command": "draw_line", "points": [[0, 50, 0], [9, 50, 0]] } }
] }
```
"#;
        let m = model(&crate::tour::load(&format!("{BLOCK}{more}")).unwrap());
        let [copy, guide, line] = &m.steps[4].moves[..] else {
            panic!("three moves");
        };
        // The original stays, the copy comes from where it is.
        assert_eq!(copy.shapes.len(), 2);
        let Some(Change::Place { from, to, .. }) = &copy.change else {
            panic!("a copy is moved");
        };
        assert_eq!((*from, *to), ([-5.0, 10.0, 3.0], [25.0, 10.0, 3.0]));
        assert!(!m.shapes[guide.shapes[2]].guides.is_empty());
        assert_eq!(m.shapes[line.shapes[2]].edges, [0, 1]);
        assert!(matches!(line.change, Some(Change::Draw { .. })));
    }

    #[test]
    fn changes_lead_back_to_the_model_before() {
        let m = built();
        let Some(Change::Draw { from, edges }) = &m.steps[0].moves[0].change else {
            panic!("a rectangle is drawn");
        };
        assert_eq!((*from, edges.len()), ([0.0; 3], 4 * 6));
        for (i, by) in [(0, 4.0), (1, 2.0)] {
            let Some(Change::Stretch { points, by: b, .. }) = &m.steps[1].moves[i].change else {
                panic!("a face is pulled");
            };
            assert_eq!((points.len(), *b), (4, [0.0, 0.0, by]));
        }
        let turned = &m.steps[3].moves[1];
        let Some(Change::Place {
            from,
            to,
            turn,
            shape,
        }) = &turned.change
        else {
            panic!("a body is turned");
        };
        assert_eq!((*from, *to), ([10.0, 5.0, 3.0], [-5.0, 10.0, 3.0]));
        // Applied to the points now, it gives the points before.
        let points = |i: usize| -> Vec<DVec3> {
            let p = m.shapes[i].points.as_chunks::<3>().0;
            p.iter()
                .map(|p| DVec3::from_array(p.map(f64::from)))
                .collect()
        };
        let v = |p: [f32; 3]| DVec3::from_array(p.map(f64::from));
        let turn = DQuat::from_array(turn.map(f64::from));
        for (new, old) in points(*shape).iter().zip(points(m.steps[3].start[0])) {
            let back = v(*from) + turn * (*new - v(*to));
            assert!(back.distance(old) < 1e-4, "{back} is not {old}");
        }
    }
}
