//! CPU-side vertex data built from a Scene.

use bytemuck::{Pod, Zeroable};
use cadget_core::triangulate::triangulate_with_holes;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, Weak};

use cadget_core::section::Section;
use cadget_core::{Body, BodyKind, Color, EntityId, FaceMesh, Scene};

use crate::Palette;

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct Vertex {
    pub pos: [f32; 3],
    /// Zero for unlit geometry (lines).
    pub normal: [f32; 3],
    pub color: [f32; 4],
}

/// Faces and Bodies to emphasise while drawing.
#[derive(Clone, Debug, Default)]
pub struct Highlight {
    pub hovered: Option<EntityId>,
    pub selected: Option<EntityId>,
    /// Bodies, Sketch Faces and loose Edges drawn in the hover colour as a whole.
    pub hovered_entities: Vec<EntityId>,
    /// Bodies, Sketch Faces and loose Edges drawn in the selection colour as a whole.
    pub selected_entities: Vec<EntityId>,
}

#[derive(Default)]
pub struct SceneGeometry {
    pub triangles: Vec<Vertex>,
    pub lines: Vec<Vertex>,
    /// How many of `lines`, from the start, belong to the scene, so that a
    /// section view cuts them (like all `triangles`); the rest are guides,
    /// grid and other aids, which stay whole.
    pub scene_lines: usize,
}

/// `base` with `tint` mixed in by the tint's alpha; opaque.
fn mix(base: [f32; 4], tint: [f32; 4]) -> [f32; 4] {
    let t = tint[3];
    [
        base[0] + (tint[0] - base[0]) * t,
        base[1] + (tint[1] - base[1]) * t,
        base[2] + (tint[2] - base[2]) * t,
        1.0,
    ]
}

/// `tint` itself, opaque: how lines show a highlight.
fn solid(tint: [f32; 4]) -> [f32; 4] {
    [tint[0], tint[1], tint[2], 1.0]
}

fn v(p: glam::DVec3, n: glam::DVec3, color: [f32; 4]) -> Vertex {
    Vertex {
        pos: p.as_vec3().to_array(),
        normal: n.as_vec3().to_array(),
        color,
    }
}

/// One Body as the GPU draws it: shared vertex positions and triangle
/// indices (Faces are lit flat from their screen-space slope, so vertices
/// need no normal), and its edges as coloured lines.
#[derive(Default)]
pub struct BodyGeometry {
    pub positions: Vec<[f32; 3]>,
    /// Three per triangle, Face by Face, those of one colour together.
    pub indices: Vec<u32>,
    /// The indices with each colour; `None` for that of the Body.
    pub runs: Vec<(Option<Color>, Range<u32>)>,
    pub lines: Vec<Vertex>,
    /// The indices of each Face within `indices`.
    pub faces: FaceRanges,
}

/// Where each Face's indices lie. A sorted list rather than a hash map: a
/// Mesh Body has a Face per triangle, and this is built far faster.
#[derive(Default)]
pub struct FaceRanges(Vec<(EntityId, Range<u32>)>);

impl FaceRanges {
    pub fn get(&self, face: EntityId) -> Option<Range<u32>> {
        let i = self.0.binary_search_by_key(&face, |(f, _)| *f).ok()?;
        Some(self.0[i].1.clone())
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (EntityId, Range<u32>)> + '_ {
        self.0.iter().cloned()
    }
}

/// Edges between Faces bent by less than this are soft: the facets of a
/// cylinder. They are not drawn, so round things look round.
const SOFT_DEGREES: f64 = cadget_core::cache::SHARP_DEGREES;
/// Faces closer to parallel than this are coplanar: the edge between them
/// was drawn on purpose and is shown. Such Faces are parallel up to rounding;
/// facets of a sphere near its poles bend by little more than this
/// (0.002° with 512 segments), and their edges stay hidden.
const COPLANAR_DEGREES: f64 = 0.001;

