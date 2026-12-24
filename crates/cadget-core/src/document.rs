//! Document: a Scene plus undo/redo, mutated only through Commands.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::boolean::BooleanOp;
use glam::{DVec2, DVec3};

use crate::command::{
    AddGuide, Boolean, Command, CommandError, ConvertBody, Cut, Delete, DrawCircle, DrawLine,
    DrawRectangle, DrawSphere, ImportKind, ImportMesh, MakeGroup, Move, Outcome, Pins,
    PlaceOnPlane, PushPull, Rename, Repair, Rotate, Scale, ScaleFace, SetGroup, SetVisible,
    Ungroup,
};
use crate::draw::{default_circle_segments, drawing_axes, place_outline};
use crate::edges::TriEdges;
use crate::import::{MAX_HOLE_EDGES, TriMesh, snap};
use crate::mesh::FaceMesh;
use crate::pins::{CutMaterial, PinSize};
use crate::scene::{Body, BodyKind, EntityId, Group, Guide, Scene};
use crate::section::Section;
use crate::tolerance::is_negligible;

/// A scene state and its revision.
type Snapshot = (Scene, u64);

/// Cloning is cheap: meshes are shared, also with the undo history.
#[derive(Clone, Default)]
pub struct Document {
    scene: Scene,
    /// Names the current scene state: it changes with every change and comes
    /// back with undo and redo, so caches and "unsaved" checks need no
    /// comparison of scenes.
    revision: u64,
    /// The last revision handed out.
    last_revision: u64,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    /// How many Transactions are open, one inside the other.
    txn_depth: u32,
}

impl Document {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_scene(scene: Scene) -> Self {
        Self {
            scene,
            ..Self::default()
        }
    }

    pub fn scene(&self) -> &Scene {
        &self.scene
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    fn new_revision(&mut self) -> u64 {
        self.last_revision += 1;
        self.last_revision
    }

    /// Executes one Command. Outside a Transaction it becomes its own undo step.
    /// A failing Command leaves the Document unchanged.
    pub fn execute(&mut self, cmd: &Command) -> Result<Outcome, CommandError> {
        let mut next = self.scene.clone();
        let outcome = apply(&mut next, cmd)?;
        let before = std::mem::replace(&mut self.scene, next);
        let before = (before, self.revision);
        self.revision = self.new_revision();
        if self.txn_depth == 0 {
            self.add_undo_step(before);
        }
        Ok(outcome)
    }

    fn add_undo_step(&mut self, before: Snapshot) {
        self.undo.push(before);
        self.redo.clear();
    }

    /// Runs `f` as one Transaction, a single undo step; on an error or a panic
    /// everything inside is rolled back. Nested calls join the outer one.
    pub fn transaction<T>(
        &mut self,
        f: impl FnOnce(&mut Self) -> Result<T, CommandError>,
    ) -> Result<T, CommandError> {
        let open = OpenTransaction::begin(self);
        let r = f(open.doc);
        if r.is_ok() {
            open.commit();
        }
        r
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty() && self.txn_depth == 0
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty() && self.txn_depth == 0
    }

    pub fn undo(&mut self) -> bool {
        if !self.can_undo() {
            return false;
        }
        let (scene, revision) = self.undo.pop().expect("checked");
        let current = std::mem::replace(&mut self.scene, scene);
        self.redo
            .push((current, std::mem::replace(&mut self.revision, revision)));
        true
    }

    pub fn redo(&mut self) -> bool {
        if !self.can_redo() {
            return false;
        }
        let (scene, revision) = self.redo.pop().expect("checked");
        let current = std::mem::replace(&mut self.scene, scene);
        self.undo
            .push((current, std::mem::replace(&mut self.revision, revision)));
        true
    }
}

/// A Transaction under way. Dropped without [`Self::commit`], also by a
/// panic, it puts the Document back to where it began.
struct OpenTransaction<'a> {
    doc: &'a mut Document,
    before: Option<Snapshot>,
}

impl<'a> OpenTransaction<'a> {
    fn begin(doc: &'a mut Document) -> Self {
        doc.txn_depth += 1;
        let before = Some((doc.scene.clone(), doc.revision));
        OpenTransaction { doc, before }
    }

    fn commit(mut self) {
        let before = self.before.take().expect("not committed yet");
        if self.doc.txn_depth == 1 && before.1 != self.doc.revision {
            self.doc.add_undo_step(before);
        }
    }
}

impl Drop for OpenTransaction<'_> {
    fn drop(&mut self) {
        self.doc.txn_depth -= 1;
        if let Some(before) = self.before.take() {
            (self.doc.scene, self.doc.revision) = before;
        }
    }
}

fn apply(scene: &mut Scene, cmd: &Command) -> Result<Outcome, CommandError> {
    let outcome = apply_command(scene, cmd)?;
    scene.prune_groups();
    scene
        .validate()
        .unwrap_or_else(|e| panic!("VALIDATE {cmd:?}: {e}"));
    Ok(outcome)
}

fn apply_command(scene: &mut Scene, cmd: &Command) -> Result<Outcome, CommandError> {
    match cmd {
        Command::DrawRectangle(c) => draw_rectangle(scene, c),
        Command::DrawCircle(c) => draw_circle(scene, c),
        Command::DrawSphere(c) => draw_sphere(scene, c),
        Command::DrawLine(c) => draw_line(scene, c),
        Command::PushPull(c) => push_pull(scene, c),
        Command::Boolean(c) => boolean(scene, c),
        Command::Cut(c) => cut(scene, c),
        Command::Delete(c) => delete(scene, c),
        Command::Move(c) => move_entities(scene, c),
        Command::Rotate(c) => rotate_entities(scene, c),
        Command::Scale(c) => scale_entities(scene, c),
        Command::ScaleFace(c) => scale_face(scene, c),
        Command::PlaceOnPlane(c) => place_on_plane(scene, c),
        Command::AddGuide(c) => add_guide(scene, c),
        Command::Group(c) => make_group(scene, c),
        Command::Ungroup(c) => ungroup(scene, c),
        Command::SetGroup(c) => set_group(scene, c),
        Command::Rename(c) => rename(scene, c),
        Command::SetVisible(c) => set_visible(scene, c),
        Command::ImportMesh(c) => import_mesh(scene, c),
        Command::ConvertBody(c) => convert_body(scene, c),
        Command::Repair(c) => repair(scene, c),
    }
}

fn finite(xs: &[f64]) -> Result<(), CommandError> {
    if xs.iter().all(|x| x.is_finite()) {
        Ok(())
    } else {
        Err(CommandError::Invalid(
            "values must be finite numbers".into(),
        ))
    }
}

