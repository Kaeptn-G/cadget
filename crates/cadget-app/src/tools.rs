//! What the tools do, without a window: a [`Cursor`] and clicks, keys or typed
//! values go in; a preview, a [`Step`] for the app and what to tell the user
//! come out. Nothing here changes the scene (ADR 0003). Hints name the keys
//! by their action, as in `[ · {scale} again]`; see `Hotkeys::fill`.

use std::sync::Arc;

use cadget_core::boolean::{BooleanColors, BooleanOp};
use cadget_core::command::{
    AddGuide, Boolean, ChamferEdges, DrawCircle, DrawLine, DrawOutline, DrawRectangle, DrawSphere,
    Move, PlaceTemplate, PushPull, Rotate, RotateFace, RoundEdges, Scale, ScaleFace, SetColor,
    Thread,
};
use cadget_core::draw::drawing_axes;
use cadget_core::inference::{Axis, Constraint, Inference, InferenceKind};
use cadget_core::measure::{Along, ScaleValue, bounds, face_middle, scale_factors, tape_segment};
use cadget_core::outline::Outline;
use cadget_core::rounding::{EdgeShape, SharpEdges};
use cadget_core::section::{Section, SectionView};
use cadget_core::thread::ThreadSize;
use cadget_core::{Body, BodyKind, Color, Command, DVec3, EntityId, FaceMesh, Hit, Ray, Scene};
use cadget_render::Camera;
use glam::DVec2;

use crate::input::{Typed, fmt_mm, parse_typed, round_angle, round_to_zoom, signed_angle};
use crate::lang::{message, tr};
use crate::slide::{self, Slide};
use crate::templates::{Template, outline_error, outline_name, outline_sizes};

/// Capture radius of Inference in screen points.
pub const SNAP_RADIUS: f64 = 10.0;

/// Alt held longer than this is no tap ([`Tools::alt_tap`]).
pub const TAP_SECONDS: f64 = 0.4;

/// The least distance from the middle, in screen points, that counts as
/// factor 1 when scaling the selection.
const MIN_GRIP: f64 = 40.0;

/// How far the mouse goes, in screen points, before a template that was just
/// put down hangs on it again.
const MOVED_ON: f64 = 4.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ToolKind {
    Select,
    Line,
    Rectangle,
    Circle,
    Sphere,
    Thread,
    PushPull,
    Edges,
    Move,
    Rotate,
    Scale,
    Tape,
    Boolean,
    Drop,
    LayFlat,
    Section,
    Color,
    Templates,
}

/// What the mouse does with the Section tool.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SectionMode {
    Move,
    Tilt,
    /// Set the pins that will join the parts of a cut.
    Pins,
}

/// The plane a shape is drawn on: the clicked Face's plane, or the ground.
#[derive(Clone, Copy, Debug)]
pub struct DrawPlane {
    pub normal: DVec3,
    pub u: DVec3,
    pub v: DVec3,
}

impl DrawPlane {
    pub fn new(normal: DVec3) -> Self {
        let (u, v) = drawing_axes(normal, None).expect("face normals are non-zero");
        DrawPlane { normal, u, v }
    }

    /// Rounds `p` to the 0.01 mm grid within the plane.
    pub fn snap(&self, p: DVec3) -> DVec3 {
        let r = p.map(|x| round_to_zoom(x, 0.0));
        r - self.normal * self.normal.dot(r - p)
    }
}

/// An operation in progress (after the first click).
#[derive(Clone, Copy, Debug)]
pub enum Pending {
    Rectangle {
        first: DVec3,
        plane: DrawPlane,
    },
    Circle {
        center: DVec3,
        plane: DrawPlane,
        /// A sphere of the circle's radius around `center` instead.
        sphere: bool,
    },
    /// An outline that comes with Cadget, around `center`.
    Outline {
        /// Its shape, in the sizes whose proportions the mouse keeps.
        outline: Outline,
        center: DVec3,
        plane: DrawPlane,
    },
    /// One of the user's templates ([`Tools::template`]) hangs on the cursor;
    /// a click puts it down, and it hangs there again.
    Template,
    Boolean {
        target: EntityId,
    },
    /// Boolean with several Bodies selected ([`Tools::targets`]): a click on
    /// one makes it the base, and the others are applied to it.
    BooleanBase,
    PushPull {
        face: EntityId,
        anchor: DVec3,
        normal: DVec3,
        /// Where on screen it was gripped.
        start: DVec2,
    },
    /// Edges of the Body in [`Tools::picked`] are picked for a chamfer or a rounding.
    Edges,
    /// A threaded rod or hole, by [`Tools::thread_hole`]: its length follows the mouse.
    Thread {
        center: DVec3,
        normal: DVec3,
        /// The Body it starts on, for a hole.
        body: Option<EntityId>,
        /// Where on screen the length is 0.
        start: DVec2,
    },
    Line {
        /// Where the next Edge starts: the end of the previous one.
        start: DVec3,
        /// Where the chain began; clicking it again ends the chain.
        first: DVec3,
    },
    /// Drop or Lay flat has just placed [`Tools::targets`] (turning
    /// `face` down, for Lay flat) onto the ground or `onto`. A click on a
    /// Face of another Body places them there instead: if the document is
    /// still at `revision`, that undoes this placement first, so the new one
    /// starts from where they were and both stay one undo step.
    Placed {
        face: Option<EntityId>,
        onto: Option<EntityId>,
        /// `None` when they already lay there and nothing changed.
        revision: Option<u64>,
    },
    /// Move, Rotate and Scale work on [`Tools::targets`].
    Move {
        /// The point picked up; it follows the cursor.
        base: DVec3,
        /// Where it could as well have been picked up.
        held: Slide,
    },
    Rotate {
        /// Rotate, set to Face: only this Face of a Body turns.
        face: Option<EntityId>,
        center: DVec3,
        axis: DVec3,
        /// Unit direction of 0°, set by the second click.
        reference: Option<DVec3>,
        /// Started on the selection or on a Face: the mouse sets the 0° direction where
        /// it is, and the arrow keys still pick the axis.
        held: bool,
    },
    /// Scale, started on the selection: by how far the mouse is from `center`.
    ScaleBy {
        center: DVec3,
        /// How far it was at factor 1, in screen points; set once the mouse
        /// is in the viewport.
        grip: Option<f64>,
    },
    Scale {
        /// The point that stays in place.
        center: DVec3,
        /// The point that is dragged, set by the second click.
        reference: Option<DVec3>,
    },
    /// Scale, set to Face.
    ScaleFace {
        face: EntityId,
        /// The middle of the Face.
        center: DVec3,
        normal: DVec3,
        /// Distance from `center` that is factor 1: where the Face was gripped.
        grip: f64,
    },
    Tape {
        /// Where the tape starts.
        start: DVec3,
        /// Direction of the Edge or guide line the tape started on: the tape
        /// then pulls a parallel guide line.
        along: Option<DVec3>,
    },
    /// The section plane follows the mouse; [`Tools::section`] is where it is now.
    Section {
        /// Where it was; cancelling puts it back.
        from: Section,
        /// The point on it that was gripped.
        anchor: DVec3,
        /// Where on screen it was gripped.
        start: DVec2,
        /// Turn it about an axis through `anchor` instead of moving it.
        tilt: bool,
        /// How far it has moved (mm) or turned (degrees).
        value: f64,
    },
}

/// The Edges picked for a chamfer or a rounding, all of one Body.
#[derive(Clone, Debug)]
pub struct Picked {
    pub body: EntityId,
    /// The Body when they were picked: the numbers below are only good for it.
    pub mesh: Arc<FaceMesh>,
    /// Numbers of its sharp Edges. Each run is what one click takes; the Edge
    /// clicked comes first.
    pub runs: Vec<Vec<usize>>,
}

impl Picked {
    fn new(body: &Body) -> Self {
        Picked {
            body: body.id,
            mesh: body.mesh.clone(),
            runs: Vec::new(),
        }
    }

    /// Takes `runs`, or leaves them out if all of them were picked.
    fn toggle(&mut self, runs: Vec<Vec<usize>>) {
        let holds = |all: &[Vec<usize>], edge: usize| all.iter().any(|r| r.contains(&edge));
        if runs.iter().all(|r| holds(&self.runs, r[0])) {
            self.runs
                .retain(|r| !holds(&runs, r[0]) && !runs.iter().any(|n| r.contains(&n[0])));
            return;
        }
        for run in runs {
            if !holds(&self.runs, run[0]) {
                self.runs.retain(|r| !run.contains(&r[0]));
                self.runs.push(run);
            }
        }
    }

    /// The ends of every Edge, run by run.
    pub fn lines(&self) -> Vec<Vec<[DVec3; 2]>> {
        let body = Body {
            id: self.body,
            name: String::new(),
            kind: BodyKind::Editable,
            mesh: self.mesh.clone(),
            hidden: false,
            color: None,
        };
        let cached = body.cached();
        let sharp = cached.feature_edges().0;
        let ends = |&i: &usize| sharp[i].map(|v| self.mesh.vertices[v as usize]);
        self.runs
            .iter()
            .map(|r| r.iter().map(ends).collect())
            .collect()
    }

    /// A point on each run, by which a Command names it.
    fn points(&self) -> Vec<[f64; 3]> {
        let lines = self.lines();
        let middle = |run: &Vec<[DVec3; 2]>| ((run[0][0] + run[0][1]) / 2.0).to_array();
        lines.iter().map(middle).collect()
    }
}

/// The tool in use, its options and the operation in progress.
#[derive(Clone, Debug)]
pub struct Tools {
    pub tool: ToolKind,
    pub pending: Option<Pending>,
    /// The Command the pending operation would execute right now.
    pub preview: Option<Command>,
    /// What the pending tape measures now: from and to.
    pub tape: Option<(DVec3, DVec3)>,
    /// Where the mouse moves the target of the pending Move.
    mouse_direction: Option<DVec3>,
    /// What is typed into the measurement box.
    pub measurement: String,
    /// What the pending Move, Rotate or Scale works on.
    pub targets: Vec<EntityId>,
    /// Axis locked with the arrow keys for the pending operation.
    pub axis_lock: Option<Axis>,
    /// Direction locked by holding Shift.
    pub shift_lock: Option<DVec3>,
    pub boolean_op: BooleanOp,
    /// Boolean: the colors of the result, until a tool is taken up again.
    pub boolean_colors: BooleanColors,
    /// Color: what a click gives; `None` takes the color away.
    pub color: Option<Color>,
    /// Edges: what is made of them, and its size in mm.
    pub edge_shape: EdgeShape,
    pub edge_size: f64,
    /// Edges: a click takes all of a Body, as it does with Ctrl held.
    pub edge_whole: bool,
    /// Edges: what was picked.
    pub picked: Option<Picked>,
    /// Size of the next thread.
    pub thread: ThreadSize,
    /// Thread: cut a hole instead of making a rod (toggled with Alt).
    pub thread_hole: bool,
    /// Scale tool: scale one Face of a Body instead of whole things (its key again toggles).
    pub scale_faces: bool,
    /// Rotate tool: rotate one Face of a Body instead of whole things (its key again toggles).
    pub rotate_faces: bool,
    /// Move, Rotate and Scale: make a copy (toggled with Alt).
    pub copy: bool,
    /// The pending Move puts down a pasted copy; `copy` ends with it.
    pub pasting: bool,
    /// Tape measure: make guides, not only measure (toggled with Alt).
    pub tape_guides: bool,
    /// Drop and Lay flat: place against the plane's normal (toggled with Alt).
    pub place_back: bool,
    /// The section view, while it is on.
    pub section: Option<Section>,
    /// Section tool: what the mouse does (Alt toggles move and tilt).
    pub section_mode: SectionMode,
    /// Pins for the next cut. The plane may have moved since they were set:
    /// they go where they meet it ([`Self::pins`]).
    pub section_pins: Vec<DVec3>,
    /// The Bodies and Groups the section opens and Cut divides; everything
    /// else stays whole. None while the tool waits for the first one.
    pub section_bodies: Vec<EntityId>,
    /// The section view stays on with other tools; else it ends with its own.
    pub section_kept: bool,
    /// Templates tool: what was picked in the card.
    pub template: Option<Template>,
    /// Where the mouse is, if it is what points.
    pointer: Option<DVec2>,
    /// Where it was when the template on the cursor was put down. Until it
    /// moves on a click does nothing: a double click must not leave two.
    put_down: Option<Option<DVec2>>,
}