/// The edges of an Editable Body worth drawing, each once: all but the soft
/// ones between two Faces (see [`SOFT_DEGREES`]).
fn visible_edges(m: &FaceMesh) -> Vec<[u32; 2]> {
    let mut sides: Vec<([u32; 2], usize)> = Vec::new();
    let mut normals = Vec::with_capacity(m.faces.len());
    for (fi, f) in m.faces.iter().enumerate() {
        normals
            .push(cadget_core::mesh::polygon_normal(&m.loop_points(&f.outer)).normalize_or_zero());
        for ring in f.loops() {
            for i in 0..ring.len() {
                let (a, c) = (ring[i], ring[(i + 1) % ring.len()]);
                sides.push(([a.min(c), a.max(c)], fi));
            }
        }
    }
    sides.sort_unstable();
    let soft = SOFT_DEGREES.to_radians().cos();
    let coplanar = COPLANAR_DEGREES.to_radians().cos();
    sides
        .chunk_by(|x, y| x.0 == y.0)
        .filter(|run| match run {
            [(_, f), (_, g)] => {
                let cos = normals[*f].dot(normals[*g]);
                !(cos > soft && cos < coplanar)
            }
            _ => true,
        })
        .map(|run| run[0].0)
        .collect()
}

/// Builds a Body's geometry from its cached triangles and edges. An
/// Editable Body shows its Faces' edges except soft ones, a Mesh Body only
/// its sharp edges; every Body shows where it is not Manifold.
pub fn body_geometry(b: &Body, palette: &Palette) -> BodyGeometry {
    let m = &b.mesh;
    let cached = b.cached();
    let tris = cached.triangles();
    let mut g = BodyGeometry {
        positions: m.vertices.iter().map(|p| p.as_vec3().to_array()).collect(),
        indices: Vec::with_capacity(tris.len() * 3),
        ..Default::default()
    };
    let own: HashMap<EntityId, Color> = match m.has_face_colors() {
        true => (m.faces.iter().filter_map(|f| Some((f.id, f.color?)))).collect(),
        false => HashMap::new(),
    };
    let mut faces = Vec::with_capacity(m.faces.len());
    for &color in cached.face_colors() {
        let first = g.indices.len() as u32;
        // Triangles come Face by Face.
        for run in tris.chunk_by(|a, b| a.face == b.face) {
            if !own.is_empty() && own.get(&run[0].face).copied() != color {
                continue;
            }
            let start = g.indices.len() as u32;
            g.indices.extend(run.iter().flat_map(|t| t.v));
            faces.push((run[0].face, start..g.indices.len() as u32));
        }
        g.runs.push((color, first..g.indices.len() as u32));
    }
    faces.sort_unstable_by_key(|(f, _)| *f);
    g.faces = FaceRanges(faces);
    let p = |i: u32| m.vertices[i as usize];
    let mut line = |a: glam::DVec3, c: glam::DVec3, color| {
        g.lines.push(v(a, glam::DVec3::ZERO, color));
        g.lines.push(v(c, glam::DVec3::ZERO, color));
    };
    let edge = match b.color {
        Some(c) if c.is_dark() => palette.edge_on_dark,
        _ => palette.edge,
    };
    let (sharp, problems) = cached.feature_edges();
    match b.kind {
        BodyKind::Editable => {
            for [a, c] in visible_edges(m) {
                line(p(a), p(c), edge);
            }
        }
        BodyKind::Mesh => {
            for [a, c] in sharp {
                line(p(*a), p(*c), edge);
            }
        }
    }
    for [a, c] in problems {
        line(p(*a), p(*c), palette.problem);
    }
    for [a, c] in cached.crossing_lines() {
        line(*a, *c, palette.problem);
    }
    g
}