fn plane(
    normal: Option<[f64; 3]>,
    x_axis: Option<[f64; 3]>,
) -> Result<(DVec3, DVec3, DVec3), CommandError> {
    let n = DVec3::from_array(normal.unwrap_or([0.0, 0.0, 1.0]));
    finite(&n.to_array())?;
    let x = x_axis.map(DVec3::from_array);
    if let Some(x) = x {
        finite(&x.to_array())?;
    }
    let (u, v) = drawing_axes(n, x).ok_or_else(|| {
        CommandError::Invalid("normal must be non-zero and x_axis not parallel to it".into())
    })?;
    Ok((u, v, n.normalize()))
}

fn draw_rectangle(scene: &mut Scene, c: &DrawRectangle) -> Result<Outcome, CommandError> {
    finite(&[c.corner[0], c.corner[1], c.corner[2], c.width, c.depth])?;
    if is_negligible(c.width) || is_negligible(c.depth) {
        return Err(CommandError::Invalid(
            "width and depth must not be zero".into(),
        ));
    }
    let (u, v, n) = plane(c.normal, c.x_axis)?;
    let o = DVec3::from_array(c.corner);
    let (x0, x1) = (c.width.min(0.0), c.width.max(0.0));
    let (y0, y1) = (c.depth.min(0.0), c.depth.max(0.0));
    let outline = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
        .map(|(x, y)| o + u * x + v * y)
        .to_vec();
    Ok(place_outline(scene, outline, n))
}

fn draw_circle(scene: &mut Scene, c: &DrawCircle) -> Result<Outcome, CommandError> {
    finite(&[c.center[0], c.center[1], c.center[2], c.radius])?;
    if c.radius <= crate::tolerance::MERGE_TOLERANCE {
        return Err(CommandError::Invalid("radius must be positive".into()));
    }
    let segments = c
        .segments
        .unwrap_or_else(|| default_circle_segments(c.radius));
    if !(3..=4096).contains(&segments) {
        return Err(CommandError::Invalid(
            "segments must be between 3 and 4096".into(),
        ));
    }
    let (u, v, n) = plane(c.normal, None)?;
    let o = DVec3::from_array(c.center);
    let outline = (0..segments)
        .map(|i| {
            let a = std::f64::consts::TAU * i as f64 / segments as f64;
            o + (u * a.cos() + v * a.sin()) * c.radius
        })
        .collect();
    Ok(place_outline(scene, outline, n))
}

/// Most segments a sphere gets by default; more only when asked for.
const MAX_DEFAULT_SPHERE_SEGMENTS: u32 = 128;

fn draw_sphere(scene: &mut Scene, c: &DrawSphere) -> Result<Outcome, CommandError> {
    finite(&[c.center[0], c.center[1], c.center[2], c.radius])?;
    if c.radius <= crate::tolerance::MERGE_TOLERANCE {
        return Err(CommandError::Invalid("radius must be positive".into()));
    }
    let segments = match c.segments {
        Some(n) if (4..=512).contains(&n) => n,
        Some(_) => {
            return Err(CommandError::Invalid(
                "segments must be between 4 and 512".into(),
            ));
        }
        // Even, so the bands meet the equator.
        None => default_circle_segments(c.radius)
            .min(MAX_DEFAULT_SPHERE_SEGMENTS)
            .next_multiple_of(2),
    };
    let bands = segments.div_ceil(2);
    let mesh = FaceMesh::sphere(
        DVec3::from_array(c.center),
        c.radius,
        segments,
        bands,
        || scene.alloc_id(),
    );
    let id = scene.alloc_id();
    let name = format!("Body {}", scene.bodies.len() + 1);
    scene.bodies.push(Body {
        id,
        name,
        kind: BodyKind::Editable,
        mesh: Arc::new(mesh),
        hidden: false,
    });
    Ok(Outcome {
        created: vec![id],
        ..Default::default()
    })
}

fn draw_line(scene: &mut Scene, c: &DrawLine) -> Result<Outcome, CommandError> {
    if c.points.len() < 2 {
        return Err(CommandError::Invalid(
            "a line needs at least two points".into(),
        ));
    }
    for p in &c.points {
        finite(p)?;
    }
    let points: Vec<DVec3> = c.points.iter().map(|p| DVec3::from_array(*p)).collect();
    if points
        .windows(2)
        .any(|w| w[0].distance(w[1]) < crate::tolerance::MERGE_TOLERANCE)
    {
        return Err(CommandError::Invalid(
            "consecutive points must differ by more than the merge tolerance".into(),
        ));
    }
    let before = scene.clone();
    crate::sketch::draw_line(scene, &points);
    Ok(crate::sketch::changes(&before, scene))
}

/// Checks that `ids` is a non-empty list of distinct Bodies and Groups.
fn bodies_or_groups(scene: &Scene, ids: &[EntityId]) -> Result<(), CommandError> {
    if ids.is_empty() {
        return Err(CommandError::Invalid("ids must not be empty".into()));
    }
    for (i, &id) in ids.iter().enumerate() {
        if ids[..i].contains(&id) {
            return Err(CommandError::Invalid(format!(
                "id {} is listed twice",
                id.0
            )));
        }
        if scene.body(id).is_none() && scene.group(id).is_none() {
            return Err(if scene.contains(id) {
                CommandError::Invalid(format!("id {} is not a Body or Group", id.0))
            } else {
                CommandError::NotFound(id)
            });
        }
    }
    Ok(())
}

/// Fails if one of `ids` lies inside a Group that is listed too.
fn no_nested(scene: &Scene, ids: &[EntityId]) -> Result<(), CommandError> {
    for &id in ids {
        if let Some(g) = scene.ancestors(id).into_iter().find(|g| ids.contains(g)) {
            return Err(CommandError::Invalid(format!(
                "id {} lies inside Group {}, which is listed too",
                id.0, g.0
            )));
        }
    }
    Ok(())
}

fn name_arg(name: &str) -> Result<String, CommandError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(CommandError::Invalid("name must not be blank".into()));
    }
    Ok(name.to_string())
}

/// Takes `id` out of its Group, if it is in one.
fn detach(scene: &mut Scene, id: EntityId) {
    for g in &mut scene.groups {
        g.children.retain(|c| *c != id);
    }
}

/// Puts `id` into `group` (the top level for `None`) right after `after`, or at the end.
fn attach(scene: &mut Scene, id: EntityId, group: Option<EntityId>, after: Option<EntityId>) {
    let Some(g) = group.and_then(|g| scene.groups.iter_mut().find(|x| x.id == g)) else {
        return;
    };
    match after.and_then(|a| g.children.iter().position(|c| *c == a)) {
        Some(i) => g.children.insert(i + 1, id),
        None => g.children.push(id),
    }
}

