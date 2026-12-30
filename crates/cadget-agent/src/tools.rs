//! Transport-independent agent tools.
//!
//! Every Command becomes a tool with the Command's own schema. Extra tools
//! read the scene, undo/redo, run several Commands as one Transaction, and
//! save or export files.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};

use cadget_core::outline::Outline;
use cadget_core::{Command, Document, Scene};
use cadget_io::{IoError, TemplateFolder};
use serde_json::{Value, json};

/// The document an agent (and the app) works on, plus the file it belongs to.
#[derive(Clone)]
pub struct Session {
    /// Differs between sessions, but not between copies of one: opening
    /// another file starts a new session.
    id: u64,
    pub doc: Document,
    pub path: Option<PathBuf>,
    /// The Document revision last saved or opened, for unsaved-changes tracking.
    pub saved: u64,
}

impl Default for Session {
    fn default() -> Self {
        Session::opened(Scene::default(), None)
    }
}

/// Locks a shared session. One left by a panic goes on being used: a
/// Document rolls back what a panic interrupts.
pub fn lock_session(session: &Mutex<Session>) -> MutexGuard<'_, Session> {
    session.lock().unwrap_or_else(|e| e.into_inner())
}

impl Session {
    /// A session on an already loaded scene from `path`.
    pub fn opened(scene: Scene, path: Option<PathBuf>) -> Self {
        static LAST_ID: AtomicU64 = AtomicU64::new(0);
        Session {
            id: LAST_ID.fetch_add(1, Ordering::Relaxed),
            saved: 0,
            doc: Document::from_scene(scene),
            path,
        }
    }

    /// Tells this session from those of other projects, for [`run_detached_in`].
    pub fn id(&self) -> u64 {
        self.id
    }

    /// True if the scene differs from the last saved or opened one.
    pub fn is_dirty(&self) -> bool {
        self.doc.revision() != self.saved
    }

    /// Saves to `path`, or to the session's own file if `None`.
    pub fn save(&mut self, path: Option<PathBuf>) -> Result<PathBuf, String> {
        let path = path
            .or_else(|| self.path.clone())
            .ok_or("no path given and the session has no file")?;
        cadget_io::write_file(&path, |w| cadget_io::save_project(self.doc.scene(), w))
            .map_err(|e| e.to_string())?;
        self.saved = self.doc.revision();
        self.path = Some(path.clone());
        Ok(path)
    }

    /// Opens `path` if it exists, otherwise starts empty and saves there later.
    pub fn open_or_new(path: PathBuf) -> Result<Self, String> {
        let scene = if path.exists() {
            let f = File::open(&path).map_err(|e| e.to_string())?;
            cadget_io::load_project(f).map_err(|e| e.to_string())?
        } else {
            Scene::default()
        };
        Ok(Session::opened(scene, Some(path)))
    }
}

static TEMPLATES: OnceLock<TemplateFolder> = OnceLock::new();

/// Says once, when the program starts, where the user's templates are.
/// Without it agents only see those that come with Cadget.
pub fn set_template_folder(folder: TemplateFolder) {
    let _ = TEMPLATES.set(folder);
}

/// The templates: the outlines that come with Cadget, and the user's own.
fn list_templates() -> Result<Value, String> {
    let outlines: Vec<Value> = (Outline::ALL.iter())
        .map(|o| json!({ "outline": o, "place_with": "draw_outline" }))
        .collect();
    let files = match TEMPLATES.get() {
        Some(folder) => folder.files().map_err(|e| e.to_string())?,
        None => Vec::new(),
    };
    let saved: Vec<Value> = files
        .iter()
        .map(|f| match f.load() {
            Ok(scene) => {
                let ids: Vec<_> = (scene.bodies.iter().map(|b| b.id))
                    .chain(scene.sketch.iter().map(|s| s.id))
                    .chain(scene.edges.iter().map(|e| e.id))
                    .collect();
                let size = cadget_core::measure::bounds(&scene, &ids)
                    .map(|(lo, hi)| (hi - lo).to_array().map(|x| (x * 1e4).round() / 1e4));
                json!({
                    "name": f.name,
                    "place_with": "place_template",
                    "size": size,
                    "bodies": scene.bodies.len(),
                    "sketch_faces": scene.sketch.len(),
                })
            }
            Err(e) => json!({ "name": f.name, "error": e.to_string() }),
        })
        .collect();
    Ok(json!({ "come_with_cadget": outlines, "saved_by_user": saved }))
}