/// One draw of a Body (or of one of its Faces) with its own placement and colour.
#[derive(Clone, Debug, PartialEq)]
pub struct BodyDraw {
    pub body: EntityId,
    /// Only this Face, drawn over the Body (e.g. the Face under push/pull).
    pub face: Option<EntityId>,
    /// Placement of the Body's vertices; `None` where they are. Used for
    /// move, rotate and scale previews.
    pub model: Option<glam::DMat4>,
    /// Colour mixed into the Faces by its alpha; the Body's edges take it whole.
    pub tint: Option<[f32; 4]>,
}

/// `section` in the coordinates of a Body that is drawn at `model`; `None`
/// if the matrix flattens it.
pub(crate) fn section_before(section: &Section, model: Option<glam::DMat4>) -> Option<Section> {
    let Some(m) = model else {
        return Some(*section);
    };
    if m.determinant().abs() < 1e-12 {
        return None;
    }
    let normal = m.transpose().transform_vector3(section.normal);
    Section::new(m.inverse().transform_point3(section.point), normal)
}

/// How many of the other Bodies lie under each one's cut material: overlapping
/// Bodies have it on the same plane, and the one with the least volume, the
/// inner one, is to be seen. Bodies whose bounds do not meet share a layer.
pub(crate) fn cap_layers(bodies: &[&Body]) -> HashMap<EntityId, u32> {
    let mut order: Vec<(&Body, _)> = bodies.iter().map(|b| (*b, b.mesh.bounds())).collect();
    order.sort_by(|(a, _), (b, _)| b.cached().volume().total_cmp(&a.cached().volume()));
    let mut layers: Vec<u32> = Vec::with_capacity(order.len());
    for (i, (_, (lo, hi))) in order.iter().enumerate() {
        let below = (0..i)
            .filter(|&k| {
                let (l, h) = order[k].1;
                lo.cmple(h).all() && l.cmple(*hi).all()
            })
            .map(|k| layers[k] + 1);
        layers.push(below.max().unwrap_or(0));
    }
    order
        .iter()
        .zip(layers)
        .map(|((b, _), l)| (b.id, l))
        .collect()
}

/// The cut material of `b` at `section` as triangles and outlines.
pub(crate) fn section_geometry(b: &Body, section: &Section, palette: &Palette) -> SceneGeometry {
    let mut g = SceneGeometry::default();
    for f in section.faces(b) {
        let all: Vec<glam::DVec3> = f
            .outline
            .iter()
            .chain(f.holes.iter().flatten())
            .copied()
            .collect();
        for i in triangulate_with_holes(&f.outline, &f.holes, section.normal)
            .into_iter()
            .flatten()
        {
            g.triangles.push(v(all[i], section.normal, palette.section));
        }
        for ring in std::iter::once(&f.outline).chain(&f.holes) {
            g.add_loop(ring, palette.edge);
        }
    }
    g
}

/// How to draw the visible Bodies with `hl`: one draw per Body, tinted if
/// it is selected or hovered, then the hovered and selected Face on top.
pub fn body_draws(scene: &Scene, hl: &Highlight, palette: &Palette) -> Vec<BodyDraw> {
    let mut draws: Vec<BodyDraw> = scene
        .visible_bodies()
        .map(|b| BodyDraw {
            body: b.id,
            face: None,
            model: None,
            tint: if hl.selected_entities.contains(&b.id) {
                Some(palette.select)
            } else if hl.hovered_entities.contains(&b.id) {
                Some(palette.hover)
            } else {
                None
            },
        })
        .collect();
    for (face, color) in [(hl.hovered, palette.hover), (hl.selected, palette.select)] {
        if let Some(f) = face
            && let Some(b) = scene.body_of_face(f)
            && scene.is_visible(b.id)
        {
            draws.push(BodyDraw {
                body: b.id,
                face: Some(f),
                model: None,
                tint: Some(color),
            });
        }
    }
    draws
}