fn make_group(scene: &mut Scene, c: &MakeGroup) -> Result<Outcome, CommandError> {
    bodies_or_groups(scene, &c.ids)?;
    no_nested(scene, &c.ids)?;
    let name = match &c.name {
        Some(n) => name_arg(n)?,
        None => (1..)
            .map(|n| format!("Group {n}"))
            .find(|n| !scene.groups.iter().any(|g| &g.name == n))
            .expect("unbounded"),
    };
    let parent = scene.parent(c.ids[0]);
    let id = scene.alloc_id();
    let position = parent.and_then(|p| {
        scene
            .group(p)
            .and_then(|g| g.children.iter().position(|x| *x == c.ids[0]))
    });
    for &x in &c.ids {
        detach(scene, x);
    }
    scene.groups.push(Group {
        id,
        name,
        children: c.ids.clone(),
        hidden: false,
    });
    if let (Some(p), Some(i)) = (parent, position) {
        let g = scene.groups.iter_mut().find(|g| g.id == p).expect("parent");
        g.children.insert(i.min(g.children.len()), id);
    }
    Ok(Outcome {
        created: vec![id],
        ..Default::default()
    })
}

fn ungroup(scene: &mut Scene, c: &Ungroup) -> Result<Outcome, CommandError> {
    let group = scene
        .group(c.id)
        .cloned()
        .ok_or_else(|| match scene.contains(c.id) {
            true => CommandError::Invalid(format!("id {} is not a Group", c.id.0)),
            false => CommandError::NotFound(c.id),
        })?;
    if let Some(p) = scene.parent(c.id) {
        let g = scene.groups.iter_mut().find(|g| g.id == p).expect("parent");
        let i = g.children.iter().position(|x| *x == c.id).expect("child");
        g.children.splice(i..=i, group.children.iter().copied());
    }
    scene.groups.retain(|g| g.id != c.id);
    Ok(Outcome {
        removed: vec![c.id],
        modified: group.children,
        ..Default::default()
    })
}

fn set_group(scene: &mut Scene, c: &SetGroup) -> Result<Outcome, CommandError> {
    bodies_or_groups(scene, &c.ids)?;
    if let Some(g) = c.group {
        if scene.group(g).is_none() {
            return Err(match scene.contains(g) {
                true => CommandError::Invalid(format!("id {} is not a Group", g.0)),
                false => CommandError::NotFound(g),
            });
        }
        if let Some(&bad) = c.ids.iter().find(|&&x| x == g || scene.is_inside(g, x)) {
            return Err(CommandError::Invalid(format!(
                "Group {} cannot go into itself or a Group inside it",
                bad.0
            )));
        }
    }
    for &x in &c.ids {
        detach(scene, x);
        attach(scene, x, c.group, None);
    }
    Ok(Outcome {
        modified: c.ids.clone(),
        ..Default::default()
    })
}

fn rename(scene: &mut Scene, c: &Rename) -> Result<Outcome, CommandError> {
    let name = name_arg(&c.name)?;
    if let Some(b) = scene.bodies.iter_mut().find(|b| b.id == c.id) {
        b.name = name;
    } else if let Some(g) = scene.groups.iter_mut().find(|g| g.id == c.id) {
        g.name = name;
    } else if scene.contains(c.id) {
        return Err(CommandError::Invalid(format!(
            "id {} is not a Body or Group",
            c.id.0
        )));
    } else {
        return Err(CommandError::NotFound(c.id));
    }
    Ok(Outcome {
        modified: vec![c.id],
        ..Default::default()
    })
}

fn set_visible(scene: &mut Scene, c: &SetVisible) -> Result<Outcome, CommandError> {
    bodies_or_groups(scene, &c.ids)?;
    for b in scene.bodies.iter_mut().filter(|b| c.ids.contains(&b.id)) {
        b.hidden = !c.visible;
    }
    for g in scene.groups.iter_mut().filter(|g| c.ids.contains(&g.id)) {
        g.hidden = !c.visible;
    }
    Ok(Outcome {
        modified: c.ids.clone(),
        ..Default::default()
    })
}

/// The cleaned-up triangles of an import.
/// The welded, cleaned and oriented mesh, with its Edges.
fn cleaned(
    vertices: &[[f64; 3]],
    triangles: &[[u32; 3]],
) -> Result<(TriMesh, TriEdges), CommandError> {
    if triangles.is_empty() {
        return Err(CommandError::Invalid("the mesh has no triangles".into()));
    }
    for v in vertices {
        finite(v)?;
    }
    if let Some(t) = triangles
        .iter()
        .find(|t| t.iter().any(|&i| i as usize >= vertices.len()))
    {
        return Err(CommandError::Invalid(format!(
            "triangle {t:?} refers to a missing vertex"
        )));
    }
    let mut mesh = TriMesh {
        vertices: vertices.iter().map(|v| DVec3::from_array(*v)).collect(),
        triangles: triangles.to_vec(),
    }
    .weld();
    mesh.drop_bad_triangles();
    if mesh.triangles.is_empty() {
        return Err(CommandError::Invalid("every triangle is degenerate".into()));
    }
    let edges = mesh.edge_uses();
    mesh.orient_with(&edges);
    Ok((mesh, edges))
}

/// The Faces of a Body of `kind` made from `mesh`.
fn body_mesh(scene: &mut Scene, mesh: &TriMesh, kind: BodyKind) -> Result<FaceMesh, CommandError> {
    match kind {
        BodyKind::Mesh => Ok(mesh.triangle_faces(|| scene.alloc_id())),
        BodyKind::Editable => mesh
            .polygon_faces(|| scene.alloc_id())
            .map_err(|e| CommandError::Invalid(format!("cannot make an Editable Body: {e}"))),
    }
}

fn import_mesh(scene: &mut Scene, c: &ImportMesh) -> Result<Outcome, CommandError> {
    let name = match &c.name {
        Some(n) => name_arg(n)?,
        None => "Imported body".into(),
    };
    let (mut mesh, edges) = cleaned(&c.vertices, &c.triangles)?;
    if !c.keep_position {
        let (mut lo, mut hi) = (DVec3::INFINITY, DVec3::NEG_INFINITY);
        for v in &mesh.vertices {
            lo = lo.min(*v);
            hi = hi.max(*v);
        }
        let shift = DVec3::new(snap((lo.x + hi.x) / 2.0), snap((lo.y + hi.y) / 2.0), lo.z);
        mesh.vertices
            .iter_mut()
            .for_each(|v| *v = (*v - shift).map(snap));
    }
    let kind = match c.kind {
        ImportKind::Mesh => BodyKind::Mesh,
        ImportKind::Editable => BodyKind::Editable,
        ImportKind::Auto if mesh.is_closed_with(&edges) && mesh.looks_angular_with(&edges) => {
            BodyKind::Editable
        }
        ImportKind::Auto => BodyKind::Mesh,
    };
    let (kind, faces) = match body_mesh(scene, &mesh, kind) {
        Ok(f) => (kind, f),
        // Auto falls back to a Mesh Body if the Faces cannot be rebuilt.
        Err(_) if c.kind == ImportKind::Auto => {
            (BodyKind::Mesh, body_mesh(scene, &mesh, BodyKind::Mesh)?)
        }
        Err(e) => return Err(e),
    };
    let id = scene.alloc_id();
    scene.bodies.push(Body {
        id,
        name,
        kind,
        mesh: Arc::new(faces),
        hidden: false,
    });
    Ok(Outcome {
        created: vec![id],
        ..Default::default()
    })
}