impl Default for Tools {
    fn default() -> Self {
        Tools {
            tool: ToolKind::Rectangle,
            pending: None,
            preview: None,
            tape: None,
            mouse_direction: None,
            measurement: String::new(),
            targets: Vec::new(),
            axis_lock: None,
            shift_lock: None,
            boolean_op: BooleanOp::Subtract,
            boolean_colors: BooleanColors::Keep,
            color: Some(Color([0xD9, 0x2B, 0x2B])),
            edge_shape: EdgeShape::Chamfer,
            edge_size: 1.0,
            edge_whole: false,
            picked: None,
            thread: ThreadSize::default(),
            thread_hole: false,
            scale_faces: false,
            rotate_faces: false,
            copy: false,
            pasting: false,
            tape_guides: true,
            place_back: false,
            section: None,
            section_mode: SectionMode::Move,
            section_pins: Vec::new(),
            section_bodies: Vec::new(),
            section_kept: false,
            template: None,
            pointer: None,
            put_down: None,
        }
    }
}

/// What the app does after a click, a key or typed values.
#[derive(Clone, Debug, PartialEq)]
#[must_use]
pub enum Step {
    /// Nothing.
    Wait,
    /// Tell the user this.
    Say(String),
    /// Execute this; the operation is over.
    Run(Command),
    /// Execute this Edge of a chain and report to [`Tools::line_drawn`].
    Line { edge: Command, end: DVec3 },
    /// Execute this, then tell the user `done`.
    Guide { guide: Command, done: String },
    /// Place `ids` on the ground or `onto` the plane of a Face, turning
    /// `face` down first; see [`Pending::Placed`].
    Place {
        ids: Vec<EntityId>,
        face: Option<EntityId>,
        onto: Option<EntityId>,
    },
    /// Execute this chamfer or rounding. Then report to [`Tools::edges_done`];
    /// if it fails, the Edges stay picked.
    Edges(Command),
    /// Select what is under the cursor.
    Select,
    /// Set or take away the pin under the cursor.
    Pin,
}

fn say(text: &str) -> Step {
    Step::Say(text.into())
}

/// Where the camera stands and the part of the screen it fills.
#[derive(Clone, Debug)]
pub struct View {
    pub camera: Camera,
    pub min: DVec2,
    pub size: DVec2,
}

impl View {
    pub fn aspect(&self) -> f64 {
        self.size.x / self.size.y.max(1.0)
    }

    /// The ray through a screen position.
    pub fn ray(&self, pos: DVec2) -> Ray {
        let at = (pos - self.min) / self.size * 2.0;
        let ndc = DVec2::new(at.x - 1.0, 1.0 - at.y);
        self.camera.ray(ndc, self.aspect())
    }

    pub fn to_screen(&self, p: DVec3) -> DVec2 {
        let ndc = self.camera.project(p, self.aspect());
        self.min + DVec2::new(ndc.x + 1.0, 1.0 - ndc.y) / 2.0 * self.size
    }

    /// Size of one screen pixel in mm at `p`.
    pub fn mm_per_px(&self, p: DVec3) -> f64 {
        let (u, _) = (self.camera.eye() - self.camera.target)
            .normalize()
            .any_orthonormal_pair();
        1.0 / self.to_screen(p).distance(self.to_screen(p + u)).max(1e-9)
    }
}

/// What the cursor is at.
#[derive(Clone, Debug)]
pub struct Cursor {
    pub view: View,
    pub scene: Scene,
    /// Where it is on screen; `None` for a point a key names.
    pub pointer: Option<DVec2>,
    /// Where it snaps to.
    pub inference: Option<Inference>,
    /// The Face under it.
    pub hover: Option<Hit>,
    /// The Body under it.
    pub body: Option<EntityId>,
    /// The sharp Edge under it: its Body and its number there.
    pub edge: Option<(EntityId, usize)>,
    /// Edges and Color: a click takes all of the Body.
    pub whole: bool,
    /// Color: a click takes up the color that is there.
    pub picks_color: bool,
    /// What a click there selects.
    pub entity: Option<EntityId>,
    pub selection: Vec<EntityId>,
}

impl Cursor {
    /// What Move, Rotate and Scale work on: the selection, else what is under the cursor.
    fn targets(&self) -> Vec<EntityId> {
        if self.selection.is_empty() {
            self.entity.into_iter().collect()
        } else {
            self.selection.clone()
        }
    }

    /// Where a drawing starts: the inferred point, on the plane of the Face
    /// it lies on, else on a horizontal plane through it.
    pub fn drawing_start(&self, i: &Inference) -> (DVec3, DrawPlane) {
        let normal = self.face_at(i).map_or(DVec3::Z, |(_, n)| n);
        let plane = DrawPlane::new(normal);
        let point = if i.kind.is_exact() {
            i.point
        } else {
            plane.snap(i.point)
        };
        (point, plane)
    }

    /// The Face of a Body that Rotate, set to Face, would turn, the point it
    /// would turn about, and its normal.
    pub fn turning_face(&self) -> Option<(EntityId, DVec3, DVec3)> {
        let hit = self.hover.filter(|h| h.body.is_some())?;
        let normal = face_normal(&self.scene, hit.face)?;
        let on_it = |i: &Inference| normal.dot(i.point - hit.point).abs() < 1e-6;
        let center = match self.inference.filter(on_it) {
            Some(i) if i.kind.is_exact() => i.point,
            Some(i) => DrawPlane::new(normal).snap(i.point),
            None => hit.point,
        };
        Some((hit.face, center, normal))
    }

    /// The Face the inferred point lies on, with its normal.
    fn face_at(&self, i: &Inference) -> Option<(Hit, DVec3)> {
        i.face
            .or(self.hover)
            .map(|h| (h, face_normal(&self.scene, h.face).unwrap_or(h.normal)))
            .filter(|(h, n)| n.dot(i.point - h.point).abs() < 1e-6)
    }

    /// How far the mouse, pressed at `start`, has pulled `anchor` along
    /// `normal`: to an exact inference, else rounded to the zoom. The
    /// inference then lies where the anchor is pulled to.
    fn pulled_distance(&mut self, (anchor, normal, start): (DVec3, DVec3, DVec2)) -> Option<f64> {
        match (&mut self.inference, self.pointer) {
            (Some(i), _) if i.kind.is_exact() => Some((i.point - anchor).dot(normal)),
            // Free movement follows the mouse along the normal on screen,
            // which stays stable when the normal points at the viewer.
            (inference, Some(p)) => {
                // Screen pixels per mm along the normal.
                let dir = self.view.to_screen(anchor + normal) - self.view.to_screen(anchor);
                let delta = p - start;
                let mm_per_px = self.view.mm_per_px(anchor);
                let distance = if dir.length() > 0.05 {
                    delta.dot(dir) / dir.length_squared()
                } else {
                    -delta.y * mm_per_px
                };
                let d = round_to_zoom(distance, mm_per_px);
                if let Some(i) = inference {
                    i.point = anchor + normal * d;
                }
                Some(d)
            }
            _ => None,
        }
    }
}

impl Tools {
    pub fn cancel(&mut self) {
        if let Some(Pending::Section { from, .. }) = self.pending {
            self.section = Some(from);
        }
        if std::mem::take(&mut self.pasting) {
            self.copy = false;
        }
        if let Some(Pending::Template) = self.pending {
            self.template = None;
        }
        self.pointer = None;
        self.put_down = None;
        self.pending = None;
        self.picked = None;
        self.preview = None;
        self.tape = None;
        self.mouse_direction = None;
        self.measurement.clear();
        self.axis_lock = None;
        self.shift_lock = None;
    }

    /// The section view of `scene`, while it is on.
    pub fn section_view(&self, scene: &Scene) -> Option<SectionView> {
        Some(SectionView {
            plane: self.section?,
            bodies: Some(scene.bodies_in(&self.section_bodies)),
        })
    }

    /// Turns the section view off. Nothing is cut.
    pub fn end_section(&mut self) {
        self.section = None;
        self.section_pins.clear();
        self.section_bodies.clear();
        self.section_mode = SectionMode::Move;
        self.section_kept = false;
    }

    /// Takes up `tool`; returns how it works.
    pub fn set_tool(&mut self, tool: ToolKind) -> String {
        self.cancel();
        if tool != ToolKind::Section && !self.section_kept {
            self.end_section();
        }
        self.tool = tool;
        self.template = None;
        self.copy = false;
        self.place_back = false;
        self.edge_whole = false;
        self.boolean_colors = BooleanColors::Keep;
        self.hint()
    }

