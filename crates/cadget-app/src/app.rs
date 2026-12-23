//! The desktop app: viewport, tools, hotkeys, files.
//!
//! The app never mutates the scene directly: every change is a Command
//! executed on the Document (ADR 0003). Tool previews execute the pending
//! Command on a throwaway copy. The Document lives in a [`Session`] shared
//! with the local MCP server, so an agent's changes show up live.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use cadget_agent::Session;
use cadget_agent::http::HttpServer;

use cadget_core::boolean::BooleanOp;
use cadget_core::command::{
    AddGuide, Boolean, Cut, Delete, DrawCircle, DrawLine, DrawRectangle, DrawSphere, MakeGroup,
    Move, Pins, PlaceOnPlane, PushPull, Rename, Rotate, Scale, ScaleFace, SetGroup, SetVisible,
    Ungroup,
};
use cadget_core::command::{ConvertBody, Repair};
use cadget_core::draw::drawing_axes;
use cadget_core::inference::{
    Axis, Constraint, Inference, InferenceKind, Query, hovered_circle_centers, infer,
};
use cadget_core::measure::{Along, ScaleValue, face_middle, scale_factors, tape_segment};
use cadget_core::pins::CutMaterial;
use cadget_core::section::Section;
use cadget_core::select::{RectMode, edge_near, guide_near, select_in_rect};
use cadget_core::{BodyKind, Command, DVec3, Document, EntityId, Hit, Ray, Scene};

use crate::config::{McpOptions, Settings};
use crate::dialog::{FileDialog, Purpose};
use crate::import::{ImportJob, is_stl};
use cadget_render::BodyDraw;
use cadget_render::{Camera, Highlight, Renderer, SceneGeometry, StandardView, body_draws, wgpu};
use eframe::egui::{self, Key, Modifiers, PointerButton, Pos2, Rect, Sense, Vec2};
use glam::DVec2;

use crate::input::{Typed, fmt_mm, parse_typed, round_angle, round_to_zoom, signed_angle};
use crate::outliner::{self, Outliner};
use crate::theme::{self, ThemeChoice};

mod chrome;

/// Capture radius of Inference in screen points.
const SNAP_RADIUS: f64 = 10.0;

pub fn run(file: Option<PathBuf>, mcp: McpOptions) -> eframe::Result {
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 800.0])
            .with_title("Cadget")
            // The name of the .desktop file, so the desktop finds the icon.
            .with_app_id("cadget")
            .with_icon(
                eframe::icon_data::from_png_bytes(include_bytes!("../assets/cadget.png"))
                    .expect("the icon is a PNG"),
            ),
        ..Default::default()
    };
    eframe::run_native(
        "Cadget",
        options,
        Box::new(move |cc| Ok(Box::new(CadgetApp::new(cc, file, mcp)))),
    )
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum ToolKind {
    Select,
    Line,
    Rectangle,
    Circle,
    Sphere,
    PushPull,
    Move,
    Rotate,
    Scale,
    Tape,
    Boolean,
    Drop,
    LayFlat,
    Section,
}

/// What the mouse does with the Section tool.
#[derive(Clone, Copy, Debug, PartialEq)]
enum SectionMode {
    Move,
    Tilt,
    /// Set the pins that will join the parts of a cut.
    Pins,
}

/// What a click with the Section tool's Pins would do.
#[derive(Clone, Debug, PartialEq)]
enum PinHover {
    Add(DVec3),
    /// It does not fit there, and why.
    Bad(DVec3, String),
    /// Takes away the pin with this index.
    Remove(usize),
}

/// The plane a shape is drawn on: the clicked Face's plane, or the ground.
#[derive(Clone, Copy, Debug)]
struct DrawPlane {
    normal: DVec3,
    u: DVec3,
    v: DVec3,
}

impl DrawPlane {
    fn new(normal: DVec3) -> Self {
        let (u, v) = drawing_axes(normal, None).expect("face normals are non-zero");
        DrawPlane { normal, u, v }
    }

    /// Rounds `p` to the 0.01 mm grid within the plane.
    fn snap(&self, p: DVec3) -> DVec3 {
        let r = p.map(|x| round_to_zoom(x, 0.0));
        r - self.normal * self.normal.dot(r - p)
    }
}

/// An operation in progress (after the first click).
#[derive(Clone, Copy, Debug)]
enum Pending {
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
    Boolean {
        target: EntityId,
    },
    PushPull {
        face: EntityId,
        anchor: DVec3,
        normal: DVec3,
        start: Pos2,
    },
    Line {
        /// Where the next Edge starts: the end of the previous one.
        start: DVec3,
        /// Where the chain began; clicking it again ends the chain.
        first: DVec3,
    },
    /// Drop or Lay flat has just placed `CadgetApp::op_targets` (turning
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
    /// Move, Rotate and Scale work on `CadgetApp::op_targets`.
    Move {
        /// The point picked up; it follows the cursor.
        base: DVec3,
    },
    Rotate {
        center: DVec3,
        axis: DVec3,
        /// Unit direction of 0°, set by the second click.
        reference: Option<DVec3>,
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
    /// The section plane follows the mouse; `CadgetApp::section` is where it is now.
    Section {
        /// Where it was; cancelling puts it back.
        from: Section,
        /// The point on it that was gripped.
        anchor: DVec3,
        start: Pos2,
        /// Turn it about an axis through `anchor` instead of moving it.
        tilt: bool,
        /// How far it has moved (mm) or turned (degrees).
        value: f64,
    },
}

/// A preview Command, the scene it shows, and the Bodies it places with a
/// matrix instead of changing their meshes.
struct PreviewCache {
    command: Command,
    scene: Scene,
    placed: Option<Placed>,
}

/// Bodies a Move, Rotate or Scale preview draws at `matrix` (as copies,
/// beside the originals, with `copy`).
#[derive(Clone)]
struct Placed {
    bodies: HashSet<EntityId>,
    matrix: glam::DMat4,
    copy: bool,
}

/// Runs the preview `cmd` on a copy of `current`. A Move, Rotate or Scale
/// only runs on what is not a Body or Group; its Bodies are placed by the
/// renderer, so large meshes need not be transformed every frame.
fn preview_of(cmd: &Command, current: &Scene) -> PreviewCache {
    let (run, placed) = match cmd.transform() {
        Some(t) if t.matrix.determinant().abs() > 1e-12 => {
            let rest: Vec<EntityId> = t
                .ids
                .iter()
                .copied()
                .filter(|&id| current.body(id).is_none() && current.group(id).is_none())
                .collect();
            let placed = Placed {
                bodies: current.bodies_in(&t.ids).into_iter().collect(),
                matrix: t.matrix,
                copy: t.copy,
            };
            (
                (!rest.is_empty()).then(|| cmd.with_ids(rest)).flatten(),
                Some(placed),
            )
        }
        _ => (Some(cmd.clone()), None),
    };
    let scene = match run {
        Some(c) => {
            let mut tmp = Document::from_scene(current.clone());
            match tmp.execute(&c) {
                Ok(_) => tmp.scene().clone(),
                Err(_) => current.clone(),
            }
        }
        None => current.clone(),
    };
    PreviewCache {
        command: cmd.clone(),
        scene,
        placed,
    }
}

/// Executes `cmd` on `doc` as one undo step. A Body that push/pull or an
/// import makes while the Group `open` is open goes into that Group.
pub(crate) fn execute_in(
    doc: &mut Document,
    cmd: &Command,
    open: Option<EntityId>,
) -> Result<cadget_core::Outcome, cadget_core::CommandError> {
    doc.transaction(|d| {
        let out = d.execute(cmd)?;
        if let (Some(g), Command::PushPull(_) | Command::ImportMesh(_)) = (open, cmd) {
            let bodies: Vec<EntityId> = out
                .created
                .iter()
                .copied()
                .filter(|id| d.scene().body(*id).is_some())
                .collect();
            if !bodies.is_empty() {
                d.execute(&Command::SetGroup(SetGroup {
                    ids: bodies,
                    group: Some(g),
                }))?;
            }
        }
        Ok(out)
    })
}

struct Viewport {
    renderer: Renderer,
    texture: Option<egui::TextureId>,
    render_state: eframe::egui_wgpu::RenderState,
}

/// The local MCP server and what an agent needs to connect to it.
struct McpState {
    runtime: tokio::runtime::Runtime,
    options: McpOptions,
    token: Option<String>,
    server: Result<HttpServer, String>,
}

impl McpState {
    fn start(options: McpOptions, session: &Arc<Mutex<Session>>) -> Option<Self> {
        if !options.enabled {
            return None;
        }
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("cadget-mcp")
            .enable_all()
            .build()
            .ok()?;
        let mut state = McpState {
            runtime,
            options,
            token: None,
            server: Err("not started".into()),
        };
        state.restart(session, false);
        Some(state)
    }

    fn restart(&mut self, session: &Arc<Mutex<Session>>, new_token: bool) {
        self.server = Err("restarting".into());
        let token = match crate::config::mcp_token(new_token) {
            Ok(t) => t,
            Err(e) => {
                self.server = Err(format!("cannot store the MCP token: {e}"));
                return;
            }
        };
        let addr = std::net::SocketAddr::from(([127, 0, 0, 1], self.options.port));
        // A server stopped a moment ago may still hold the port: retry briefly.
        self.server = self.runtime.block_on(async {
            let mut tries = 0;
            loop {
                match cadget_agent::http::serve_http(session.clone(), addr, &token).await {
                    Err(e) if e.kind() == std::io::ErrorKind::AddrInUse && tries < 20 => {
                        tries += 1;
                        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                    }
                    r => break r.map_err(|e| format!("MCP server on {addr} failed: {e}")),
                }
            }
        });
        self.token = Some(token);
    }

    /// The command that registers this server with Claude Code.
    fn claude_command(&self) -> Option<String> {
        let (Ok(server), Some(token)) = (&self.server, &self.token) else {
            return None;
        };
        Some(format!(
            "claude mcp add --transport http cadget {} --header \"Authorization: Bearer {token}\"",
            server.url()
        ))
    }
}

pub struct CadgetApp {
    session: Arc<Mutex<Session>>,
    import: Option<ImportJob>,
    /// Files dragged into the window on Wayland; egui knows of them elsewhere.
    #[cfg(target_os = "linux")]
    wayland_drop: Option<crate::wayland_drop::WaylandDrop>,
    /// A file dialog to show with the next frame, and the one on screen.
    ask: Option<Purpose>,
    dialog: Option<FileDialog>,
    devshot: Option<crate::devshot::DevShot>,
    mcp: Option<McpState>,
    camera: Camera,
    /// The point a middle-button drag orbits about: what was under the cursor when it began.
    orbit_pivot: Option<DVec3>,
    /// See through Bodies; for this run only, not a setting.
    transparent: bool,
    /// The section view, while it is on.
    section: Option<Section>,
    /// Section tool: what the mouse does (Ctrl toggles move and tilt).
    section_mode: SectionMode,
    /// What the section cuts, and the document revision it was made for.
    cut_material: Option<(u64, CutMaterial)>,
    /// Pins for the next cut. The plane may have moved since they were set:
    /// they go where they meet it ([`Self::pins`]).
    section_pins: Vec<DVec3>,
    pin_hover: Option<PinHover>,
    tool: ToolKind,
    pending: Option<Pending>,
    /// The Command the pending operation would execute right now.
    preview: Option<Command>,
    /// The last preview Command and the scene it produces (booleans are too
    /// slow to recompute every frame).
    preview_cache: Option<PreviewCache>,
    boolean_op: BooleanOp,
    measurement: String,
    hover: Option<Hit>,
    /// The Body whose cut material is under the cursor, in a section view.
    hover_cut: Option<EntityId>,
    /// The loose Edge or guide under the cursor, which wins over the Face behind it.
    hover_edge: Option<EntityId>,
    /// Where the cursor snaps to right now.
    inference: Option<Inference>,
    /// Centers of the circles under the cursor, shown as markers.
    circle_centers: Vec<DVec3>,
    /// Axis locked with the arrow keys for the pending operation.
    axis_lock: Option<Axis>,
    /// Direction locked by holding Shift.
    shift_lock: Option<DVec3>,
    settings: Settings,
    /// Scale tool: scale one Face of a Body instead of whole things (S again toggles).
    scale_faces: bool,
    /// Move tool: move a copy (toggled with Ctrl).
    move_copy: bool,
    /// Ctrl is held and no other key was pressed with it (a Ctrl tap toggles
    /// `move_copy`, or `tape_guides` for the tape measure).
    ctrl_tap: Option<bool>,
    /// Tape measure: make guides, not only measure (toggled with Ctrl).
    tape_guides: bool,
    /// Drop and Lay flat: place against the plane's normal (toggled with Ctrl).
    place_back: bool,
    /// What the pending tape measures now: from and to.
    tape: Option<(DVec3, DVec3)>,
    /// Selected Bodies, Groups, Sketch Faces, loose Edges and guides.
    selection: Vec<EntityId>,
    /// The Group opened for editing: clicks select inside it. `None` is the top level.
    open_group: Option<EntityId>,
    outliner: Outliner,
    /// Bodies that are not Manifold, shown in a dialog before an export goes ahead.
    export_warning: Option<Vec<cadget_io::ExportProblem>>,
    /// Whether the window with the licenses of the libraries is open.
    show_licenses: bool,
    /// What the pending Move, Rotate or Scale works on.
    op_targets: Vec<EntityId>,
    /// Start of a selection rectangle being dragged.
    drag_start: Option<Pos2>,
    /// Modifier keys of the current frame, for clicks.
    modifiers: Modifiers,
    status: String,
    viewport: Option<Viewport>,
    /// The viewport's last screen rectangle.
    viewport_rect: Rect,
}

impl CadgetApp {
    fn new(cc: &eframe::CreationContext<'_>, file: Option<PathBuf>, mcp: McpOptions) -> Self {
        let viewport = cc.wgpu_render_state.as_ref().map(|rs| Viewport {
            renderer: Renderer::new(&rs.device, &rs.queue),
            texture: None,
            render_state: rs.clone(),
        });
        let session = Arc::new(Mutex::new(Session::default()));
        let mcp = McpState::start(mcp, &session);
        let mut app = CadgetApp {
            session,
            import: None,
            #[cfg(target_os = "linux")]
            wayland_drop: crate::wayland_drop::WaylandDrop::new(cc),
            ask: None,
            dialog: None,
            devshot: crate::devshot::DevShot::from_env(),
            mcp,
            camera: Camera::default(),
            orbit_pivot: None,
            transparent: crate::devshot::transparent(),
            section: None,
            section_mode: SectionMode::Move,
            cut_material: None,
            section_pins: Vec::new(),
            pin_hover: None,
            tool: ToolKind::Rectangle,
            pending: None,
            preview: None,
            preview_cache: None,
            boolean_op: BooleanOp::Subtract,
            measurement: String::new(),
            hover: None,
            hover_cut: None,
            hover_edge: None,
            inference: None,
            circle_centers: Vec::new(),
            axis_lock: None,
            shift_lock: None,
            settings: Settings::load(),
            scale_faces: false,
            move_copy: false,
            ctrl_tap: None,
            tape_guides: true,
            place_back: false,
            tape: None,
            selection: Vec::new(),
            open_group: None,
            outliner: Outliner::default(),
            export_warning: None,
            show_licenses: false,
            op_targets: Vec::new(),
            drag_start: None,
            modifiers: Modifiers::NONE,
            status: "R rectangle · C circle · P push/pull · B boolean · Space select · type values + Enter · Shift+S snap".into(),
            viewport,
            viewport_rect: Rect::NOTHING,
        };
        let theme = crate::devshot::theme_override().unwrap_or(app.settings.theme);
        theme::install(&cc.egui_ctx, theme);
        if let Some(path) = file {
            app.open_path(path);
        }
        if crate::devshot::section() {
            app.start_section();
        }
        app
    }

