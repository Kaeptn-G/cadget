//! The desktop app: viewport, tools, hotkeys, files.
//!
//! The app never mutates the scene directly: every change is a Command
//! executed on the Document (ADR 0003). Tool previews execute the pending
//! Command on a throwaway copy. The Document lives in a [`Session`] shared
//! with the local MCP server, so an agent's changes show up live.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use cadget_agent::http::HttpServer;
use cadget_agent::{Session, lock_session};

use cadget_core::boolean::BooleanOp;
use cadget_core::command::ConvertBody;
use cadget_core::command::{
    Cut, Delete, MakeGroup, Pins, PlaceOnPlane, Rename, SetColor, SetGroup, SetVisible, Ungroup,
};
use cadget_core::document::{preview_edges, preview_thread};
use cadget_core::draw::drawing_axes;
use cadget_core::inference::{
    Axis, Inference, InferenceKind, Query, hovered_circle_centers, infer,
};
use cadget_core::pins::CutMaterial;
use cadget_core::rounding::Refusal;
use cadget_core::section::Section;
use cadget_core::select::{RectMode, edge_near, guide_near, select_in_rect, sharp_edge_near};
use cadget_core::sight::{Eye, Sight};
use cadget_core::{BodyKind, Command, DVec3, Document, EntityId, Hit, Ray, Scene};

use crate::config::{McpOptions, Settings, config_dir};
use crate::dialog::{ExportFormat, FileDialog, Next, Purpose};
use crate::hotkeys::{Action, Hotkeys, is_modifier};
use crate::import::{Files, ImportJob, Step as ImportStep, can_import};
use cadget_render::BodyDraw;
use cadget_render::{Camera, Highlight, Renderer, SceneGeometry, StandardView, body_draws, wgpu};
use eframe::egui::{self, Key, Modifiers, PointerButton, Pos2, Rect, Sense, Vec2};
use glam::DVec2;

use crate::lang::{self, LanguageChoice, tr};
use crate::outliner::{self, Outliner};
use crate::recent::Recent;
use crate::templates::Shelf;
use crate::theme::{self, ThemeChoice};
use crate::tools::{
    Cursor, DrawPlane, Pending, SNAP_RADIUS, SectionMode, Step, TAP_SECONDS, ToolKind, Tools, View,
    next_op, op_label,
};
use crate::touchpad::{Gesture, Touchpad};

mod chrome;
mod color;
mod edges;
mod files;
mod keys;
mod paint;
mod palette;
mod repair;
mod section;
mod templates;
mod thread;
mod updates;

use palette::Item;

/// The narrowest and lowest window: below that the cards at the top would lie
/// on each other, in German and with a file open.
const MIN_WINDOW: [f32; 2] = [1280.0, 640.0];

pub fn run(file: Option<PathBuf>, mcp: McpOptions) -> eframe::Result {
    let mut options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size(MIN_WINDOW)
            .with_title("Cadget")
            // The name of the .desktop file, so the desktop finds the icon.
            .with_app_id("cadget")
            .with_icon(
                eframe::icon_data::from_png_bytes(include_bytes!("../assets/cadget.png"))
                    .expect("the icon is a PNG"),
            ),
        ..Default::default()
    };
    let mut touchpad = Touchpad::default();
    touchpad.prepare(&mut options);
    eframe::run_native(
        "Cadget",
        options,
        Box::new(move |cc| {
            let mut app = CadgetApp::new(cc, file, mcp);
            touchpad.listen(cc);
            app.touchpad = touchpad;
            Ok(Box::new(app))
        }),
    )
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