    /// Right after the tool was chosen with something selected: Move, Rotate,
    /// Scale and Push/Pull start on it at once, as if its middle had been
    /// clicked, and the mouse sets the value. Returns what to tell the user;
    /// `None` when there is nothing to start on.
    pub fn hold(&mut self, at: &Cursor) -> Option<&'static str> {
        if at.selection.is_empty() {
            return None;
        }
        let (pending, hint) = match self.tool {
            ToolKind::Move => (
                Pending::Move {
                    base: underside(&at.scene, &at.selection)?,
                    held: Slide::Fixed,
                },
                tr!(
                    "Move: move the mouse, or type a distance or x;y;z · click[, {!move}] or Enter: done · arrows lock an axis · Alt toggles copy · Esc: stop"
                ),
            ),
            ToolKind::Rotate if !self.rotate_faces => (
                Pending::Rotate {
                    face: None,
                    center: middle(&at.scene, &at.selection)?,
                    axis: self.rotate_axis(DVec3::Z),
                    reference: None,
                    held: true,
                },
                tr!(
                    "Rotate: move the mouse around the middle, or type degrees · click[, {!rotate}] or Enter: done · arrows pick the axis · Alt toggles copy · Esc: stop"
                ),
            ),
            ToolKind::Scale if !self.scale_faces => (
                Pending::ScaleBy {
                    center: middle(&at.scene, &at.selection)?,
                    grip: None,
                },
                tr!(
                    "Scale: move the mouse away from the middle or towards it, or type a factor, a size like 25mm, or x;y;z · click[, {!scale}] or Enter: done · arrows scale along one axis · Alt toggles copy · Esc: stop"
                ),
            ),
            ToolKind::PushPull => {
                let face = held_face(at)?;
                let (anchor, _) = face_middle(&at.scene, face)?;
                (
                    Pending::PushPull {
                        face,
                        anchor,
                        normal: face_normal(&at.scene, face)?,
                        start: at.view.to_screen(anchor),
                    },
                    tr!(
                        "Push/Pull: move the mouse, or type a distance · click[, {!push_pull}] or Enter: done · Esc: stop"
                    ),
                )
            }
            _ => return None,
        };
        self.targets = at.selection.clone();
        self.pending = Some(pending);
        Some(hint)
    }

    /// Whether the pending operation sets one value of something that is
    /// there: a typed value then shows at once, and a click or the tool's key
    /// takes it.
    fn adjusts(&self) -> bool {
        matches!(
            self.pending,
            Some(
                Pending::Move { .. }
                    | Pending::Rotate { .. }
                    | Pending::Scale { .. }
                    | Pending::ScaleBy { .. }
                    | Pending::ScaleFace { .. }
                    | Pending::PushPull { .. }
                    | Pending::Thread { .. }
                    | Pending::Outline { .. }
                    | Pending::Template
            )
        )
    }

    /// The tool's key again: ends the operation with the value it has now.
    /// `None` when it has none yet.
    pub fn confirm(&mut self, scene: &Scene) -> Option<Step> {
        if let Some(Pending::Edges) = self.pending {
            return Some(self.enter(scene));
        }
        if !self.adjusts() {
            return None;
        }
        if !self.measurement.is_empty() {
            return Some(self.enter(scene));
        }
        let cmd = self.preview.take()?;
        Some(self.run(cmd))
    }

    /// Takes up Move with a copy of `ids` at the cursor, held at the middle
    /// of its underside. Returns what to tell the user.
    pub fn paste(&mut self, scene: &Scene, ids: Vec<EntityId>) -> &'static str {
        self.set_tool(ToolKind::Move);
        let Some(base) = underside(scene, &ids) else {
            return tr!("nothing to paste");
        };
        self.targets = ids;
        self.pending = Some(Pending::Move {
            base,
            held: Slide::Fixed,
        });
        self.copy = true;
        self.pasting = true;
        tr!(
            "paste: click where the copy goes, or type its distance or x;y;z from the original + Enter · arrows lock an axis · Esc: no copy"
        )
    }

    /// Picks `template` for the Templates tool. An outline waits for a click
    /// on its middle; one of the user's own hangs on the cursor at once.
    /// Returns what to tell the user.
    pub fn take_template(&mut self, template: Template) -> String {
        self.set_tool(ToolKind::Templates);
        if let Template::Saved { .. } = template {
            self.pending = Some(Pending::Template);
        }
        self.template = Some(template);
        self.hint()
    }

    /// Boolean on the selected `bodies`: asks which one is the base.
    pub fn choose_base(&mut self, bodies: Vec<EntityId>) -> String {
        let two = bodies.len() == 2;
        self.targets = bodies;
        self.pending = Some(Pending::BooleanBase);
        let operation = op_label(self.boolean_op);
        if two {
            tr!(
                "{operation}: click the base, the other is applied to it[ · {!boolean} switches the operation] · Esc: pick bodies one by one",
                operation = operation
            )
        } else {
            tr!(
                "{operation}: click the base, the others are applied to it[ · {!boolean} switches the operation] · Esc: pick bodies one by one",
                operation = operation
            )
        }
    }

    /// How the tool works.
    fn hint(&self) -> String {
        match self.tool {
            ToolKind::Select => tr!("Select: click a body (Ctrl adds, Shift toggles), drag a window → or a crossing ←[, {select_all} all]").into(),
            ToolKind::Line => {
                tr!("Line: click the start point, then each next point · a closed loop becomes a face, a line across a face splits it").into()
            }
            ToolKind::Rectangle => {
                tr!("Rectangle: click the first corner on a face or the ground, then type width;depth or click").into()
            }
            ToolKind::Circle => {
                tr!("Circle: click the center on a face or the ground, then type the radius or click").into()
            }
            ToolKind::Sphere => {
                tr!("Sphere: click the center, then type the radius or click[ · {drop} then drops it onto the ground]").into()
            }
            ToolKind::Thread => self.thread_hint(),
            ToolKind::Boolean => tr!(
                "Boolean ({operation}): click the target body, then the tool body[ · {boolean} again switches the operation]",
                operation = op_label(self.boolean_op)
            ),
            ToolKind::PushPull => {
                tr!("Push/Pull: click a face, move the mouse, click or type a distance + Enter").into()
            }
            ToolKind::Edges => self.edges_hint(),
            ToolKind::Color => {
                tr!("Color: click a face · Shift+click: the whole body · Alt+click: take up its color · with a selection, choosing a color in the card colors it").into()
            }
            ToolKind::Move => {
                tr!("Move: click a point on a body or sketch face to pick it up · Alt toggles copy").into()
            }
            ToolKind::Scale if self.scale_faces => {
                tr!("Scale a face: click it, then move the mouse or type a factor or a size like 8mm · 0 makes a tip[ · {scale} again: scale whole bodies]").into()
            }
            ToolKind::Scale => {
                tr!("Scale: click the point that stays in place, then the point to drag · arrows scale along one axis · Alt toggles copy[ · {scale} again: scale one face]").into()
            }
            ToolKind::Rotate if self.rotate_faces => {
                tr!("Rotate a face: click the point it turns about, then move the mouse or type degrees · arrows pick the axis[ · {rotate} again: rotate whole bodies]").into()
            }
            ToolKind::Rotate => {
                tr!("Rotate: click the center on a body or sketch face (arrows pick the axis, else the face's) · Alt toggles copy[ · {rotate} again: rotate one face]").into()
            }
            ToolKind::Templates => match &self.template {
                None => tr!("Templates: click one in the card").into(),
                Some(Template::Outline(o)) => tr!(
                    "{name}: click where its middle goes, on a face or the ground, then pull or type {sizes}",
                    name = outline_name(o),
                    sizes = outline_sizes(o)
                ),
                Some(Template::Saved { name, .. }) => tr!(
                    "{name}: click where it goes, on a face or the ground · type degrees to turn it · Esc: put it away",
                    name = name
                ),
            },
            ToolKind::Tape => self.tape_hint(),
            ToolKind::Section => self.section_hint(),
            ToolKind::Drop => {
                tr!("Drop: click a body to put it straight onto the ground, then a face of another body to put it on that face's plane instead · Alt: other side").into()
            }
            ToolKind::LayFlat => {
                tr!("Lay flat: click the face of a body (or of the selection) that should lie on the ground, then optionally a face of another body · Alt: other side").into()
            }
        }
    }

    fn thread_hint(&self) -> String {
        if self.thread_hole {
            tr!("Thread: click where the hole goes on a face, then type its depth or click · deeper than the body goes through · Alt: rod")
        } else {
            tr!("Thread: click the middle on a face or the ground, then type the length or click · Alt: hole")
        }
        .into()
    }

    /// Whether Thread makes a hole or a rod from now on; a length being
    /// dragged goes on.
    pub fn set_thread_hole(&mut self, hole: bool) -> Step {
        self.thread_hole = hole;
        match self.pending {
            Some(Pending::Thread { body: None, .. }) if hole => say(tr!(
                "a threaded hole starts on a face of a body · Esc, then click one"
            )),
            Some(Pending::Thread { .. }) => say(self.thread_length_hint()),
            _ => Step::Say(self.thread_hint()),
        }
    }

    fn thread_length_hint(&self) -> &'static str {
        if self.thread_hole {
            tr!("move the mouse and click, or type the depth + Enter · Alt: rod")
        } else {
            tr!("move the mouse and click, or type the length + Enter · Alt: hole")
        }
    }

    /// The Command for the pending thread; `None` for a hole without a Body.
    fn thread_command(&self, length: f64) -> Option<Command> {
        let Some(Pending::Thread {
            center,
            normal,
            body,
            ..
        }) = self.pending
        else {
            return None;
        };
        let hole_in = match self.thread_hole {
            true => Some(body?),
            false => None,
        };
        Some(Command::Thread(Thread {
            center: center.to_array(),
            diameter: self.thread.diameter,
            pitch: Some(self.thread.pitch),
            // A hole goes into the Body whichever way the mouse moves.
            length: if self.thread_hole {
                length.abs()
            } else {
                length
            },
            normal: Some(normal.to_array()),
            hole_in,
            clearance: hole_in.map(|_| self.thread.clearance),
        }))
    }

    fn edges_hint(&self) -> String {
        if self.edge_whole {
            return tr!("Edges: click a body to pick all its edges").into();
        }
        match self.edge_shape {
            EdgeShape::Chamfer => tr!("Edges: click the edges to chamfer, or a face for all around it · Ctrl + click: all of a body · Alt: round them"),
            EdgeShape::Rounding => tr!("Edges: click the edges to round, or a face for all around it · Ctrl + click: all of a body · Alt: chamfer them"),
        }
        .into()
    }

    /// What to do with the picked Edges, how many there are and how to go on.
    pub fn picked_hint(&self) -> String {
        let n = self.picked.as_ref().map_or(0, |p| p.runs.len());
        match n {
            0 => self.edges_hint(),
            1 => tr!("1 edge · type the size · a click adds an edge or leaves it out · Enter: done · Esc: drop it").into(),
            _ => tr!("{n} edges · type the size · a click adds an edge or leaves it out · Enter: done · Esc: drop them", n = n),
        }
    }

    /// Whether Edges are chamfered or rounded from now on.
    pub fn set_edge_shape(&mut self, shape: EdgeShape) -> Step {
        self.edge_shape = shape;
        Step::Say(self.picked_hint())
    }

    /// Whether a click takes all Edges of a Body from now on.
    pub fn set_edge_whole(&mut self, whole: bool) -> Step {
        self.edge_whole = whole;
        Step::Say(self.picked_hint())
    }

    /// The size that counts now: the typed one, else the last.
    pub fn edge_size_now(&self) -> f64 {
        match parse_typed(&self.measurement).as_deref() {
            Some([one]) => one.mm(),
            _ => self.edge_size,
        }
    }

    /// The Command for the picked Edges.
    fn edges_command(&self) -> Option<Command> {
        let picked = self.picked.as_ref()?;
        let (body, size) = (picked.body, self.edge_size_now());
        let (points, faces) = (picked.points(), Vec::new());
        Some(match self.edge_shape {
            EdgeShape::Chamfer => Command::ChamferEdges(ChamferEdges {
                body,
                size,
                points,
                faces,
            }),
            EdgeShape::Rounding => Command::RoundEdges(RoundEdges {
                body,
                size,
                points,
                faces,
            }),
        })
    }

    /// The picked Edges were chamfered or rounded; the next ones start with
    /// the same size.
    pub fn edges_done(&mut self) {
        self.edge_size = self.edge_size_now();
        self.cancel();
    }

    /// A click with the Edges tool: takes the Edge there, all Edges of the Face
    /// or all of the Body, or leaves them out if they were picked.
    fn pick_edges(&mut self, at: &Cursor) -> Step {
        let face = at.hover.and_then(|h| Some((h.body?, h.face)));
        let id = at.edge.map(|e| e.0).or(face.map(|f| f.0));
        let Some(id) = id.or(at.body.filter(|_| at.whole)) else {
            return say(tr!("click an edge or a face of a body"));
        };
        let body = at.scene.body(id).expect("it is under the cursor");
        if body.kind == BodyKind::Mesh {
            return say(tr!(
                "this is a mesh body: right-click it in the list and convert it to an editable body first"
            ));
        }
        if self.picked.as_ref().is_some_and(|p| p.body != id) {
            return say(tr!(
                "that edge is on another body: Enter for the picked ones first, or Esc"
            ));
        }
        let cached = body.cached();
        let sharp = SharpEdges::new(&body.mesh, cached.feature_edges().0);
        let runs = match (at.edge, face) {
            _ if at.whole => sharp.runs(),
            (Some((_, edge)), _) => vec![sharp.run(edge)],
            (None, Some((_, face))) => {
                let face = body.mesh.face_index(face).expect("it is under the cursor");
                sharp.runs_of_face(&body.mesh.faces[face])
            }
            _ => Vec::new(),
        };
        if runs.is_empty() {
            return say(tr!("this face has no sharp edge"));
        }
        let picked = self.picked.get_or_insert_with(|| Picked::new(body));
        picked.toggle(runs);
        self.after_picking()
    }

    /// Picks all sharp Edges of the Body whose Edges are being picked, else
    /// of the one under the cursor.
    pub fn pick_all_edges(&mut self, at: &Cursor) -> Step {
        let id = self.picked.as_ref().map(|p| p.body).or(at.body);
        let Some(body) = id.and_then(|id| at.scene.body(id)) else {
            return say(tr!("point at a body to pick all its edges"));
        };
        if body.kind == BodyKind::Mesh {
            return say(tr!(
                "this is a mesh body: right-click it in the list and convert it to an editable body first"
            ));
        }
        let cached = body.cached();
        let sharp = SharpEdges::new(&body.mesh, cached.feature_edges().0);
        let mut picked = Picked::new(body);
        picked.runs = sharp.runs();
        self.picked = Some(picked);
        self.after_picking()
    }

    fn after_picking(&mut self) -> Step {
        self.picked = self.picked.take().filter(|p| !p.runs.is_empty());
        self.pending = self.picked.as_ref().map(|_| Pending::Edges);
        if self.picked.is_none() {
            self.preview = None;
            self.measurement.clear();
        }
        Step::Say(self.picked_hint())
    }

    fn tape_hint(&self) -> String {
        if self.tape_guides {
            tr!("Tape: click an edge or guide and pull a parallel guide, or click a point and measure to a new guide point · Alt: measure only").into()
        } else {
            tr!("Tape (measure only): click two points · Alt: make guides").into()
        }
    }

    pub fn section_hint(&self) -> String {
        if self.section.is_none() {
            return tr!("Section: click the body to look into or to cut · Ctrl + click adds more[ · {section}: off]").into();
        }
        match self.section_mode {
            SectionMode::Move => tr!("Section: click and move the mouse to move the plane, or type a distance + Enter · arrows set it across an axis · Ctrl + click adds a body · Alt: tilt[ · {section}: off]").into(),
            SectionMode::Tilt => tr!("Section: click and move the mouse to tilt the plane, or type degrees + Enter · arrows pick the axis · Alt: move[ · {section}: off]").into(),
            SectionMode::Pins => tr!("Pins: click cut material to set a pin, click a pin to take it away · Cut makes the holes and the pins · Alt: move the plane").into(),
        }
    }

    /// The axis the section plane is bound to: it lies across this one, or
    /// tilts about it. `None` if it lies across none.
    pub fn section_axis(&self) -> Option<Axis> {
        let s = self.section?;
        if self.section_mode != SectionMode::Tilt {
            return Axis::of(s.normal);
        }
        // While it tilts, what counts is how it lay before.
        let normal = match self.pending {
            Some(Pending::Section { from, .. }) => from.normal,
            _ => s.normal,
        };
        Some(tilt_axis(normal, self.axis_lock))
    }

    /// What the mouse does with the section plane from now on.
    pub fn set_section_mode(&mut self, mode: SectionMode) -> Step {
        self.cancel();
        if self.section.is_some() {
            self.section_mode = mode;
        }
        Step::Say(self.section_hint())
    }

    /// The pins set for the next cut, on the plane as it is now.
    pub fn pins(&self) -> Vec<DVec3> {
        let Some(s) = self.section else {
            return Vec::new();
        };
        self.section_pins.iter().map(|p| s.project(*p)).collect()
    }

    /// Moves or tilts the gripped section plane to `value` from where it was.
    fn set_section_value(&mut self, to: f64) {
        let axis_lock = self.axis_lock;
        let Some(Pending::Section {
            from,
            anchor,
            tilt,
            value,
            ..
        }) = &mut self.pending
        else {
            return;
        };
        *value = to;
        self.section = if *tilt {
            Section::new(*anchor, tilted(from.normal, axis_lock, to))
        } else {
            Section::new(*anchor + from.normal * to, from.normal)
        };
    }

    /// Leaves the gripped section plane where it is now.
    fn drop_section(&mut self) -> Step {
        self.pending = None;
        self.cancel();
        Step::Say(self.section_hint())
    }

    fn move_command(&self, offset: DVec3) -> Command {
        Command::Move(Move {
            ids: self.targets.clone(),
            offset: offset.to_array(),
            copy: self.copy,
        })
    }

    fn rotate_command(
        &self,
        face: Option<EntityId>,
        center: DVec3,
        axis: DVec3,
        angle: f64,
    ) -> Command {
        if let Some(face) = face {
            return Command::RotateFace(RotateFace {
                face,
                center: center.to_array(),
                axis: axis.to_array(),
                angle,
            });
        }
        Command::Rotate(Rotate {
            ids: self.targets.clone(),
            center: center.to_array(),
            axis: axis.to_array(),
            angle,
            copy: self.copy,
        })
    }

    fn scale_command(&self, center: DVec3, factors: DVec3) -> Command {
        Command::Scale(Scale {
            ids: self.targets.clone(),
            center: center.to_array(),
            factors: factors.to_array(),
            copy: self.copy,
        })
    }

    /// The world axis Scale works along (arrow keys, or Shift on an axis), if any;
    /// otherwise it scales uniformly.
    pub fn scale_axis(&self) -> Option<Axis> {
        self.axis_lock.or(self.shift_lock.and_then(Axis::of))
    }

    /// The rotation axis Rotate would use on a Face with `normal`: the
    /// arrow-key axis if one is locked.
    pub fn rotate_axis(&self, normal: DVec3) -> DVec3 {
        self.axis_lock.map_or(normal, Axis::dir)
    }

    /// The axis Rotate, set to Face, would use on a Face with `normal`: the
    /// arrow-key axis if one is locked, else a level one in the Face, about
    /// which a positive angle tips the upper end of a wall outwards.
    pub fn tilt_axis(&self, normal: DVec3) -> DVec3 {
        let level = DVec3::Z.cross(normal);
        let level = match level.length() > 1e-6 {
            true => level.normalize(),
            false => DVec3::X,
        };
        self.rotate_axis(level)
    }

    /// Direction of a typed move distance: the axis lock, else where the
    /// mouse currently moves the target.
    fn move_direction(&self) -> Option<DVec3> {
        let current = match &self.preview {
            // The preview may show the typed distance already.
            Some(Command::Move(_)) => self.mouse_direction,
            Some(Command::DrawLine(l)) => {
                (DVec3::from_array(l.points[1]) - DVec3::from_array(l.points[0])).try_normalize()
            }
            _ => None,
        };
        self.locked().map(DVec3::normalize).or(current)
    }

    /// The direction locked with Shift or the arrow keys.
    fn locked(&self) -> Option<DVec3> {
        self.shift_lock.or(self.axis_lock.map(Axis::dir))
    }

    /// The constraint and start point the pending operation puts on the cursor.
    pub fn constraint(&self) -> (Constraint, Option<DVec3>) {
        let lock = self.locked();
        match self.pending {
            // Axes through the first corner would only give flat rectangles.
            Some(Pending::Rectangle { first, plane }) => (
                Constraint::Plane {
                    point: first,
                    normal: plane.normal,
                },
                None,
            ),
            Some(
                Pending::Circle { center, plane, .. } | Pending::Outline { center, plane, .. },
            ) => {
                let c = match lock {
                    Some(dir) if dir.dot(plane.normal).abs() < 1e-9 => {
                        Constraint::Line { point: center, dir }
                    }
                    _ => Constraint::Plane {
                        point: center,
                        normal: plane.normal,
                    },
                };
                (c, Some(center))
            }
            Some(
                Pending::PushPull { anchor, normal, .. }
                | Pending::Thread {
                    center: anchor,
                    normal,
                    ..
                },
            ) => (
                Constraint::Line {
                    point: anchor,
                    dir: normal,
                },
                Some(anchor),
            ),
            Some(
                Pending::Move { base, .. }
                | Pending::Line { start: base, .. }
                | Pending::Tape { start: base, .. },
            ) => match lock {
                Some(dir) => (Constraint::Line { point: base, dir }, Some(base)),
                None => (Constraint::None, Some(base)),
            },
            Some(Pending::Rotate { center, axis, .. }) => (
                Constraint::Plane {
                    point: center,
                    normal: axis,
                },
                Some(center),
            ),
            Some(Pending::Scale {
                center,
                reference: Some(r),
                ..
            }) => {
                let dir = self.scale_axis().map_or(r - center, Axis::dir);
                (Constraint::Line { point: center, dir }, Some(center))
            }
            Some(Pending::Scale { center, .. }) => (Constraint::None, Some(center)),
            Some(Pending::ScaleFace { center, normal, .. }) => (
                Constraint::Plane {
                    point: center,
                    normal,
                },
                Some(center),
            ),
            Some(Pending::Section {
                from,
                anchor,
                tilt: false,
                ..
            }) => (
                Constraint::Line {
                    point: anchor,
                    dir: from.normal,
                },
                Some(anchor),
            ),
            // Pins go on the section plane; axes run through the last one.
            None if self.tool == ToolKind::Section && self.section_mode == SectionMode::Pins => {
                match self.section {
                    Some(s) => (
                        Constraint::Plane {
                            point: s.point,
                            normal: s.normal,
                        },
                        self.pins().last().copied(),
                    ),
                    None => (Constraint::None, None),
                }
            }
            Some(
                Pending::Boolean { .. }
                | Pending::BooleanBase
                | Pending::Edges
                | Pending::Template
                | Pending::ScaleBy { .. }
                | Pending::Placed { .. }
                | Pending::Section { .. },
            )
            | None => (Constraint::None, None),
        }
    }

    /// Whether the tool takes a point next, such as the origin.
    pub fn takes_point(&self) -> bool {
        match self.pending {
            None if self.tool == ToolKind::Templates => self.template.is_some(),
            None => matches!(
                self.tool,
                ToolKind::Line
                    | ToolKind::Rectangle
                    | ToolKind::Circle
                    | ToolKind::Sphere
                    | ToolKind::Thread
                    | ToolKind::Tape
                    | ToolKind::Move
                    | ToolKind::Rotate
                    | ToolKind::Scale
            ),
            Some(p) => matches!(
                p,
                Pending::Line { .. }
                    | Pending::Tape { .. }
                    | Pending::Rectangle { .. }
                    | Pending::Circle { .. }
                    | Pending::Thread { .. }
                    | Pending::Outline { .. }
                    | Pending::Template
                    | Pending::PushPull { .. }
                    | Pending::Move { .. }
                    | Pending::Rotate { .. }
                    | Pending::Scale { .. }
            ),
        }
    }

    /// Alt pressed and released on its own: the tool's other way to work.
    pub fn alt_tap(&mut self) -> Step {
        match self.tool {
            ToolKind::Drop | ToolKind::LayFlat => self.toggle_place_side(),
            ToolKind::Section => self.set_section_mode(match self.section_mode {
                SectionMode::Move => SectionMode::Tilt,
                SectionMode::Tilt | SectionMode::Pins => SectionMode::Move,
            }),
            ToolKind::Thread => self.set_thread_hole(!self.thread_hole),
            ToolKind::Edges => self.set_edge_shape(match self.edge_shape {
                EdgeShape::Chamfer => EdgeShape::Rounding,
                EdgeShape::Rounding => EdgeShape::Chamfer,
            }),
            ToolKind::Tape => {
                self.tape_guides = !self.tape_guides;
                if let Some(Pending::Tape { along, .. }) = &mut self.pending {
                    *along = None;
                }
                Step::Say(self.tape_hint())
            }
            ToolKind::Scale if self.scale_faces => Step::Wait,
            ToolKind::Rotate if self.rotate_faces => Step::Wait,
            // Without the copy it would move the original.
            ToolKind::Move if self.pasting => Step::Wait,
            ToolKind::Move | ToolKind::Rotate | ToolKind::Scale => {
                self.copy = !self.copy;
                say(if self.copy {
                    tr!("copy (Alt again changes the original)")
                } else {
                    tr!("original (Alt again makes a copy)")
                })
            }
            _ => Step::Wait,
        }
    }

    /// Drop and Lay flat: the other side of the plane; what was just placed
    /// moves over at once.
    pub fn toggle_place_side(&mut self) -> Step {
        self.place_back = !self.place_back;
        if let Some(Pending::Placed { face, onto, .. }) = self.pending {
            return Step::Place {
                ids: self.targets.clone(),
                face,
                onto,
            };
        }
        say(if self.place_back {
            tr!("back side: against the face's normal (Alt again: front)")
        } else {
            tr!("front side (Alt again: back)")
        })
    }

    /// `ids` were placed (see [`Pending::Placed`]); returns what to tell the user.
    pub fn placed(
        &mut self,
        ids: Vec<EntityId>,
        face: Option<EntityId>,
        onto: Option<EntityId>,
        revision: Option<u64>,
    ) -> String {
        self.targets = ids;
        self.pending = Some(Pending::Placed {
            face,
            onto,
            revision,
        });
        match (onto, self.place_back) {
            (Some(_), false) => tr!(
                "on that face's plane · click another face to try it · Alt: other side · Esc: done"
            ),
            (Some(_), true) => tr!(
                "on that face's plane (back side) · click another face to try it · Alt: other side · Esc: done"
            ),
            (None, false) => tr!(
                "on the ground · click a face of another body to put it there instead · Alt: other side · Esc: done"
            ),
            (None, true) => tr!(
                "on the ground (back side) · click a face of another body to put it there instead · Alt: other side · Esc: done"
            ),
        }
        .into()
    }

    /// A click with Drop or Lay flat: on a Face of another Body after a
    /// placement it moves what was placed there; otherwise it places what
    /// was clicked (the selection, if it holds that Body) onto the ground.
    fn place_click(&mut self, at: &Cursor) -> Step {
        let Some((face, body)) = at.hover.and_then(|h| Some((h.face, h.body?))) else {
            if self.pending.is_some() {
                self.cancel();
                return say(tr!("done"));
            }
            return say(tr!("click a body"));
        };
        if let Some(Pending::Placed { face: turned, .. }) = self.pending {
            let ids = self.targets.clone();
            if !at.scene.bodies_in(&ids).contains(&body) {
                return Step::Place {
                    ids,
                    face: turned,
                    onto: Some(face),
                };
            }
            if self.tool == ToolKind::Drop {
                return say(tr!(
                    "already placed · click a face of another body to put it there"
                ));
            }
            // Lay flat on what was placed: another Face down, from where it was.
            return Step::Place {
                ids,
                face: Some(face),
                onto: None,
            };
        }
        let ids = if at.scene.bodies_in(&at.selection).contains(&body) {
            at.selection.clone()
        } else {
            at.entity.into_iter().collect()
        };
        if ids.is_empty() {
            return Step::Wait;
        }
        Step::Place {
            ids,
            face: (self.tool == ToolKind::LayFlat).then_some(face),
            onto: None,
        }
    }

    /// A click where `at` is; the preview must be up to date with it.
    pub fn click(&mut self, at: &Cursor) -> Step {
        match self.pending {
            None => self.first_click(at),
            // The typed value counts, not where the mouse is.
            Some(_) if self.adjusts() && !self.measurement.is_empty() => self.enter(&at.scene),
            Some(pending) => self.next_click(pending, at),
        }
    }

    /// Starts an operation.
    fn first_click(&mut self, at: &Cursor) -> Step {
        let (pending, hint) = match self.tool {
            ToolKind::Select => return Step::Select,
            ToolKind::Drop | ToolKind::LayFlat => return self.place_click(at),
            ToolKind::Edges => return self.pick_edges(at),
            ToolKind::Color => return self.color_click(at),
            ToolKind::Section if self.section_mode == SectionMode::Pins => return Step::Pin,
            ToolKind::Rectangle => {
                let Some(i) = at.inference else {
                    return Step::Wait;
                };
                let (first, plane) = at.drawing_start(&i);
                (
                    Pending::Rectangle { first, plane },
                    tr!("second corner, or type width;depth + Enter"),
                )
            }
            ToolKind::Templates => {
                let Some(Template::Outline(outline)) = self.template else {
                    return Step::Say(self.hint());
                };
                let Some(i) = at.inference else {
                    return Step::Wait;
                };
                let (center, plane) = at.drawing_start(&i);
                self.pending = Some(Pending::Outline {
                    outline,
                    center,
                    plane,
                });
                return Step::Say(tr!(
                    "pull it to its size and direction and click, or type {sizes} + Enter",
                    sizes = outline_sizes(&outline)
                ));
            }
            ToolKind::Circle | ToolKind::Sphere => {
                let Some(i) = at.inference else {
                    return Step::Wait;
                };
                let (center, plane) = at.drawing_start(&i);
                (
                    Pending::Circle {
                        center,
                        plane,
                        sphere: self.tool == ToolKind::Sphere,
                    },
                    tr!("click the radius, or type it + Enter"),
                )
            }
            ToolKind::Thread => {
                let Some(i) = at.inference else {
                    return Step::Wait;
                };
                let (center, plane) = at.drawing_start(&i);
                let body = at.face_at(&i).and_then(|(h, _)| h.body);
                if self.thread_hole && body.is_none() {
                    return say(tr!("a threaded hole starts on a face of a body: click one"));
                }
                let pending = Pending::Thread {
                    center,
                    normal: plane.normal,
                    body,
                    start: at.pointer.unwrap_or_else(|| at.view.to_screen(center)),
                };
                (pending, self.thread_length_hint())
            }
            ToolKind::Boolean => {
                let Some(target) = at.body else {
                    return Step::Wait;
                };
                self.pending = Some(Pending::Boolean { target });
                return Step::Say(tr!(
                    "{operation}: now click the tool body[ ({!boolean} switches the operation)]",
                    operation = op_label(self.boolean_op)
                ));
            }
            ToolKind::PushPull => {
                let body = at.hover.and_then(|h| h.body);
                let body = body.and_then(|b| at.scene.body(b));
                if body.is_some_and(|b| b.kind == BodyKind::Mesh) {
                    return say(tr!(
                        "a Mesh Body cannot be push/pulled · right click it in the outliner → Convert to Editable Body"
                    ));
                }
                let (Some(h), Some(start)) = (at.hover, at.pointer) else {
                    return Step::Wait;
                };
                (
                    Pending::PushPull {
                        face: h.face,
                        anchor: h.point,
                        normal: face_normal(&at.scene, h.face).unwrap_or(h.normal),
                        start,
                    },
                    tr!("move the mouse, click, or type a distance + Enter"),
                )
            }
            ToolKind::Line => {
                let Some(i) = at.inference else {
                    return Step::Wait;
                };
                (
                    Pending::Line {
                        start: i.point,
                        first: i.point,
                    },
                    tr!(
                        "click the next point, or type a length or x;y;z + Enter · arrows lock an axis"
                    ),
                )
            }
            ToolKind::Tape => {
                let Some(i) = at.inference else {
                    return Step::Wait;
                };
                let along = i.direction.filter(|_| {
                    self.tape_guides
                        && matches!(i.kind, InferenceKind::OnEdge | InferenceKind::OnGuide)
                });
                let hint = match along {
                    Some(_) => {
                        tr!("pull the guide to its place, click or type the distance + Enter")
                    }
                    None if self.tape_guides => {
                        tr!(
                            "click the second point, or type a length or x;y;z + Enter · arrows lock an axis"
                        )
                    }
                    None => tr!("click the second point"),
                };
                let start = i.point;
                (Pending::Tape { start, along }, hint)
            }
            ToolKind::Section => {
                let (Some(from), Some(p)) = (self.section, at.pointer) else {
                    return Step::Wait;
                };
                // Far away, near its horizon, the plane would fly off.
                let anchor = at
                    .view
                    .ray(p)
                    .hit_plane(from.point, from.normal)
                    .filter(|a| a.distance(from.point) < at.view.camera.distance)
                    .unwrap_or(from.point);
                let tilt = self.section_mode == SectionMode::Tilt;
                (
                    Pending::Section {
                        from,
                        anchor,
                        start: p,
                        tilt,
                        value: 0.0,
                    },
                    if tilt {
                        tr!(
                            "move the mouse and click, or type degrees + Enter · arrows pick the axis"
                        )
                    } else {
                        tr!("move the mouse and click, or type a distance + Enter")
                    },
                )
            }
            ToolKind::Scale if self.scale_faces => {
                let grabbed = at.hover.and_then(|h| {
                    let middle = face_middle(&at.scene, h.face)?;
                    Some((h, face_normal(&at.scene, h.face)?, middle))
                });
                let Some((h, normal, (center, size))) = grabbed else {
                    return Step::Wait;
                };
                let gripped = h.point.distance(center);
                // Near the middle a small move would scale far too much.
                let grip = if gripped > size / 4.0 {
                    gripped
                } else {
                    size / 2.0
                };
                (
                    Pending::ScaleFace {
                        face: h.face,
                        center,
                        normal,
                        grip,
                    },
                    tr!(
                        "move towards the middle or away and click, or type a factor or a size like 8mm + Enter · 0 makes a tip"
                    ),
                )
            }
            ToolKind::Rotate if self.rotate_faces => {
                let Some((face, center, normal)) = at.turning_face() else {
                    return Step::Wait;
                };
                (
                    Pending::Rotate {
                        face: Some(face),
                        center,
                        axis: self.tilt_axis(normal),
                        reference: None,
                        held: true,
                    },
                    tr!("move the mouse and click, or type degrees + Enter · arrows pick the axis"),
                )
            }
            ToolKind::Move | ToolKind::Rotate | ToolKind::Scale => {
                let targets = at.targets();
                let (false, Some(i)) = (targets.is_empty(), at.inference) else {
                    return Step::Wait;
                };
                self.targets = targets;
                match self.tool {
                    ToolKind::Move => (
                        Pending::Move {
                            base: i.point,
                            held: Slide::of(&i),
                        },
                        tr!(
                            "click the destination, or type a distance or x;y;z + Enter · arrows lock an axis · Alt toggles copy"
                        ),
                    ),
                    ToolKind::Rotate => {
                        let (center, plane) = at.drawing_start(&i);
                        (
                            Pending::Rotate {
                                face: None,
                                center,
                                axis: self.rotate_axis(plane.normal).normalize(),
                                reference: None,
                                held: false,
                            },
                            tr!("click where the angle starts, or type degrees + Enter"),
                        )
                    }
                    _ => (
                        Pending::Scale {
                            center: i.point,
                            reference: None,
                        },
                        tr!(
                            "click the point to drag (e.g. a corner), or type a factor, a size like 25mm, or x;y;z + Enter"
                        ),
                    ),
                }
            }
        };
        self.pending = Some(pending);
        say(hint)
    }

    /// Colors the Face under the cursor or its whole Body, or takes up the
    /// color there. In a Mesh Body each triangle is a Face, so it is always
    /// the whole Body.
    fn color_click(&mut self, at: &Cursor) -> Step {
        let Some(hit) = at.hover else {
            return Step::Wait;
        };
        let Some(body) = hit.body.and_then(|b| at.scene.body(b)) else {
            return say(tr!(
                "only bodies have colors: pull this face into a body first"
            ));
        };
        let face = body.mesh.face_index(hit.face);
        let own = face.and_then(|i| body.mesh.faces[i].color);
        if at.picks_color {
            self.color = own.or(body.color);
            return match self.color {
                Some(color) => Step::Say(tr!("took up {color}", color = color)),
                None => say(tr!("took up: no color")),
            };
        }
        let whole = at.whole || body.kind == BodyKind::Mesh;
        let done = if whole {
            body.color == self.color && !body.mesh.has_face_colors()
        } else {
            own.or(body.color) == self.color
        };
        if done {
            return Step::Wait;
        }
        if !whole && self.color.is_none() && own.is_none() {
            return say(tr!(
                "this face has the color of its body · Shift+click takes that away"
            ));
        }
        self.run(Command::SetColor(SetColor {
            ids: vec![if whole { body.id } else { hit.face }],
            color: self.color,
        }))
    }

    /// Goes on with the `pending` operation, or ends it.
    fn next_click(&mut self, pending: Pending, at: &Cursor) -> Step {
        match pending {
            Pending::Placed { .. } => self.place_click(at),
            Pending::Edges => self.pick_edges(at),
            Pending::Section { .. } => self.drop_section(),
            Pending::BooleanBase => match self.preview.take() {
                Some(cmd) => self.run(cmd),
                None => say(tr!("click one of the selected bodies: it is the base")),
            },
            // `tape` is already the snapped and rounded segment.
            Pending::Tape { start, along } => match self.tape {
                Some((_, to)) => self.tape_to(start, along, to),
                None => Step::Wait,
            },
            Pending::Line { start, .. } => {
                let end = match &self.preview {
                    Some(Command::DrawLine(l)) => Some(DVec3::from_array(l.points[1])),
                    _ => at.inference.map(|i| i.point),
                };
                match end.filter(|e| e.distance(start) > 1e-6) {
                    Some(end) => self.line_to(start, end),
                    None => Step::Wait,
                }
            }
            Pending::Scale {
                center,
                reference: None,
            } => match at.inference {
                Some(i) if i.point.distance(center) > 1e-6 => {
                    self.pending = Some(Pending::Scale {
                        center,
                        reference: Some(i.point),
                    });
                    say(tr!(
                        "click where it goes, or type a factor or a size like 25mm + Enter · arrows scale along one axis · Alt toggles copy"
                    ))
                }
                _ => Step::Wait,
            },
            // The mouse has not said yet where 0° is.
            Pending::Rotate {
                face: Some(_),
                reference: None,
                ..
            } => Step::Wait,
            Pending::Rotate {
                face: None,
                center,
                axis,
                reference: None,
                held,
            } => {
                let v = at.inference.map(|i| i.point - center);
                let reference = v.and_then(|v| (v - axis * v.dot(axis)).try_normalize());
                if reference.is_none() {
                    return Step::Wait;
                }
                self.pending = Some(Pending::Rotate {
                    face: None,
                    center,
                    axis,
                    reference,
                    held,
                });
                say(tr!(
                    "click where the angle ends, or type degrees + Enter · Alt toggles copy"
                ))
            }
            Pending::Rectangle { .. }
            | Pending::Circle { .. }
            | Pending::Outline { .. }
            | Pending::Template
            | Pending::Boolean { .. }
            | Pending::PushPull { .. }
            | Pending::Thread { .. }
            | Pending::Move { .. }
            | Pending::Rotate { .. }
            | Pending::Scale { .. }
            | Pending::ScaleBy { .. }
            | Pending::ScaleFace { .. } => match self.preview.take() {
                Some(cmd) => self.run(cmd),
                None => Step::Wait,
            },
        }
    }

    /// Ends the operation with `cmd`.
    fn run(&mut self, cmd: Command) -> Step {
        if let Some(Pending::Template) = self.pending {
            // It hangs on the cursor again, turned as it was.
            self.preview = None;
            self.put_down = Some(self.pointer);
            return Step::Run(cmd);
        }
        self.cancel();
        Step::Run(cmd)
    }

    /// The next Edge of the chain, to `end`.
    fn line_to(&mut self, start: DVec3, end: DVec3) -> Step {
        self.preview = None;
        let edge = Command::DrawLine(DrawLine {
            points: vec![start.to_array(), end.to_array()],
        });
        Step::Line { edge, end }
    }

    /// The Edge to `end` was drawn. The chain ends when it `closed` a Face or
    /// returns to where the chain began. Returns what to tell the user.
    pub fn line_drawn(&mut self, end: DVec3, closed: bool) -> &'static str {
        match self.pending {
            Some(Pending::Line { first, .. }) if !closed && end.distance(first) >= 1e-6 => {
                self.pending = Some(Pending::Line { start: end, first });
                self.axis_lock = None;
                tr!("click the next point, or type a length or x;y;z + Enter · Esc ends the line")
            }
            _ => {
                self.cancel();
                tr!("line ✔ · click to start a new line")
            }
        }
    }

    /// Ends the pending tape at `end`: makes the guide, or reports the distance.
    fn tape_to(&mut self, start: DVec3, along: Option<DVec3>, end: DVec3) -> Step {
        let (from, to) = tape_segment(start, along, end);
        let d = to - from;
        if d.length() < 1e-6 {
            return Step::Wait;
        }
        let distance = format!(
            "{} (Δ {}; {}; {})",
            fmt_mm(d.length()),
            fmt_mm(d.x),
            fmt_mm(d.y),
            fmt_mm(d.z)
        );
        self.cancel();
        if !self.tape_guides {
            return Step::Say(tr!("distance {distance}", distance = distance));
        }
        Step::Guide {
            guide: guide(to, along),
            done: match along {
                Some(_) => tr!("guide line ✔ at {distance}", distance = distance),
                None => tr!("guide point ✔ at {distance}", distance = distance),
            },
        }
    }

    /// Enter: ends the pending operation with the typed values.
    pub fn enter(&mut self, scene: &Scene) -> Step {
        if let (Some(Pending::Template), "") = (self.pending, self.measurement.as_str()) {
            return match self.preview.take() {
                Some(cmd) => self.run(cmd),
                None => Step::Wait,
            };
        }
        if let (Some(Pending::Edges), "") = (self.pending, self.measurement.as_str()) {
            return self.edges_command().map_or(Step::Wait, Step::Edges);
        }
        let Some(typed) = parse_typed(&self.measurement) else {
            return Step::Say(tr!("cannot read '{text}'", text = self.measurement));
        };
        let Some(pending) = self.pending else {
            return Step::Wait;
        };
        let values: Vec<f64> = typed.iter().map(|t| t.mm()).collect();
        let degrees = matches!(
            pending,
            Pending::Rotate { .. } | Pending::Section { tilt: true, .. } | Pending::Template
        );
        if degrees && typed.iter().any(|t| matches!(t, Typed::Length(_))) {
            return say(tr!("type the angle in degrees, without a unit"));
        }
        let cmd = match (pending, values.as_slice()) {
            (Pending::Edges, [_]) => {
                return self.edges_command().map_or(Step::Wait, Step::Edges);
            }
            (Pending::Edges, _) => return say(tr!("type one value: the size at the edges")),
            (Pending::Scale { center, reference }, _) => {
                return self.enter_scale(scene, center, reference, &typed);
            }
            (Pending::ScaleBy { center, .. }, _) => {
                return self.enter_scale(scene, center, None, &typed);
            }
            (Pending::ScaleFace { face, .. }, _) => {
                return self.enter_scale_face(scene, face, &typed);
            }
            (Pending::Tape { start, along }, values) => {
                return self.enter_tape(start, along, values);
            }
            (Pending::Section { .. }, [v]) => {
                self.set_section_value(*v);
                return self.drop_section();
            }
            (Pending::Section { .. }, _) => {
                return say(tr!("type one value: a distance, or degrees when tilting"));
            }
            (Pending::Line { start, .. }, values) => {
                let end = match values {
                    [d] => match self.move_direction() {
                        Some(dir) => start + dir * *d,
                        None => {
                            return say(tr!("move the mouse to set a direction, or type x;y;z"));
                        }
                    },
                    [x, y, z] => start + DVec3::new(*x, *y, *z),
                    _ => return say(tr!("type a length, or x;y;z for the next point")),
                };
                self.measurement.clear();
                return self.line_to(start, end);
            }
            (Pending::Rectangle { first, plane }, [w, d]) => rectangle(first, plane, *w, *d),
            (Pending::Rectangle { first, plane }, [w]) => rectangle(first, plane, *w, *w),
            (
                Pending::Circle {
                    center,
                    plane,
                    sphere,
                },
                [r],
            ) => circle_or_sphere(center, plane, *r, sphere),
            (
                Pending::Outline {
                    outline,
                    center,
                    plane,
                },
                sizes,
            ) => {
                let Some(outline) = outline.with_sizes(sizes) else {
                    let sizes = outline_sizes(&outline);
                    return Step::Say(tr!("type {sizes} + Enter", sizes = sizes));
                };
                if let Err(e) = outline.points() {
                    return Step::Say(outline_error(e));
                }
                // In the direction the mouse has given it.
                let x_axis = match &self.preview {
                    Some(Command::DrawOutline(o)) => o.x_axis,
                    _ => Some(plane.u.to_array()),
                };
                Command::DrawOutline(DrawOutline {
                    outline,
                    center: center.to_array(),
                    normal: Some(plane.normal.to_array()),
                    x_axis,
                })
            }
            (Pending::Template, &[degrees]) => match self.preview.take() {
                Some(Command::PlaceTemplate(c)) => {
                    let n = DVec3::from_array(c.normal.unwrap_or([0.0, 0.0, 1.0]));
                    let (x, y) = drawing_axes(n, None).expect("face normals are non-zero");
                    let (sin, cos) = sin_cos(degrees);
                    Command::PlaceTemplate(PlaceTemplate {
                        x_axis: Some((x * cos + y * sin).to_array()),
                        ..c
                    })
                }
                _ => return say(tr!("point at where it goes first")),
            },
            (Pending::Template, _) => return say(tr!("type one angle in degrees")),
            (Pending::PushPull { face, .. }, [d]) => {
                Command::PushPull(PushPull { face, distance: *d })
            }
            (Pending::Thread { .. }, [d]) => match self.thread_command(*d) {
                Some(cmd) => cmd,
                None => return self.set_thread_hole(self.thread_hole),
            },
            (Pending::Thread { .. }, _) => {
                return say(tr!("type one value: the length of the thread"));
            }
            (Pending::Move { .. }, [d]) => match self.move_direction() {
                Some(dir) => self.move_command(dir * *d),
                None => return say(tr!("move the mouse to set a direction, or type x;y;z")),
            },
            (Pending::Move { .. }, [x, y, z]) => self.move_command(DVec3::new(*x, *y, *z)),
            (
                Pending::Rotate {
                    face, center, axis, ..
                },
                [a],
            ) => self.rotate_command(face, center, axis, *a),
            _ => {
                return say(tr!(
                    "type 'width;depth' for a rectangle, a radius for a circle, one distance for push/pull, a distance or x;y;z for move, or an angle in degrees for rotate"
                ));
            }
        };
        self.run(cmd)
    }

    fn enter_tape(&mut self, start: DVec3, along: Option<DVec3>, values: &[f64]) -> Step {
        if !self.tape_guides {
            return say(tr!(
                "measure only: click the second point (Alt makes guides)"
            ));
        }
        // A guide line moves away from its Edge the way the mouse pulls it;
        // a guide point lies along the locked axis or the mouse direction.
        let pulled = self.tape.and_then(|(a, b)| (b - a).try_normalize());
        let dir = match along {
            Some(_) => pulled,
            None => self.locked().map(DVec3::normalize).or(pulled),
        };
        let end = match (values, along) {
            ([d], _) => match dir {
                Some(dir) => start + dir * *d,
                None => return say(tr!("move the mouse to set a direction first")),
            },
            ([x, y, z], None) => start + DVec3::new(*x, *y, *z),
            (_, Some(_)) => return say(tr!("type the distance of the guide")),
            (_, None) => return say(tr!("type a length, or x;y;z for the guide point")),
        };
        self.tape_to(start, along, end)
    }

    /// Scale with typed values: plain numbers are factors, lengths with a
    /// unit (`25mm`) the size the targets should get. One value scales along
    /// the locked axis, else uniformly and measured along the world axis
    /// nearest to the dragged direction; three values scale x, y and z.
    fn enter_scale(
        &mut self,
        scene: &Scene,
        center: DVec3,
        reference: Option<DVec3>,
        typed: &[Typed],
    ) -> Step {
        let values: Vec<ScaleValue> = typed
            .iter()
            .map(|t| match *t {
                Typed::Number(f) => ScaleValue::Factor(f),
                Typed::Length(mm) => ScaleValue::Size(mm),
            })
            .collect();
        let along = match self.scale_axis() {
            Some(axis) => Along::Axis(axis),
            None => Along::Uniform(reference.and_then(|r| nearest_axis(r - center))),
        };
        match scale_factors(scene, &self.targets, &values, along) {
            Ok(factors) => self.run(self.scale_command(center, factors)),
            Err(e) => Step::Say(message(e)),
        }
    }

    /// Scale, set to Face, with a typed value: a factor, or with a unit the
    /// size the longest side (of a circle the diameter) should get.
    fn enter_scale_face(&mut self, scene: &Scene, face: EntityId, typed: &[Typed]) -> Step {
        let size = face_middle(scene, face).map(|(_, size)| size);
        let factor = match (typed, size) {
            ([Typed::Number(f)], _) => *f,
            ([Typed::Length(mm)], Some(size)) => mm / size,
            _ => return say(tr!("type one value: a factor, or a size like 8mm")),
        };
        self.run(scale_face_command(face, factor))
    }

    /// The Command the pending operation would execute at the current inference.
    /// Values from geometry snaps stay exact; free values are rounded to the zoom.
    /// A typed value that can be used wins over the mouse.
    pub fn update_preview(&mut self, at: &mut Cursor) {
        self.follow_mouse(at);
        self.mouse_direction = match &self.preview {
            Some(Command::Move(m)) => {
                (DVec3::from_array(m.offset).try_normalize()).or_else(|| self.pulled(at))
            }
            _ => None,
        };
        if self.adjusts()
            && !self.measurement.is_empty()
            && let Step::Run(cmd) = self.clone().enter(&at.scene)
        {
            self.preview = Some(cmd);
        }
        self.pointer = at.pointer;
        match (self.put_down, at.pointer) {
            (Some(Some(then)), Some(now)) if then.distance(now) > MOVED_ON => self.put_down = None,
            (Some(then), now) if then.is_some() == now.is_some() => self.preview = None,
            _ => {}
        }
    }

    /// Where the mouse pulls what is moved, also if that is too little for a
    /// step; `None` within a pixel.
    fn pulled(&self, at: &Cursor) -> Option<DVec3> {
        let (Some(Pending::Move { base, .. }), Some(i)) = (self.pending, at.inference) else {
            return None;
        };
        let way = i.point - base;
        (way.length() > at.view.mm_per_px(i.point)).then(|| way.normalize())
    }

    fn follow_mouse(&mut self, at: &mut Cursor) {
        self.preview = None;
        self.follow_held(at);
        let inf = at.inference;
        let view = at.view.clone();
        let round = |v: f64, at: DVec3, exact: bool| {
            if exact {
                v
            } else {
                round_to_zoom(v, view.mm_per_px(at))
            }
        };
        match self.pending {
            Some(Pending::Rectangle { first, plane }) => {
                if let Some(i) = inf {
                    let d = i.point - first;
                    let exact = i.kind.is_exact();
                    let w = round(d.dot(plane.u), i.point, exact);
                    let h = round(d.dot(plane.v), i.point, exact);
                    self.preview = Some(rectangle(first, plane, w, h));
                }
            }
            Some(Pending::Circle {
                center,
                plane,
                sphere,
            }) => {
                if let Some(i) = inf {
                    let d = i.point - center;
                    let r = (d - plane.normal * d.dot(plane.normal)).length();
                    let r = round(r, i.point, i.kind.is_exact());
                    self.preview = Some(circle_or_sphere(center, plane, r, sphere));
                }
            }
            Some(Pending::Boolean { target }) => {
                if let Some(tool) = at.body
                    && tool != target
                {
                    self.preview = Some(Command::Boolean(Boolean {
                        op: self.boolean_op,
                        target,
                        tool,
                        also: Vec::new(),
                        keep_tool: false,
                        colors: self.boolean_colors,
                    }));
                }
            }
            Some(Pending::BooleanBase) => {
                if let Some(target) = at.body.filter(|b| self.targets.contains(b)) {
                    let mut others = self.targets.iter().copied().filter(|t| *t != target);
                    self.preview = others.next().map(|tool| {
                        Command::Boolean(Boolean {
                            op: self.boolean_op,
                            target,
                            tool,
                            also: others.collect(),
                            keep_tool: false,
                            colors: self.boolean_colors,
                        })
                    });
                }
            }
            Some(Pending::PushPull {
                face,
                anchor,
                normal,
                start,
            }) => {
                if let Some(distance) = at.pulled_distance((anchor, normal, start)) {
                    self.preview = Some(Command::PushPull(PushPull { face, distance }));
                }
            }
            Some(Pending::Thread {
                center,
                normal,
                start,
                ..
            }) => {
                if let Some(length) = at.pulled_distance((center, normal, start)) {
                    self.preview = self.thread_command(length);
                }
            }
            Some(Pending::Section {
                from,
                anchor,
                start,
                tilt,
                ..
            }) => {
                let value = if tilt {
                    // Right or up turns it one way, left or down the other.
                    at.pointer
                        .map(|p| round_angle(((p.x - start.x) - (p.y - start.y)) * 0.4))
                } else {
                    at.pulled_distance((anchor, from.normal, start))
                };
                if let Some(v) = value {
                    self.set_section_value(v);
                }
            }
            Some(Pending::Line { start, .. }) => {
                if let Some(i) = inf {
                    let offset = i.point - start;
                    let offset = match (i.kind.is_exact(), self.constraint().0) {
                        (true, _) => offset,
                        (false, Constraint::Line { dir, .. }) => {
                            let dir = dir.normalize();
                            dir * round(offset.dot(dir), i.point, false)
                        }
                        (false, _) => offset.map(|c| round(c, i.point, false)),
                    };
                    self.preview = (offset.length() > 1e-6).then(|| {
                        Command::DrawLine(DrawLine {
                            points: vec![start.to_array(), (start + offset).to_array()],
                        })
                    });
                }
            }
            Some(Pending::Tape { start, along }) => {
                self.tape = None;
                if let Some(i) = inf {
                    let (from, to) = tape_segment(start, along, i.point);
                    let d = to - from;
                    let len = d.length();
                    if len < 1e-6 {
                        return;
                    }
                    let len = round(len, i.point, i.kind.is_exact());
                    let to = from + d / d.length() * len;
                    self.tape = Some((from, to));
                    if self.tape_guides {
                        self.preview = Some(guide(to, along));
                    }
                }
            }
            Some(Pending::Move { base, held }) => {
                if let Some(i) = inf {
                    let mm_per_px = view.mm_per_px(i.point);
                    let offset = slide::offset(base, held, &i, self.constraint().0, mm_per_px);
                    self.preview = Some(self.move_command(offset));
                }
            }
            Some(Pending::Rotate {
                face,
                center,
                axis,
                reference: Some(reference),
                ..
            }) => {
                if let Some(i) = inf {
                    let v = i.point - center;
                    let v = v - axis * v.dot(axis);
                    if v.length() > 1e-9 {
                        let angle = signed_angle(reference, v, axis);
                        let angle = if i.kind.is_exact() {
                            angle
                        } else {
                            round_angle(angle)
                        };
                        // Back at 0° there is nothing to do.
                        self.preview = (face.is_none() || angle != 0.0)
                            .then(|| self.rotate_command(face, center, axis, angle));
                    }
                }
            }
            Some(Pending::Rotate { .. }) => {}
            Some(Pending::Scale {
                center,
                reference: Some(r),
            }) => {
                if let Some(i) = inf {
                    let axis = self.scale_axis();
                    let dir = axis.map_or(r - center, Axis::dir).normalize();
                    let from = (r - center).dot(dir);
                    let to = (i.point - center).dot(dir);
                    let to = round(to, i.point, i.kind.is_exact());
                    if from.abs() > 1e-6 {
                        let f = to / from;
                        let factors = match axis {
                            Some(a) => DVec3::ONE + a.dir() * (f - 1.0),
                            None => DVec3::splat(f),
                        };
                        self.preview = Some(self.scale_command(center, factors));
                    }
                }
            }
            Some(Pending::Scale { .. }) => {}
            Some(Pending::ScaleBy {
                center,
                grip: Some(grip),
            }) => {
                if let Some(p) = at.pointer {
                    // Gripped near the middle, a small move would scale far too much.
                    let moved = p.distance(view.to_screen(center)) - grip;
                    let f = 1.0 + moved / grip.max(MIN_GRIP);
                    let f = ((f * 100.0).round() / 100.0).max(0.01);
                    let factors = match self.scale_axis() {
                        Some(a) => DVec3::ONE + a.dir() * (f - 1.0),
                        None => DVec3::splat(f),
                    };
                    self.preview = Some(self.scale_command(center, factors));
                }
            }
            Some(Pending::ScaleBy { .. }) => {}
            Some(Pending::ScaleFace {
                face, center, grip, ..
            }) => {
                if let Some(i) = inf {
                    let to = i.point.distance(center);
                    // At the middle it snaps to a tip.
                    let to = if to < SNAP_RADIUS * view.mm_per_px(center) {
                        0.0
                    } else {
                        round(to, i.point, i.kind.is_exact())
                    };
                    self.preview = Some(scale_face_command(face, to / grip));
                }
            }
            Some(Pending::Outline {
                outline,
                center,
                plane,
            }) => {
                // Near the middle the mouse gives no direction yet.
                let near = at
                    .pointer
                    .is_some_and(|p| p.distance(view.to_screen(center)) < SNAP_RADIUS);
                if let Some(i) = inf.filter(|_| !near) {
                    let guided = i.kind.is_exact() || i.direction.or(self.locked()).is_some();
                    self.preview = pulled_outline(
                        &outline,
                        center,
                        plane,
                        i.point,
                        |v| round(v, i.point, i.kind.is_exact()),
                        guided,
                    );
                }
            }
            Some(Pending::Template) => {
                if let (Some(i), Some(Template::Saved { name, content })) = (inf, &self.template) {
                    let (point, plane) = at.drawing_start(&i);
                    self.preview = Some(Command::PlaceTemplate(PlaceTemplate {
                        name: name.clone(),
                        point: point.to_array(),
                        normal: Some(plane.normal.to_array()),
                        x_axis: Some(plane.u.to_array()),
                        content: Some(content.clone()),
                    }));
                }
            }
            Some(Pending::Edges) => {
                let body = self.picked.as_ref().and_then(|p| at.scene.body(p.body));
                // An agent or undo may have changed the Body meanwhile.
                match (body, &self.picked) {
                    (Some(b), Some(p)) if Arc::ptr_eq(&b.mesh, &p.mesh) => {
                        self.preview = self.edges_command();
                    }
                    _ => self.cancel(),
                }
            }
            Some(Pending::Placed { .. }) => {}
            None => {}
        }
    }

    /// What an operation on the selection still needs from the mouse: where
    /// it is when it first is in the viewport counts as 0° or factor 1.
    fn follow_held(&mut self, at: &Cursor) {
        let turned = match self.pending {
            Some(Pending::Rotate {
                face: Some(face), ..
            }) => face_normal(&at.scene, face),
            _ => None,
        };
        let locked = match turned {
            Some(normal) => self.tilt_axis(normal),
            None => self.rotate_axis(DVec3::Z),
        };
        let pointer = at.pointer;
        match &mut self.pending {
            Some(Pending::ScaleBy { center, grip }) if grip.is_none() => {
                *grip = pointer.map(|p| p.distance(at.view.to_screen(*center)));
            }
            Some(Pending::Rotate {
                center,
                axis,
                reference,
                held: true,
                ..
            }) => {
                if *axis != locked {
                    // The cursor is on the new plane from the next frame on.
                    *axis = locked;
                    *reference = None;
                } else if let (None, Some(p), Some(i)) = (&reference, pointer, at.inference)
                    && p.distance(at.view.to_screen(*center)) > SNAP_RADIUS
                {
                    let v = i.point - *center;
                    *reference = (v - *axis * v.dot(*axis)).try_normalize();
                }
            }
            _ => {}
        }
    }

    /// The value shown next to the cursor.
    pub fn label(&self) -> Option<String> {
        if let Some((from, to)) = self.tape {
            return Some(fmt_mm(from.distance(to)));
        }
        if let Some(Pending::Section { tilt, value, .. }) = self.pending {
            return Some(match tilt {
                true => format!("{value:.1}°"),
                false => fmt_mm(value),
            });
        }
        let copied = |label: String, copy| match copy {
            true => tr!("{value} (copy)", value = label),
            false => label,
        };
        Some(match self.preview.as_ref()? {
            Command::DrawRectangle(r) => {
                format!("{} × {}", fmt_mm(r.width.abs()), fmt_mm(r.depth.abs()))
            }
            Command::DrawCircle(c) => format!("r {}", fmt_mm(c.radius)),
            Command::DrawSphere(c) => format!("r {}", fmt_mm(c.radius)),
            Command::DrawOutline(o) => fmt_sizes(&o.outline),
            Command::PushPull(pp) => fmt_mm(pp.distance),
            Command::Thread(t) => fmt_mm(t.length),
            Command::Move(m) => copied(fmt_mm(DVec3::from_array(m.offset).length()), m.copy),
            Command::Rotate(r) => copied(format!("{:.1}°", r.angle), r.copy),
            Command::Scale(sc) => copied(fmt_factors(sc.factors), sc.copy),
            Command::ScaleFace(s) => fmt_factors([s.factor; 3]),
            Command::RotateFace(r) => format!("{:.1}°", r.angle),
            Command::Boolean(b) => op_label(b.op).to_string(),
            _ => return None,
        })
    }

    /// What the measurement box shows: a name and the value typed or measured.
    pub fn readout(&self) -> (&'static str, String) {
        let name = match (&self.preview, self.tool) {
            (Some(Command::DrawRectangle(_)), _) | (None, ToolKind::Rectangle) => tr!("Size"),
            (_, ToolKind::Templates) => match self.pending {
                Some(Pending::Template) => tr!("Angle"),
                _ => tr!("Size"),
            },
            (Some(Command::DrawCircle(_) | Command::DrawSphere(_)), _)
            | (None, ToolKind::Circle | ToolKind::Sphere) => tr!("Radius"),
            (Some(Command::Rotate(_) | Command::RotateFace(_)), _) | (None, ToolKind::Rotate) => {
                tr!("Angle")
            }
            (Some(Command::Scale(_) | Command::ScaleFace(_)), _) | (None, ToolKind::Scale) => {
                tr!("Scale")
            }
            (Some(Command::DrawLine(_) | Command::Thread(_)), _)
            | (None, ToolKind::Line | ToolKind::Tape | ToolKind::Thread) => tr!("Length"),
            (_, ToolKind::Edges) => match self.edge_shape {
                EdgeShape::Chamfer => tr!("Size"),
                EdgeShape::Rounding => tr!("Radius"),
            },
            (None, ToolKind::Section) if self.section_mode == SectionMode::Tilt => tr!("Angle"),
            (Some(Command::PushPull(_) | Command::Move(_)), _)
            | (None, ToolKind::PushPull | ToolKind::Move | ToolKind::Section) => tr!("Distance"),
            _ => tr!("Value"),
        };
        if !self.measurement.is_empty() {
            return (name, self.measurement.clone());
        }
        if let Some(Pending::Section { tilt, value, .. }) = self.pending {
            let unit = if tilt { "°" } else { "" };
            return (name, format!("{value:.2}{unit}"));
        }
        let value = match &self.preview {
            Some(Command::DrawRectangle(r)) => format!("{:.2}; {:.2}", r.width, r.depth),
            Some(Command::PushPull(p)) => format!("{:.2}", p.distance),
            Some(Command::Thread(t)) => format!("{:.2}", t.length),
            Some(Command::DrawLine(l)) => format!(
                "{:.2}",
                DVec3::from_array(l.points[0]).distance(DVec3::from_array(l.points[1]))
            ),
            Some(Command::Move(m)) => format!("{:.2}", DVec3::from_array(m.offset).length()),
            Some(Command::Rotate(Rotate { angle, .. }))
            | Some(Command::RotateFace(RotateFace { angle, .. })) => format!("{angle:.1}°"),
            Some(Command::Scale(sc)) => fmt_factors(sc.factors),
            Some(Command::ScaleFace(s)) => fmt_factors([s.factor; 3]),
            Some(Command::DrawCircle(c)) => format!("{:.2}", c.radius),
            Some(Command::DrawSphere(c)) => format!("{:.2}", c.radius),
            Some(Command::DrawOutline(o)) => fmt_sizes(&o.outline),
            Some(Command::ChamferEdges(ChamferEdges { size, .. }))
            | Some(Command::RoundEdges(RoundEdges { size, .. })) => format!("{size:.2}"),
            _ => match self.tape {
                Some((a, b)) => format!("{:.2}", a.distance(b)),
                None => String::new(),
            },
        };
        (name, value)
    }
}