/// Per-draw values for the shader: where the Body's vertices go and the
/// colour mixed into its Faces (by `tint[3]`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct DrawUniform {
    pub model: [[f32; 4]; 4],
    pub tint: [f32; 4],
    /// The section plane that hides part of this draw: its normal and its
    /// distance from the origin along it. All zero for none.
    pub section: [f32; 4],
    /// The first value brings the draw this much nearer in the depth buffer.
    pub nearer: [f32; 4],
    /// The Body's own colour; all zero for the usual one.
    pub color: [f32; 4],
}

impl DrawUniform {
    /// Vertices where they are, Faces in their own colour.
    pub const IDENTITY: DrawUniform = DrawUniform {
        model: [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ],
        tint: [0.0; 4],
        section: [0.0; 4],
        nearer: [0.0; 4],
        color: [0.0; 4],
    };

    pub fn of(d: &BodyDraw) -> Self {
        let mut u = Self::IDENTITY;
        if let Some(m) = d.model {
            u.model = m.as_mat4().to_cols_array_2d();
        }
        if let Some(t) = d.tint {
            u.tint = t;
        }
        u
    }

    /// The same draw of a Body that has `color`.
    pub fn colored(self, color: Option<Color>) -> Self {
        let color = color.map_or([0.0; 4], crate::palette::rgba);
        DrawUniform { color, ..self }
    }

    /// The same draw without what `section` hides.
    pub fn cut_by(self, section: Option<&Section>) -> Self {
        let section = section.map_or([0.0; 4], |s| {
            let n = s.normal.as_vec3();
            n.extend(s.point.dot(s.normal) as f32).to_array()
        });
        DrawUniform { section, ..self }
    }
}

/// Per-Body data kept across frames and rebuilt only when a Body's mesh
/// changes. A mesh is never changed in place while shared, so the same
/// `Arc` means the same data; the `Weak` keeps its address from being reused.
pub struct BodyCache<T> {
    entries: HashMap<EntityId, Entry<T>>,
}

struct Entry<T> {
    mesh: Weak<FaceMesh>,
    kind: BodyKind,
    /// Whether lines were known where its surface passes through itself.
    crossed: bool,
    /// Whether its edges are drawn as on a dark Body.
    dark: bool,
    built: T,
}

impl<T> Default for BodyCache<T> {
    fn default() -> Self {
        BodyCache {
            entries: HashMap::new(),
        }
    }
}