/// A preview Command, the scene it shows, and the Bodies it places with a
/// matrix instead of changing their meshes.
struct PreviewCache {
    command: Command,
    /// The document revision the Command ran on.
    revision: u64,
    scene: Scene,
    placed: Option<Placed>,
    /// Why the picked Edges cannot be chamfered or rounded.
    refusal: Option<Refusal>,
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
fn preview_of(cmd: &Command, doc: &Document) -> PreviewCache {
    let current = doc.scene();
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
    let mut refusal = None;
    let scene = match run {
        Some(c @ (Command::ChamferEdges(_) | Command::RoundEdges(_))) => {
            let mut scene = current.clone();
            refusal = preview_edges(&mut scene, &c).and_then(Result::err);
            scene
        }
        // A plain cylinder until the length is set: a thread has thousands of Faces.
        Some(Command::Thread(t)) => {
            let mut scene = current.clone();
            match preview_thread(&mut scene, &t) {
                Ok(_) => scene,
                Err(_) => current.clone(),
            }
        }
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
        revision: doc.revision(),
        scene,
        placed,
        refusal,
    }
}

/// Executes `cmd` on `doc` as one undo step. A Body that push/pull, a sphere, a thread or a
/// template makes while the Group `open` is open goes into that Group.
pub(crate) fn execute_in(
    doc: &mut Document,
    cmd: &Command,
    open: Option<EntityId>,
) -> Result<cadget_core::Outcome, cadget_core::CommandError> {
    doc.transaction(|d| {
        let out = d.execute(cmd)?;
        if let (
            Some(g),
            Command::PushPull(_)
            | Command::DrawSphere(_)
            | Command::Thread(_)
            | Command::PlaceTemplate(_),
        ) = (open, cmd)
        {
            let scene = d.scene();
            let ids: Vec<EntityId> = (out.created.iter().copied())
                .filter(|id| scene.body(*id).is_some() || scene.group(*id).is_some())
                .filter(|id| scene.parent(*id).is_none())
                .collect();
            if !ids.is_empty() {
                d.execute(&Command::SetGroup(SetGroup {
                    ids,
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
    options: McpOptions,
    /// What the server and its connections run on.
    runtime: Option<tokio::runtime::Runtime>,
    token: Option<String>,
    /// `None` while it is off.
    server: Option<Result<HttpServer, String>>,
}

impl McpState {
    /// `on` is what the user has chosen; `options` can forbid it for this run.
    fn new(options: McpOptions, on: bool, session: &Arc<Mutex<Session>>) -> Self {
        let mut state = McpState {
            options,
            runtime: None,
            token: None,
            server: None,
        };
        if on && options.enabled {
            state.restart(session, false);
        }
        state
    }

    /// Stops the server and cuts off the agents connected to it.
    fn stop(&mut self) {
        self.server = None;
        self.token = None;
        if let Some(runtime) = self.runtime.take() {
            // Does not wait: a call under way may itself wait for the project.
            runtime.shutdown_background();
        }
    }

    fn restart(&mut self, session: &Arc<Mutex<Session>>, new_token: bool) {
        self.stop();
        self.server = Some(self.serve(session, new_token));
    }

    fn serve(
        &mut self,
        session: &Arc<Mutex<Session>>,
        new_token: bool,
    ) -> Result<HttpServer, String> {
        let token = crate::config::mcp_token(new_token)
            .map_err(|e| format!("cannot store the MCP token: {e}"))?;
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("cadget-mcp")
            .enable_all()
            .build()
            .map_err(|e| format!("MCP server failed: {e}"))?;
        let addr = std::net::SocketAddr::from(([127, 0, 0, 1], self.options.port));
        // A server stopped a moment ago may still hold the port: retry briefly.
        let server = runtime.block_on(async {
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
        self.runtime = Some(runtime);
        self.token = Some(token);
        server
    }

    /// The command that registers this server with Claude Code.
    fn claude_command(&self) -> Option<String> {
        let (Some(Ok(server)), Some(token)) = (&self.server, &self.token) else {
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
    /// Files to import that hold several parts, while the app asks what to do.
    parts_question: Option<Files>,
    /// A Repair or Separate that is running.
    work: Option<repair::Work>,
    unrepaired: Option<repair::Unrepaired>,
    /// Files dragged into the window on Wayland; egui knows of them elsewhere.
    #[cfg(target_os = "linux")]
    wayland_drop: Option<crate::wayland_drop::WaylandDrop>,
    touchpad: Touchpad,
    /// A file dialog to show with the next frame, and the one on screen.
    ask: Option<Purpose>,
    dialog: Option<FileDialog>,
    devshot: Option<crate::devshot::DevShot>,
    mcp: McpState,
    camera: Camera,
    /// The point a middle-button drag orbits about: what was under the cursor when it began.
    orbit_pivot: Option<DVec3>,
    /// The same for fingers on a touchpad: where the cursor was, when they last turned the view,
    /// and the point.
    finger_pivot: Option<(Pos2, f64, Option<DVec3>)>,
    /// See through Bodies; for this run only, not a setting.
    transparent: bool,
    /// What the section cuts, and the document revision and Bodies it was made for.
    cut_material: Option<(u64, Vec<EntityId>, CutMaterial)>,
    pin_hover: Option<PinHover>,
    tools: Tools,
    /// The last preview Command and the scene it produces (booleans are too
    /// slow to recompute every frame).
    preview_cache: Option<PreviewCache>,
    hover: Option<Hit>,
    /// The Body whose cut material is under the cursor, in a section view.
    hover_cut: Option<EntityId>,
    /// The loose Edge or guide under the cursor, which wins over the Face behind it.
    hover_edge: Option<EntityId>,
    /// The sharp Edge under the cursor, for the Edges tool: its Body and number.
    hover_sharp: Option<(EntityId, usize)>,
    /// Where the cursor snaps to right now.
    inference: Option<Inference>,
    /// Centers of the circles under the cursor, shown as markers.
    circle_centers: Vec<DVec3>,
    settings: Settings,
    hotkeys: Hotkeys,
    recent: Recent,
    /// The project file last put into `recent`.
    remembered: Option<PathBuf>,
    hotkeys_window: Option<keys::HotkeysWindow>,
    held: keys::Held,
    /// The search for a command, while it is open.
    palette: Option<palette::Palette>,
    pause: Option<palette::Pause>,
    /// The commands used last, the newest first; for this run only.
    last_used: Vec<Item>,
    /// Since when Alt is held, and whether it was alone all the time (an Alt tap toggles
    /// `move_copy`, or `tape_guides` for the tape measure).
    alt_tap: Option<(f64, bool)>,
    /// Selected Bodies, Groups, Sketch Faces, loose Edges and guides.
    selection: Vec<EntityId>,
    /// What Ctrl+C copied; Ctrl+V pastes it as it is by then.
    copied: Vec<EntityId>,
    /// The Group opened for editing: clicks select inside it. `None` is the top level.
    open_group: Option<EntityId>,
    outliner: Outliner,
    /// The user's own templates.
    shelf: Shelf,
    /// The question about a template that is open.
    template_question: Option<templates::Question>,
    /// Bodies that are not Manifold, shown in a dialog before an export goes ahead.
    export_warning: Option<Vec<cadget_io::ExportProblem>>,
    /// What waits for the answer whether to save the unsaved changes.
    unsaved: Option<Next>,
    /// The window may close, unsaved changes or not.
    quit: bool,
    /// Whether the window with the licenses of the libraries is open.
    show_licenses: bool,
    updates: updates::Updates,
    /// Start of a selection rectangle being dragged.
    drag_start: Option<Pos2>,
    /// Modifier keys of the current frame, for clicks.
    modifiers: Modifiers,
    /// What to tell the user; [`Hotkeys::fill`] puts the keys in.
    status: String,
    viewport: Option<Viewport>,
    /// The viewport's last screen rectangle.
    viewport_rect: Rect,
    /// Where the mouse was in it in the last frame.
    pointer: Option<Pos2>,
}

impl CadgetApp {
    fn new(cc: &eframe::CreationContext<'_>, file: Option<PathBuf>, mcp: McpOptions) -> Self {
        let viewport = cc.wgpu_render_state.as_ref().map(|rs| Viewport {
            renderer: Renderer::new(&rs.device, &rs.queue),
            texture: None,
            render_state: rs.clone(),
        });
        let session = Arc::new(Mutex::new(Session::default()));
        // Tests must not depend on the settings of whoever runs them.
        let settings = match cfg!(test) {
            true => Settings::default(),
            false => Settings::load(),
        };
        let mcp = McpState::new(mcp, settings.mcp, &session);
        if !cfg!(test) {
            let language = crate::devshot::language_override().unwrap_or(settings.language);
            lang::set(language.language());
        }
        let devshot = crate::devshot::DevShot::from_env();
        let screenshot = devshot.is_some();
        let mut app = CadgetApp {
            session,
            import: None,
            parts_question: None,
            work: None,
            unrepaired: None,
            #[cfg(target_os = "linux")]
            wayland_drop: crate::wayland_drop::WaylandDrop::new(cc),
            touchpad: Touchpad::default(),
            ask: None,
            dialog: None,
            devshot,
            mcp,
            camera: Camera::default(),
            orbit_pivot: None,
            finger_pivot: None,
            transparent: crate::devshot::transparent(),
            cut_material: None,
            pin_hover: None,
            tools: Tools::default(),
            preview_cache: None,
            hover: None,
            hover_cut: None,
            hover_edge: None,
            hover_sharp: None,
            inference: None,
            circle_centers: Vec::new(),
            settings,
            hotkeys: Hotkeys::load(match cfg!(test) {
                true => None,
                false => config_dir().map(|d| d.join("hotkeys.json")),
            }),
            recent: Recent::load(match cfg!(test) {
                true => None,
                false => config_dir().map(|d| d.join("recent.json")),
            }),
            remembered: None,
            hotkeys_window: None,
            held: keys::Held::default(),
            palette: None,
            pause: None,
            last_used: Vec::new(),
            alt_tap: None,
            selection: Vec::new(),
            copied: Vec::new(),
            open_group: None,
            outliner: Outliner::default(),
            shelf: Shelf::new(match cfg!(test) {
                true => None,
                false => crate::config::template_folder(),
            }),
            template_question: None,
            export_warning: None,
            unsaved: None,
            quit: false,
            show_licenses: false,
            updates: updates::Updates::start(screenshot),
            drag_start: None,
            modifiers: Modifiers::NONE,
            status: tr!("[{rectangle} rectangle · ][{circle} circle · ][{push_pull} push/pull · ][{boolean} boolean · ][{select} select · ]type values + Enter[ · {snap} snap]").into(),
            viewport,
            viewport_rect: Rect::NOTHING,
            pointer: None,
        };
        app.tools.thread = app.settings.thread;
        app.tools.edge_shape = app.settings.edge_shape;
        app.tools.edge_size = app.settings.edge_size;
        let theme = crate::devshot::theme_override().unwrap_or(app.settings.theme);
        theme::install(&cc.egui_ctx, theme);
        if screenshot {
            // The text cursor is in every picture.
            (cc.egui_ctx).all_styles_mut(|s| s.visuals.text_cursor.blink = false);
        }
        if let Some(path) = file {
            app.open_path(path);
        }
        if crate::devshot::section() {
            let first = app
                .session()
                .doc
                .scene()
                .visible_bodies()
                .next()
                .map(|b| b.id);
            app.selection = first.into_iter().collect();
            app.start_section();
        }
        app.report_hotkeys();
        if let Some((query, take)) = crate::devshot::find() {
            app.open_palette(&cc.egui_ctx);
            if let Some(palette) = &mut app.palette {
                palette.query = query;
            }
            if take {
                app.palette_key(&cc.egui_ctx, Key::Enter, Modifiers::NONE, false);
            }
        }
        app
    }

    /// Tells what is wrong with `hotkeys.json`, after what the status says already.
    fn report_hotkeys(&mut self) {
        let what = match self.hotkeys.problems.as_slice() {
            [] => return,
            [one] => one.clone(),
            [first, rest @ ..] => tr!(
                "{first} · {n} more, see Edit → {name}",
                first = first,
                n = rest.len(),
                name = Action::Hotkeys.title()
            ),
        };
        let opened = match self.session().path {
            Some(_) => format!("{} · ", self.status),
            None => String::new(),
        };
        self.status = format!("{opened}hotkeys.json: {what}");
    }

    // ---------- commands ----------

    /// The shared session. Hold the guard only briefly: the MCP server waits on it.
    fn session(&self) -> MutexGuard<'_, Session> {
        lock_session(&self.session)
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
            Ok(_) => self.status = format!("{} ✔", lang::translate(cmd.name())),
            Err(e) => self.status = failed(&cmd, e),
        }
        result
    }

    fn toggle_snap(&mut self) {
        self.settings.auto_snap = !self.settings.auto_snap;
        self.status = match self.settings.save() {
            Ok(()) if self.settings.auto_snap => tr!("auto-snap on").into(),
            Ok(()) => tr!("auto-snap off[ ({snap} turns it back on)]").into(),
            Err(e) => tr!(
                "auto-snap toggled, but the setting was not saved: {error}",
                error = lang::message(e)
            ),
        };
    }

    fn toggle_touchpad(&mut self) {
        self.settings.touchpad = !self.settings.touchpad;
        self.status = match self.settings.save() {
            Ok(()) if self.settings.touchpad => tr!(
                "touchpad: two fingers shift the view, pull apart to zoom, turn to turn it · Shift: tilt it too"
            )
            .into(),
            Ok(()) => tr!("mouse: the wheel zooms, pressed it turns the view").into(),
            Err(e) => tr!(
                "touchpad toggled, but the setting was not saved: {error}",
                error = lang::message(e)
            ),
        };
    }

    fn toggle_transparent(&mut self) {
        self.transparent = !self.transparent;
        self.status = if self.transparent {
            tr!("transparent bodies on[ ({transparent} turns them solid again)]").into()
        } else {
            tr!("transparent bodies off").into()
        };
    }

    /// Arrow keys: lock (or unlock) the pending operation to an axis.
    fn toggle_axis_lock(&mut self, axis: Axis) {
        if self.tools.tool == ToolKind::Section && self.tools.section_mode != SectionMode::Tilt {
            if self.tools.section_mode == SectionMode::Move
                && self.tools.pending.is_none()
                && self.tools.section.is_some()
            {
                self.section_across(axis);
                self.status = tr!("section across the {axis} axis", axis = axis_name(axis));
            }
            return;
        }
        // Before the first click of Rotate, or of tilting the section, the
        // lock picks the rotation axis.
        if self.tools.pending.is_none()
            && !matches!(self.tools.tool, ToolKind::Rotate | ToolKind::Section)
        {
            return;
        }
        self.tools.axis_lock = (self.tools.axis_lock != Some(axis)).then_some(axis);
        self.status = match self.tools.axis_lock {
            Some(a) => tr!(
                "locked to the {axis} axis (press the arrow again to unlock)",
                axis = axis_name(a)
            ),
            None => tr!("axis lock off").into(),
        };
    }

    /// Uses the origin as the next point.
    fn origin_point(&mut self) {
        if !self.tools.takes_point() {
            return;
        }
        let (constraint, _) = self.tools.constraint();
        let point = constraint.project(DVec3::ZERO);
        self.inference = Some(Inference {
            from: (point != DVec3::ZERO).then_some(DVec3::ZERO),
            ..Inference::at(point, InferenceKind::Origin)
        });
        self.update_preview(self.viewport_rect, None);
        self.click(None);
    }

    fn set_tool(&mut self, tool: ToolKind) {
        self.pause = None;
        if tool == ToolKind::Templates {
            self.shelf.refresh();
        }
        self.status = self.tools.set_tool(tool);
        let cursor = self.cursor(self.viewport_rect, None);
        if let Some(hint) = self.tools.hold(&cursor) {
            self.status = hint.into();
        }
        if tool == ToolKind::Boolean {
            let scene = cursor.scene;
            let mut bodies = self.selection.clone();
            bodies.retain(|id| scene.body(*id).is_some());
            if bodies.len() > 1 {
                self.status = self.tools.choose_base(bodies);
            }
        }
    }

    /// Ctrl+C: remembers the selection for [`Self::paste`].
    fn copy_selection(&mut self, ctx: &egui::Context) {
        self.used(Item::Copy);
        if self.selection.is_empty() {
            self.status = tr!("select something to copy").into();
            return;
        }
        self.copied = self.selection.clone();
        let n = self.copied.len();
        // Ctrl+V only arrives while the system's clipboard holds something.
        ctx.copy_text(format!("Cadget: {n} copied"));
        self.status = tr!("{n} copied · Ctrl+V pastes", n = n);
    }

    /// Ctrl+V: a copy of what was copied hangs on the cursor until a click.
    fn paste(&mut self) {
        self.used(Item::Paste);
        self.pause = None;
        let scene = self.session().doc.scene().clone();
        self.copied.retain(|id| scene.contains(*id));
        self.status = if self.copied.is_empty() {
            tr!("nothing to paste · select something and press Ctrl+C").into()
        } else {
            self.tools.paste(&scene, self.copied.clone()).into()
        };
    }

    fn cancel(&mut self) {
        self.tools.cancel();
    }

    /// What the cursor (`pointer`, if any) is at in the viewport `rect`.
    fn cursor(&self, rect: Rect, pointer: Option<Pos2>) -> Cursor {
        // Not inside the expression below, which locks the session again.
        let scene = self.session().doc.scene().clone();
        Cursor {
            view: self.view(rect),
            scene,
            pointer: pointer.map(on_screen),
            inference: self.inference,
            hover: self.hover,
            body: self.hovered_body(),
            edge: self.hover_sharp,
            whole: self.takes_whole_body(),
            picks_color: self.modifiers.alt,
            entity: self.hovered_entity(),
            selection: self.selection.clone(),
        }
    }

    fn update_preview(&mut self, rect: Rect, pointer: Option<Pos2>) {
        let mut cursor = self.cursor(rect, pointer);
        self.tools.update_preview(&mut cursor);
        self.inference = cursor.inference;
    }

    /// A click at the current inference (`pointer` is the cursor, if any).
    fn click(&mut self, pointer: Option<Pos2>) {
        if self.chooses_cut_body() {
            return self.choose_cut_body();
        }
        let cursor = self.cursor(self.viewport_rect, pointer);
        let step = self.tools.click(&cursor);
        self.take(step);
    }

    /// Enter: the typed values.
    fn enter(&mut self) {
        let scene = self.session().doc.scene().clone();
        let step = self.tools.enter(&scene);
        self.take(step);
    }

    /// Does what a tool asks for.
    fn take(&mut self, step: Step) {
        match step {
            Step::Wait => {}
            Step::Say(text) => self.status = text,
            Step::Run(cmd) => {
                let copies = cmd.transform().is_some_and(|t| t.copy);
                let placed = matches!(cmd, Command::PlaceTemplate(_));
                if let Some(mut out) = self.execute(cmd)
                    && (copies || placed)
                {
                    // What became Faces of a Body cannot be selected.
                    let scene = self.session().doc.scene().clone();
                    out.created.retain(|id| scene.contains(*id));
                    self.selection = out.created;
                }
            }
            Step::Edges(cmd) => self.shape_edges(cmd),
            Step::Line { edge, end } => {
                let Some(out) = self.execute(edge) else {
                    return;
                };
                let closed = {
                    let session = self.session();
                    let sketch = &session.doc.scene().sketch;
                    let mut ids = out.created.iter().chain(&out.modified);
                    ids.any(|id| sketch.iter().any(|s| s.id == *id))
                };
                self.status = self.tools.line_drawn(end, closed).into();
            }
            Step::Guide { guide, done } => {
                if self.execute(guide).is_some() {
                    self.status = done;
                }
            }
            Step::Place { ids, face, onto } => self.place(ids, face, onto),
            Step::Select => {
                let ids: Vec<EntityId> = self.hovered_entity().into_iter().collect();
                let m = self.modifiers;
                if ids.is_empty() && self.open_group.is_some() && !m.command && !m.shift {
                    // A click outside the open Group closes it.
                    self.open(None);
                } else {
                    self.select(&ids, m);
                }
            }
            Step::Pin => self.pin_click(),
        }
    }

    /// The key and the button of Drop: the Drop tool, and a selection goes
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
        let replace = matches!(self.tools.pending, Some(Pending::Placed { revision: Some(r), .. })
            if r == self.session().doc.revision());
        if replace {
            self.session().doc.undo();
        }
        let cmd = Command::PlaceOnPlane(PlaceOnPlane {
            ids: ids.clone(),
            face,
            onto,
            back: self.tools.place_back,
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
        self.status = self.tools.placed(ids, face, onto, revision);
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
            let section = self.tools.section_view(scene);
            let section = section.as_ref();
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
                tr!(
                    "editing group {name} · Esc or a click outside leaves it",
                    name = name
                )
            }
            None => tr!("top level").into(),
        };
    }

    /// Esc inside a Group: close it and select it.
    fn leave_group(&mut self) {
        let Some(g) = self.open_group else { return };
        let parent = self.session().doc.scene().parent(g);
        self.open(parent);
        self.selection = vec![g];
    }

    /// Group: puts the selected Bodies and Groups into a new Group.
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
            self.status = tr!("select bodies or groups to group").into();
            return;
        }
        if let Some(out) = self.execute(Command::Group(MakeGroup { ids, name: None })) {
            self.selection = out.created;
        }
    }

    /// Ungroup: dissolves the selected Groups; their children become the selection.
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
            self.status = tr!("select a group to ungroup").into();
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
                self.status = tr!("ungrouped {n} ✔", n = groups.len());
            }
            Err(e) => self.status = failed(&Command::Ungroup(Ungroup { id: groups[0] }), &e),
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
            A::SetColor(id, color) => {
                let ids = self.with_selection(id);
                self.color_all(ids, color);
            }
            A::Repair(id) => self.repair(id),
            A::Separate(id) if self.selection.contains(&id) => self.separate_selection(),
            A::Separate(id) => self.separate(vec![id]),
            A::Convert(id, to) => {
                self.execute(Command::ConvertBody(ConvertBody { id, to }));
            }
            A::Drop { dragged, into } => {
                let ids = self.with_selection(dragged);
                self.execute(Command::SetGroup(SetGroup { ids, group: into }));
            }
        }
    }

    /// What an action on the entry `id` of the outliner is for: all selected
    /// Bodies and Groups if it is one of them, else only itself.
    fn with_selection(&self, id: EntityId) -> Vec<EntityId> {
        if !self.selection.contains(&id) {
            return vec![id];
        }
        let session = self.session();
        let scene = session.doc.scene();
        (self.selection.iter().copied())
            .filter(|id| scene.body(*id).is_some() || scene.group(*id).is_some())
            .collect()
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
            0 => tr!("nothing selected").into(),
            1 => tr!("1 selected[ · {delete} removes it][ · {move}/{rotate}/{scale} move, rotate or scale it]").into(),
            n => tr!(
                "{n} selected[ · {delete} removes them][ · {move}/{rotate}/{scale} move, rotate or scale them]",
                n = n
            ),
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

    // ---------- viewport ----------

    /// The camera on the viewport `rect`.
    fn view(&self, rect: Rect) -> View {
        View {
            camera: self.camera.clone(),
            min: on_screen(rect.min),
            size: on_screen(rect.size().to_pos2()),
        }
    }

    fn ray_at(&self, rect: Rect, pos: Pos2) -> Ray {
        self.view(rect).ray(on_screen(pos))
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
        let section = self.tools.section_view(scene);
        let section = section.as_ref();
        let hit = scene.pick_visible(ray, &[], section);
        let cut = match (hit, section) {
            (None, Some(s)) => scene.section_hit(ray, &[], s),
            _ => None,
        };
        (hit, cut)
    }

    fn mm_per_px(&self, rect: Rect, p: DVec3) -> f64 {
        self.view(rect).mm_per_px(p)
    }

    /// Moves the view as two fingers on a touchpad do, with the cursor at `p`.
    fn touchpad_moves(&mut self, ui: &egui::Ui, rect: Rect, p: Pos2, gestures: &[Gesture]) {
        let now = ui.input(|i| i.time);
        for gesture in gestures {
            match *gesture {
                Gesture::Zoom(apart) => {
                    let anchor = self.point_under(rect, p);
                    self.camera.zoom_to(1.0 / apart, anchor);
                }
                Gesture::Turn(angle) => {
                    let pivot = self.pivot_of_fingers(rect, p, now);
                    self.camera.turn_about(pivot, angle);
                }
            }
        }
        if self.touchpad.repeats_as_wheel() {
            return;
        }
        // As they come: egui would turn them aside with Shift and keep those with Ctrl.
        let line = ui.options(|o| o.input_options.line_scroll_speed);
        let wheel: Vec<(DVec2, Modifiers)> = ui.input(|i| {
            let moves = i.events.iter().filter_map(|e| match e {
                egui::Event::MouseWheel {
                    unit,
                    delta,
                    modifiers,
                    ..
                } => {
                    let px = match unit {
                        egui::MouseWheelUnit::Point => 1.0,
                        egui::MouseWheelUnit::Line => line,
                        egui::MouseWheelUnit::Page => rect.height(),
                    };
                    let d = DVec2::new(f64::from(delta.x), f64::from(delta.y)) * f64::from(px);
                    Some((d, *modifiers))
                }
                _ => None,
            });
            moves.filter(|(d, _)| *d != DVec2::ZERO).collect()
        });
        for (d, modifiers) in wheel {
            if modifiers.ctrl || modifiers.command {
                let anchor = self.point_under(rect, p);
                self.camera.zoom_to((-d.y * 0.005).exp(), anchor);
            } else if modifiers.shift {
                match self.pivot_of_fingers(rect, p, now) {
                    Some(pivot) => self.camera.orbit_about(pivot, d),
                    None => self.camera.orbit(d),
                }
            } else {
                self.camera.pan(d, f64::from(rect.height()));
            }
        }
    }

    /// The point under the cursor at `p`, which stays the same while the fingers go on.
    fn pivot_of_fingers(&mut self, rect: Rect, p: Pos2, now: f64) -> Option<DVec3> {
        let pivot = match self.finger_pivot {
            Some((at, last, pivot)) if at == p && now - last < 0.3 => pivot,
            _ => self.point_under(rect, p),
        };
        self.finger_pivot = Some((p, now, pivot));
        pivot
    }

    fn viewport_ui(&mut self, ui: &mut egui::Ui) {
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        // Behind the search for a command everything stays as it is.
        let paused = self.palette.is_some();
        self.end_pause(ui.ctx());
        let pointer = self.paused_pointer(response.hover_pos());
        self.pointer = pointer;

        // Navigation
        let (mut shift, scroll) = ui.input(|i| (i.modifiers.shift, i.smooth_scroll_delta.y));
        if response.drag_started_by(PointerButton::Middle) {
            self.orbit_pivot = response
                .interact_pointer_pos()
                .and_then(|p| self.point_under(rect, p));
        }
        if response.dragged_by(PointerButton::Middle) && !paused {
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
        let gestures = self.touchpad.take(self.settings.touchpad);
        let gestured = !gestures.is_empty();
        if self.settings.touchpad {
            if let (Some(p), false) = (pointer, paused) {
                self.touchpad_moves(ui, rect, p, &gestures);
            }
        } else if let (Some(p), true) = (pointer, scroll != 0.0 && !paused) {
            let anchor = self.point_under(rect, p);
            self.camera.zoom_to((-scroll as f64 * 0.002).exp(), anchor);
        }

        // Hover, inference and tool preview
        self.viewport_rect = rect;
        {
            let session = lock_session(&self.session);
            let scene = session.doc.scene();
            self.selection.retain(|id| scene.contains(*id));
            if self.open_group.is_some_and(|g| scene.group(g).is_none()) {
                self.open_group = None;
            }
        }
        self.sync_section();
        let (mut alt, now, other) = ui.input(|i| {
            // keys_down, unlike events, is not emptied by handle_keys. It
            // lacks C and V, which come as Copy and Paste.
            (
                i.modifiers.alt,
                i.time,
                i.modifiers.command
                    || i.modifiers.ctrl
                    || i.modifiers.shift
                    // Alt+Tab went to another window.
                    || !i.raw.focused
                    || i.keys_down.iter().any(|k| !is_modifier(*k))
                    || i.pointer.any_down()
                    || gestured
                    || i.events.iter().any(|e| {
                        matches!(
                            e,
                            egui::Event::Copy
                                | egui::Event::Cut
                                | egui::Event::Paste(_)
                                | egui::Event::PasteImage(_)
                                | egui::Event::PointerButton { .. }
                                | egui::Event::MouseWheel { .. }
                        )
                    }),
            )
        });
        // A short Alt tap (released without another key or a click) switches
        // the option of the tool. Held longer, Alt only suspends snapping.
        let tapped = match (alt, self.alt_tap) {
            (true, tap) => {
                let (since, alone) = tap.unwrap_or((now, true));
                self.alt_tap = Some((since, alone && !other && !paused));
                false
            }
            (false, tap) => {
                self.alt_tap = None;
                tap.is_some_and(|(since, alone)| alone && !other && now - since < TAP_SECONDS)
            }
        };
        if tapped && self.hotkeys_window.is_none() {
            let step = self.tools.alt_tap();
            self.take(step);
        }
        if let Some(pause) = self.pause.as_ref().filter(|_| paused) {
            (alt, shift) = (pause.modifiers.alt, pause.modifiers.shift);
        }
        if shift && self.tools.pending.is_some() {
            if self.tools.shift_lock.is_none() {
                self.tools.shift_lock = self.inference.and_then(|i| i.direction);
            }
        } else {
            self.tools.shift_lock = None;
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
            let section = self.tools.section_view(scene);
            let section = section.as_ref();
            let sight = Sight::new(scene, self.eye(), &project, &[], section);
            let (radius, sees) = (SNAP_RADIUS / 2.0, |p| sight.sees(p));
            edge_near(scene, &ray, &project, cursor, radius, section, &sees)
                .or_else(|| guide_near(scene, &ray, &project, cursor, radius, &sees))
        });
        self.hover_sharp = pointer.and_then(|p| self.sharp_edge_at(rect, p));
        let snap = self.settings.auto_snap && !alt;
        self.update_cut_material();
        // The section plane only snaps while it moves, and scaling by the
        // distance of the mouse never does.
        let scales_by = matches!(self.tools.pending, Some(Pending::ScaleBy { .. }));
        let snaps = !scales_by
            && self.tools.tool != ToolKind::Edges
            && (self.tools.tool != ToolKind::Section
                || self.tools.section_mode == SectionMode::Pins
                || matches!(
                    self.tools.pending,
                    Some(Pending::Section { tilt: false, .. })
                ));
        (self.inference, self.circle_centers) = match pointer {
            Some(p) if snaps => self.infer_at(rect, p, snap),
            _ => (None, Vec::new()),
        };
        self.pin_hover = pointer
            .filter(|_| {
                self.tools.tool == ToolKind::Section && self.tools.section_mode == SectionMode::Pins
            })
            .and_then(|p| self.pin_hover_at(&self.ray_at(rect, p)));
        self.update_preview(rect, pointer);

        // Clicks and selection rectangles
        self.modifiers = ui.input(|i| i.modifiers);
        if paused {
            self.modifiers = self.pause.as_ref().map_or(Modifiers::NONE, |p| p.modifiers);
            self.paint(ui, rect);
            return;
        }
        if response.clicked_by(PointerButton::Primary) && pointer.is_some() {
            self.click(pointer);
        }
        if response.double_clicked_by(PointerButton::Primary)
            && self.tools.tool == ToolKind::Select
            && let Some(id) = self.hovered_entity()
            && self.session().doc.scene().group(id).is_some()
        {
            self.open(Some(id));
        }
        if self.tools.tool == ToolKind::Select {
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

    /// World point to screen position inside `rect`; `None` behind the camera.
    fn projector(&self, rect: Rect) -> impl Fn(DVec3) -> Option<DVec2> + use<> {
        let m = self.camera.view_proj(self.view(rect).aspect());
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

    /// Where Bodies hide things from; `None` while they are transparent.
    fn eye(&self) -> Option<Eye> {
        (!self.transparent).then(|| self.camera.viewer())
    }

    /// The inference at `pos` and the centers of the circles under it.
    fn infer_at(&self, rect: Rect, pos: Pos2, snap: bool) -> (Option<Inference>, Vec<DVec3>) {
        let (constraint, start) = self.tools.constraint();
        let to_screen = self.projector(rect);
        // What is being moved is not there to snap to, unless a copy leaves it in place.
        let exclude: Vec<EntityId> = match self.tools.pending {
            Some(Pending::Move { .. }) if !self.tools.copy => {
                self.with_members(self.tools.targets.clone())
            }
            // The hidden Edges at the back of the Body lie behind the Face on
            // screen; snapping to them would hold the Face at its old size.
            Some(
                Pending::ScaleFace { face, .. }
                | Pending::Rotate {
                    face: Some(face), ..
                },
            ) => {
                let session = self.session();
                let body = session.doc.scene().body_of_face(face).map(|b| b.id);
                vec![body.unwrap_or(face)]
            }
            _ => Vec::new(),
        };
        let section = self.tools.section_view(self.session().doc.scene());
        let q = Query {
            ray: self.ray_at(rect, pos),
            cursor: DVec2::new(pos.x as f64, pos.y as f64),
            to_screen: &to_screen,
            radius_px: SNAP_RADIUS,
            start,
            constraint,
            snap,
            exclude: &exclude,
            section: section.as_ref(),
            cut: self.cut_material.as_ref().map(|(.., m)| m),
            eye: self.eye(),
        };
        let session = self.session();
        let scene = session.doc.scene();
        (infer(scene, &q), hovered_circle_centers(scene, &q))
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
            Ok(()) => tr!("deleted {n} ✔", n = ids.len()),
            Err(e) => failed(&Command::Delete(Delete { id: ids[0] }), e),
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
            self.status = tr!("no guides").into();
            return;
        }
        let result = self.session().doc.transaction(|d| {
            for &id in &ids {
                d.execute(&Command::Delete(Delete { id }))?;
            }
            Ok(())
        });
        self.status = match result {
            Ok(()) if ids.len() == 1 => tr!("deleted 1 guide ✔").into(),
            Ok(()) => tr!("deleted {n} guides ✔", n = ids.len()),
            Err(e) => failed(&Command::Delete(Delete { id: ids[0] }), e),
        };
    }

    /// Starts or stops the MCP server, now and for the next runs.
    fn let_agents_connect(&mut self, on: bool) {
        self.settings.mcp = on;
        match on {
            true => self.mcp.restart(&self.session, false),
            false => self.mcp.stop(),
        }
        self.status = match self.settings.save() {
            Ok(()) if on => tr!("agents can connect").into(),
            Ok(()) => tr!("agents can no longer connect").into(),
            Err(e) => tr!(
                "agents switched, but the setting was not saved: {error}",
                error = lang::message(e)
            ),
        };
    }

    fn agent_menu(&mut self, ui: &mut egui::Ui) {
        if !self.mcp.options.enabled {
            chrome::flush(ui, |ui| {
                ui.label(tr!("MCP server is off (started with --no-mcp)"))
            });
            return;
        }
        let mut on = self.settings.mcp;
        let switch = chrome::flush(ui, |ui| ui.checkbox(&mut on, tr!("Let agents connect")));
        let tip = tr!("Off: no agent can connect, and those connected are cut off");
        if switch.on_hover_text(tip).clicked() {
            self.do_item(Item::LetAgents, ui.ctx());
        }
        match &self.mcp.server {
            None => return,
            Some(Ok(server)) => {
                let text = tr!("MCP server: {url}", url = server.url());
                chrome::flush(ui, |ui| ui.label(text));
            }
            Some(Err(e)) => {
                let text = lang::message(e);
                chrome::flush(ui, |ui| ui.colored_label(egui::Color32::RED, text));
            }
        }
        let command = self.mcp.claude_command().is_some();
        if command && ui.button(tr!("Copy Claude Code command")).clicked() {
            self.do_item(Item::CopyCommand, ui.ctx());
        }
        if self.mcp.token.is_some() && ui.button(tr!("Copy token")).clicked() {
            self.do_item(Item::CopyToken, ui.ctx());
        }
        if ui
            .button(tr!("New token"))
            .on_hover_text(tr!("Disconnects agents that use the old token"))
            .clicked()
        {
            self.do_item(Item::NewToken, ui.ctx());
        }
    }

    fn copy_agent_command(&mut self, ctx: &egui::Context) {
        if let Some(cmd) = self.mcp.claude_command() {
            ctx.copy_text(cmd);
            self.status = tr!("copied: run it in a terminal to connect Claude Code").into();
        }
    }

    fn copy_agent_token(&mut self, ctx: &egui::Context) {
        if let Some(token) = &self.mcp.token {
            ctx.copy_text(token.clone());
            self.status = tr!("token copied").into();
        }
    }

    fn new_agent_token(&mut self) {
        self.mcp.restart(&self.session, true);
        self.status = tr!("new MCP token; reconnect your agents").into();
    }
}

/// Says that `cmd` did not work, and why.
fn failed(cmd: &Command, why: impl std::fmt::Display) -> String {
    format!("{}: {}", lang::translate(cmd.name()), lang::message(why))
}

fn axis_name(axis: Axis) -> &'static str {
    match axis {
        Axis::X => tr!("red (X)"),
        Axis::Y => tr!("green (Y)"),
        Axis::Z => tr!("blue (Z)"),
    }
}

/// A position on screen as the tools take it.
fn on_screen(p: Pos2) -> DVec2 {
    DVec2::new(p.x as f64, p.y as f64)
}

impl eframe::App for CadgetApp {
    fn raw_input_hook(&mut self, _: &egui::Context, input: &mut egui::RawInput) {
        // Pictures look the same whether or not the desktop gave the window the focus.
        if self.devshot.is_some() {
            input.focused = true;
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.poll_dialog(ui.ctx(), frame);
        self.poll_drop(ui.ctx());
        self.poll_import(ui.ctx());
        self.poll_work(ui.ctx());
        self.check_unrepaired();
        self.poll_updates(ui.ctx());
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
                .unwrap_or_else(|| tr!("untitled").into());
            format!("Cadget — {name}{}", if s.is_dirty() { " •" } else { "" })
        };
        ui.ctx()
            .send_viewport_cmd(egui::ViewportCommand::Title(title));
        // A text field (renaming in the outliner) gets the keys first.
        self.poll_close(ui.ctx());
        self.track_keys(ui.ctx());
        if self.unsaved.is_some() {
            self.close_palette(ui.ctx());
        }
        if self.unsaved.is_none() && !self.asks_about_updates() {
            if self.hotkeys_window.is_some() {
                self.capture_key(ui.ctx());
            } else if self.palette.is_some() {
                self.palette_keys(ui.ctx());
            } else if self.parts_question.is_none()
                && self.template_question.is_none()
                && !ui.ctx().egui_wants_keyboard_input()
            {
                self.handle_keys(ui.ctx());
            }
        }

        egui::CentralPanel::no_frame().show(ui, |ui| self.viewport_ui(ui));
        self.chrome(ui.ctx());
        self.updates_ui(ui.ctx());
        self.export_warning_ui(ui.ctx());
        self.parts_question_ui(ui.ctx());
        self.unsaved_ui(ui.ctx());
        self.licenses_ui(ui.ctx());
        self.hotkeys_ui(ui.ctx());
        self.template_question_ui(ui.ctx());
        self.palette_ui(ui.ctx());
        self.remember_file();
    }

    fn on_exit(&mut self) {
        self.updates.stop();
    }
}

#[cfg(test)]
mod flows;
#[cfg(test)]
mod german;
#[cfg(test)]
mod testing;

#[cfg(test)]
mod tests {
    use super::*;

    /// A character the fonts lack shows as an empty box.
    #[test]
    fn the_fonts_have_every_character_the_app_shows() {
        let sources = [
            include_str!("app.rs"),
            include_str!("app/chrome.rs"),
            include_str!("app/edges.rs"),
            include_str!("app/files.rs"),
            include_str!("app/keys.rs"),
            include_str!("app/paint.rs"),
            include_str!("app/palette.rs"),
            include_str!("app/repair.rs"),
            include_str!("app/section.rs"),
            include_str!("app/thread.rs"),
            include_str!("app/updates.rs"),
            include_str!("app/templates.rs"),
            include_str!("dialog.rs"),
            include_str!("hotkeys.rs"),
            include_str!("import.rs"),
            include_str!("outliner.rs"),
            include_str!("recent.rs"),
            include_str!("templates.rs"),
            include_str!("tools.rs"),
            include_str!("updates.rs"),
            include_str!("lang.rs"),
        ];
        let german = crate::lang::german_files();
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        // Fonts are there from the first frame on.
        let mut out = ctx.run_ui(egui::RawInput::default(), |_| {});
        out.textures_delta.clear();
        let code = sources.into_iter().chain(german).flat_map(str::lines);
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
}