/// The middle of the box around `ids`; of guides alone, the point of the first.
fn middle(scene: &Scene, ids: &[EntityId]) -> Option<DVec3> {
    let guide = || scene.guides.iter().find(|g| ids.contains(&g.id));
    bounds(scene, ids)
        .map(|(lo, hi)| (lo + hi) / 2.0)
        .or_else(|| Some(guide()?.point))
}

/// [`middle`], but as low as `ids` reach: what is held there stands on what is
/// under the cursor.
fn underside(scene: &Scene, ids: &[EntityId]) -> Option<DVec3> {
    let mut p = middle(scene, ids)?;
    if let Some((lo, _)) = bounds(scene, ids) {
        p.z = lo.z;
    }
    Some(p)
}

/// What Push/Pull starts on: the only selected Sketch Face, else the Face
/// under the cursor if its Body is selected and has Faces to pull.
fn held_face(at: &Cursor) -> Option<EntityId> {
    if let [id] = at.selection[..]
        && at.scene.sketch.iter().any(|s| s.id == id)
    {
        return Some(id);
    }
    let h = at.hover?;
    let body = at.scene.body(h.body?)?;
    let selected = at.scene.bodies_in(&at.selection).contains(&body.id);
    (selected && body.kind == BodyKind::Editable).then_some(h.face)
}