fn body_index(scene: &Scene, id: EntityId) -> Result<usize, CommandError> {
    scene
        .bodies
        .iter()
        .position(|b| b.id == id)
        .ok_or_else(|| match scene.contains(id) {
            true => CommandError::Invalid(format!("id {} is not a Body", id.0)),
            false => CommandError::NotFound(id),
        })
}

fn convert_body(scene: &mut Scene, c: &ConvertBody) -> Result<Outcome, CommandError> {
    let bi = body_index(scene, c.id)?;
    let mesh = TriMesh::from_faces(&scene.bodies[bi].mesh);
    let faces = body_mesh(scene, &mesh, c.to)?;
    let body = &mut scene.bodies[bi];
    body.mesh = Arc::new(faces);
    body.kind = c.to;
    Ok(Outcome {
        modified: vec![c.id],
        ..Default::default()
    })
}

fn repair(scene: &mut Scene, c: &Repair) -> Result<Outcome, CommandError> {
    let bi = body_index(scene, c.id)?;
    let mut mesh = TriMesh::from_faces(&scene.bodies[bi].mesh).weld();
    mesh.drop_bad_triangles();
    if mesh.triangles.is_empty() {
        return Err(CommandError::Invalid("nothing is left to repair".into()));
    }
    mesh.orient();
    if mesh.fill_holes(MAX_HOLE_EDGES) > 0 {
        mesh.orient();
    }
    let kind = scene.bodies[bi].kind;
    let (kind, faces) = match body_mesh(scene, &mesh, kind) {
        Ok(f) => (kind, f),
        Err(_) => (BodyKind::Mesh, body_mesh(scene, &mesh, BodyKind::Mesh)?),
    };
    let body = &mut scene.bodies[bi];
    body.mesh = Arc::new(faces);
    body.kind = kind;
    Ok(Outcome {
        modified: vec![c.id],
        ..Default::default()
    })
}

fn add_guide(scene: &mut Scene, c: &AddGuide) -> Result<Outcome, CommandError> {
    finite(&c.point)?;
    let direction = match c.direction {
        Some(d) => {
            finite(&d)?;
            Some(
                DVec3::from_array(d)
                    .try_normalize()
                    .ok_or_else(|| CommandError::Invalid("direction must not be zero".into()))?,
            )
        }
        None => None,
    };
    let id = scene.alloc_id();
    scene.guides.push(Guide {
        id,
        point: DVec3::from_array(c.point),
        direction,
    });
    Ok(Outcome {
        created: vec![id],
        ..Default::default()
    })
}

fn boolean(scene: &mut Scene, c: &Boolean) -> Result<Outcome, CommandError> {
    if c.target == c.tool {
        return Err(CommandError::Invalid(
            "target and tool must be different Bodies".into(),
        ));
    }
    let ti = scene
        .bodies
        .iter()
        .position(|b| b.id == c.target)
        .ok_or(CommandError::NotFound(c.target))?;
    let tool = scene.body(c.tool).ok_or(CommandError::NotFound(c.tool))?;
    let (a, b) = (scene.bodies[ti].mesh.clone(), tool.mesh.clone());
    let mut mesh = crate::boolean::boolean(&a, &b, c.op, || scene.alloc_id())
        .map_err(CommandError::Invalid)?;
    if scene.bodies[ti].kind == BodyKind::Mesh {
        mesh = TriMesh::from_faces(&mesh).triangle_faces(|| scene.alloc_id());
    } else if c.keep_tool {
        // The tool keeps its Faces, so those the target got from it need new ids.
        let kept: HashSet<EntityId> = b.faces.iter().map(|f| f.id).collect();
        for f in mesh.faces.iter_mut().filter(|f| kept.contains(&f.id)) {
            f.id = scene.alloc_id();
        }
    }
    scene.bodies[ti].mesh = Arc::new(mesh);
    let mut outcome = Outcome {
        modified: vec![c.target],
        ..Default::default()
    };
    if !c.keep_tool {
        scene.bodies.retain(|b| b.id != c.tool);
        outcome.removed.push(c.tool);
    }
    Ok(outcome)
}

fn cut(scene: &mut Scene, c: &Cut) -> Result<Outcome, CommandError> {
    let normal = DVec3::from_array(c.normal.unwrap_or([0.0, 0.0, 1.0]));
    let section = Section::new(DVec3::from_array(c.point), normal).ok_or_else(|| {
        CommandError::Invalid("point must be finite and normal finite and not zero".into())
    })?;
    if let Some(&id) = c.ids.iter().find(|&&id| !scene.contains(id)) {
        return Err(CommandError::NotFound(id));
    }
    let ids: Vec<EntityId> = if c.ids.is_empty() {
        scene.visible_bodies().map(|b| b.id).collect()
    } else {
        scene.bodies_in(&c.ids)
    };
    let mut holes = pin_holes(scene, &section, &ids, c.pins.as_ref())?;
    let mut outcome = Outcome::default();
    for id in ids {
        let bi = body_index(scene, id)?;
        let mut body = scene.bodies[bi].clone();
        if let Some(holes) = holes.remove(&id) {
            drill(scene, &mut body, &holes)?;
        }
        let parts = section
            .split(&body, || scene.alloc_id())
            .map_err(|e| CommandError::Invalid(format!("cannot cut '{}': {e}", body.name)))?;
        let Some([(kind, mesh), (other_kind, other_mesh)]) = parts else {
            continue;
        };
        let new = scene.alloc_id();
        scene.bodies[bi].kind = kind;
        scene.bodies[bi].mesh = Arc::new(mesh);
        let other = Body {
            id: new,
            name: format!("{} cut", body.name),
            kind: other_kind,
            mesh: Arc::new(other_mesh),
            hidden: body.hidden,
        };
        scene.bodies.insert(bi + 1, other);
        for g in &mut scene.groups {
            if let Some(i) = g.children.iter().position(|&x| x == id) {
                g.children.insert(i + 1, new);
            }
        }
        outcome.modified.push(id);
        outcome.created.push(new);
    }
    if outcome.modified.is_empty() {
        return Err(CommandError::Invalid(
            "the plane passes through no Body".into(),
        ));
    }
    if let Some(p) = &c.pins {
        outcome.created.extend(add_pins(scene, p));
    }
    Ok(outcome)
}