impl<T> BodyCache<T> {
    /// Makes the cache hold exactly `bodies`, building the entries of new or
    /// changed ones with `build`. Returns how many were built.
    pub fn sync<'a>(
        &mut self,
        bodies: impl IntoIterator<Item = &'a Body>,
        mut build: impl FnMut(&Body) -> T,
    ) -> usize {
        let mut built = 0;
        let mut keep = std::collections::HashSet::new();
        for b in bodies {
            keep.insert(b.id);
            // These lines can come to be known after the Body was built.
            let cached = b.cached();
            cached.report_so_far();
            let crossed = !cached.crossing_lines().is_empty();
            let dark = b.color.is_some_and(Color::is_dark);
            let fresh = self.entries.get(&b.id).is_some_and(|e| {
                std::ptr::eq(e.mesh.as_ptr(), Arc::as_ptr(&b.mesh))
                    && e.kind == b.kind
                    && e.crossed == crossed
                    && e.dark == dark
            });
            if !fresh {
                let entry = Entry {
                    mesh: Arc::downgrade(&b.mesh),
                    kind: b.kind,
                    crossed,
                    dark,
                    built: build(b),
                };
                self.entries.insert(b.id, entry);
                built += 1;
            }
        }
        self.entries.retain(|id, _| keep.contains(id));
        built
    }

    pub fn get(&self, id: EntityId) -> Option<&T> {
        self.entries.get(&id).map(|e| &e.built)
    }

    /// Whether a Body has its edges drawn as on a dark one.
    pub fn any_dark(&self) -> bool {
        self.entries.values().any(|e| e.dark)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

impl SceneGeometry {
    /// Sketch Faces and loose Edges. Bodies are drawn from their own buffers
    /// ([`body_geometry`], [`body_draws`]), uploaded only when they change.
    pub fn from_scene(scene: &Scene, hl: Highlight, palette: &Palette) -> Self {
        let mut g = SceneGeometry::default();
        let tint_of = |id: EntityId| {
            if hl.selected == Some(id) || hl.selected_entities.contains(&id) {
                Some(palette.select)
            } else if hl.hovered == Some(id) || hl.hovered_entities.contains(&id) {
                Some(palette.hover)
            } else {
                None
            }
        };
        for s in &scene.sketch {
            let tint = tint_of(s.id);
            let c = tint.map_or(palette.sketch, |t| mix(palette.sketch, t));
            let all: Vec<glam::DVec3> = s.loops().flatten().copied().collect();
            for t in triangulate_with_holes(&s.outline, &s.holes, s.normal) {
                for i in t {
                    g.triangles.push(v(all[i], s.normal, c));
                }
            }
            for ring in s.loops() {
                g.add_loop(ring, tint.map_or(palette.edge, solid));
            }
        }
        for e in &scene.edges {
            g.add_line(e.a, e.b, tint_of(e.id).map_or(palette.edge, solid));
        }
        g.scene_lines = g.lines.len();
        g
    }

    /// Guides as dashed lines: each guide line from `extent` before to `extent`
    /// after its point nearest `center`, with dashes and gaps `dash` long; each
    /// guide point as a small cross.
    pub fn add_guides(
        &mut self,
        scene: &Scene,
        hl: &Highlight,
        center: glam::DVec3,
        extent: f64,
        dash: f64,
        palette: &Palette,
    ) {
        let dash = dash.max(extent / 2000.0);
        for g in &scene.guides {
            let c = if hl.selected_entities.contains(&g.id) {
                solid(palette.select)
            } else if hl.hovered_entities.contains(&g.id) {
                solid(palette.hover)
            } else {
                palette.guide
            };
            match g.direction {
                Some(d) => {
                    let mid = g.point + d * d.dot(center - g.point);
                    let n = (extent / dash).ceil() as i64;
                    for k in (-n..n).step_by(2) {
                        let a = mid + d * (k as f64 * dash);
                        self.add_line(a, a + d * dash, c);
                    }
                }
                None => {
                    for axis in [glam::DVec3::X, glam::DVec3::Y, glam::DVec3::Z] {
                        self.add_line(g.point - axis * dash, g.point + axis * dash, c);
                    }
                }
            }
        }
    }

    pub fn add_loop(&mut self, pts: &[glam::DVec3], color: [f32; 4]) {
        for i in 0..pts.len() {
            self.add_line(pts[i], pts[(i + 1) % pts.len()], color);
        }
    }

    pub fn add_line(&mut self, a: glam::DVec3, b: glam::DVec3, color: [f32; 4]) {
        self.lines.push(v(a, glam::DVec3::ZERO, color));
        self.lines.push(v(b, glam::DVec3::ZERO, color));
    }

    /// Ground grid on z = 0 with X (red) and Y (green) axes.
    pub fn add_grid(&mut self, half_extent: f64, step: f64, palette: &Palette) {
        let n = (half_extent / step).round() as i64;
        let e = n as f64 * step;
        for i in -n..=n {
            let x = i as f64 * step;
            let major = i % 10 == 0;
            let c = if major {
                palette.grid_major
            } else {
                palette.grid
            };
            if i != 0 {
                self.add_line(glam::DVec3::new(x, -e, 0.0), glam::DVec3::new(x, e, 0.0), c);
                self.add_line(glam::DVec3::new(-e, x, 0.0), glam::DVec3::new(e, x, 0.0), c);
            }
        }
        self.add_line(
            glam::DVec3::new(-e, 0.0, 0.0),
            glam::DVec3::new(e, 0.0, 0.0),
            palette.axes[0],
        );
        self.add_line(
            glam::DVec3::new(0.0, -e, 0.0),
            glam::DVec3::new(0.0, e, 0.0),
            palette.axes[1],
        );
        self.add_line(
            glam::DVec3::ZERO,
            glam::DVec3::new(0.0, 0.0, e / 2.0),
            palette.axes[2],
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadget_core::command::{
        AddGuide, DrawCircle, DrawLine, DrawRectangle, Move, PushPull, SetVisible,
    };
    use cadget_core::{Command, DVec3, Document};

    fn cube(doc: &mut Document, x: f64) -> EntityId {
        let s = doc
            .execute(&Command::DrawRectangle(DrawRectangle {
                corner: [x, 0.0, 0.0],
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
    fn body_cache_rebuilds_only_changed_bodies_and_drops_hidden_ones() {
        let mut doc = Document::new();
        let a = cube(&mut doc, 0.0);
        let b = cube(&mut doc, 20.0);
        let mut cache = BodyCache::default();
        let build = |body: &Body| body_geometry(body, &Palette::light()).indices.len();
        assert_eq!(cache.sync(doc.scene().visible_bodies(), build), 2);
        assert_eq!(cache.get(a), Some(&36));
        // An unchanged scene, even a copy of it, builds nothing.
        let copy = doc.scene().clone();
        assert_eq!(cache.sync(copy.visible_bodies(), build), 0);
        // Moving one Body rebuilds only that one.
        doc.execute(&Command::Move(Move {
            ids: vec![b],
            offset: [0.0, 5.0, 0.0],
            copy: false,
        }))
        .unwrap();
        assert_eq!(cache.sync(doc.scene().visible_bodies(), build), 1);
        doc.execute(&Command::SetVisible(SetVisible {
            ids: vec![a],
            visible: false,
        }))
        .unwrap();
        assert_eq!(cache.sync(doc.scene().visible_bodies(), build), 0);
        assert_eq!(cache.get(a), None);
        assert_eq!(cache.len(), 1);
    }

    #[test]
    fn body_geometry_shares_vertices_and_knows_each_faces_indices() {
        let mut doc = Document::new();
        let id = cube(&mut doc, 0.0);
        let body = doc.scene().body(id).unwrap();
        let g = body_geometry(body, &Palette::light());
        assert_eq!(g.positions.len(), 8);
        assert_eq!(g.indices.len(), 36);
        assert_eq!(g.faces.len(), 6);
        let mut ranges: Vec<Range<u32>> = g.faces.iter().map(|(_, r)| r).collect();
        for (f, r) in g.faces.iter() {
            assert_eq!(g.faces.get(f), Some(r));
        }
        ranges.sort_by_key(|r| r.start);
        assert_eq!(ranges.first().unwrap().start, 0);
        assert_eq!(ranges.last().unwrap().end, 36);
        assert!(ranges.windows(2).all(|w| w[0].end == w[1].start));
        // Twelve box edges, each drawn once as a line pair.
        assert_eq!(g.lines.len(), 12 * 2);
    }

    #[test]
    fn soft_edges_of_a_cylinder_are_hidden_but_box_and_drawn_edges_stay() {
        let mut doc = Document::new();
        let disc = doc
            .execute(&Command::DrawCircle(DrawCircle {
                center: [0.0, 0.0, 0.0],
                radius: 10.0,
                normal: None,
                segments: Some(32),
            }))
            .unwrap()
            .created[0];
        let cyl = doc
            .execute(&Command::PushPull(PushPull {
                face: disc,
                distance: 10.0,
            }))
            .unwrap()
            .created[0];
        let g = body_geometry(doc.scene().body(cyl).unwrap(), &Palette::light());
        // Only the top and bottom rings: 2 × 32 edges, no seams down the side.
        assert_eq!(g.lines.len(), 2 * 32 * 2);

        // A line drawn across a box's top splits it into coplanar Faces:
        // that edge stays, and so do the box's 12, two of them now cut in two.
        let b = cube(&mut doc, 40.0);
        doc.execute(&Command::DrawLine(DrawLine {
            points: vec![[45.0, 0.0, 10.0], [45.0, 10.0, 10.0]],
        }))
        .unwrap();
        let g = body_geometry(doc.scene().body(b).unwrap(), &Palette::light());
        assert_eq!(g.lines.len(), 15 * 2);
    }

    #[test]
    fn a_fine_sphere_shows_no_edges_even_where_facets_meet_at_its_poles() {
        let mut doc = Document::new();
        for segments in [48, 128, 512] {
            let ball = doc
                .execute(&Command::DrawSphere(cadget_core::command::DrawSphere {
                    center: [0.0, 0.0, 0.0],
                    radius: 20.0,
                    segments: Some(segments),
                }))
                .unwrap()
                .created[0];
            let g = body_geometry(doc.scene().body(ball).unwrap(), &Palette::light());
            // Neighbouring facets near a pole bend by far less than a degree,
            // but they are not coplanar.
            assert!(
                g.lines.is_empty(),
                "{segments}: {} lines",
                g.lines.len() / 2
            );
        }
    }

    #[test]
    fn draw_uniforms_carry_placement_and_tint() {
        let id = EntityId(1);
        let plain = DrawUniform::of(&BodyDraw {
            body: id,
            face: None,
            model: None,
            tint: None,
        });
        assert_eq!(plain, DrawUniform::IDENTITY);
        let scaled = DrawUniform::of(&BodyDraw {
            body: id,
            face: None,
            model: Some(glam::DMat4::from_scale(DVec3::new(2.0, 1.0, 1.0))),
            tint: Some(Palette::light().select),
        });
        assert_eq!(scaled.model[0][0], 2.0);
        assert_eq!(scaled.tint, Palette::light().select);
    }

    #[test]
    fn a_selected_sketch_face_mixes_in_the_selection_and_its_outline_takes_it_whole() {
        let mut doc = Document::new();
        let s = doc
            .execute(&Command::DrawRectangle(DrawRectangle {
                corner: [0.0, 0.0, 0.0],
                width: 10.0,
                depth: 10.0,
                ..Default::default()
            }))
            .unwrap()
            .created[0];
        let p = Palette::dark();
        let plain = SceneGeometry::from_scene(doc.scene(), Highlight::default(), &p);
        assert!(plain.triangles.iter().all(|v| v.color == p.sketch));
        assert!(plain.lines.iter().all(|v| v.color == p.edge));
        let hl = Highlight {
            selected_entities: vec![s],
            ..Default::default()
        };
        let sel = SceneGeometry::from_scene(doc.scene(), hl, &p);
        let face = sel.triangles[0].color;
        assert!(face != p.sketch && face != solid(p.select));
        assert!((face[0] - mix(p.sketch, p.select)[0]).abs() < 1e-6);
        assert!(sel.lines.iter().all(|v| v.color == solid(p.select)));
    }

    #[test]
    fn guide_lines_are_dashed_around_the_center_and_points_are_crosses() {
        let mut doc = Document::new();
        for (point, direction) in [
            ([0.0, 5.0, 0.0], Some([1.0, 0.0, 0.0])),
            ([1.0, 2.0, 3.0], None),
        ] {
            doc.execute(&Command::AddGuide(AddGuide { point, direction }))
                .unwrap();
        }
        let mut g = SceneGeometry::default();
        g.add_guides(
            doc.scene(),
            &Highlight::default(),
            DVec3::new(100.0, 0.0, 0.0),
            10.0,
            1.0,
            &Palette::light(),
        );
        // Line: 10 dashes of 1 mm with 1 mm gaps over 90..110; point: 3 short lines.
        assert_eq!(g.lines.len(), 2 * (10 + 3));
        let xs: Vec<f32> = g.lines[..20].iter().map(|v| v.pos[0]).collect();
        assert_eq!(xs[0], 90.0);
        assert_eq!(xs[19], 109.0);
        assert!(g.lines[..20].iter().all(|v| v.pos[1] == 5.0));
    }
}