/// The normal of a Sketch Face or a Face of a Body.
fn face_normal(scene: &Scene, face: EntityId) -> Option<DVec3> {
    if let Some(s) = scene.sketch.iter().find(|s| s.id == face) {
        return Some(s.normal);
    }
    let body = scene.body_of_face(face)?;
    let f = &body.mesh.faces[body.mesh.face_index(face)?];
    Some(body.mesh.face_normal(f))
}

/// A guide line through `point`, or a guide point.
fn guide(point: DVec3, along: Option<DVec3>) -> Command {
    Command::AddGuide(AddGuide {
        point: point.to_array(),
        direction: along.map(|d| d.to_array()),
    })
}

/// The world axis `dir` is closest to; `None` for a zero vector.
fn nearest_axis(dir: DVec3) -> Option<Axis> {
    let a = dir.abs();
    (a.max_element() > 1e-9).then(|| match a.max_position() {
        0 => Axis::X,
        1 => Axis::Y,
        _ => Axis::Z,
    })
}

/// "×1.50" for uniform factors, else "×(2.00, 1.00, 1.00)".
fn fmt_factors(f: [f64; 3]) -> String {
    if f[0] == f[1] && f[1] == f[2] {
        format!("×{:.2}", f[0])
    } else {
        format!("×({:.2}, {:.2}, {:.2})", f[0], f[1], f[2])
    }
}

