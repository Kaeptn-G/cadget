//! Document: a Scene plus undo/redo, mutated only through Commands. The
//! submodules hold what each Command does to the scene.

mod cut;
mod draw;
mod edges;
mod groups;
mod import;
mod place;
mod solid;
mod template;
mod thread;
mod transform;

pub use edges::preview as preview_edges;
pub use template::template_of;
pub use thread::preview as preview_thread;
pub use transform::Transform;

use glam::DVec3;

use crate::command::{Command, CommandError, Outcome};
use crate::draw::drawing_axes;
use crate::scene::{EntityId, Scene};

use cut::cut;
use draw::{add_guide, draw_circle, draw_line, draw_outline, draw_rectangle, draw_sphere};
use edges::{chamfer_edges, round_edges};
use groups::{make_group, rename, set_color, set_group, set_visible, ungroup};
pub(crate) use import::cleaned;
use import::{convert_body, import_mesh, repair, separate};
use place::place_on_plane;
use solid::{boolean, delete, push_pull, rotate_face, scale_face};
use template::place_template;
use thread::thread;
use transform::{move_entities, rotate_entities, scale_entities};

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
    scene.bodies.iter_mut().for_each(groups::settle_color);
    scene
        .validate()
        .unwrap_or_else(|e| panic!("VALIDATE {cmd:?}: {e}"));
    Ok(outcome)
}

fn apply_command(scene: &mut Scene, cmd: &Command) -> Result<Outcome, CommandError> {
    match cmd {
        Command::DrawRectangle(c) => draw_rectangle(scene, c),
        Command::DrawCircle(c) => draw_circle(scene, c),
        Command::DrawOutline(c) => draw_outline(scene, c),
        Command::DrawSphere(c) => draw_sphere(scene, c),
        Command::Thread(c) => thread(scene, c),
        Command::DrawLine(c) => draw_line(scene, c),
        Command::PushPull(c) => push_pull(scene, c),
        Command::Boolean(c) => boolean(scene, c),
        Command::Cut(c) => cut(scene, c),
        Command::Delete(c) => delete(scene, c),
        Command::Move(c) => move_entities(scene, c),
        Command::Rotate(c) => rotate_entities(scene, c),
        Command::Scale(c) => scale_entities(scene, c),
        Command::ScaleFace(c) => scale_face(scene, c),
        Command::RotateFace(c) => rotate_face(scene, c),
        Command::ChamferEdges(c) => chamfer_edges(scene, c),
        Command::RoundEdges(c) => round_edges(scene, c),
        Command::PlaceOnPlane(c) => place_on_plane(scene, c),
        Command::AddGuide(c) => add_guide(scene, c),
        Command::Group(c) => make_group(scene, c),
        Command::Ungroup(c) => ungroup(scene, c),
        Command::SetGroup(c) => set_group(scene, c),
        Command::Rename(c) => rename(scene, c),
        Command::SetVisible(c) => set_visible(scene, c),
        Command::SetColor(c) => set_color(scene, c),
        Command::ImportMesh(c) => import_mesh(scene, c),
        Command::ConvertBody(c) => convert_body(scene, c),
        Command::Repair(c) => repair(scene, c),
        Command::Separate(c) => separate(scene, c),
        Command::PlaceTemplate(c) => place_template(scene, c),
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