/// Puts what is in the template it names into a place_template Command.
fn with_template(mut cmd: Command) -> Result<Command, String> {
    if let Command::PlaceTemplate(c) = &mut cmd {
        let find = |folder: &TemplateFolder| folder.find(&c.name).map_err(|e| e.to_string());
        let file = (TEMPLATES.get().map(find).transpose()?.flatten())
            .ok_or_else(|| format!("no template '{}', see list_templates", c.name))?;
        let scene = file
            .load()
            .map_err(|e| format!("template '{}': {e}", c.name))?;
        c.content = Some(std::sync::Arc::new(scene));
    }
    Ok(cmd)
}

/// What a tool returns: JSON for the agent, or an image to look at.
#[derive(Clone, Debug, PartialEq)]
pub enum ToolOutput {
    Json(Value),
    Png(Vec<u8>),
}

impl ToolOutput {
    /// The JSON payload; panics for images. Convenient in tests.
    pub fn json(self) -> Value {
        match self {
            ToolOutput::Json(v) => v,
            ToolOutput::Png(_) => panic!("tool returned an image"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct ToolDef {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

fn tool(name: &str, description: &str, input_schema: Value) -> ToolDef {
    ToolDef {
        name: name.into(),
        description: description.into(),
        input_schema,
    }
}

pub fn tool_defs() -> Vec<ToolDef> {
    let mut out: Vec<ToolDef> = Command::specs()
        .into_iter()
        .map(|s| ToolDef {
            name: s.name.into(),
            description: s.description,
            input_schema: s.params_schema,
        })
        .collect();
    let commands_item = json!({
        "type": "object",
        "description": "A command: {\"command\": <tool name>, ...its arguments}",
        "properties": { "command": { "type": "string", "enum": Command::specs().iter().map(|s| s.name).collect::<Vec<_>>() } },
        "required": ["command"]
    });
    out.extend([
        tool(
            "get_scene",
            "Describe the scene: units, sketch faces, loose edges, bodies with ids, volume, bounds, manifold state and every face (id, normal, vertices), the Group a body is in and whether it is hidden, groups (id, name, children) and guides (id, point, direction for guide lines) if any. Call this before referring to ids.",
            json!({ "type": "object", "properties": {} }),
        ),
        tool(
            "measure",
            "Measure the straight distance between two points in mm, and the difference to - from per axis. Changes nothing.",
            json!({ "type": "object", "properties": {
                "from": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3, "description": "[x, y, z] in mm" },
                "to": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3, "description": "[x, y, z] in mm" }
            }, "required": ["from", "to"] }),
        ),
        tool(
            "run_commands",
            "Run several commands in order as ONE undo step. If any fails, none is applied. Prefer this for multi-step changes. \
A string \"$N\" in place of an id means the first id created by command N of this list, e.g. \
[{\"command\":\"draw_rectangle\",...}, {\"command\":\"push_pull\",\"face\":\"$0\",\"distance\":10}].",
            json!({ "type": "object", "properties": { "commands": { "type": "array", "items": commands_item } }, "required": ["commands"] }),
        ),
        tool(
            "render_view",
            "Render the scene to a PNG image so you can check your work visually. Edges are dark lines, the ground grid lies on z = 0 (X axis red, Y green, Z blue).",
            json!({ "type": "object", "properties": {
                "view": { "type": "string", "enum": ["iso", "front", "back", "left", "right", "top", "bottom"], "description": "Viewing direction (default iso)" },
                "width": { "type": "integer", "minimum": 64, "maximum": 2048, "description": "Pixels (default 800)" },
                "height": { "type": "integer", "minimum": 64, "maximum": 2048, "description": "Pixels (default 600)" },
                "transparent": { "type": "boolean", "description": "See through bodies: glass faces, hidden edges faint. Shows cavities and bodies inside others (default false)" },
                "section": { "type": "object", "description": "Show only one side of a plane: hides everything on the side the normal points to and fills the material it passes through in its own colour. Shows wall thicknesses and cavities; changes no body (use cut for that). Pick a view that looks at the cut, e.g. normal [0, -1, 0] with view front", "properties": {
                    "point": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3, "description": "[x, y, z] in mm on the plane" },
                    "normal": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3, "description": "Towards the hidden side (default [0, 0, 1])" }
                }, "required": ["point"] }
            } }),
        ),
        tool(
            "import_stl",
            "Import an STL file (binary or ASCII, in mm) as a new body, cleaned up like import_mesh. It is placed on the ground (lowest point at z = 0, centred on the origin in x and y) unless keep_position is true, and becomes an Editable Body for angular closed parts or a Mesh Body for organic or open meshes (kind \"mesh\" in get_scene). Returns the new body's id as created.",
            json!({ "type": "object", "properties": {
                "path": { "type": "string", "description": "The .stl file" },
                "name": { "type": "string", "description": "Body name (default: the file name)" },
                "keep_position": { "type": "boolean", "description": "Keep the file's coordinates (default false)" },
                "kind": { "type": "string", "enum": ["auto", "editable", "mesh"], "description": "Default auto" },
                "separate": { "type": "boolean", "description": "If the file holds several closed parts, make a body of each, in a group with the name, like separate; created then lists the group first (default false: one body)" }
            }, "required": ["path"] }),
        ),
        tool(
            "import_3mf",
            "Import a 3MF file with its units, names, places and colors. Every object becomes a body, or a group if it has several parts. All of it together is placed on the ground (lowest point at z = 0, centred on the origin in x and y) unless keep_position is true. Files of slicers: filaments become colors, negative volumes are subtracted from the parts of their object (hidden if that fails), modifiers and supports become hidden bodies, print settings are left out. Returns the new top-level bodies and groups as created; get_scene shows what is in them.",
            json!({ "type": "object", "properties": {
                "path": { "type": "string", "description": "The .3mf file" },
                "name": { "type": "string", "description": "Name for what has none in the file (default: the file name)" },
                "keep_position": { "type": "boolean", "description": "Keep the file's coordinates (default false)" },
                "separate": { "type": "boolean", "description": "If a single mesh holds several closed parts, make a body of each, in a group with its name, like separate (default false)" }
            }, "required": ["path"] }),
        ),
        tool(
            "list_templates",
            "List the templates: outlines that come with Cadget (hexagon for nuts, slot, keyhole and so on, each with its sizes in mm, here common ones; draw them in any size with draw_outline) and what the user has saved, with its size [x, y, z] in mm (put it into the scene with place_template). Only the user can save, rename and delete templates.",
            json!({ "type": "object", "properties": {} }),
        ),
        tool("undo", "Undo the last change.", json!({ "type": "object", "properties": {} })),
        tool("redo", "Redo the last undone change.", json!({ "type": "object", "properties": {} })),
        tool(
            "save",
            "Save the project as a .cadget file. Without a path, saves to the file the session was opened with.",
            json!({ "type": "object", "properties": { "path": { "type": "string" } } }),
        ),
        tool(
            "export_stl",
            "Export all visible bodies as an STL file in millimetres (hidden ones are left out). Fails if a visible body is not manifold, naming the problem, unless force is true; then the problems come back as warnings. Prefer repair before forcing.",
            json!({ "type": "object", "properties": {
                "path": { "type": "string", "description": "Target .stl path" },
                "force": { "type": "boolean", "description": "Export even if bodies are not manifold (default false)" },
                "ascii": { "type": "boolean", "description": "ASCII instead of binary STL (default false)" }
            }, "required": ["path"] }),
        ),
        tool(
            "export_3mf",
            "Export all visible bodies as a 3MF file in millimetres (hidden ones are left out). Prefer it to export_stl: slicers read the unit, the names and separate bodies from it. A top-level group becomes one object with a named part per body in it, also for bodies in nested groups; every other body becomes an object of its own. So group bodies that belong together, such as a part and its inlay, before exporting. Bodies that are not manifold are treated as by export_stl.",
            json!({ "type": "object", "properties": {
                "path": { "type": "string", "description": "Target .3mf path" },
                "force": { "type": "boolean", "description": "Export even if bodies are not manifold (default false)" }
            }, "required": ["path"] }),
        ),
    ]);
    out
}

/// Replaces string values `"$N"` by the first id created by command N.
fn resolve_refs(v: &Value, outcomes: &[cadget_core::Outcome]) -> Result<Value, String> {
    Ok(match v {
        Value::String(s) if s.starts_with('$') => {
            let n: usize = s[1..].parse().map_err(|_| format!("bad reference '{s}'"))?;
            let id = outcomes
                .get(n)
                .ok_or_else(|| format!("'{s}' refers to a command that has not run yet"))?
                .created
                .first()
                .ok_or_else(|| format!("command {n} created nothing for '{s}' to refer to"))?;
            json!(id)
        }
        Value::Object(o) => Value::Object(
            o.iter()
                .map(|(k, v)| Ok((k.clone(), resolve_refs(v, outcomes)?)))
                .collect::<Result<_, String>>()?,
        ),
        Value::Array(a) => Value::Array(
            a.iter()
                .map(|v| resolve_refs(v, outcomes))
                .collect::<Result<_, _>>()?,
        ),
        other => other.clone(),
    })
}

/// A point argument `[x, y, z]`.
fn point_arg(args: &Value, key: &str) -> Result<glam::DVec3, String> {
    let p: [f64; 3] = args
        .get(key)
        .cloned()
        .and_then(|v| serde_json::from_value(v).ok())
        .ok_or_else(|| format!("'{key}' must be [x, y, z]"))?;
    Ok(glam::DVec3::from_array(p))
}

fn path_arg(args: &Value, key: &str) -> Option<PathBuf> {
    args.get(key).and_then(Value::as_str).map(PathBuf::from)
}

/// Runs `f` on a copy of the session without holding its lock, so long work
/// (an import, a boolean of large meshes) does not stall whoever else uses
/// the session, such as the app's window. The copy, with the caches of its
/// new meshes warmed, replaces the session if that did not change in the
/// meantime; otherwise `f` runs again, on the session itself, under the lock.
/// If another project was opened or started in the meantime, `f` does not run
/// again, because its ids mean something else there: its result is dropped and
/// `Err` says so.
///
/// Detached calls take turns (one process has one session), so a client that
/// sends a change and then a read without waiting sees the change, as when
/// calls held the lock throughout. Only the session's other users, such as
/// the window, go on meanwhile. `f` must not call `run_detached` itself.
pub fn run_detached<T>(
    session: &Mutex<Session>,
    f: impl FnMut(&mut Session) -> T,
) -> Result<T, String> {
    detached(session, None, f)
}

/// [`run_detached`] for work that was started in the session with the given
/// [`Session::id`], perhaps a while ago: `f` does not run at all if another
/// project has been opened or started since.
pub fn run_detached_in<T>(
    session: &Mutex<Session>,
    id: u64,
    f: impl FnMut(&mut Session) -> T,
) -> Result<T, String> {
    detached(session, Some(id), f)
}

fn detached<T>(
    session: &Mutex<Session>,
    id: Option<u64>,
    mut f: impl FnMut(&mut Session) -> T,
) -> Result<T, String> {
    const ANOTHER: &str =
        "another project was opened or started meanwhile, so nothing was changed in it";
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let state = |s: &Session| (s.doc.revision(), s.saved, s.path.clone());
    let mut copy = lock_session(session).clone();
    if id.is_some_and(|id| id != copy.id) {
        return Err(ANOTHER.into());
    }
    let base = state(&copy);
    let before = copy.doc.scene().clone();
    let out = f(&mut copy);
    for b in copy.doc.scene().bodies_changed_since(&before) {
        b.cached().warm();
    }
    let mut s = lock_session(session);
    if s.id != copy.id {
        return Err(ANOTHER.into());
    }
    if state(&s) == base {
        *s = copy;
        return Ok(out);
    }
    let before = s.doc.scene().clone();
    let out = f(&mut s);
    cadget_core::cache::warm_in_background(s.doc.scene().bodies_changed_since(&before));
    Ok(out)
}

/// Executes one tool call. `Err` carries a message meant for the agent.
pub fn call_tool(session: &mut Session, name: &str, args: Value) -> Result<ToolOutput, String> {
    if name == "render_view" {
        return render_view(session, &args).map(ToolOutput::Png);
    }
    call_json_tool(session, name, args).map(ToolOutput::Json)
}

/// Renders `scene` as `render_view` would; usable without holding a session lock.
pub fn render_scene_view(scene: &Scene, args: &Value) -> Result<Vec<u8>, String> {
    render_view(&Session::opened(scene.clone(), None), args)
}

fn render_view(session: &Session, args: &Value) -> Result<Vec<u8>, String> {
    // So that the picture shows where a surface passes through itself.
    for b in session.doc.scene().visible_bodies() {
        b.cached().report();
    }
    use cadget_render::{Camera, StandardView};
    let view = match args.get("view").and_then(Value::as_str).unwrap_or("iso") {
        "iso" => StandardView::Iso,
        "front" => StandardView::Front,
        "back" => StandardView::Back,
        "left" => StandardView::Left,
        "right" => StandardView::Right,
        "top" => StandardView::Top,
        "bottom" => StandardView::Bottom,
        other => return Err(format!("unknown view '{other}'")),
    };
    let dim = |k: &str, d: u64| {
        args.get(k)
            .and_then(Value::as_u64)
            .unwrap_or(d)
            .clamp(64, 2048) as u32
    };
    let transparent = match args.get("transparent") {
        None | Some(Value::Null) => false,
        Some(v) => v.as_bool().ok_or("'transparent' must be true or false")?,
    };
    let section = match args.get("section") {
        None | Some(Value::Null) => None,
        Some(s) => {
            let normal = match s.get("normal") {
                None | Some(Value::Null) => glam::DVec3::Z,
                Some(_) => point_arg(s, "normal")?,
            };
            let section = cadget_core::section::Section::new(point_arg(s, "point")?, normal);
            Some(section.ok_or("section: 'normal' must not be zero")?.into())
        }
    };
    let scene = session.doc.scene();
    let mut camera = Camera::default();
    camera.set_view(view);
    let pts = scene
        .bodies
        .iter()
        .flat_map(|b| b.mesh.vertices.iter().copied())
        .chain(scene.sketch.iter().flat_map(|s| s.outline.iter().copied()))
        .chain(scene.edges.iter().flat_map(|e| [e.a, e.b]));
    let (mut lo, mut hi) = (glam::DVec3::INFINITY, glam::DVec3::NEG_INFINITY);
    for p in pts {
        lo = lo.min(p);
        hi = hi.max(p);
    }
    if lo.x.is_finite() {
        camera.frame(lo, hi);
    }
    cadget_render::render_png(
        scene,
        &camera,
        [dim("width", 800), dim("height", 600)],
        cadget_render::ViewOptions {
            grid: true,
            transparent,
            section,
        },
    )
}

fn call_json_tool(session: &mut Session, name: &str, args: Value) -> Result<Value, String> {
    let doc = &mut session.doc;
    match name {
        "get_scene" => Ok(doc.scene().summary()),
        "measure" => {
            let delta = point_arg(&args, "to")? - point_arg(&args, "from")?;
            Ok(json!({ "distance": delta.length(), "delta": delta.to_array() }))
        }
        "list_templates" => list_templates(),
        "undo" => Ok(json!({ "undone": doc.undo() })),
        "redo" => Ok(json!({ "redone": doc.redo() })),
        "run_commands" => {
            let list = args
                .get("commands")
                .and_then(Value::as_array)
                .ok_or("'commands' must be an array")?
                .clone();
            let outcomes = doc
                .transaction(|d| {
                    let mut outcomes: Vec<cadget_core::Outcome> = Vec::new();
                    for (i, raw) in list.iter().enumerate() {
                        let fail = |msg: String| {
                            cadget_core::CommandError::Invalid(format!("command {i}: {msg}"))
                        };
                        let resolved = resolve_refs(raw, &outcomes).map_err(fail)?;
                        let cmd: Command =
                            serde_json::from_value(resolved).map_err(|e| fail(e.to_string()))?;
                        let cmd = with_template(cmd).map_err(fail)?;
                        outcomes.push(
                            d.execute(&cmd)
                                .map_err(|e| fail(format!("{} {e}", cmd.name())))?,
                        );
                    }
                    Ok(outcomes)
                })
                .map_err(|e| e.to_string())?;
            Ok(json!({ "outcomes": outcomes }))
        }
        "save" => {
            let path = session.save(path_arg(&args, "path"))?;
            Ok(json!({ "saved": path }))
        }
        "import_stl" | "import_3mf" => {
            let path = path_arg(&args, "path").ok_or("'path' is required")?;
            let given = args.get("name").and_then(Value::as_str);
            let file_name = || path.file_stem().map(|s| s.to_string_lossy().into_owned());
            let name_of_all = (given.map(str::to_string))
                .or_else(file_name)
                .unwrap_or_else(|| "Imported body".into());
            let flag = |key: &str| args.get(key).and_then(Value::as_bool).unwrap_or(false);
            let (keep_position, separate) = (flag("keep_position"), flag("separate"));
            let f = File::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let f = std::io::BufReader::new(f);
            if name == "import_3mf" {
                let mut file = cadget_io::read_3mf(f, &name_of_all).map_err(|e| e.to_string())?;
                file.set_separate(separate);
                let added = file.add(doc, keep_position).map_err(|e| e.to_string())?;
                let mut out = json!({ "created": added.top });
                for (key, n) in [
                    ("negative_volumes_subtracted", added.subtracted),
                    ("negative_volumes_hidden", added.not_subtracted),
                    ("slicer_parts_hidden", added.aside),
                ] {
                    if n > 0 {
                        out[key] = n.into();
                    }
                }
                if file.simplified {
                    out["note"] = "finely painted triangles have their main color".into();
                }
                return Ok(out);
            }
            let mut mesh = cadget_io::import_stl(f, &name_of_all).map_err(|e| e.to_string())?;
            mesh.keep_position = keep_position;
            mesh.separate = separate;
            if let Some(k) = args.get("kind") {
                mesh.kind = serde_json::from_value(k.clone()).map_err(|e| format!("kind: {e}"))?;
            }
            let outcome = doc.execute(&Command::ImportMesh(mesh));
            let outcome = outcome.map_err(|e| e.to_string())?;
            Ok(serde_json::to_value(outcome).expect("outcome serializes"))
        }
        "export_stl" | "export_3mf" => {
            let path = path_arg(&args, "path").ok_or("'path' is required")?;
            let force = args.get("force").and_then(Value::as_bool).unwrap_or(false);
            let problems = cadget_io::export_problems(doc.scene());
            if !force && !problems.is_empty() {
                let list: Vec<String> = problems
                    .iter()
                    .map(|p| format!("'{}': {}", p.body, p.issue))
                    .collect();
                return Err(format!(
                    "not manifold, would not print: {}. Use repair, or export with force: true",
                    list.join("; ")
                ));
            }
            let mut out = if name == "export_3mf" {
                export_3mf(doc.scene(), &path)
            } else {
                let ascii = args.get("ascii").and_then(Value::as_bool).unwrap_or(false);
                export_stl(doc.scene(), &path, ascii)
            }
            .map_err(|e| e.to_string())?;
            if name == "export_stl" && doc.scene().visible_bodies().any(|b| b.colors() != [None]) {
                out["note"] = "STL has no colors; export_3mf keeps them".into();
            }
            if !problems.is_empty() {
                out["warnings"] = problems
                    .iter()
                    .map(|p| json!({ "body": p.body, "issue": p.issue }))
                    .collect();
            }
            Ok(out)
        }
        _ => {
            let cmd = Command::from_call(name, args).map_err(|e| e.to_string())?;
            let cmd = with_template(cmd)?;
            let outcome = doc.execute(&cmd).map_err(|e| e.to_string())?;
            Ok(serde_json::to_value(outcome).expect("outcome serializes"))
        }
    }
}

fn export_stl(scene: &Scene, path: &Path, ascii: bool) -> Result<Value, IoError> {
    let mesh = cadget_io::scene_to_mesh(scene, true)?;
    cadget_io::write_file(path, |w| match ascii {
        true => cadget_io::write_stl_ascii(&mesh, w),
        false => cadget_io::write_stl_binary(&mesh, w),
    })?;
    Ok(json!({ "exported": path, "triangles": mesh.triangles.len(), "volume_mm3": mesh.volume() }))
}

fn export_3mf(scene: &Scene, path: &Path) -> Result<Value, IoError> {
    let mut written = cadget_io::Written::default();
    cadget_io::write_file(path, |w| {
        written = cadget_io::write_3mf(scene, true, w)?;
        Ok::<_, IoError>(())
    })?;
    let volume: f64 = scene.visible_bodies().map(|b| b.cached().volume()).sum();
    Ok(
        json!({ "exported": path, "objects": written.objects, "triangles": written.triangles, "volume_mm3": volume }),
    )
}