/// What a plane with `normal` tilts about: the `locked` axis, else the red
/// one. An axis along `normal` would turn nothing; then another one is used.
fn tilt_axis(normal: DVec3, locked: Option<Axis>) -> Axis {
    [locked.unwrap_or(Axis::X), Axis::X, Axis::Y]
        .into_iter()
        .find(|a| a.dir().dot(normal).abs() < 0.999)
        .expect("X and Y are not parallel")
}

/// `normal` turned by `degrees` about its [`tilt_axis`].
fn tilted(normal: DVec3, locked: Option<Axis>, degrees: f64) -> DVec3 {
    let axis = tilt_axis(normal, locked).dir();
    glam::DQuat::from_axis_angle(axis, degrees.to_radians()) * normal
}

pub fn rectangle(first: DVec3, plane: DrawPlane, width: f64, depth: f64) -> Command {
    Command::DrawRectangle(DrawRectangle {
        corner: first.to_array(),
        width,
        depth,
        normal: Some(plane.normal.to_array()),
        x_axis: Some(plane.u.to_array()),
    })
}

/// A circle on `plane`, or a sphere around `center` with `sphere`.
fn circle_or_sphere(center: DVec3, plane: DrawPlane, radius: f64, sphere: bool) -> Command {
    if sphere {
        Command::DrawSphere(DrawSphere {
            center: center.to_array(),
            radius,
            segments: None,
        })
    } else {
        circle(center, plane, radius)
    }
}