fn pin_size(p: &Pins) -> PinSize {
    let d = PinSize::default();
    PinSize {
        diameter: p.diameter.unwrap_or(d.diameter),
        depth: p.depth.unwrap_or(d.depth),
        clearance: p.clearance.unwrap_or(d.clearance),
    }
}

/// The holes for `pins` by the Body among `ids` they go into.
fn pin_holes(
    scene: &mut Scene,
    section: &Section,
    ids: &[EntityId],
    pins: Option<&Pins>,
) -> Result<HashMap<EntityId, Vec<FaceMesh>>, CommandError> {
    let mut holes: HashMap<EntityId, Vec<FaceMesh>> = HashMap::new();
    let Some(pins) = pins else {
        return Ok(holes);
    };
    let size = pin_size(pins);
    size.check().map_err(CommandError::Invalid)?;
    finite(pins.at.as_flattened())?;
    let at: Vec<DVec3> = pins.at.iter().map(|p| DVec3::from_array(*p)).collect();
    let material = CutMaterial::new(*section, ids.iter().filter_map(|id| scene.body(*id)));
    for (i, &p) in at.iter().enumerate() {
        let body = material
            .pin_body(scene, p, &size, &at[..i])
            .map_err(|e| CommandError::Invalid(format!("pin {}: {e}", i + 1)))?;
        let hole = size.hole(section, section.project(p), || scene.alloc_id());
        holes.entry(body).or_default().push(hole);
    }
    Ok(holes)
}

/// Takes `holes` out of `body`; they must lie entirely in its material.
fn drill(scene: &mut Scene, body: &mut Body, holes: &[FaceMesh]) -> Result<(), CommandError> {
    let fail = |e: String| CommandError::Invalid(format!("cannot drill '{}': {e}", body.name));
    let mut mesh = (*body.mesh).clone();
    for hole in holes {
        mesh = crate::boolean::boolean(&mesh, hole, BooleanOp::Subtract, || scene.alloc_id())
            .map_err(fail)?;
    }
    let drilled: f64 = holes.iter().map(FaceMesh::volume).sum();
    if (body.mesh.volume() - mesh.volume() - drilled).abs() > 1e-4 * drilled {
        return Err(fail("a pin would break through its surface".into()));
    }
    if body.kind == BodyKind::Mesh {
        mesh = TriMesh::from_faces(&mesh).triangle_faces(|| scene.alloc_id());
    }
    body.mesh = Arc::new(mesh);
    Ok(())
}

/// Lays the pins in a row on the ground, beside everything visible.
fn add_pins(scene: &mut Scene, pins: &Pins) -> Vec<EntityId> {
    const GAP: f64 = 5.0;
    let size = pin_size(pins);
    let visible: Vec<EntityId> = scene.visible_bodies().map(|b| b.id).collect();
    let (lo, hi) = crate::measure::bounds(scene, &visible).unwrap_or_default();
    let first = scene
        .bodies
        .iter()
        .filter(|b| b.name.starts_with("Pin "))
        .count()
        + 1;
    (0..pins.at.len())
        .map(|i| {
            let y = lo.y + size.diameter / 2.0 + i as f64 * (size.diameter + GAP);
            let mesh = size.pin(DVec2::new(hi.x + GAP, y), || scene.alloc_id());
            let id = scene.alloc_id();
            scene.bodies.push(Body {
                id,
                name: format!("Pin {}", first + i),
                kind: BodyKind::Editable,
                mesh: Arc::new(mesh),
                hidden: false,
            });
            id
        })
        .collect()
}

fn push_pull(scene: &mut Scene, c: &PushPull) -> Result<Outcome, CommandError> {
    finite(&[c.distance])?;
    if is_negligible(c.distance) {
        return Err(CommandError::Invalid("distance must not be zero".into()));
    }
    if let Some(i) = scene.sketch.iter().position(|s| s.id == c.face) {
        let sketch = scene.sketch.remove(i);
        let mesh = FaceMesh::prism_with_holes(
            &sketch.outline,
            &sketch.holes,
            sketch.normal,
            c.distance,
            || scene.alloc_id(),
        );
        let id = scene.alloc_id();
        let name = format!("Body {}", scene.bodies.len() + 1);
        scene.bodies.push(Body {
            id,
            name,
            kind: BodyKind::Editable,
            mesh: Arc::new(mesh),
            hidden: false,
        });
        return Ok(Outcome {
            created: vec![id],
            removed: vec![sketch.id],
            ..Default::default()
        });
    }
    let bi = scene
        .bodies
        .iter()
        .position(|b| b.mesh.face_index(c.face).is_some())
        .ok_or(CommandError::NotFound(c.face))?;
    editable(&scene.bodies[bi])?;
    let mut mesh = (*scene.bodies[bi].mesh).clone();
    let fi = mesh.face_index(c.face).expect("found above");
    mesh.push_pull(fi, c.distance, || scene.alloc_id())
        .map_err(CommandError::Invalid)?;
    scene.bodies[bi].mesh = Arc::new(mesh);
    Ok(Outcome {
        modified: vec![scene.bodies[bi].id],
        ..Default::default()
    })
}

fn delete(scene: &mut Scene, c: &Delete) -> Result<Outcome, CommandError> {
    if !scene.contains(c.id) {
        return Err(CommandError::NotFound(c.id));
    }
    scene.sketch.retain(|s| s.id != c.id);
    scene.edges.retain(|e| e.id != c.id);
    scene.bodies.retain(|b| b.id != c.id);
    scene.guides.retain(|g| g.id != c.id);
    let mut removed = vec![c.id];
    if scene.group(c.id).is_some() {
        let inside: Vec<EntityId> = scene
            .groups
            .iter()
            .map(|g| g.id)
            .chain(scene.bodies.iter().map(|b| b.id))
            .filter(|&x| scene.is_inside(x, c.id))
            .collect();
        scene.bodies.retain(|b| !inside.contains(&b.id));
        scene
            .groups
            .retain(|g| g.id != c.id && !inside.contains(&g.id));
        removed.extend(inside);
    }
    Ok(Outcome {
        removed,
        ..Default::default()
    })
}

fn move_entities(scene: &mut Scene, c: &Move) -> Result<Outcome, CommandError> {
    finite(&c.offset)?;
    let offset = DVec3::from_array(c.offset);
    if !c.copy && offset.length() < crate::tolerance::MERGE_TOLERANCE {
        return Err(CommandError::Invalid("offset must not be zero".into()));
    }
    transform_entities(scene, &c.ids, c.copy, RIGID, |p| p + offset, |d| d)
}