    // ---------- commands ----------

    /// The shared session. Hold the guard only briefly: the MCP server waits on it.
    fn session(&self) -> MutexGuard<'_, Session> {
        self.session.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Executes `cmd` as one undo step (see [`execute_in`]) and warms the
    /// caches of the meshes it made on another thread.
    fn execute(&mut self, cmd: Command) -> Option<cadget_core::Outcome> {
        self.try_execute(cmd).ok()
    }

    /// [`Self::execute`], with the error.
    fn try_execute(
        &mut self,
        cmd: Command,
    ) -> Result<cadget_core::Outcome, cadget_core::CommandError> {
        let open = self.open_group;
        let result = {
            let mut s = self.session();
            let before = s.doc.scene().clone();
            let result = execute_in(&mut s.doc, &cmd, open);
            cadget_core::cache::warm_in_background(s.doc.scene().bodies_changed_since(&before));
            result
        };
        match &result {
            Ok(_) => self.status = format!("{} ✔", cmd.name()),
            Err(e) => self.status = format!("{}: {e}", cmd.name()),
        }
        result
    }

    fn cancel(&mut self) {
        if let Some(Pending::Section { from, .. }) = self.pending {
            self.section = Some(from);
        }
        self.pending = None;
        self.preview = None;
        self.tape = None;
        self.measurement.clear();
        self.axis_lock = None;
        self.shift_lock = None;
    }

    fn toggle_snap(&mut self) {
        self.settings.auto_snap = !self.settings.auto_snap;
        self.status = match self.settings.save() {
            Ok(()) if self.settings.auto_snap => "auto-snap on".into(),
            Ok(()) => "auto-snap off (Shift+S turns it back on)".into(),
            Err(e) => format!("auto-snap toggled, but the setting was not saved: {e}"),
        };
    }

    fn toggle_transparent(&mut self) {
        self.transparent = !self.transparent;
        self.status = if self.transparent {
            "transparent bodies on (V turns them solid again)".into()
        } else {
            "transparent bodies off".into()
        };
    }

    /// The box around all visible Bodies.
    fn visible_bounds(scene: &Scene) -> Option<(DVec3, DVec3)> {
        let ids: Vec<EntityId> = scene.visible_bodies().map(|b| b.id).collect();
        cadget_core::measure::bounds(scene, &ids)
    }

    /// Puts the section plane across `axis` through the middle of the model,
    /// hiding the side towards the viewer. Returns whether there is a model.
    fn section_across(&mut self, axis: Axis) -> bool {
        let bounds = Self::visible_bounds(self.session().doc.scene());
        let Some((lo, hi)) = bounds else {
            self.status = "no visible body to look into".into();
            return false;
        };
        let to_viewer = self.camera.eye() - self.camera.target;
        // Seen from the side a horizontal plane hides the top.
        let normal = match axis.dir().dot(to_viewer) < -1e-9 * to_viewer.length() {
            true => -axis.dir(),
            false => axis.dir(),
        };
        self.section = Section::new((lo + hi) / 2.0, normal);
        self.section_pins.clear();
        true
    }

    /// The Section tool; turns the section view on if it is off.
    fn start_section(&mut self) {
        self.cancel();
        if self.section.is_some() || self.section_across(Axis::Z) {
            self.set_tool(ToolKind::Section);
        }
    }

    fn close_section(&mut self) {
        self.cancel();
        self.section = None;
        self.section_pins.clear();
        if self.tool == ToolKind::Section {
            self.set_tool(ToolKind::Select);
        }
        self.status = "section view off".into();
    }

    /// `X`: the section view with its tool; with the tool active, off again.
    fn section_key(&mut self) {
        if self.tool == ToolKind::Section && self.section.is_some() {
            self.close_section();
        } else {
            self.start_section();
        }
    }

    fn section_hint(&self) -> String {
        match self.section_mode {
            SectionMode::Move => "Section: click and move the mouse to move the plane, or type a distance + Enter · arrows set it across an axis · Ctrl: tilt · X: off".into(),
            SectionMode::Tilt => "Section: click and move the mouse to tilt the plane, or type degrees + Enter · arrows pick the axis · Ctrl: move · X: off".into(),
            SectionMode::Pins => "Pins: click cut material to set a pin, click a pin to take it away · Cut makes the holes and the pins · Ctrl: move the plane".into(),
        }
    }

    fn set_section_mode(&mut self, mode: SectionMode) {
        self.cancel();
        self.section_mode = mode;
        self.status = self.section_hint();
    }

    /// The pins set for the next cut, on the plane as it is now.
    fn pins(&self) -> Vec<DVec3> {
        let Some(s) = self.section else {
            return Vec::new();
        };
        self.section_pins.iter().map(|p| s.project(*p)).collect()
    }

    /// The selected Bodies and Groups: what a cut works on, if there are any.
    fn cut_targets(&self) -> Vec<EntityId> {
        let session = self.session();
        let scene = session.doc.scene();
        self.selection
            .iter()
            .copied()
            .filter(|id| scene.body(*id).is_some() || scene.group(*id).is_some())
            .collect()
    }

    /// Whether a pin at `at` fits beside `others`, else why not.
    fn check_pin(&self, at: DVec3, others: &[DVec3]) -> Result<(), String> {
        let Some((_, material)) = &self.cut_material else {
            return Err("nothing is cut here".into());
        };
        let targets = self.cut_targets();
        let session = self.session();
        let scene = session.doc.scene();
        let body = material.pin_body(scene, at, &self.settings.pins, others)?;
        if !targets.is_empty() && !scene.bodies_in(&targets).contains(&body) {
            return Err("this body is not selected, so it is not cut".into());
        }
        Ok(())
    }

    /// Brings `cut_material` up to date. Not while the plane moves: it would
    /// snap to itself.
    fn update_cut_material(&mut self) {
        let Some(section) = self
            .section
            .filter(|_| !matches!(self.pending, Some(Pending::Section { .. })))
        else {
            self.cut_material = None;
            return;
        };
        let session = self.session.lock().unwrap_or_else(|e| e.into_inner());
        let revision = session.doc.revision();
        let fresh = self
            .cut_material
            .as_ref()
            .is_some_and(|(r, m)| *r == revision && m.section == section);
        if !fresh {
            let material = CutMaterial::new(section, session.doc.scene().visible_bodies());
            self.cut_material = Some((revision, material));
        }
    }

    /// What a click at `ray` does with the Section tool's Pins.
    fn pin_hover_at(&self, ray: &Ray) -> Option<PinHover> {
        let s = self.section?;
        let under = ray.hit_plane(s.point, s.normal)?;
        let pins = self.pins();
        let r = self.settings.pins.hole_radius();
        if let Some(i) = pins.iter().position(|p| p.distance(under) <= r) {
            return Some(PinHover::Remove(i));
        }
        // On cut material only, not where something lies in front of the plane.
        self.hover_cut?;
        let plane = DrawPlane::new(s.normal);
        let free = s.project(plane.snap(under));
        let snapped = self.inference.map_or(free, |i| {
            if i.kind.is_exact() {
                i.point
            } else {
                plane.snap(i.point)
            }
        });
        let snapped = s.project(snapped);
        // An Edge nearby attracts the cursor to where no pin fits.
        [snapped, free]
            .into_iter()
            .find(|p| self.check_pin(*p, &pins).is_ok())
            .map(PinHover::Add)
            .or_else(|| {
                let why = self.check_pin(free, &pins).err()?;
                Some(PinHover::Bad(free, why))
            })
    }

    /// A click with the Section tool's Pins.
    fn pin_click(&mut self) {
        match self.pin_hover.take() {
            Some(PinHover::Add(p)) => self.section_pins.push(p),
            Some(PinHover::Remove(i)) => {
                self.section_pins.remove(i);
            }
            Some(PinHover::Bad(_, why)) => {
                self.status = format!("no pin here: {why}");
                return;
            }
            None => {
                self.status = "click cut material to set a pin".into();
                return;
            }
        }
        self.status = match self.section_pins.len() {
            0 => "no pins".into(),
            1 => "1 pin · Cut makes the holes and the pin".into(),
            n => format!("{n} pins · Cut makes the holes and the pins"),
        };
    }