fn circle(center: DVec3, plane: DrawPlane, radius: f64) -> Command {
    Command::DrawCircle(DrawCircle {
        center: center.to_array(),
        radius,
        normal: Some(plane.normal.to_array()),
        segments: None,
    })
}

/// `outline` around `center` as the mouse at `to` pulls it: turned there, in
/// its proportions, its main size rounded by `round`. Unless something
/// `guided` the mouse, it turns in steps of 15°. `None` if it is too small.
fn pulled_outline(
    outline: &Outline,
    center: DVec3,
    plane: DrawPlane,
    to: DVec3,
    round: impl Fn(f64) -> f64,
    guided: bool,
) -> Option<Command> {
    let pull = DVec2::new((to - center).dot(plane.u), (to - center).dot(plane.v));
    let sizes: Vec<f64> = outline.sizes().iter().map(|(_, s)| *s).collect();
    // Of a slot and a rectangle it is the length that the mouse pulls.
    let main = match outline {
        Outline::Slot { .. } | Outline::RoundedRectangle { .. } => sizes[1],
        _ => sizes[0],
    };
    let pulled = round(main * pull.length() / outline.reach());
    let sizes: Vec<f64> = (sizes.iter())
        .map(|s| match *s == main {
            true => pulled,
            false => (s * pulled / main * 100.0).round() / 100.0,
        })
        .collect();
    let outline = outline.with_sizes(&sizes)?;
    outline.points().ok()?;
    let mut degrees = pull.y.atan2(pull.x).to_degrees();
    if !guided {
        degrees = (degrees / 15.0).round() * 15.0;
    }
    // The mouse gives the y axis; x is a quarter turn before it.
    let (sin, cos) = sin_cos(degrees - 90.0);
    Some(Command::DrawOutline(DrawOutline {
        outline,
        center: center.to_array(),
        normal: Some(plane.normal.to_array()),
        x_axis: Some((plane.u * cos + plane.v * sin).to_array()),
    }))
}