fn rotate_entities(scene: &mut Scene, c: &Rotate) -> Result<Outcome, CommandError> {
    finite(&[c.center[0], c.center[1], c.center[2], c.angle])?;
    finite(&c.axis)?;
    let axis = DVec3::from_array(c.axis)
        .try_normalize()
        .ok_or_else(|| CommandError::Invalid("axis must not be zero".into()))?;
    let turns = c.angle / 360.0;
    if !c.copy && (turns - turns.round()).abs() < 1e-12 {
        return Err(CommandError::Invalid(
            "angle must not be zero or a full turn".into(),
        ));
    }
    let r = rotation(axis, c.angle);
    let center = DVec3::from_array(c.center);
    transform_entities(
        scene,
        &c.ids,
        c.copy,
        RIGID,
        |p| center + r * (p - center),
        |d| r * d,
    )
}

fn scale_entities(scene: &mut Scene, c: &Scale) -> Result<Outcome, CommandError> {
    finite(&c.center)?;
    finite(&c.factors)?;
    let f = DVec3::from_array(c.factors);
    if f.abs().min_element() < 1e-9 {
        return Err(CommandError::Invalid("factors must not be zero".into()));
    }
    if !c.copy && f == DVec3::ONE {
        return Err(CommandError::Invalid(
            "factors [1, 1, 1] change nothing".into(),
        ));
    }
    let center = DVec3::from_array(c.center);
    let shape = Shape {
        mirrored: f.x * f.y * f.z < 0.0,
        keeps_angles: f.x.abs() == f.y.abs() && f.y.abs() == f.z.abs(),
    };
    // Normals transform with the inverse transpose, i.e. divide by the factors.
    transform_entities(
        scene,
        &c.ids,
        c.copy,
        shape,
        |p| center + (p - center) * f,
        |n| (n / f).normalize(),
    )
}

/// Refuses a Mesh Body, whose Faces cannot be worked on.
fn editable(body: &Body) -> Result<(), CommandError> {
    match body.kind {
        BodyKind::Editable => Ok(()),
        BodyKind::Mesh => Err(CommandError::Invalid(format!(
            "'{}' is a Mesh Body; convert_body it to editable first",
            body.name
        ))),
    }
}

fn scale_face(scene: &mut Scene, c: &ScaleFace) -> Result<Outcome, CommandError> {
    finite(&[c.factor])?;
    finite(&c.center.unwrap_or_default())?;
    if c.factor < 0.0 {
        return Err(CommandError::Invalid(
            "the factor must not be negative".into(),
        ));
    }
    if c.factor == 1.0 {
        return Err(CommandError::Invalid("factor 1 changes nothing".into()));
    }
    let center = match c.center {
        Some(p) => DVec3::from_array(p),
        None => {
            crate::measure::face_middle(scene, c.face)
                .ok_or(CommandError::NotFound(c.face))?
                .0
        }
    };
    if let Some(sketch) = scene.sketch.iter().find(|s| s.id == c.face) {
        if c.factor == 0.0 {
            return Err(CommandError::Invalid(
                "only a face of a body can shrink to a tip".into(),
            ));
        }
        let off = sketch.normal * sketch.normal.dot(center - sketch.outline[0]);
        let center = center - off;
        return transform_entities(
            scene,
            &[c.face],
            false,
            RIGID,
            |p| center + (p - center) * c.factor,
            |n| n,
        );
    }
    let bi = scene
        .bodies
        .iter()
        .position(|b| b.mesh.face_index(c.face).is_some())
        .ok_or(CommandError::NotFound(c.face))?;
    editable(&scene.bodies[bi])?;
    let mut mesh = (*scene.bodies[bi].mesh).clone();
    let fi = mesh.face_index(c.face).expect("found above");
    mesh.scale_face(fi, center, c.factor)
        .map_err(CommandError::Invalid)?;
    scene.bodies[bi].mesh = Arc::new(mesh);
    Ok(Outcome {
        modified: vec![scene.bodies[bi].id],
        ..Default::default()
    })
}

/// Where place_on_plane puts things: turn by `r` about `centre`, then move by `offset`.
struct Placement {
    r: glam::DMat3,
    centre: DVec3,
    offset: DVec3,
}

impl Placement {
    fn point(&self, p: DVec3) -> DVec3 {
        self.centre + self.r * (p - self.centre) + self.offset
    }
}

fn placement(scene: &Scene, c: &PlaceOnPlane) -> Result<Placement, CommandError> {
    if c.ids.is_empty() {
        return Err(CommandError::Invalid("ids must not be empty".into()));
    }
    for &id in &c.ids {
        if !scene.contains(id) {
            return Err(CommandError::NotFound(id));
        }
    }
    let bodies = scene.bodies_in(&c.ids);
    let face_of = |face: EntityId| -> Result<(&Body, DVec3, Vec<DVec3>), CommandError> {
        let body = scene
            .body_of_face(face)
            .ok_or(CommandError::NotFound(face))?;
        let f = &body.mesh.faces[body.mesh.face_index(face).expect("found")];
        let normal = body
            .mesh
            .face_normal(f)
            .try_normalize()
            .ok_or_else(|| CommandError::Invalid(format!("Face {} has no normal", face.0)))?;
        Ok((body, normal, body.mesh.face_points(f)))
    };
    // The plane: a point on it and its unit normal.
    let (origin, n) = match c.onto {
        Some(onto) => {
            if c.point.is_some() || c.normal.is_some() {
                return Err(CommandError::Invalid(
                    "give either onto or point and normal, not both".into(),
                ));
            }
            let (body, normal, points) = face_of(onto)?;
            if bodies.contains(&body.id) {
                return Err(CommandError::Invalid(
                    "onto must be a Face of a Body that is not being placed".into(),
                ));
            }
            (points[0], normal)
        }
        None => {
            let point = c.point.unwrap_or([0.0; 3]);
            let normal = c.normal.unwrap_or([0.0, 0.0, 1.0]);
            finite(&point)?;
            finite(&normal)?;
            let n = DVec3::from_array(normal)
                .try_normalize()
                .ok_or_else(|| CommandError::Invalid("normal must not be zero".into()))?;
            (DVec3::from_array(point), n)
        }
    };
    let n = if c.back { -n } else { n };
    // Turn the Face to lay down against the normal, about its centre.
    let (turn, rest) = match c.face {
        Some(face) => {
            let (body, normal, points) = face_of(face)?;
            if !bodies.contains(&body.id) {
                return Err(CommandError::Invalid(
                    "face must be a Face of a Body that is being placed".into(),
                ));
            }
            let centre = points.iter().sum::<DVec3>() / points.len() as f64;
            let r = turn_onto(normal, -n);
            (Some((r, centre)), Some(centre))
        }
        None => (None, None),
    };
    let turned = |p: DVec3| match turn {
        Some((r, centre)) => centre + r * (p - centre),
        None => p,
    };
    // How far above the plane the turned entities are.
    let height = match rest {
        Some(centre) => (centre - origin).dot(n),
        None => {
            let lowest = crate::measure::bounds_points(scene, &c.ids)
                .map(|p| (turned(p) - origin).dot(n))
                .fold(f64::INFINITY, f64::min);
            if lowest == f64::INFINITY {
                return Err(CommandError::Invalid(
                    "nothing to place: guides alone have no lowest point".into(),
                ));
            }
            lowest
        }
    };
    let offset = -n * height;
    let unturned = turn.is_none_or(|(r, _)| r == glam::DMat3::IDENTITY);
    if unturned && offset.length() < crate::tolerance::MERGE_TOLERANCE {
        return Err(CommandError::Invalid(crate::command::ALREADY_PLACED.into()));
    }
    let (r, centre) = turn.unwrap_or((glam::DMat3::IDENTITY, DVec3::ZERO));
    Ok(Placement { r, centre, offset })
}