    /// Shows the other side of the section plane.
    fn flip_section(&mut self) {
        self.cancel();
        if let Some(s) = &mut self.section {
            s.normal = -s.normal;
        }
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
    fn drop_section(&mut self) {
        self.pending = None;
        self.cancel();
        self.status = self.section_hint();
    }

    /// Cuts the selected Bodies, or all visible ones, along the section
    /// plane. The section view ends, so that both parts can be seen, and the
    /// parts become the selection.
    fn cut_at_section(&mut self) {
        self.cancel();
        let Some(s) = self.section else { return };
        let at: Vec<[f64; 3]> = self.pins().iter().map(|p| p.to_array()).collect();
        let size = self.settings.pins;
        let pins = at.len();
        let cmd = Command::Cut(Cut {
            ids: self.cut_targets(),
            point: s.point.to_array(),
            normal: Some(s.normal.to_array()),
            pins: (pins > 0).then_some(Pins {
                at,
                diameter: Some(size.diameter),
                depth: Some(size.depth),
                clearance: Some(size.clearance),
            }),
        });
        let Some(out) = self.execute(cmd) else {
            return;
        };
        let mut parts: Vec<EntityId> = Vec::new();
        {
            let session = self.session();
            let scene = session.doc.scene();
            // The pins come last and are not part of what was cut.
            let created = &out.created[..out.created.len() - pins];
            for id in out.modified.iter().chain(created) {
                if let Some(id) = scene.child_of_context(*id, self.open_group)
                    && !parts.contains(&id)
                {
                    parts.push(id);
                }
            }
        }
        self.section = None;
        self.section_pins.clear();
        self.section_mode = SectionMode::Move;
        self.set_tool(ToolKind::Select);
        self.selection = parts;
        let what = match out.modified.len() {
            1 => "cut 1 body in two · both parts are selected".into(),
            n => format!("cut {n} bodies in two · the parts are selected"),
        };
        self.status = match pins {
            0 => what,
            1 => format!("{what} · the pin lies beside them"),
            n => format!("{what} · {n} pins lie beside them"),
        };
    }

    /// Arrow keys: lock (or unlock) the pending operation to an axis.
    fn toggle_axis_lock(&mut self, axis: Axis) {
        if self.tool == ToolKind::Section && self.section_mode != SectionMode::Tilt {
            if self.section_mode == SectionMode::Move
                && self.pending.is_none()
                && self.section_across(axis)
            {
                self.status = format!("section across the {} axis", axis_name(axis));
            }
            return;
        }
        // Before the first click of Rotate, or of tilting the section, the
        // lock picks the rotation axis.
        if self.pending.is_none() && !matches!(self.tool, ToolKind::Rotate | ToolKind::Section) {
            return;
        }
        self.axis_lock = (self.axis_lock != Some(axis)).then_some(axis);
        self.status = match self.axis_lock {
            Some(a) => format!(
                "locked to the {} axis (press the arrow again to unlock)",
                axis_name(a)
            ),
            None => "axis lock off".into(),
        };
    }

    /// `O`: uses the origin as the next point.
    fn origin_point(&mut self) {
        let starts = self.pending.is_none()
            && matches!(
                self.tool,
                ToolKind::Line
                    | ToolKind::Rectangle
                    | ToolKind::Circle
                    | ToolKind::Sphere
                    | ToolKind::Tape
                    | ToolKind::Move
                    | ToolKind::Rotate
                    | ToolKind::Scale
            );
        let continues = matches!(
            self.pending,
            Some(
                Pending::Line { .. }
                    | Pending::Tape { .. }
                    | Pending::Rectangle { .. }
                    | Pending::Circle { .. }
                    | Pending::PushPull { .. }
                    | Pending::Move { .. }
                    | Pending::Rotate { .. }
                    | Pending::Scale { .. }
            )
        );
        if !(starts || continues) {
            return;
        }
        let (constraint, _) = self.constraint();
        let point = constraint.project(DVec3::ZERO);
        self.inference = Some(Inference {
            from: (point != DVec3::ZERO).then_some(DVec3::ZERO),
            ..Inference::at(point, InferenceKind::Origin)
        });
        self.update_preview(self.viewport_rect, None);
        self.click(None);
    }

    fn set_tool(&mut self, tool: ToolKind) {
        self.cancel();
        self.tool = tool;
        self.move_copy = false;
        self.status = match tool {
            ToolKind::Select => "Select: click a body (Ctrl adds, Shift toggles), drag a window → or a crossing ←, Ctrl+A all".into(),
            ToolKind::Line => {
                "Line: click the start point, then each next point · a closed loop becomes a face, a line across a face splits it".into()
            }
            ToolKind::Rectangle => {
                "Rectangle: click the first corner on a face or the ground, then type width;depth or click".into()
            }
            ToolKind::Circle => {
                "Circle: click the center on a face or the ground, then type the radius or click".into()
            }
            ToolKind::Sphere => {
                "Sphere: click the center, then type the radius or click · G then drops it onto the ground".into()
            }
            ToolKind::Boolean => format!(
                "Boolean ({}): click the target body, then the tool body · B again switches the operation",
                op_label(self.boolean_op)
            ),
            ToolKind::PushPull => {
                "Push/Pull: click a face, move the mouse, click or type a distance + Enter".into()
            }
            ToolKind::Move => {
                "Move: click a point on a body or sketch face to pick it up · Ctrl toggles copy".into()
            }
            ToolKind::Scale if self.scale_faces => {
                "Scale a face: click it, then move the mouse or type a factor or a size like 8mm · 0 makes a tip · S again: scale whole bodies".into()
            }
            ToolKind::Scale => {
                "Scale: click the point that stays in place, then the point to drag · arrows scale along one axis · Ctrl toggles copy · S again: scale one face".into()
            }
            ToolKind::Rotate => {
                "Rotate: click the center on a body or sketch face (arrows pick the axis, else the face's) · Ctrl toggles copy".into()
            }
            ToolKind::Tape => self.tape_hint(),
            ToolKind::Section => self.section_hint(),
            ToolKind::Drop => {
                "Drop: click a body to put it straight onto the ground, then a face of another body to put it on that face's plane instead · Ctrl: other side".into()
            }
            ToolKind::LayFlat => {
                "Lay flat: click the face of a body (or of the selection) that should lie on the ground, then optionally a face of another body · Ctrl: other side".into()
            }
        };
    }

    fn tape_hint(&self) -> String {
        if self.tape_guides {
            "Tape: click an edge or guide and pull a parallel guide, or click a point and measure to a new guide point · Ctrl: measure only".into()
        } else {
            "Tape (measure only): click two points · Ctrl: make guides".into()
        }
    }

    /// Ends the pending tape at `end`: makes the guide, or reports the distance.
    fn tape_to(&mut self, start: DVec3, along: Option<DVec3>, end: DVec3) {
        let (from, to) = tape_segment(start, along, end);
        let d = to - from;
        if d.length() < 1e-6 {
            return;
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
            self.status = format!("distance {distance}");
            return;
        }
        let cmd = Command::AddGuide(AddGuide {
            point: to.to_array(),
            direction: along.map(|d| d.to_array()),
        });
        if self.execute(cmd).is_some() {
            let what = if along.is_some() {
                "guide line"
            } else {
                "guide point"
            };
            self.status = format!("{what} ✔ at {distance}");
        }
    }

    /// Commits the pending operation with typed values (from the measurement box).
    fn commit_typed(&mut self, typed: &[Typed]) {
        if let Some(Pending::Scale { center, reference }) = self.pending {
            return self.commit_scale(center, reference, typed);
        }
        if let Some(Pending::ScaleFace { face, .. }) = self.pending {
            return self.commit_scale_face(face, typed);
        }
        if matches!(
            self.pending,
            Some(Pending::Rotate { .. } | Pending::Section { tilt: true, .. })
        ) && typed.iter().any(|t| matches!(t, Typed::Length(_)))
        {
            self.status = "type the angle in degrees, without a unit".into();
            return;
        }
        let values: Vec<f64> = typed.iter().map(|t| t.mm()).collect();
        if matches!(self.pending, Some(Pending::Section { .. })) {
            if let [v] = values[..] {
                self.set_section_value(v);
                self.drop_section();
            } else {
                self.status = "type one value: a distance, or degrees when tilting".into();
            }
            return;
        }
        if let Some(Pending::Tape { start, along }) = self.pending {
            if !self.tape_guides {
                self.status = "measure only: click the second point (Ctrl makes guides)".into();
                return;
            }
            // A guide line moves away from its Edge the way the mouse pulls it;
            // a guide point lies along the locked axis or the mouse direction.
            let locked = self.shift_lock.or(self.axis_lock.map(Axis::dir));
            let pulled = self.tape.and_then(|(a, b)| (b - a).try_normalize());
            let dir = match along {
                Some(_) => pulled,
                None => locked.map(DVec3::normalize).or(pulled),
            };
            let end = match (values.as_slice(), along) {
                ([d], _) => match dir {
                    Some(dir) => start + dir * *d,
                    None => {
                        self.status = "move the mouse to set a direction first".into();
                        return;
                    }
                },
                ([x, y, z], None) => start + DVec3::new(*x, *y, *z),
                _ => {
                    self.status = match along {
                        Some(_) => "type the distance of the guide".into(),
                        None => "type a length, or x;y;z for the guide point".into(),
                    };
                    return;
                }
            };
            return self.tape_to(start, along, end);
        }
        if let Some(Pending::Line { start, .. }) = self.pending {
            let end = match values.as_slice() {
                [d] => match self.move_direction() {
                    Some(dir) => start + dir * *d,
                    None => {
                        self.status = "move the mouse to set a direction, or type x;y;z".into();
                        return;
                    }
                },
                [x, y, z] => start + DVec3::new(*x, *y, *z),
                _ => {
                    self.status = "type a length, or x;y;z for the next point".into();
                    return;
                }
            };
            self.measurement.clear();
            return self.line_to(end);
        }
        let cmd = match (self.pending, values.as_slice()) {
            (Some(Pending::Rectangle { first, plane }), [w, d]) => rectangle(first, plane, *w, *d),
            (Some(Pending::Rectangle { first, plane }), [w]) => rectangle(first, plane, *w, *w),
            (
                Some(Pending::Circle {
                    center,
                    plane,
                    sphere,
                }),
                [r],
            ) => circle_or_sphere(center, plane, *r, sphere),
            (Some(Pending::PushPull { face, .. }), [d]) => {
                Command::PushPull(PushPull { face, distance: *d })
            }
            (Some(Pending::Move { .. }), [d]) => {
                let Some(dir) = self.move_direction() else {
                    self.status = "move the mouse to set a direction, or type x;y;z".into();
                    return;
                };
                self.move_command(dir * *d)
            }
            (Some(Pending::Move { .. }), [x, y, z]) => self.move_command(DVec3::new(*x, *y, *z)),
            (Some(Pending::Rotate { center, axis, .. }), [a]) => {
                self.rotate_command(center, axis, *a)
            }
            _ => {
                self.status =
                    "type 'width;depth' for a rectangle, a radius for a circle, one distance for push/pull, a distance or x;y;z for move, or an angle in degrees for rotate".into();
                return;
            }
        };
        self.cancel();
        self.commit(cmd);
    }

    /// Draws the next Edge of the chain to `end`. The chain ends when the
    /// Edge closes a Face or returns to where the chain began.
    fn line_to(&mut self, end: DVec3) {
        let Some(Pending::Line { start, first }) = self.pending else {
            return;
        };
        let cmd = Command::DrawLine(DrawLine {
            points: vec![start.to_array(), end.to_array()],
        });
        self.preview = None;
        let Some(out) = self.execute(cmd) else {
            return;
        };
        let closed_face = {
            let session = self.session();
            let scene = session.doc.scene();
            out.created
                .iter()
                .chain(&out.modified)
                .any(|id| scene.sketch.iter().any(|s| s.id == *id))
        };
        if closed_face || end.distance(first) < 1e-6 {
            self.cancel();
            self.status = "line ✔ · click to start a new line".into();
        } else {
            self.pending = Some(Pending::Line { start: end, first });
            self.axis_lock = None;
            self.status =
                "click the next point, or type a length or x;y;z + Enter · Esc ends the line"
                    .into();
        }
    }

    /// Scale with typed values: plain numbers are factors, lengths with a
    /// unit (`25mm`) the size the targets should get. One value scales along
    /// the locked axis, else uniformly and measured along the world axis
    /// nearest to the dragged direction; three values scale x, y and z.
    fn commit_scale(&mut self, center: DVec3, reference: Option<DVec3>, typed: &[Typed]) {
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
        let targets = self.op_targets.clone();
        let factors = scale_factors(self.session().doc.scene(), &targets, &values, along);
        match factors {
            Ok(factors) => {
                let cmd = self.scale_command(center, factors);
                self.cancel();
                self.commit(cmd);
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// Scale, set to Face, with a typed value: a factor, or with a unit the
    /// size the longest side (of a circle the diameter) should get.
    fn commit_scale_face(&mut self, face: EntityId, typed: &[Typed]) {
        let size = face_middle(self.session().doc.scene(), face).map(|(_, size)| size);
        let factor = match (typed, size) {
            ([Typed::Number(f)], _) => *f,
            ([Typed::Length(mm)], Some(size)) => mm / size,
            _ => {
                self.status = "type one value: a factor, or a size like 8mm".into();
                return;
            }
        };
        self.cancel();
        self.commit(scale_face_command(face, factor));
    }

    /// Executes a tool's Command; copies made by Move, Rotate or Scale become the selection.
    fn commit(&mut self, cmd: Command) {
        let copies = matches!(
            &cmd,
            Command::Move(Move { copy: true, .. })
                | Command::Rotate(Rotate { copy: true, .. })
                | Command::Scale(Scale { copy: true, .. })
        );
        if let Some(out) = self.execute(cmd)
            && copies
        {
            self.selection = out.created;
        }
    }

    fn move_command(&self, offset: DVec3) -> Command {
        Command::Move(Move {
            ids: self.op_targets.clone(),
            offset: offset.to_array(),
            copy: self.move_copy,
        })
    }

    fn rotate_command(&self, center: DVec3, axis: DVec3, angle: f64) -> Command {
        Command::Rotate(Rotate {
            ids: self.op_targets.clone(),
            center: center.to_array(),
            axis: axis.to_array(),
            angle,
            copy: self.move_copy,
        })
    }

    fn scale_command(&self, center: DVec3, factors: DVec3) -> Command {
        Command::Scale(Scale {
            ids: self.op_targets.clone(),
            center: center.to_array(),
            factors: factors.to_array(),
            copy: self.move_copy,
        })
    }

    /// The world axis Scale works along (arrow keys, or Shift on an axis), if any;
    /// otherwise it scales uniformly.
    fn scale_axis(&self) -> Option<Axis> {
        self.axis_lock.or(self.shift_lock.and_then(Axis::of))
    }

    /// The rotation axis Rotate would use at `i`: the arrow-key axis, else the
    /// normal of the Face the point lies on, else up.
    fn rotate_axis(&self, i: &Inference) -> DVec3 {
        self.axis_lock
            .map(Axis::dir)
            .unwrap_or_else(|| self.drawing_start(i).1.normal)
    }

    /// Direction of a typed move distance: the axis lock, else where the
    /// mouse currently moves the target.
    fn move_direction(&self) -> Option<DVec3> {
        let locked = self.shift_lock.or(self.axis_lock.map(Axis::dir));
        let current = match &self.preview {
            Some(Command::Move(m)) => DVec3::from_array(m.offset).try_normalize(),
            Some(Command::DrawLine(l)) => {
                (DVec3::from_array(l.points[1]) - DVec3::from_array(l.points[0])).try_normalize()
            }
            _ => None,
        };
        locked.map(DVec3::normalize).or(current)
    }

    /// What Move, Rotate and Scale work on: the selection, else what is under the cursor.
    fn targets(&self) -> Vec<EntityId> {
        if self.selection.is_empty() {
            self.hovered_entity().into_iter().collect()
        } else {
            self.selection.clone()
        }
    }

    /// `G` and the Drop button: the Drop tool, and a selection goes
    /// straight onto the ground at once.
    fn start_drop(&mut self) {
        self.set_tool(ToolKind::Drop);
        if !self.selection.is_empty() {
            self.place(self.selection.clone(), None, None);
        }
    }

    /// Places `ids` onto the plane of `onto` (else the ground) on the side
    /// `place_back` picks, turning `face` down first if given. Replaces the
    /// placement just made, if nothing changed since (see [`Pending::Placed`]).
    fn place(&mut self, ids: Vec<EntityId>, face: Option<EntityId>, onto: Option<EntityId>) {
        let replace = matches!(self.pending, Some(Pending::Placed { revision: Some(r), .. })
            if r == self.session().doc.revision());
        if replace {
            self.session().doc.undo();
        }
        let cmd = Command::PlaceOnPlane(PlaceOnPlane {
            ids: ids.clone(),
            face,
            onto,
            back: self.place_back,
            ..Default::default()
        });
        self.cancel();
        let revision = match self.try_execute(cmd) {
            Ok(_) => Some(self.session().doc.revision()),
            // Already there: still placed, so a target can be clicked next.
            Err(cadget_core::CommandError::Invalid(m))
                if m == cadget_core::command::ALREADY_PLACED =>
            {
                None
            }
            Err(_) => {
                if replace {
                    // Put back the placement this one was to replace.
                    self.session().doc.redo();
                }
                return;
            }
        };
        self.op_targets = ids;
        self.pending = Some(Pending::Placed {
            face,
            onto,
            revision,
        });
        let side = if self.place_back { " (back side)" } else { "" };
        self.status = match onto {
            Some(_) => format!(
                "on that face's plane{side} · click another face to try it · Ctrl: other side · Esc: done"
            ),
            None => format!(
                "on the ground{side} · click a face of another body to put it there instead · Ctrl: other side · Esc: done"
            ),
        };
    }

    /// Ctrl tap in Drop and Lay flat: the other side of the plane; what was
    /// just placed moves over at once.
    fn toggle_place_side(&mut self) {
        self.place_back = !self.place_back;
        if let Some(Pending::Placed { face, onto, .. }) = self.pending {
            self.place(self.op_targets.clone(), face, onto);
        } else {
            self.status = if self.place_back {
                "back side: against the face's normal (Ctrl again: front)".into()
            } else {
                "front side (Ctrl again: back)".into()
            };
        }
    }

    fn select_all(&mut self) {
        let ids: Vec<EntityId> = {
            let session = self.session();
            let scene = session.doc.scene();
            match self.open_group.and_then(|g| scene.group(g)) {
                Some(g) => g.children.clone(),
                None => scene
                    .sketch
                    .iter()
                    .map(|s| s.id)
                    .chain(scene.edges.iter().map(|e| e.id))
                    .chain(scene.groups.iter().map(|g| g.id))
                    .chain(scene.bodies.iter().map(|b| b.id))
                    .filter(|id| scene.parent(*id).is_none())
                    .collect(),
            }
        };
        self.select(&ids, Modifiers::NONE);
    }

    /// Selects with the rectangle dragged from `a` to `b`: left to right
    /// selects what is entirely inside (window), right to left what it touches.
    fn select_rect(&mut self, rect: Rect, a: Pos2, b: Pos2) {
        let mode = if b.x >= a.x {
            RectMode::Window
        } else {
            RectMode::Crossing
        };
        let (a, b) = (
            DVec2::new(a.x as f64, a.y as f64),
            DVec2::new(b.x as f64, b.y as f64),
        );
        let to_screen = self.projector(rect);
        let ids = {
            let session = self.session();
            let scene = session.doc.scene();
            let mut ids: Vec<EntityId> = Vec::new();
            let section = self.section.as_ref();
            for id in select_in_rect(scene, &to_screen, a.min(b), a.max(b), mode, section) {
                let id = if scene.body(id).is_some() {
                    scene.child_of_context(id, self.open_group)
                } else {
                    self.open_group.is_none().then_some(id)
                };
                if let Some(id) = id.filter(|id| !ids.contains(id)) {
                    ids.push(id);
                }
            }
            ids
        };
        let m = self.modifiers;
        self.select(&ids, m);
    }

    /// The Body or Sketch Face under the cursor.
    /// What a click selects there: a Body or Group within the open Group
    /// (its child that holds the Body); outside any Group also Sketch Faces,
    /// loose Edges and guides.
    fn hovered_entity(&self) -> Option<EntityId> {
        let raw = self
            .hover_edge
            .or(self.hover.map(|h| h.body.unwrap_or(h.face)))
            .or(self.hover_cut)?;
        let session = self.session();
        let scene = session.doc.scene();
        if scene.body(raw).is_some() {
            scene.child_of_context(raw, self.open_group)
        } else {
            self.open_group.is_none().then_some(raw)
        }
    }

    /// The Body under the cursor, by a Face or its cut material.
    fn hovered_body(&self) -> Option<EntityId> {
        self.hover.and_then(|h| h.body).or(self.hover_cut)
    }

    /// `ids` plus the Bodies inside the Groups among them.
    fn with_members(&self, mut ids: Vec<EntityId>) -> Vec<EntityId> {
        let members = self.session().doc.scene().bodies_in(&ids);
        for m in members {
            if !ids.contains(&m) {
                ids.push(m);
            }
        }
        ids
    }

    /// Opens `group` for editing (`None` closes every Group).
    fn open(&mut self, group: Option<EntityId>) {
        self.cancel();
        self.open_group = group;
        self.selection.clear();
        self.status = match group {
            Some(g) => {
                let name = self
                    .session()
                    .doc
                    .scene()
                    .group(g)
                    .map(|g| g.name.clone())
                    .unwrap_or_default();
                format!("editing group {name} · Esc or a click outside leaves it")
            }
            None => "top level".into(),
        };
    }

    /// Esc inside a Group: close it and select it.
    fn leave_group(&mut self) {
        let Some(g) = self.open_group else { return };
        let parent = self.session().doc.scene().parent(g);
        self.open(parent);
        self.selection = vec![g];
    }

    /// Ctrl+G: puts the selected Bodies and Groups into a new Group.
    fn group_selection(&mut self) {
        let ids: Vec<EntityId> = {
            let session = self.session();
            let scene = session.doc.scene();
            self.selection
                .iter()
                .copied()
                .filter(|id| scene.body(*id).is_some() || scene.group(*id).is_some())
                .collect()
        };
        if ids.is_empty() {
            self.status = "select bodies or groups to group".into();
            return;
        }
        if let Some(out) = self.execute(Command::Group(MakeGroup { ids, name: None })) {
            self.selection = out.created;
        }
    }

    /// Ctrl+Shift+G: dissolves the selected Groups; their children become the selection.
    fn ungroup_selection(&mut self) {
        let groups: Vec<EntityId> = {
            let session = self.session();
            let scene = session.doc.scene();
            self.selection
                .iter()
                .copied()
                .filter(|id| scene.group(*id).is_some())
                .collect()
        };
        if groups.is_empty() {
            self.status = "select a group to ungroup".into();
            return;
        }
        let result = self.session().doc.transaction(|d| {
            let mut children = Vec::new();
            for &id in &groups {
                children.extend(d.execute(&Command::Ungroup(Ungroup { id }))?.modified);
            }
            Ok(children)
        });
        match result {
            Ok(children) => {
                self.selection = children;
                self.status = format!("ungrouped {} ✔", groups.len());
            }
            Err(e) => self.status = format!("ungroup: {e}"),
        }
    }

    /// Carries out what the user did in the outliner.
    fn outliner_action(&mut self, action: outliner::Action) {
        use outliner::Action as A;
        match action {
            A::Select(id, m) => {
                let context = self.session().doc.scene().parent(id);
                if context != self.open_group {
                    self.open(context);
                    self.select(&[id], egui::Modifiers::NONE);
                } else {
                    self.select(&[id], m);
                }
            }
            A::Open(id) => self.open(Some(id)),
            A::Ungroup(id) => {
                self.selection = vec![id];
                self.ungroup_selection();
            }
            A::SetVisible(id, visible) => {
                self.execute(Command::SetVisible(SetVisible {
                    ids: vec![id],
                    visible,
                }));
            }
            A::Rename(id, name) => {
                self.execute(Command::Rename(Rename { id, name }));
            }
            A::Repair(id) => {
                if self.execute(Command::Repair(Repair { id })).is_some() {
                    let issue = self
                        .session()
                        .doc
                        .scene()
                        .body(id)
                        .and_then(|b| b.mesh.manifold_report().describe());
                    self.status = match issue {
                        Some(i) => format!("repaired what could be repaired · still: {i}"),
                        None => "repaired ✔ manifold".into(),
                    };
                }
            }
            A::Convert(id, to) => {
                self.execute(Command::ConvertBody(ConvertBody { id, to }));
            }
            A::Drop { dragged, into } => {
                // Dragging one of several selected entries moves them all.
                let ids = if self.selection.contains(&dragged) {
                    let session = self.session();
                    let scene = session.doc.scene();
                    self.selection
                        .iter()
                        .copied()
                        .filter(|id| scene.body(*id).is_some() || scene.group(*id).is_some())
                        .collect()
                } else {
                    vec![dragged]
                };
                self.execute(Command::SetGroup(SetGroup { ids, group: into }));
            }
        }
    }

    /// Changes the selection with `ids` as a click or drag does: Ctrl adds,
    /// Shift toggles, Ctrl+Shift removes, no modifier replaces.
    fn select(&mut self, ids: &[EntityId], m: Modifiers) {
        match (m.command, m.shift) {
            (false, false) => self.selection = ids.to_vec(),
            (true, false) => {
                for id in ids {
                    if !self.selection.contains(id) {
                        self.selection.push(*id);
                    }
                }
            }
            (false, true) => {
                for id in ids {
                    match self.selection.iter().position(|s| s == id) {
                        Some(i) => {
                            self.selection.remove(i);
                        }
                        None => self.selection.push(*id),
                    }
                }
            }
            (true, true) => self.selection.retain(|s| !ids.contains(s)),
        }
        self.status = match self.selection.len() {
            0 => "nothing selected".into(),
            1 => "1 selected · Delete removes it · M/Q/S move, rotate or scale it".into(),
            n => format!("{n} selected · Delete removes them · M/Q/S move, rotate or scale them"),
        };
    }

    // ---------- files ----------

    fn open_path(&mut self, path: PathBuf) {
        match std::fs::File::open(&path)
            .map_err(|e| e.to_string())
            .and_then(|f| cadget_io::load_project(f).map_err(|e| e.to_string()))
        {
            Ok(scene) => {
                *self.session() = Session::opened(scene, Some(path.clone()));
                self.close_section();
                self.status = format!("opened {}", path.display());
                self.selection.clear();
                self.frame_all();
            }
            Err(e) => self.status = format!("open failed: {e}"),
        }
    }

    /// Asks for a file; the answer arrives in [`Self::poll_dialog`].
    fn ask_for_file(&mut self, purpose: Purpose) {
        if self.dialog.is_some() || self.ask.is_some() {
            self.status = "a file dialog is already open".into();
        } else {
            self.ask = Some(purpose);
        }
    }

    /// Shows a requested file dialog and acts on the file chosen in it.
    fn poll_dialog(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        if let Some(purpose) = self.ask.take() {
            self.dialog = Some(FileDialog::show(purpose, frame));
        }
        let Some(dialog) = self.dialog.take() else {
            return;
        };
        match dialog.poll(ctx) {
            Err(open) => self.dialog = Some(open),
            Ok((Purpose::Import, paths)) => self.import_paths(paths),
            Ok((purpose, mut paths)) => match (purpose, paths.pop()) {
                (Purpose::Open, Some(path)) => self.open_path(path),
                (Purpose::Save, Some(path)) => self.save_to(path),
                (Purpose::Export(mesh), Some(path)) => self.write_stl(&mesh, &path),
                _ => {}
            },
        }
    }

    fn open_dialog(&mut self) {
        self.ask_for_file(Purpose::Open);
    }

    fn save(&mut self, save_as: bool) {
        let current = self.session().path.clone();
        match current {
            Some(path) if !save_as => self.save_to(path),
            _ => self.ask_for_file(Purpose::Save),
        }
    }

    fn save_to(&mut self, path: PathBuf) {
        let result = self.session().save(Some(path));
        self.status = match result {
            Ok(path) => format!("saved {}", path.display()),
            Err(e) => format!("save failed: {e}"),
        };
    }

    /// Ctrl+E: warns first if a visible Body is not Manifold.
    fn export_stl(&mut self) {
        let problems = cadget_io::export_problems(self.session().doc.scene());
        if problems.is_empty() {
            self.ask_for_stl();
        } else {
            self.export_warning = Some(problems);
        }
    }

    /// The export warning: which Bodies may not print, and the choice to go on.
    fn export_warning_ui(&mut self, ctx: &egui::Context) {
        let Some(problems) = &self.export_warning else {
            return;
        };
        let (mut go, mut cancel) = (false, false);
        egui::Window::new("Not manifold")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label("These bodies are not closed solids and may not print:");
                ui.add_space(4.0);
                for p in problems {
                    ui.label(format!("⚠ {}: {}", p.body, p.issue));
                }
                ui.add_space(4.0);
                ui.label("Repair them from the outliner (right click), or export anyway.");
                ui.horizontal(|ui| {
                    go = ui.button("Export anyway").clicked();
                    cancel = ui.button("Cancel").clicked();
                });
            });
        if go || cancel {
            self.export_warning = None;
        }
        if go {
            self.ask_for_stl();
        }
    }

    /// Ctrl+I: asks for STL files to import as new Bodies.
    fn import_stl(&mut self) {
        if !self.still_importing() {
            self.ask_for_file(Purpose::Import);
        }
    }

    /// Whether an import is running; says so if it is.
    fn still_importing(&mut self) -> bool {
        if let Some(job) = &self.import {
            self.status = format!("still importing {}…", job.what);
        }
        self.import.is_some()
    }

    /// Imports STL files on another thread; the window stays usable
    /// meanwhile ([`Self::poll_import`] picks up the result).
    fn import_paths(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() || self.still_importing() {
            return;
        }
        let job = ImportJob::start(paths, self.session.clone(), self.open_group);
        self.status = format!("importing {}…", job.what);
        self.import = Some(job);
    }

    /// Finishes an import once its thread is done: selects and frames the
    /// new Bodies and reports what became of the files.
    fn poll_import(&mut self, ctx: &egui::Context) {
        let Some(done) = self.import.as_ref().and_then(|job| job.poll(ctx)) else {
            return;
        };
        self.import = None;
        let status = done.describe(self.session().doc.scene());
        self.status = status;
        if !done.created.is_empty() {
            self.selection = done.created;
            self.frame_all();
        }
    }

    /// Imports the STL files dragged into the window. While some hover over
    /// it, says what letting go will do.
    fn poll_drop(&mut self, ctx: &egui::Context) {
        #[allow(unused_mut)]
        let (mut hovering, mut paths) = ctx.input(|i| {
            let dropped = i.raw.dropped_files.iter();
            let paths: Vec<PathBuf> = dropped.map(|f| f.path().to_path_buf()).collect();
            (!i.raw.hovered_files.is_empty(), paths)
        });
        #[cfg(target_os = "linux")]
        if let Some(drop) = &mut self.wayland_drop {
            paths.extend(drop.take());
            hovering |= drop.hovering();
        }
        if hovering {
            self.drop_hint(ctx);
        }
        if paths.is_empty() {
            return;
        }
        paths.retain(|p| is_stl(p));
        if paths.is_empty() {
            self.status = "only STL files can be dropped here".into();
        }
        self.import_paths(paths);
    }

    fn ask_for_stl(&mut self) {
        let mesh = cadget_io::scene_to_mesh(self.session().doc.scene(), true);
        match mesh {
            Ok(mesh) => self.ask_for_file(Purpose::Export(mesh)),
            Err(e) => self.status = format!("export failed: {e}"),
        }
    }

    fn write_stl(&mut self, mesh: &cadget_io::TriangleMesh, path: &std::path::Path) {
        let result = std::fs::File::create(path)
            .map_err(|e| e.to_string())
            .and_then(|f| {
                cadget_io::write_stl_binary(mesh, std::io::BufWriter::new(f))
                    .map_err(|e| e.to_string())
            });
        self.status = match result {
            Ok(()) => format!(
                "exported {} triangles to {}",
                mesh.triangles.len(),
                path.display()
            ),
            Err(e) => format!("export failed: {e}"),
        };
    }

    // ---------- view ----------

    fn frame_all(&mut self) {
        let (mut lo, mut hi) = (DVec3::INFINITY, DVec3::NEG_INFINITY);
        {
            let session = self.session();
            let scene = session.doc.scene();
            let pts = scene
                .bodies
                .iter()
                .flat_map(|b| b.mesh.vertices.iter().copied())
                .chain(scene.sketch.iter().flat_map(|s| s.outline.iter().copied()))
                .chain(scene.edges.iter().flat_map(|e| [e.a, e.b]));
            for p in pts {
                lo = lo.min(p);
                hi = hi.max(p);
            }
        }
        if lo.x.is_finite() {
            self.camera.frame(lo, hi);
        } else {
            self.camera = Camera {
                ortho: self.camera.ortho,
                ..Camera::default()
            };
        }
    }

    // ---------- input ----------

    fn handle_keys(&mut self, ctx: &egui::Context) {
        let mut actions: Vec<Action> = Vec::new();
        ctx.input_mut(|i| {
            let cmd = Modifiers::COMMAND;
            if i.consume_key(cmd | Modifiers::SHIFT, Key::Z) || i.consume_key(cmd, Key::Y) {
                actions.push(Box::new(|s| {
                    let redone = s.session().doc.redo();
                    s.status = if redone {
                        "redo".into()
                    } else {
                        "nothing to redo".into()
                    }
                }));
            }
            if i.consume_key(cmd, Key::Z) {
                actions.push(Box::new(|s| {
                    s.cancel();
                    let undone = s.session().doc.undo();
                    s.status = if undone {
                        "undo".into()
                    } else {
                        "nothing to undo".into()
                    };
                }));
            }
            if i.consume_key(cmd | Modifiers::SHIFT, Key::S) {
                actions.push(Box::new(|s| s.save(true)));
            }
            if i.consume_key(cmd, Key::S) {
                actions.push(Box::new(|s| s.save(false)));
            }
            if i.consume_key(cmd, Key::O) {
                actions.push(Box::new(|s| s.open_dialog()));
            }
            if i.consume_key(cmd, Key::E) {
                actions.push(Box::new(|s| s.export_stl()));
            }
            if i.consume_key(cmd, Key::I) {
                actions.push(Box::new(|s| s.import_stl()));
            }
            if i.consume_key(cmd, Key::A) {
                actions.push(Box::new(|s| s.select_all()));
            }
            if i.consume_key(cmd | Modifiers::SHIFT, Key::G) {
                actions.push(Box::new(|s| s.ungroup_selection()));
            }
            if i.consume_key(cmd, Key::G) {
                actions.push(Box::new(|s| s.group_selection()));
            }
            if i.modifiers.command || i.modifiers.alt {
                return;
            }
            if i.consume_key(Modifiers::SHIFT, Key::S) {
                actions.push(Box::new(|s| s.toggle_snap()));
            }
            for (key, axis) in [
                (Key::ArrowRight, Axis::X),
                (Key::ArrowLeft, Axis::Y),
                (Key::ArrowUp, Axis::Z),
            ] {
                if i.consume_key(Modifiers::NONE, key) {
                    actions.push(Box::new(move |s| s.toggle_axis_lock(axis)));
                }
            }
            if i.consume_key(Modifiers::NONE, Key::V) {
                actions.push(Box::new(|s| s.toggle_transparent()));
            }
            if i.consume_key(Modifiers::NONE, Key::X) {
                actions.push(Box::new(|s| s.section_key()));
            }
            if i.consume_key(Modifiers::NONE, Key::O) {
                actions.push(Box::new(|s| s.origin_point()));
            }
            // After Drop or Lay flat nothing waits for typed values.
            let in_progress = self
                .pending
                .is_some_and(|p| !matches!(p, Pending::Placed { .. }));
            // Once a value is being typed, letters belong to its unit
            // (`25mm`, `2in`) and no longer switch tools.
            let typing = in_progress && !self.measurement.is_empty();
            for ev in &i.events {
                if let egui::Event::Text(t) = ev
                    && in_progress
                    && t.chars().all(|c| {
                        c.is_ascii_digit()
                            || ".,;-".contains(c)
                            || (typing && "mMcCiInN\" ".contains(c))
                    })
                {
                    let t = t.clone();
                    actions.push(Box::new(move |s| s.measurement.push_str(&t)));
                }
            }
            if in_progress {
                if i.consume_key(Modifiers::NONE, Key::Backspace) {
                    actions.push(Box::new(|s| {
                        s.measurement.pop();
                    }));
                }
                if i.consume_key(Modifiers::NONE, Key::Enter) {
                    actions.push(Box::new(|s| match parse_typed(&s.measurement) {
                        Some(v) => s.commit_typed(&v),
                        None => s.status = format!("cannot read '{}'", s.measurement),
                    }));
                }
            } else {
                let views = [
                    (Key::Num1, StandardView::Front),
                    (Key::Num2, StandardView::Back),
                    (Key::Num3, StandardView::Left),
                    (Key::Num4, StandardView::Right),
                    (Key::Num5, StandardView::Top),
                    (Key::Num6, StandardView::Bottom),
                    (Key::Num7, StandardView::Iso),
                ];
                for (key, view) in views {
                    if i.consume_key(Modifiers::NONE, key) {
                        actions.push(Box::new(move |s| s.camera.set_view(view)));
                    }
                }
                if i.consume_key(Modifiers::NONE, Key::Num0) {
                    actions.push(Box::new(|s| s.camera.ortho = !s.camera.ortho));
                }
                if i.consume_key(Modifiers::NONE, Key::F) {
                    actions.push(Box::new(|s| s.frame_all()));
                }
                if i.consume_key(Modifiers::NONE, Key::G) {
                    actions.push(Box::new(|s| s.start_drop()));
                }
            }
            for (key, tool) in [
                (Key::R, ToolKind::Rectangle),
                (Key::C, ToolKind::Circle),
                (Key::K, ToolKind::Sphere),
                (Key::P, ToolKind::PushPull),
                (Key::B, ToolKind::Boolean),
                (Key::L, ToolKind::Line),
                (Key::M, ToolKind::Move),
                (Key::Q, ToolKind::Rotate),
                (Key::S, ToolKind::Scale),
                (Key::T, ToolKind::Tape),
                (Key::D, ToolKind::LayFlat),
                (Key::Space, ToolKind::Select),
            ] {
                if !typing && i.consume_key(Modifiers::NONE, key) {
                    actions.push(Box::new(move |s| {
                        if tool == s.tool {
                            match tool {
                                ToolKind::Boolean => s.boolean_op = next_op(s.boolean_op),
                                ToolKind::Scale => s.scale_faces = !s.scale_faces,
                                _ => {}
                            }
                        }
                        s.set_tool(tool)
                    }));
                }
            }
            if !in_progress
                && (i.consume_key(Modifiers::NONE, Key::Delete)
                    || i.consume_key(Modifiers::NONE, Key::Backspace))
            {
                actions.push(Box::new(|s| s.delete_selected()));
            }
            if i.consume_key(Modifiers::NONE, Key::Escape) {
                actions.push(Box::new(|s| {
                    if s.pending.is_some() {
                        s.cancel();
                    } else if !s.selection.is_empty() {
                        s.select(&[], Modifiers::NONE);
                    } else if s.open_group.is_some() {
                        s.leave_group();
                    } else {
                        s.set_tool(ToolKind::Select);
                    }
                }));
            }
        });
        for a in actions {
            a(self);
        }
    }

    /// Ray through a screen position inside `rect`.
    fn ray_at(&self, rect: Rect, pos: Pos2) -> Ray {
        let ndc = DVec2::new(
            ((pos.x - rect.min.x) / rect.width() * 2.0 - 1.0) as f64,
            (1.0 - (pos.y - rect.min.y) / rect.height() * 2.0) as f64,
        );
        self.camera.ray(ndc, aspect(rect))
    }

    fn to_screen(&self, rect: Rect, p: DVec3) -> Pos2 {
        let ndc = self.camera.project(p, aspect(rect));
        Pos2::new(
            rect.min.x + ((ndc.x + 1.0) / 2.0) as f32 * rect.width(),
            rect.min.y + ((1.0 - ndc.y) / 2.0) as f32 * rect.height(),
        )
    }

    /// What the cursor at `p` shows: a point on a Body, else on the ground.
    fn point_under(&self, rect: Rect, p: Pos2) -> Option<DVec3> {
        let ray = self.ray_at(rect, p);
        let (hit, cut) = self.pick(&ray);
        hit.map(|h| h.point)
            .or(cut.map(|(_, p)| p))
            .or_else(|| ray.hit_z_plane(0.0))
    }

    /// The Face `ray` hits among what the section view shows, or the cut
    /// material (whose, and where).
    fn pick(&self, ray: &Ray) -> (Option<Hit>, Option<(EntityId, DVec3)>) {
        let session = self.session();
        let scene = session.doc.scene();
        let section = self.section.as_ref();
        let hit = scene.pick_visible(ray, &[], section);
        let cut = match (hit, section) {
            (None, Some(s)) => scene.section_hit(ray, &[], s),
            _ => None,
        };
        (hit, cut)
    }

    /// Size of one screen pixel in mm at `p`.
    fn mm_per_px(&self, rect: Rect, p: DVec3) -> f64 {
        let a = self.to_screen(rect, p);
        let (u, _) = (self.camera.eye() - self.camera.target)
            .normalize()
            .any_orthonormal_pair();
        let b = self.to_screen(rect, p + u);
        1.0 / (a.distance(b) as f64).max(1e-9)
    }

    fn viewport_ui(&mut self, ui: &mut egui::Ui) {
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        let pointer = response.hover_pos();

        // Navigation
        let (shift, scroll) = ui.input(|i| (i.modifiers.shift, i.smooth_scroll_delta.y));
        if response.drag_started_by(PointerButton::Middle) {
            self.orbit_pivot = response
                .interact_pointer_pos()
                .and_then(|p| self.point_under(rect, p));
        }
        if response.dragged_by(PointerButton::Middle) {
            let d = DVec2::new(
                response.drag_delta().x as f64,
                response.drag_delta().y as f64,
            );
            match (shift, self.orbit_pivot) {
                (true, _) => self.camera.pan(d, rect.height() as f64),
                (false, Some(pivot)) => self.camera.orbit_about(pivot, d),
                (false, None) => self.camera.orbit(d),
            }
        }
        if let (Some(p), true) = (pointer, scroll != 0.0) {
            let anchor = self.point_under(rect, p);
            self.camera.zoom_to((-scroll as f64 * 0.002).exp(), anchor);
        }

        // Hover, inference and tool preview
        self.viewport_rect = rect;
        {
            let session = self.session.lock().unwrap_or_else(|e| e.into_inner());
            let scene = session.doc.scene();
            self.selection.retain(|id| scene.contains(*id));
            if self.open_group.is_some_and(|g| scene.group(g).is_none()) {
                self.open_group = None;
            }
        }
        let (alt, ctrl, other_key) = ui.input(|i| {
            // keys_down, unlike events, is not emptied by handle_keys.
            (
                i.modifiers.alt,
                i.modifiers.command,
                i.keys_down.iter().any(|k| !is_modifier(*k)),
            )
        });
        // A Ctrl tap (released without another key, so not Ctrl+Z) toggles copy.
        let tapped = match (ctrl, self.ctrl_tap) {
            (true, Some(alone)) => {
                self.ctrl_tap = Some(alone && !other_key);
                false
            }
            (true, None) => {
                self.ctrl_tap = Some(!other_key);
                false
            }
            (false, tap) => {
                self.ctrl_tap = None;
                tap == Some(true)
            }
        };
        if tapped && matches!(self.tool, ToolKind::Drop | ToolKind::LayFlat) {
            self.toggle_place_side();
        } else if tapped && self.tool == ToolKind::Section {
            self.set_section_mode(match self.section_mode {
                SectionMode::Move => SectionMode::Tilt,
                SectionMode::Tilt | SectionMode::Pins => SectionMode::Move,
            });
        } else if tapped && self.tool == ToolKind::Tape {
            self.tape_guides = !self.tape_guides;
            if let Some(Pending::Tape {
                start,
                along: Some(_),
            }) = self.pending
            {
                self.pending = Some(Pending::Tape { start, along: None });
            }
            self.status = self.tape_hint();
        } else if tapped
            && !(self.tool == ToolKind::Scale && self.scale_faces)
            && matches!(
                self.tool,
                ToolKind::Move | ToolKind::Rotate | ToolKind::Scale
            )
        {
            self.move_copy = !self.move_copy;
            self.status = if self.move_copy {
                "copy (Ctrl again changes the original)".into()
            } else {
                "original (Ctrl again makes a copy)".into()
            };
        }
        if shift && self.pending.is_some() {
            if self.shift_lock.is_none() {
                self.shift_lock = self.inference.and_then(|i| i.direction);
            }
        } else {
            self.shift_lock = None;
        }
        let (hover, cut) = pointer.map_or((None, None), |p| self.pick(&self.ray_at(rect, p)));
        self.hover = hover;
        self.hover_cut = cut.map(|(body, _)| body);
        let project = self.projector(rect);
        self.hover_edge = pointer.and_then(|p| {
            let cursor = DVec2::new(p.x as f64, p.y as f64);
            let ray = self.ray_at(rect, p);
            let session = self.session();
            let scene = session.doc.scene();
            let section = self.section.as_ref();
            edge_near(scene, &project, cursor, SNAP_RADIUS / 2.0, section)
                .or_else(|| guide_near(scene, &ray, &project, cursor, SNAP_RADIUS / 2.0))
        });
        let snap = self.settings.auto_snap && !alt;
        self.update_cut_material();
        // The section plane only snaps while it moves.
        let snaps = self.tool != ToolKind::Section
            || self.section_mode == SectionMode::Pins
            || matches!(self.pending, Some(Pending::Section { tilt: false, .. }));
        (self.inference, self.circle_centers) = match pointer {
            Some(p) if snaps => self.infer_at(rect, p, snap),
            _ => (None, Vec::new()),
        };
        self.pin_hover = pointer
            .filter(|_| self.tool == ToolKind::Section && self.section_mode == SectionMode::Pins)
            .and_then(|p| self.pin_hover_at(&self.ray_at(rect, p)));
        self.update_preview(rect, pointer);

        // Clicks and selection rectangles
        self.modifiers = ui.input(|i| i.modifiers);
        if response.clicked_by(PointerButton::Primary) && pointer.is_some() {
            self.click(pointer);
        }
        if response.double_clicked_by(PointerButton::Primary)
            && self.tool == ToolKind::Select
            && let Some(id) = self.hovered_entity()
            && self.session().doc.scene().group(id).is_some()
        {
            self.open(Some(id));
        }
        if self.tool == ToolKind::Select {
            if response.drag_started_by(PointerButton::Primary) {
                self.drag_start = ui.input(|i| i.pointer.press_origin());
            }
            if response.drag_stopped_by(PointerButton::Primary)
                && let (Some(a), Some(b)) = (self.drag_start.take(), pointer)
            {
                self.select_rect(rect, a, b);
            }
        } else {
            self.drag_start = None;
        }

        self.paint(ui, rect);
    }

    /// The constraint and start point the pending operation puts on the cursor.
    fn constraint(&self) -> (Constraint, Option<DVec3>) {
        let lock = self.shift_lock.or(self.axis_lock.map(Axis::dir));
        match self.pending {
            // Axes through the first corner would only give flat rectangles.
            Some(Pending::Rectangle { first, plane }) => (
                Constraint::Plane {
                    point: first,
                    normal: plane.normal,
                },
                None,
            ),
            Some(Pending::Circle { center, plane, .. }) => {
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
            Some(Pending::PushPull { anchor, normal, .. }) => (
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
            Some(Pending::Boolean { .. } | Pending::Placed { .. } | Pending::Section { .. })
            | None => (Constraint::None, None),
        }
    }

    /// World point to screen position inside `rect`; `None` behind the camera.
    fn projector(&self, rect: Rect) -> impl Fn(DVec3) -> Option<DVec2> + use<> {
        let m = self.camera.view_proj(aspect(rect));
        move |p| {
            let c = m * p.extend(1.0);
            (c.w > 1e-12).then(|| {
                DVec2::new(
                    rect.min.x as f64 + (c.x / c.w + 1.0) / 2.0 * rect.width() as f64,
                    rect.min.y as f64 + (1.0 - c.y / c.w) / 2.0 * rect.height() as f64,
                )
            })
        }
    }

    /// The inference at `pos` and the centers of the circles under it.
    fn infer_at(&self, rect: Rect, pos: Pos2, snap: bool) -> (Option<Inference>, Vec<DVec3>) {
        let (constraint, start) = self.constraint();
        let to_screen = self.projector(rect);
        // What is being moved is not there to snap to, unless a copy leaves it in place.
        let exclude: Vec<EntityId> = match self.pending {
            Some(Pending::Move { .. }) if !self.move_copy => {
                self.with_members(self.op_targets.clone())
            }
            // The hidden Edges at the back of the Body lie behind the Face on
            // screen; snapping to them would hold the Face at its old size.
            Some(Pending::ScaleFace { face, .. }) => {
                let session = self.session();
                let body = session.doc.scene().body_of_face(face).map(|b| b.id);
                vec![body.unwrap_or(face)]
            }
            _ => Vec::new(),
        };
        let q = Query {
            ray: self.ray_at(rect, pos),
            cursor: DVec2::new(pos.x as f64, pos.y as f64),
            to_screen: &to_screen,
            radius_px: SNAP_RADIUS,
            start,
            constraint,
            snap,
            exclude: &exclude,
            section: self.section.as_ref(),
            cut: self.cut_material.as_ref().map(|(_, m)| m),
        };
        let session = self.session();
        let scene = session.doc.scene();
        (infer(scene, &q), hovered_circle_centers(scene, &q))
    }

    /// How far the mouse, pressed at `start`, has pulled `anchor` along
    /// `normal`: to an exact inference, else rounded to the zoom.
    fn pulled_distance(
        &mut self,
        rect: Rect,
        pointer: Option<Pos2>,
        (anchor, normal, start): (DVec3, DVec3, Pos2),
    ) -> Option<f64> {
        match (self.inference, pointer) {
            (Some(i), _) if i.kind.is_exact() => Some((i.point - anchor).dot(normal)),
            // Free movement follows the mouse along the normal on screen,
            // which stays stable when the normal points at the viewer.
            (_, Some(p)) => {
                let (a, b) = (
                    self.to_screen(rect, anchor),
                    self.to_screen(rect, anchor + normal),
                );
                let dir = b - a; // screen pixels per mm along the normal
                let delta = p - start;
                let distance = if dir.length() > 0.05 {
                    delta.dot(dir) / dir.length_sq()
                } else {
                    -delta.y * self.mm_per_px(rect, anchor) as f32
                } as f64;
                let d = round_to_zoom(distance, self.mm_per_px(rect, anchor));
                if let Some(i) = &mut self.inference {
                    i.point = anchor + normal * d;
                }
                Some(d)
            }
            _ => None,
        }
    }

    /// The Command the pending operation would execute at the current inference.
    /// Values from geometry snaps stay exact; free values are rounded to the zoom.
    fn update_preview(&mut self, rect: Rect, pointer: Option<Pos2>) {
        self.preview = None;
        let inf = self.inference;
        let round = |s: &Self, v: f64, at: DVec3, exact: bool| {
            if exact {
                v
            } else {
                round_to_zoom(v, s.mm_per_px(rect, at))
            }
        };
        match self.pending {
            Some(Pending::Rectangle { first, plane }) => {
                if let Some(i) = inf {
                    let d = i.point - first;
                    let exact = i.kind.is_exact();
                    let w = round(self, d.dot(plane.u), i.point, exact);
                    let h = round(self, d.dot(plane.v), i.point, exact);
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
                    let r = round(self, r, i.point, i.kind.is_exact());
                    self.preview = Some(circle_or_sphere(center, plane, r, sphere));
                }
            }
            Some(Pending::Boolean { target }) => {
                if let Some(tool) = self.hovered_body()
                    && tool != target
                {
                    self.preview = Some(Command::Boolean(Boolean {
                        op: self.boolean_op,
                        target,
                        tool,
                        keep_tool: false,
                    }));
                }
            }
            Some(Pending::PushPull {
                face,
                anchor,
                normal,
                start,
            }) => {
                if let Some(distance) = self.pulled_distance(rect, pointer, (anchor, normal, start))
                {
                    self.preview = Some(Command::PushPull(PushPull { face, distance }));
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
                    pointer.map(|p| round_angle(((p.x - start.x) - (p.y - start.y)) as f64 * 0.4))
                } else {
                    self.pulled_distance(rect, pointer, (anchor, from.normal, start))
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
                            dir * round(self, offset.dot(dir), i.point, false)
                        }
                        (false, _) => offset.map(|c| round(self, c, i.point, false)),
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
                    let len = round(self, len, i.point, i.kind.is_exact());
                    let to = from + d / d.length() * len;
                    self.tape = Some((from, to));
                    if self.tape_guides {
                        self.preview = Some(Command::AddGuide(AddGuide {
                            point: to.to_array(),
                            direction: along.map(|d| d.to_array()),
                        }));
                    }
                }
            }
            Some(Pending::Move { base }) => {
                if let Some(i) = inf {
                    let offset = i.point - base;
                    let offset = match (i.kind.is_exact(), self.constraint().0) {
                        (true, _) => offset,
                        // Along a locked line, round the distance so the point stays on it.
                        (false, Constraint::Line { dir, .. }) => {
                            let dir = dir.normalize();
                            dir * round(self, offset.dot(dir), i.point, false)
                        }
                        (false, _) => offset.map(|c| round(self, c, i.point, false)),
                    };
                    self.preview = Some(self.move_command(offset));
                }
            }
            Some(Pending::Rotate {
                center,
                axis,
                reference: Some(reference),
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
                        self.preview = Some(self.rotate_command(center, axis, angle));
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
                    let to = round(self, to, i.point, i.kind.is_exact());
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
            Some(Pending::ScaleFace {
                face, center, grip, ..
            }) => {
                if let Some(i) = inf {
                    let to = i.point.distance(center);
                    // At the middle it snaps to a tip.
                    let to = if to < SNAP_RADIUS * self.mm_per_px(rect, center) {
                        0.0
                    } else {
                        round(self, to, i.point, i.kind.is_exact())
                    };
                    self.preview = Some(scale_face_command(face, to / grip));
                }
            }
            Some(Pending::Placed { .. }) => {}
            None => {}
        }
    }

    /// A click with Drop or Lay flat: on a Face of another Body after a
    /// placement it moves what was placed there; otherwise it places what
    /// was clicked (the selection, if it holds that Body) onto the ground.
    fn place_click(&mut self) {
        let Some((face, body)) = self.hover.and_then(|h| Some((h.face, h.body?))) else {
            if self.pending.is_some() {
                self.cancel();
                self.status = "done".into();
            } else {
                self.status = "click a body".into();
            }
            return;
        };
        let (placed, in_selection) = {
            let session = self.session();
            let scene = session.doc.scene();
            (
                scene.bodies_in(&self.op_targets).contains(&body),
                scene.bodies_in(&self.selection).contains(&body),
            )
        };
        if let Some(Pending::Placed { face: turned, .. }) = self.pending {
            if !placed {
                return self.place(self.op_targets.clone(), turned, Some(face));
            }
            if self.tool == ToolKind::Drop {
                self.status =
                    "already placed · click a face of another body to put it there".into();
                return;
            }
            // Lay flat on what was placed: another Face down, from where it was.
            return self.place(self.op_targets.clone(), Some(face), None);
        }
        let targets = if in_selection {
            self.selection.clone()
        } else {
            self.hovered_entity().into_iter().collect()
        };
        if targets.is_empty() {
            return;
        }
        let face = (self.tool == ToolKind::LayFlat).then_some(face);
        self.place(targets, face, None);
    }

    /// A click at the current inference (`pointer` is the cursor, if any).
    fn click(&mut self, pointer: Option<Pos2>) {
        match (self.tool, self.pending) {
            (ToolKind::Select, _) => {
                let ids: Vec<EntityId> = self.hovered_entity().into_iter().collect();
                let m = self.modifiers;
                if ids.is_empty() && self.open_group.is_some() && !m.command && !m.shift {
                    // A click outside the open Group closes it.
                    self.open(None);
                } else {
                    self.select(&ids, m);
                }
            }
            (ToolKind::Rectangle | ToolKind::Circle | ToolKind::Sphere, None) => {
                if let Some(i) = self.inference {
                    let (first, plane) = self.drawing_start(&i);
                    if self.tool == ToolKind::Rectangle {
                        self.pending = Some(Pending::Rectangle { first, plane });
                        self.status = "second corner, or type width;depth + Enter".into();
                    } else {
                        self.pending = Some(Pending::Circle {
                            center: first,
                            plane,
                            sphere: self.tool == ToolKind::Sphere,
                        });
                        self.status = "click the radius, or type it + Enter".into();
                    }
                }
            }
            (ToolKind::Boolean, None) => {
                if let Some(target) = self.hovered_body() {
                    self.pending = Some(Pending::Boolean { target });
                    self.status = format!(
                        "{}: now click the tool body (B switches the operation)",
                        op_label(self.boolean_op)
                    );
                }
            }
            (ToolKind::PushPull, None) => {
                let mesh_body = self.hover.and_then(|h| h.body).is_some_and(|b| {
                    self.session()
                        .doc
                        .scene()
                        .body(b)
                        .is_some_and(|b| b.kind == BodyKind::Mesh)
                });
                if mesh_body {
                    self.status = "a Mesh Body cannot be push/pulled · right click it in the outliner → Convert to Editable Body".into();
                } else if let (Some(h), Some(p)) = (self.hover, pointer) {
                    let normal = self.face_normal(h.face).unwrap_or(h.normal);
                    self.pending = Some(Pending::PushPull {
                        face: h.face,
                        anchor: h.point,
                        normal,
                        start: p,
                    });
                    self.status = "move the mouse, click, or type a distance + Enter".into();
                }
            }
            (ToolKind::Line, None) => {
                if let Some(i) = self.inference {
                    self.pending = Some(Pending::Line {
                        start: i.point,
                        first: i.point,
                    });
                    self.status = "click the next point, or type a length or x;y;z + Enter · arrows lock an axis".into();
                }
            }
            (ToolKind::Tape, None) => {
                if let Some(i) = self.inference {
                    let along = i.direction.filter(|_| {
                        self.tape_guides
                            && matches!(i.kind, InferenceKind::OnEdge | InferenceKind::OnGuide)
                    });
                    self.pending = Some(Pending::Tape {
                        start: i.point,
                        along,
                    });
                    self.status = match along {
                        Some(_) => "pull the guide to its place, click or type the distance + Enter".into(),
                        None if self.tape_guides => "click the second point, or type a length or x;y;z + Enter · arrows lock an axis".into(),
                        None => "click the second point".into(),
                    };
                }
            }
            (_, Some(Pending::Tape { start, along })) => {
                // `tape` is already the snapped and rounded segment.
                if let Some((_, to)) = self.tape {
                    self.tape_to(start, along, to);
                }
            }
            (_, Some(Pending::Line { start, .. })) => {
                let end = match &self.preview {
                    Some(Command::DrawLine(l)) => Some(DVec3::from_array(l.points[1])),
                    _ => self.inference.map(|i| i.point),
                };
                if let Some(end) = end.filter(|e| e.distance(start) > 1e-6) {
                    self.line_to(end);
                }
            }
            (ToolKind::Drop | ToolKind::LayFlat, None | Some(Pending::Placed { .. })) => {
                self.place_click();
            }
            (ToolKind::Section, None) if self.section_mode == SectionMode::Pins => self.pin_click(),
            (ToolKind::Section, None) => {
                if let (Some(from), Some(p)) = (self.section, pointer) {
                    // Far away, near its horizon, the plane would fly off.
                    let anchor = self
                        .ray_at(self.viewport_rect, p)
                        .hit_plane(from.point, from.normal)
                        .filter(|a| a.distance(from.point) < self.camera.distance)
                        .unwrap_or(from.point);
                    self.pending = Some(Pending::Section {
                        from,
                        anchor,
                        start: p,
                        tilt: self.section_mode == SectionMode::Tilt,
                        value: 0.0,
                    });
                    self.status = if self.section_mode == SectionMode::Tilt {
                        "move the mouse and click, or type degrees + Enter · arrows pick the axis"
                            .into()
                    } else {
                        "move the mouse and click, or type a distance + Enter".into()
                    };
                }
            }
            (_, Some(Pending::Section { .. })) => self.drop_section(),
            (ToolKind::Move, None) => {
                let targets = self.targets();
                if let (false, Some(i)) = (targets.is_empty(), self.inference) {
                    self.op_targets = targets;
                    self.pending = Some(Pending::Move { base: i.point });
                    self.status = "click the destination, or type a distance or x;y;z + Enter · arrows lock an axis · Ctrl toggles copy".into();
                }
            }
            (ToolKind::Rotate, None) => {
                let targets = self.targets();
                if let (false, Some(i)) = (targets.is_empty(), self.inference) {
                    let (center, _) = self.drawing_start(&i);
                    self.op_targets = targets;
                    self.pending = Some(Pending::Rotate {
                        center,
                        axis: self.rotate_axis(&i).normalize(),
                        reference: None,
                    });
                    self.status = "click where the angle starts, or type degrees + Enter".into();
                }
            }
            (ToolKind::Scale, None) if self.scale_faces => {
                let grabbed = self.hover.and_then(|h| {
                    let middle = face_middle(self.session().doc.scene(), h.face)?;
                    Some((h, self.face_normal(h.face)?, middle))
                });
                if let Some((h, normal, (center, size))) = grabbed {
                    let gripped = h.point.distance(center);
                    // Near the middle a small move would scale far too much.
                    let grip = if gripped > size / 4.0 {
                        gripped
                    } else {
                        size / 2.0
                    };
                    self.pending = Some(Pending::ScaleFace {
                        face: h.face,
                        center,
                        normal,
                        grip,
                    });
                    self.status = "move towards the middle or away and click, or type a factor or a size like 8mm + Enter · 0 makes a tip".into();
                }
            }
            (ToolKind::Scale, None) => {
                let targets = self.targets();
                if let (false, Some(i)) = (targets.is_empty(), self.inference) {
                    self.op_targets = targets;
                    self.pending = Some(Pending::Scale {
                        center: i.point,
                        reference: None,
                    });
                    self.status = "click the point to drag (e.g. a corner), or type a factor, a size like 25mm, or x;y;z + Enter".into();
                }
            }
            (
                _,
                Some(Pending::Scale {
                    center,
                    reference: None,
                }),
            ) => {
                if let Some(i) = self.inference
                    && i.point.distance(center) > 1e-6
                {
                    self.pending = Some(Pending::Scale {
                        center,
                        reference: Some(i.point),
                    });
                    self.status = "click where it goes, or type a factor or a size like 25mm + Enter · arrows scale along one axis · Ctrl toggles copy".into();
                }
            }
            (
                _,
                Some(Pending::Rotate {
                    center,
                    axis,
                    reference: None,
                }),
            ) => {
                let v = self.inference.map(|i| i.point - center);
                if let Some(r) = v.and_then(|v| (v - axis * v.dot(axis)).try_normalize()) {
                    self.pending = Some(Pending::Rotate {
                        center,
                        axis,
                        reference: Some(r),
                    });
                    self.status =
                        "click where the angle ends, or type degrees + Enter · Ctrl toggles copy"
                            .into();
                }
            }
            (_, Some(_)) => {
                if let Some(cmd) = self.preview.take() {
                    self.cancel();
                    self.execute(cmd);
                }
            }
        }
    }

    /// Where a drawing starts: the inferred point, on the plane of the Face
    /// it lies on, else on a horizontal plane through it.
    fn drawing_start(&self, i: &Inference) -> (DVec3, DrawPlane) {
        let normal = i
            .face
            .or(self.hover)
            .map(|h| (h, self.face_normal(h.face).unwrap_or(h.normal)))
            .filter(|(h, n)| n.dot(i.point - h.point).abs() < 1e-6)
            .map_or(DVec3::Z, |(_, n)| n);
        let plane = DrawPlane::new(normal);
        let point = if i.kind.is_exact() {
            i.point
        } else {
            plane.snap(i.point)
        };
        (point, plane)
    }

    /// Deletes the selection as one undo step.
    fn delete_selected(&mut self) {
        let ids = std::mem::take(&mut self.selection);
        if ids.is_empty() {
            return;
        }
        let result = self.session().doc.transaction(|d| {
            for &id in &ids {
                d.execute(&Command::Delete(Delete { id }))?;
            }
            Ok(())
        });
        self.status = match result {
            Ok(()) => format!("deleted {} ✔", ids.len()),
            Err(e) => format!("delete: {e}"),
        };
    }

    /// Deletes every guide as one undo step.
    fn delete_guides(&mut self) {
        let ids: Vec<EntityId> = self
            .session()
            .doc
            .scene()
            .guides
            .iter()
            .map(|g| g.id)
            .collect();
        if ids.is_empty() {
            self.status = "no guides".into();
            return;
        }
        let result = self.session().doc.transaction(|d| {
            for &id in &ids {
                d.execute(&Command::Delete(Delete { id }))?;
            }
            Ok(())
        });
        self.status = match result {
            Ok(()) => format!("deleted {} guides ✔", ids.len()),
            Err(e) => format!("delete: {e}"),
        };
    }

    fn agent_menu(&mut self, ui: &mut egui::Ui) {
        let Some(mcp) = &mut self.mcp else {
            ui.label("MCP server is off (started with --no-mcp)");
            return;
        };
        match &mcp.server {
            Ok(server) => {
                ui.label(format!("MCP server: {}", server.url()));
            }
            Err(e) => {
                ui.colored_label(egui::Color32::RED, e);
            }
        }
        if let Some(cmd) = mcp.claude_command()
            && ui.button("Copy Claude Code command").clicked()
        {
            ui.ctx().copy_text(cmd);
            self.status = "copied: run it in a terminal to connect Claude Code".into();
        }
        if let Some(token) = &mcp.token
            && ui.button("Copy token").clicked()
        {
            ui.ctx().copy_text(token.clone());
            self.status = "token copied".into();
        }
        if ui
            .button("New token")
            .on_hover_text("Disconnects agents that use the old token")
            .clicked()
        {
            mcp.restart(&self.session, true);
            self.status = "new MCP token; reconnect your agents".into();
        }
    }

    fn face_normal(&self, face: EntityId) -> Option<DVec3> {
        let session = self.session();
        let scene = session.doc.scene();
        if let Some(s) = scene.sketch.iter().find(|s| s.id == face) {
            return Some(s.normal);
        }
        let body = scene.body_of_face(face)?;
        let f = &body.mesh.faces[body.mesh.face_index(face)?];
        Some(body.mesh.face_normal(f))
    }

    fn paint(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let (shown_scene, placed) = match &self.preview {
            Some(cmd) => {
                let fresh = self
                    .preview_cache
                    .as_ref()
                    .is_none_or(|c| &c.command != cmd);
                if fresh {
                    let preview = preview_of(cmd, self.session().doc.scene());
                    self.preview_cache = Some(preview);
                }
                let c = self.preview_cache.as_ref().expect("filled above");
                (c.scene.clone(), c.placed.clone())
            }
            None => (self.session().doc.scene().clone(), None),
        };
        let mut highlight = Highlight {
            hovered: match self.tool {
                ToolKind::PushPull => self.hover.map(|h| h.face),
                ToolKind::Scale if self.scale_faces => self.hover.map(|h| h.face),
                ToolKind::LayFlat => self.hover.filter(|h| h.body.is_some()).map(|h| h.face),
                ToolKind::Drop if self.pending.is_some() => {
                    self.hover.filter(|h| h.body.is_some()).map(|h| h.face)
                }
                _ => None,
            },
            selected: match self.pending {
                Some(Pending::PushPull { face, .. } | Pending::ScaleFace { face, .. }) => {
                    Some(face)
                }
                Some(Pending::Placed { face, .. }) => face,
                _ => None,
            },
            hovered_entities: match (self.tool, &self.preview, self.pending) {
                (ToolKind::Scale, ..) if self.scale_faces => Vec::new(),
                (ToolKind::Boolean, None, _) => self.hovered_body().into_iter().collect(),
                (
                    ToolKind::Select
                    | ToolKind::Move
                    | ToolKind::Rotate
                    | ToolKind::Scale
                    | ToolKind::Drop,
                    _,
                    None,
                ) if self.selection.is_empty() || self.tool == ToolKind::Select => {
                    self.hovered_entity().into_iter().collect()
                }
                _ => Vec::new(),
            },
            selected_entities: match self.pending {
                Some(Pending::Boolean { target }) if self.preview.is_none() => vec![target],
                Some(
                    Pending::Move { .. }
                    | Pending::Rotate { .. }
                    | Pending::Scale { .. }
                    | Pending::Placed { .. },
                ) => self.op_targets.clone(),
                _ => self.selection.clone(),
            },
        };
        // A Group lights up through the Bodies inside it.
        highlight.hovered_entities = self.with_members(highlight.hovered_entities);
        highlight.selected_entities = self.with_members(highlight.selected_entities);
        let palette = theme::palette(ui.ctx().theme());
        let mut geometry = SceneGeometry::from_scene(&shown_scene, highlight.clone(), &palette);
        let mut draws = body_draws(&shown_scene, &highlight, &palette);
        if let Some(p) = &placed {
            let mut copies = Vec::new();
            for d in draws.iter_mut().filter(|d| p.bodies.contains(&d.body)) {
                if p.copy {
                    if d.face.is_none() {
                        copies.push(BodyDraw {
                            model: Some(p.matrix),
                            tint: None,
                            ..d.clone()
                        });
                    }
                } else {
                    d.model = Some(p.matrix);
                }
            }
            draws.extend(copies);
        }
        if let Some((lo, hi)) = self
            .open_group
            .and_then(|g| cadget_core::measure::bounds(&shown_scene, &[g]))
        {
            add_box(
                &mut geometry,
                lo,
                hi,
                self.mm_per_px(rect, (lo + hi) / 2.0) * 6.0,
            );
        }
        let d = self.camera.distance;
        geometry.add_guides(
            &shown_scene,
            &highlight,
            self.camera.target,
            d * 20.0,
            d / 80.0,
            &palette,
        );
        // The Section tool shows its plane as a frame around the model.
        if let (ToolKind::Section, Some(s), Some((lo, hi))) =
            (self.tool, self.section, Self::visible_bounds(&shown_scene))
        {
            let [r, g, b, _] = palette.select;
            geometry.add_loop(&section_frame(&s, lo, hi), [r, g, b, 1.0]);
        }
        let grid_extent = (self.camera.distance * 2.0).clamp(10.0, 5000.0);
        let grid_step = 10f64.powf((grid_extent / 20.0).log10().floor()).max(0.01);
        geometry.add_grid(grid_extent, grid_step, &palette);

        let Some(vp) = &mut self.viewport else {
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "wgpu unavailable",
                egui::FontId::default(),
                egui::Color32::RED,
            );
            return;
        };
        let ppp = ui.ctx().pixels_per_point();
        let size = [
            (rect.width() * ppp).round() as u32,
            (rect.height() * ppp).round() as u32,
        ];
        vp.renderer.set_palette(palette);
        vp.renderer.set_transparent(self.transparent);
        vp.renderer.set_section(self.section);
        vp.renderer.set_scene(&shown_scene, &draws, &geometry);
        let recreated = vp.renderer.render(&self.camera, size);
        if recreated || vp.texture.is_none() {
            let view = vp.renderer.output_view().expect("rendered");
            let mut r = vp.render_state.renderer.write();
            match vp.texture {
                Some(id) => r.update_egui_texture_from_wgpu_texture(
                    &vp.render_state.device,
                    view,
                    wgpu::FilterMode::Linear,
                    id,
                ),
                None => {
                    vp.texture = Some(r.register_native_texture(
                        &vp.render_state.device,
                        view,
                        wgpu::FilterMode::Linear,
                    ))
                }
            }
        }
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        ui.painter().image(
            vp.texture.expect("registered"),
            rect,
            uv,
            egui::Color32::WHITE,
        );

        self.paint_protractor(ui, rect);
        if let (Some(a), Some(b)) = (self.drag_start, ui.input(|i| i.pointer.hover_pos())) {
            let r = Rect::from_two_pos(a, b);
            let color = theme::Colors::of(ui.ctx().theme()).accent;
            let painter = ui.painter_at(rect);
            painter.rect_filled(r, 0.0, color.gamma_multiply(0.08));
            let stroke = egui::Stroke::new(1.0, color);
            if b.x >= a.x {
                painter.rect_stroke(r, 0.0, stroke, egui::StrokeKind::Inside);
            } else {
                let c = [
                    r.left_top(),
                    r.right_top(),
                    r.right_bottom(),
                    r.left_bottom(),
                    r.left_top(),
                ];
                painter.extend(egui::Shape::dashed_line(&c, stroke, 5.0, 3.0));
            }
        }
        self.paint_scale_handles(ui, rect);
        self.paint_pins(ui, rect);
        self.paint_tape(ui, rect);
        self.paint_inference(ui, rect);

        // Live dimension next to the cursor
        let colors = theme::Colors::of(ui.ctx().theme());
        if let (Some((from, to)), Some(p)) = (self.tape, ui.input(|i| i.pointer.hover_pos())) {
            value_chip(
                ui,
                &colors,
                p + Vec2::new(14.0, 14.0),
                fmt_mm(from.distance(to)),
            );
        } else if let (Some(Pending::Section { tilt, value, .. }), Some(p)) =
            (self.pending, ui.input(|i| i.pointer.hover_pos()))
        {
            let label = if tilt {
                format!("{value:.1}°")
            } else {
                fmt_mm(value)
            };
            value_chip(ui, &colors, p + Vec2::new(14.0, 14.0), label);
        } else if let (Some(cmd), Some(p)) = (&self.preview, ui.input(|i| i.pointer.hover_pos())) {
            let label = match cmd {
                Command::DrawRectangle(r) => {
                    format!("{} × {}", fmt_mm(r.width.abs()), fmt_mm(r.depth.abs()))
                }
                Command::DrawCircle(c) => format!("r {}", fmt_mm(c.radius)),
                Command::DrawSphere(c) => format!("r {}", fmt_mm(c.radius)),
                Command::PushPull(pp) => fmt_mm(pp.distance),
                Command::Move(m) => {
                    let d = fmt_mm(DVec3::from_array(m.offset).length());
                    if m.copy { format!("{d} (copy)") } else { d }
                }
                Command::Rotate(r) => {
                    let a = format!("{:.1}°", r.angle);
                    if r.copy { format!("{a} (copy)") } else { a }
                }
                Command::Scale(sc) => {
                    let f = fmt_factors(sc.factors);
                    if sc.copy { format!("{f} (copy)") } else { f }
                }
                Command::ScaleFace(s) => fmt_factors([s.factor; 3]),
                Command::Boolean(b) => op_label(b.op).to_string(),
                _ => String::new(),
            };
            if !label.is_empty() {
                value_chip(ui, &colors, p + Vec2::new(14.0, 14.0), label);
            }
        }
        // Input repaints at once; this only picks up changes from elsewhere
        // (agents over MCP, the chat) without drawing every frame.
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(100));
    }
}

impl CadgetApp {
    /// Rotate's protractor: a ring with 15° ticks in the rotation plane, the
    /// 0° direction once set, and a line to the cursor.
    fn paint_protractor(&self, ui: &egui::Ui, rect: Rect) {
        use egui::{Shape, Stroke};
        let (center, axis, reference) = match (self.pending, self.inference) {
            (
                Some(Pending::Rotate {
                    center,
                    axis,
                    reference,
                    ..
                }),
                _,
            ) => (center, axis, reference),
            (None, Some(i)) if self.tool == ToolKind::Rotate => {
                (self.drawing_start(&i).0, self.rotate_axis(&i), None)
            }
            _ => return,
        };
        let Some((u, v)) = drawing_axes(axis, None) else {
            return;
        };
        let painter = ui.painter_at(rect);
        let to_screen = self.projector(rect);
        let pos = |p: DVec3| to_screen(p).map(|s| Pos2::new(s.x as f32, s.y as f32));
        let color = Axis::of(axis).map_or(theme::Colors::of(ui.ctx().theme()).muted, axis_color);
        let stroke = Stroke::new(1.5, color);
        let radius = 45.0 * self.mm_per_px(rect, center);
        let at = |deg: f64, r: f64| {
            let a = deg.to_radians();
            center + (u * a.cos() + v * a.sin()) * r
        };
        let ring: Option<Vec<Pos2>> = (0..=72).map(|k| pos(at(k as f64 * 5.0, radius))).collect();
        if let Some(ring) = ring {
            painter.add(Shape::line(ring, stroke));
        }
        for k in 0..24 {
            let deg = k as f64 * 15.0;
            let inner = if k % 6 == 0 { 0.75 } else { 0.88 };
            if let (Some(a), Some(b)) = (pos(at(deg, radius * inner)), pos(at(deg, radius))) {
                painter.line_segment([a, b], stroke);
            }
        }
        if let Some(c) = pos(center) {
            painter.circle_filled(c, 3.0, color);
            if let Some(r) = reference.and_then(|r| pos(center + r * radius * 1.3)) {
                painter.line_segment([c, r], Stroke::new(2.0, color));
            }
            if let Some(p) = reference.and(self.inference).and_then(|i| pos(i.point)) {
                painter.extend(Shape::dashed_line(
                    &[c, p],
                    Stroke::new(1.5, color),
                    6.0,
                    4.0,
                ));
            }
        }
    }

    /// The pins set for the next cut as discs on the section plane, red where
    /// one does not fit, and what a click would do.
    fn paint_pins(&self, ui: &egui::Ui, rect: Rect) {
        use egui::{Shape, Stroke};
        let Some(s) = self.section.filter(|_| self.tool == ToolKind::Section) else {
            return;
        };
        let colors = theme::Colors::of(ui.ctx().theme());
        let bad = egui::Color32::from_rgb(217, 45, 45);
        let painter = ui.painter_at(rect);
        let to_screen = self.projector(rect);
        let (u, v) = drawing_axes(s.normal, None).expect("the normal has unit length");
        let r = self.settings.pins.hole_radius();
        let disc = |center: DVec3, color: egui::Color32, fill: f32| {
            let ring: Option<Vec<Pos2>> = (0..48)
                .map(|k| {
                    let a = (k as f64 * 7.5).to_radians();
                    let p = to_screen(center + (u * a.cos() + v * a.sin()) * r)?;
                    Some(Pos2::new(p.x as f32, p.y as f32))
                })
                .collect();
            if let Some(ring) = ring {
                let stroke = Stroke::new(2.0, color);
                painter.add(Shape::convex_polygon(
                    ring,
                    color.gamma_multiply(fill),
                    stroke,
                ));
            }
        };
        let pins = self.pins();
        for (i, p) in pins.iter().enumerate() {
            let mut others = pins.clone();
            others.remove(i);
            let fits = self.check_pin(*p, &others).is_ok();
            let removing = self.pin_hover == Some(PinHover::Remove(i));
            let color = if fits { colors.accent } else { bad };
            disc(*p, color, if removing { 0.2 } else { 0.7 });
        }
        match &self.pin_hover {
            Some(PinHover::Add(p)) => disc(*p, colors.accent, 0.25),
            Some(PinHover::Bad(p, _)) => disc(*p, bad, 0.25),
            _ => {}
        }
    }

    /// Tape measure: a line from where it starts to where it measures.
    fn paint_tape(&self, ui: &egui::Ui, rect: Rect) {
        use egui::Stroke;
        let Some((from, to)) = self.tape else { return };
        let to_screen = self.projector(rect);
        let pos = |p: DVec3| to_screen(p).map(|s| Pos2::new(s.x as f32, s.y as f32));
        if let (Some(a), Some(b)) = (pos(from), pos(to)) {
            let painter = ui.painter_at(rect);
            let color = theme::Colors::of(ui.ctx().theme()).icon;
            painter.line_segment([a, b], Stroke::new(1.5, color));
            painter.circle_stroke(a, 3.0, Stroke::new(1.5, color));
        }
    }

    /// Scale: the fixed center and the dragged reference point.
    fn paint_scale_handles(&self, ui: &egui::Ui, rect: Rect) {
        use egui::{Color32, Stroke};
        let Some(Pending::Scale {
            center, reference, ..
        }) = self.pending
        else {
            return;
        };
        let painter = ui.painter_at(rect);
        let to_screen = self.projector(rect);
        let pos = |p: DVec3| to_screen(p).map(|s| Pos2::new(s.x as f32, s.y as f32));
        let color = Color32::from_rgb(200, 0, 200);
        if let Some(c) = pos(center) {
            painter.circle_stroke(c, 5.0, Stroke::new(2.0, color));
            if let Some(r) = reference.and_then(pos) {
                painter.line_segment([c, r], Stroke::new(1.0, color));
                let handle = Rect::from_center_size(r, Vec2::splat(8.0));
                painter.rect_filled(handle, 0.0, color);
            }
        }
    }

    /// Inference marker, dashed guides and tooltip.
    fn paint_inference(&self, ui: &egui::Ui, rect: Rect) {
        use egui::{Color32, Shape, Stroke};
        let Some(i) = self.inference else { return };
        let painter = ui.painter_at(rect);
        let to_screen = self.projector(rect);
        let pos = |p: DVec3| to_screen(p).map(|s| Pos2::new(s.x as f32, s.y as f32));
        let dashed = |a: DVec3, b: DVec3, color: Color32| {
            if let (Some(a), Some(b)) = (pos(a), pos(b)) {
                painter.extend(Shape::dashed_line(
                    &[a, b],
                    Stroke::new(1.5, color),
                    6.0,
                    4.0,
                ));
            }
        };
        let (_, start) = self.constraint();
        match i.kind {
            InferenceKind::OnAxis { axis, from_start } => {
                let origin = start.filter(|_| from_start).unwrap_or(DVec3::ZERO);
                dashed(origin, i.point, axis_color(axis));
            }
            InferenceKind::OnLine => {
                if let Some(s) = start {
                    dashed(s, i.point, Color32::from_rgb(200, 0, 200));
                }
            }
            _ => {}
        }
        if let Some(from) = i.from {
            dashed(from, i.point, theme::Colors::of(ui.ctx().theme()).muted);
        }

        // Circle centers under the cursor: a small cross in a ring.
        let center_color = Color32::from_rgb(230, 160, 0);
        for c in &self.circle_centers {
            if let Some(p) = pos(*c) {
                let stroke = Stroke::new(1.5, center_color);
                painter.circle_stroke(p, 4.0, stroke);
                painter.line_segment([p - Vec2::X * 7.0, p + Vec2::X * 7.0], stroke);
                painter.line_segment([p - Vec2::Y * 7.0, p + Vec2::Y * 7.0], stroke);
            }
        }

        if let Some(p) = pos(i.point) {
            let outline = Stroke::new(1.0, Color32::from_gray(20));
            match i.kind {
                InferenceKind::Endpoint => {
                    painter.circle(p, 5.0, Color32::from_rgb(0, 170, 0), outline);
                }
                InferenceKind::Midpoint => {
                    painter.circle(p, 5.0, Color32::from_rgb(0, 190, 220), outline);
                }
                InferenceKind::Origin | InferenceKind::Center => {
                    painter.circle(p, 5.0, Color32::from_rgb(230, 160, 0), outline);
                }
                InferenceKind::OnEdge => {
                    let r = Rect::from_center_size(p, Vec2::splat(9.0));
                    painter.rect_filled(r, 0.0, Color32::from_rgb(220, 30, 30));
                    painter.rect_stroke(r, 0.0, outline, egui::StrokeKind::Outside);
                }
                InferenceKind::OnFace => {
                    let d = 5.5;
                    let pts = vec![
                        p + Vec2::new(0.0, -d),
                        p + Vec2::new(d, 0.0),
                        p + Vec2::new(0.0, d),
                        p + Vec2::new(-d, 0.0),
                    ];
                    painter.add(Shape::convex_polygon(
                        pts,
                        Color32::from_rgb(40, 80, 230),
                        outline,
                    ));
                }
                _ => {}
            }
        }

        let cursor = ui.input(|inp| inp.pointer.hover_pos());
        if let (Some(label), Some(c)) = (i.kind.label(), cursor) {
            let colors = theme::Colors::of(ui.ctx().theme());
            let galley = painter.layout_no_wrap(
                label.to_string(),
                egui::FontId::proportional(12.0),
                colors.text,
            );
            let at = c + Vec2::new(14.0, -10.0 - galley.size().y);
            let bg = Rect::from_min_size(at, galley.size()).expand2(Vec2::new(7.0, 3.0));
            painter.rect(
                bg,
                4.0,
                colors.card,
                Stroke::new(1.0, colors.card_border),
                egui::StrokeKind::Inside,
            );
            painter.galley(at, galley, colors.text);
        }
    }
}

/// The live value next to the cursor: accent pill, monospace.
fn value_chip(ui: &egui::Ui, colors: &theme::Colors, at: Pos2, text: String) {
    let painter = ui.painter();
    let galley = painter.layout_no_wrap(text, egui::FontId::monospace(12.0), colors.on_accent);
    let bg = Rect::from_min_size(at, galley.size()).expand2(Vec2::new(7.0, 3.0));
    painter.rect_filled(bg, 4.0, colors.accent);
    painter.galley(at, galley, colors.on_accent);
}

/// "×1.50" for uniform factors, else "×(2.00, 1.00, 1.00)".
/// The world axis `dir` is closest to; `None` for a zero vector.
fn nearest_axis(dir: DVec3) -> Option<Axis> {
    let a = dir.abs();
    (a.max_element() > 1e-9).then(|| match a.max_position() {
        0 => Axis::X,
        1 => Axis::Y,
        _ => Axis::Z,
    })
}

fn fmt_factors(f: [f64; 3]) -> String {
    if f[0] == f[1] && f[1] == f[2] {
        format!("×{:.2}", f[0])
    } else {
        format!("×({:.2}, {:.2}, {:.2})", f[0], f[1], f[2])
    }
}

fn axis_color(axis: Axis) -> egui::Color32 {
    match axis {
        Axis::X => egui::Color32::from_rgb(220, 30, 30),
        Axis::Y => egui::Color32::from_rgb(20, 160, 20),
        Axis::Z => egui::Color32::from_rgb(30, 60, 230),
    }
}

fn axis_name(axis: Axis) -> &'static str {
    match axis {
        Axis::X => "red (X)",
        Axis::Y => "green (Y)",
        Axis::Z => "blue (Z)",
    }
}

/// Whether `key` is itself a modifier key; egui lists those among the keys
/// held down as well.
fn is_modifier(key: Key) -> bool {
    matches!(
        key,
        Key::ControlLeft
            | Key::ControlRight
            | Key::ShiftLeft
            | Key::ShiftRight
            | Key::AltLeft
            | Key::AltRight
            | Key::SuperLeft
            | Key::SuperRight
    )
}

/// `normal` turned by `degrees` about the `locked` axis, else about the red
/// one. An axis along `normal` would turn nothing; then another one is used.
fn tilted(normal: DVec3, locked: Option<Axis>, degrees: f64) -> DVec3 {
    let axis = [locked.unwrap_or(Axis::X), Axis::X, Axis::Y]
        .into_iter()
        .map(Axis::dir)
        .find(|a| a.dot(normal).abs() < 0.999)
        .expect("X and Y are not parallel");
    glam::DQuat::from_axis_angle(axis, degrees.to_radians()) * normal
}

/// A rectangle on the section plane, a little larger than the box `lo`–`hi`.
fn section_frame(s: &Section, lo: DVec3, hi: DVec3) -> [DVec3; 4] {
    let (u, v) = drawing_axes(s.normal, None).expect("the normal has unit length");
    let center = (lo + hi) / 2.0;
    let on_plane = center - s.normal * s.height(center);
    let half = (hi - lo) / 2.0;
    let margin = 0.08 * (hi - lo).length();
    // How far the box reaches along each axis of the plane.
    let (a, b) = (
        u * (half.dot(u.abs()) + margin),
        v * (half.dot(v.abs()) + margin),
    );
    [
        on_plane - a - b,
        on_plane + a - b,
        on_plane + a + b,
        on_plane - a + b,
    ]
}

type Action = Box<dyn FnOnce(&mut CadgetApp)>;

/// The open Group's box: its bounds grown by `margin` on every side.
fn add_box(geometry: &mut SceneGeometry, lo: DVec3, hi: DVec3, margin: f64) {
    let (lo, hi) = (lo - DVec3::splat(margin), hi + DVec3::splat(margin));
    let corner = |i: usize| {
        DVec3::new(
            if i & 1 == 0 { lo.x } else { hi.x },
            if i & 2 == 0 { lo.y } else { hi.y },
            if i & 4 == 0 { lo.z } else { hi.z },
        )
    };
    let color = [0.45, 0.47, 0.52, 1.0];
    for i in 0..8 {
        for bit in [1, 2, 4] {
            if i & bit == 0 {
                geometry.add_line(corner(i), corner(i | bit), color);
            }
        }
    }
}

fn rectangle(first: DVec3, plane: DrawPlane, width: f64, depth: f64) -> Command {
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

fn op_label(op: BooleanOp) -> &'static str {
    match op {
        BooleanOp::Union => "Union",
        BooleanOp::Subtract => "Subtract",
        BooleanOp::Intersect => "Intersect",
    }
}

fn next_op(op: BooleanOp) -> BooleanOp {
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

fn aspect(rect: Rect) -> f64 {
    (rect.width() / rect.height().max(1.0)) as f64
}

impl eframe::App for CadgetApp {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.poll_dialog(ui.ctx(), frame);
        self.poll_drop(ui.ctx());
        self.poll_import(ui.ctx());
        if let Some(shot) = &mut self.devshot {
            shot.frame(ui.ctx());
        }
        let title = {
            let s = self.session();
            let name = s
                .path
                .as_ref()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "untitled".into());
            format!("Cadget — {name}{}", if s.is_dirty() { " •" } else { "" })
        };
        ui.ctx()
            .send_viewport_cmd(egui::ViewportCommand::Title(title));
        // A text field (renaming in the outliner) gets the keys first.
        if !ui.ctx().egui_wants_keyboard_input() {
            self.handle_keys(ui.ctx());
        }

        egui::CentralPanel::no_frame().show(ui, |ui| self.viewport_ui(ui));
        self.chrome(ui.ctx());
        self.export_warning_ui(ui.ctx());
        self.licenses_ui(ui.ctx());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A character the fonts lack shows as an empty box.
    #[test]
    fn the_fonts_have_every_character_the_app_shows() {
        let sources = [
            include_str!("app.rs"),
            include_str!("app/chrome.rs"),
            include_str!("dialog.rs"),
            include_str!("import.rs"),
            include_str!("outliner.rs"),
        ];
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        // Fonts are there from the first frame on.
        let mut out = ctx.run_ui(egui::RawInput::default(), |_| {});
        out.textures_delta.clear();
        let code = sources.iter().flat_map(|s| s.lines());
        let shown = code.filter(|l| !l.trim_start().starts_with("//"));
        let special: std::collections::BTreeSet<char> = shown
            .flat_map(str::chars)
            .filter(|c| !c.is_ascii())
            .collect();
        let font = egui::FontId::proportional(13.0);
        let missing: Vec<char> = ctx.fonts_mut(|f| {
            special
                .into_iter()
                .filter(|c| !f.has_glyph(&font, *c))
                .collect()
        });
        assert!(missing.is_empty(), "{missing:?}");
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

    #[test]
    fn the_section_frame_lies_on_the_plane_around_the_model() {
        let (lo, hi) = (DVec3::ZERO, DVec3::new(10.0, 20.0, 30.0));
        for normal in [DVec3::Z, DVec3::NEG_X, DVec3::new(1.0, 2.0, 3.0)] {
            let s = Section::new(DVec3::new(100.0, 0.0, 5.0), normal).unwrap();
            let frame = section_frame(&s, lo, hi);
            assert!(frame.iter().all(|p| s.height(*p).abs() < 1e-9));
        }
        let s = Section::new(DVec3::Z * 5.0, DVec3::Z).unwrap();
        let [a, _, c, _] = section_frame(&s, lo, hi);
        assert!(a.x < 0.0 && a.y < 0.0 && c.x > 10.0 && c.y > 20.0);
    }
}