/// Sine and cosine of an angle in degrees, exact for quarter turns.
fn sin_cos(degrees: f64) -> (f64, f64) {
    let quarters = degrees / 90.0;
    match quarters == quarters.round() {
        true => match quarters.rem_euclid(4.0) as u8 {
            0 => (0.0, 1.0),
            1 => (1.0, 0.0),
            2 => (0.0, -1.0),
            _ => (-1.0, 0.0),
        },
        false => degrees.to_radians().sin_cos(),
    }
}

/// "4.50; 15.00", in the order the sizes are typed.
fn fmt_sizes(outline: &Outline) -> String {
    let sizes = outline.sizes();
    let sizes: Vec<String> = sizes.iter().map(|(_, s)| format!("{s:.2}")).collect();
    sizes.join("; ")
}

pub fn op_label(op: BooleanOp) -> &'static str {
    match op {
        BooleanOp::Union => tr!("Union"),
        BooleanOp::Subtract => tr!("Subtract"),
        BooleanOp::Intersect => tr!("Intersect"),
    }
}

pub fn next_op(op: BooleanOp) -> BooleanOp {
    match op {
        BooleanOp::Union => BooleanOp::Subtract,
        BooleanOp::Subtract => BooleanOp::Intersect,
        BooleanOp::Intersect => BooleanOp::Union,
    }
}

fn scale_face_command(face: EntityId, factor: f64) -> Command {
    Command::ScaleFace(ScaleFace {
        face,
        factor,
        center: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadget_core::Document;

    /// A cursor over an empty scene that snaps to `point`.
    fn at(point: DVec3) -> Cursor {
        Cursor {
            view: View {
                camera: Camera::default(),
                min: DVec2::ZERO,
                size: DVec2::new(800.0, 600.0),
            },
            scene: Scene::default(),
            pointer: Some(DVec2::new(400.0, 300.0)),
            inference: Some(Inference::at(point, InferenceKind::Endpoint)),
            hover: None,
            body: None,
            edge: None,
            whole: false,
            picks_color: false,
            entity: None,
            selection: Vec::new(),
        }
    }

    fn typed(tools: &mut Tools, text: &str) -> Step {
        tools.measurement = text.into();
        tools.enter(&Scene::default())
    }

    #[test]
    fn click_type_enter_draws_a_rectangle() {
        let mut tools = Tools::default();
        assert!(matches!(tools.click(&at(DVec3::ZERO)), Step::Say(_)));
        let Step::Run(Command::DrawRectangle(r)) = typed(&mut tools, "12,35;4") else {
            panic!("no rectangle");
        };
        assert_eq!((r.width, r.depth), (12.35, 4.0));
        assert!(tools.pending.is_none() && tools.measurement.is_empty());
    }

    #[test]
    fn the_preview_is_what_a_second_click_runs() {
        for tool in [ToolKind::Rectangle, ToolKind::Circle, ToolKind::Sphere] {
            let mut tools = Tools::default();
            tools.set_tool(tool);
            let _ = tools.click(&at(DVec3::ZERO));
            let mut second = at(DVec3::new(3.0, 4.0, 0.0));
            tools.update_preview(&mut second);
            let preview = tools.preview.clone().unwrap();
            let label = match tool {
                ToolKind::Rectangle => "3.00 mm × 4.00 mm",
                _ => "r 5.00 mm",
            };
            assert_eq!(tools.label().as_deref(), Some(label));
            assert_eq!(tools.click(&second), Step::Run(preview));
        }
    }

    #[test]
    fn a_line_goes_on_until_it_closes() {
        let mut tools = Tools::default();
        tools.set_tool(ToolKind::Line);
        let _ = tools.click(&at(DVec3::ZERO));
        let Step::Line { edge, end } = typed(&mut tools, "0;10;0") else {
            panic!("no line");
        };
        assert_eq!(end, DVec3::Y * 10.0);
        assert!(Document::new().execute(&edge).is_ok());
        tools.line_drawn(end, false);
        assert!(matches!(tools.pending, Some(Pending::Line { start, .. }) if start == end));
        tools.line_drawn(DVec3::ZERO, false);
        assert!(tools.pending.is_none(), "back where it began");
    }

    #[test]
    fn nothing_under_the_cursor_starts_nothing() {
        for tool in [
            ToolKind::Move,
            ToolKind::Rotate,
            ToolKind::Scale,
            ToolKind::Boolean,
            ToolKind::PushPull,
            ToolKind::Section,
            ToolKind::Color,
        ] {
            let mut tools = Tools::default();
            tools.set_tool(tool);
            assert_eq!(tools.click(&at(DVec3::ZERO)), Step::Wait, "{tool:?}");
            assert!(tools.pending.is_none());
        }
    }

    #[test]
    fn tilting_turns_about_the_locked_axis_or_one_that_does_something() {
        let near = |a: DVec3, b: DVec3| a.abs_diff_eq(b, 1e-12);
        assert!(near(tilted(DVec3::Z, None, 90.0), DVec3::NEG_Y));
        assert!(near(tilted(DVec3::Z, Some(Axis::Y), 90.0), DVec3::X));
        // About the normal itself nothing would turn.
        assert!(near(tilted(DVec3::Z, Some(Axis::Z), 90.0), DVec3::NEG_Y));
        assert!(near(tilted(DVec3::X, None, 90.0), DVec3::NEG_Z));
    }
}