fn place_on_plane(scene: &mut Scene, c: &PlaceOnPlane) -> Result<Outcome, CommandError> {
    let placement = placement(scene, c)?;
    let r = placement.r;
    transform_entities(
        scene,
        &c.ids,
        false,
        RIGID,
        |p| placement.point(p),
        |d| r * d,
    )
}

/// The rotation that turns the unit vector `from` into the unit vector `to`
/// by the smallest angle; a half turn about an axis across `to` if they are
/// opposite. Angles within 1e-9° of a quarter turn are made exact.
fn turn_onto(from: DVec3, to: DVec3) -> glam::DMat3 {
    let cos = from.dot(to).clamp(-1.0, 1.0);
    let axis = from.cross(to);
    let mut degrees = cos.acos().to_degrees();
    let quarters = (degrees / 90.0).round();
    if (degrees - quarters * 90.0).abs() < 1e-9 {
        degrees = quarters * 90.0;
    }
    if degrees == 0.0 {
        return glam::DMat3::IDENTITY;
    }
    let axis = match axis.try_normalize() {
        Some(a) if degrees < 180.0 => a,
        _ => drawing_axes(to, None).expect("unit vector").0,
    };
    rotation(axis, degrees)
}

/// A Move, Rotate or Scale as one affine matrix.
#[derive(Clone, Debug, PartialEq)]
pub struct Transform {
    /// The ids the Command names.
    pub ids: Vec<EntityId>,
    /// Maps a point where it is to where the Command puts it.
    pub matrix: glam::DMat4,
    /// Whether the Command transforms copies and keeps the originals.
    pub copy: bool,
}

impl Command {
    /// The matrix a Move, Rotate or Scale applies; `None` for every other
    /// Command and for a Rotate about a zero axis. Lets a preview place
    /// unchanged meshes instead of transforming them.
    pub fn transform(&self) -> Option<Transform> {
        let (ids, matrix, copy) = match self {
            Command::Move(c) => (
                &c.ids,
                glam::DMat4::from_translation(DVec3::from_array(c.offset)),
                c.copy,
            ),
            Command::Rotate(c) => {
                let axis = DVec3::from_array(c.axis).try_normalize()?;
                let center = DVec3::from_array(c.center);
                let r = glam::DMat4::from_mat3(rotation(axis, c.angle));
                let m = glam::DMat4::from_translation(center)
                    * r
                    * glam::DMat4::from_translation(-center);
                (&c.ids, m, c.copy)
            }
            Command::Scale(c) => {
                let center = DVec3::from_array(c.center);
                let m = glam::DMat4::from_translation(center)
                    * glam::DMat4::from_scale(DVec3::from_array(c.factors))
                    * glam::DMat4::from_translation(-center);
                (&c.ids, m, c.copy)
            }
            _ => return None,
        };
        Some(Transform {
            ids: ids.clone(),
            matrix,
            copy,
        })
    }

    /// This Move, Rotate or Scale applied to `ids` instead; `None` for
    /// every other Command.
    pub fn with_ids(&self, ids: Vec<EntityId>) -> Option<Command> {
        let mut c = self.clone();
        match &mut c {
            Command::Move(m) => m.ids = ids,
            Command::Rotate(r) => r.ids = ids,
            Command::Scale(s) => s.ids = ids,
            _ => return None,
        }
        Some(c)
    }
}

/// Rotation matrix about the unit vector `axis` by `degrees` (Rodrigues).
/// Sine and cosine of multiples of 90° are exact, so quarter turns of
/// coordinates on the grid stay on it.
fn rotation(axis: DVec3, degrees: f64) -> glam::DMat3 {
    let quarter = degrees / 90.0;
    let (s, c) = if quarter == quarter.round() {
        match (quarter as i64).rem_euclid(4) {
            0 => (0.0, 1.0),
            1 => (1.0, 0.0),
            2 => (0.0, -1.0),
            _ => (-1.0, 0.0),
        }
    } else {
        degrees.to_radians().sin_cos()
    };
    let k = axis;
    let cross = glam::DMat3::from_cols(
        DVec3::new(0.0, k.z, -k.y),
        DVec3::new(-k.z, 0.0, k.x),
        DVec3::new(k.y, -k.x, 0.0),
    );
    let outer = glam::DMat3::from_cols(k * k.x, k * k.y, k * k.z);
    glam::DMat3::IDENTITY * c + cross * s + outer * (1.0 - c)
}

/// Applies an affine transform to Bodies, Sketch Faces, loose Edges and
/// Guides: `point` maps
/// positions, `normal` maps Sketch Face normals, and `mirrored` (a negative
/// determinant) reverses every loop so Faces keep their orientation. With
/// `copy` the transformed copies get new ids and the originals stay. Fails
/// if an Edge would become shorter than the merge tolerance.
/// What an affine transform does to shapes besides placing them.
#[derive(Clone, Copy)]
struct Shape {
    /// A negative determinant: loops must be reversed.
    mirrored: bool,
    /// A similarity (rigid, possibly mirrored, uniformly scaled): angles
    /// between Faces stay, so a mesh's edge analysis carries over.
    keeps_angles: bool,
}

const RIGID: Shape = Shape {
    mirrored: false,
    keeps_angles: true,
};

/// Gives `to`, a transform of `from` by `shape`, the edge analysis of `from`
/// if that keeps it.
fn carry(shape: Shape, from: &Arc<FaceMesh>, to: &Arc<FaceMesh>) {
    if shape.keeps_angles {
        crate::cache::carry_edges(from, to);
    }
}

fn transform_entities(
    scene: &mut Scene,
    ids: &[EntityId],
    copy: bool,
    shape: Shape,
    point: impl Fn(DVec3) -> DVec3,
    normal: impl Fn(DVec3) -> DVec3,
) -> Result<Outcome, CommandError> {
    let collapsed = || {
        CommandError::Invalid(format!(
            "an Edge would be shorter than the merge tolerance ({} mm)",
            crate::tolerance::MERGE_TOLERANCE
        ))
    };
    if ids.is_empty() {
        return Err(CommandError::Invalid("ids must not be empty".into()));
    }
    no_nested(scene, ids)?;
    for (i, id) in ids.iter().enumerate() {
        if ids[..i].contains(id) {
            return Err(CommandError::Invalid(format!(
                "id {} is listed twice",
                id.0
            )));
        }
        if !scene.contains(*id) {
            return Err(CommandError::NotFound(*id));
        }
    }
    let mut outcome = Outcome::default();
    for &id in ids {
        if scene.group(id).is_some() {
            if copy {
                let parent = scene.parent(id);
                let new = copy_group(scene, id, shape, &point)?;
                attach(scene, new, parent, Some(id));
                outcome.created.push(new);
            } else {
                for b in scene.bodies_in(&[id]) {
                    let bi = scene.bodies.iter().position(|x| x.id == b).expect("body");
                    let old = scene.bodies[bi].mesh.clone();
                    scene.bodies[bi] = transformed_body(&scene.bodies[bi], shape.mirrored, &point)?;
                    carry(shape, &old, &scene.bodies[bi].mesh);
                }
                outcome.modified.push(id);
            }
        } else if let Some(bi) = scene.bodies.iter().position(|b| b.id == id) {
            let old = scene.bodies[bi].mesh.clone();
            let body = transformed_body(&scene.bodies[bi], shape.mirrored, &point)?;
            if copy {
                let parent = scene.parent(id);
                let new = push_body_copy(scene, body, true);
                carry(shape, &old, &scene.body(new).expect("pushed").mesh);
                attach(scene, new, parent, Some(id));
                outcome.created.push(new);
            } else {
                scene.bodies[bi] = body;
                carry(shape, &old, &scene.bodies[bi].mesh);
                outcome.modified.push(id);
            }
        } else if let Some(gi) = scene.guides.iter().position(|g| g.id == id) {
            let mut guide = scene.guides[gi].clone();
            let from = guide.point;
            guide.point = point(from);
            // Directions map like the difference of two points.
            guide.direction = guide
                .direction
                .map(|d| (point(from + d) - guide.point).normalize());
            if copy {
                guide.id = scene.alloc_id();
                outcome.created.push(guide.id);
                scene.guides.push(guide);
            } else {
                scene.guides[gi] = guide;
                outcome.modified.push(id);
            }
        } else if let Some(ei) = scene.edges.iter().position(|e| e.id == id) {
            let mut edge = scene.edges[ei].clone();
            (edge.a, edge.b) = (point(edge.a), point(edge.b));
            if has_short_edge(&[edge.a, edge.b]) {
                return Err(collapsed());
            }
            if copy {
                edge.id = scene.alloc_id();
                outcome.created.push(edge.id);
                scene.edges.push(edge);
            } else {
                scene.edges[ei] = edge;
                outcome.modified.push(id);
            }
        } else {
            let si = scene
                .sketch
                .iter()
                .position(|s| s.id == id)
                .expect("checked above");
            let mut face = scene.sketch[si].clone();
            face.outline.iter_mut().for_each(|p| *p = point(*p));
            face.holes.iter_mut().flatten().for_each(|p| *p = point(*p));
            face.normal = normal(face.normal);
            if shape.mirrored {
                face.outline.reverse();
                face.holes.iter_mut().for_each(|h| h.reverse());
            }
            if face.loops().any(|l| has_short_edge(l)) {
                return Err(collapsed());
            }
            if copy {
                face.id = scene.alloc_id();
                outcome.created.push(face.id);
                scene.sketch.push(face);
            } else {
                scene.sketch[si] = face;
                outcome.modified.push(id);
            }
        }
    }
    Ok(outcome)
}

fn collapsed() -> CommandError {
    CommandError::Invalid(format!(
        "an Edge would be shorter than the merge tolerance ({} mm)",
        crate::tolerance::MERGE_TOLERANCE
    ))
}

/// `body` with every vertex mapped by `point`; loops reversed when `mirrored`.
fn transformed_body(
    body: &Body,
    mirrored: bool,
    point: &dyn Fn(DVec3) -> DVec3,
) -> Result<Body, CommandError> {
    let mut body = body.clone();
    let mesh = Arc::make_mut(&mut body.mesh);
    mesh.vertices.iter_mut().for_each(|v| *v = point(*v));
    if mirrored {
        for f in &mut mesh.faces {
            f.outer.reverse();
            f.holes.iter_mut().for_each(|h| h.reverse());
        }
    }
    let mesh = &body.mesh;
    let p = |i: u32| mesh.vertices[i as usize];
    let short = mesh.faces.iter().flat_map(|f| f.loops()).any(|l| {
        (0..l.len())
            .any(|k| p(l[k]).distance(p(l[(k + 1) % l.len()])) < crate::tolerance::MERGE_TOLERANCE)
    });
    if short {
        return Err(collapsed());
    }
    Ok(body)
}

/// Adds `body` as a copy with new ids for it and its Faces; returns its id.
fn push_body_copy(scene: &mut Scene, mut body: Body, rename: bool) -> EntityId {
    for f in &mut Arc::make_mut(&mut body.mesh).faces {
        f.id = scene.alloc_id();
    }
    body.id = scene.alloc_id();
    if rename {
        body.name = format!("{} copy", body.name);
    }
    let id = body.id;
    scene.bodies.push(body);
    id
}

/// Copies the Group `id` and everything inside it, transformed; the copy is
/// not attached to any Group yet. Returns the copy's id.
fn copy_group(
    scene: &mut Scene,
    id: EntityId,
    shape: Shape,
    point: &dyn Fn(DVec3) -> DVec3,
) -> Result<EntityId, CommandError> {
    let group = scene.group(id).cloned().expect("a Group");
    let mut children = Vec::new();
    for c in group.children {
        if scene.group(c).is_some() {
            children.push(copy_group(scene, c, shape, point)?);
        } else if let Some(b) = scene.body(c) {
            let old = b.mesh.clone();
            let body = transformed_body(b, shape.mirrored, point)?;
            let new = push_body_copy(scene, body, false);
            carry(shape, &old, &scene.body(new).expect("pushed").mesh);
            children.push(new);
        }
    }
    let new = scene.alloc_id();
    scene.groups.push(Group {
        id: new,
        name: format!("{} copy", group.name),
        children,
        hidden: group.hidden,
    });
    Ok(new)
}

fn has_short_edge(ring: &[DVec3]) -> bool {
    (0..ring.len())
        .any(|i| ring[i].distance(ring[(i + 1) % ring.len()]) < crate::tolerance::MERGE_TOLERANCE)
}
