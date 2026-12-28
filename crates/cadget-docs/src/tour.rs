//! A tour: a Markdown file whose `##` sections are the steps of building a
//! model. A step may hold one code block marked `cadget`, a JSON object (see
//! [`Plan`]) that says what the reader does in the app and what comes of it.
//!
//! In another language a tour has only its texts (see [`translate`]).

use std::collections::BTreeMap;

use cadget_core::command::{AddGuide, Cut};
use cadget_core::mesh::polygon_normal;
use cadget_core::outline::Outline;
use cadget_core::section::Section;
use cadget_core::triangulate::{plane_basis, point_in_polygon};
use cadget_core::{Body, Command, DVec3, Document, EntityId, Face, Scene};
use cadget_render::{Icon, TOOLS, Tool};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::lang::Lang;

/// How far a point named in a tour may lie off the Face it is meant to be on.
const ON_FACE: f64 = 1e-3;

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Plan {
    /// What the reader does, in order.
    pub play: Vec<Move>,
    /// A standard view: iso (default), front, back, left, right, top, bottom.
    pub view: Option<String>,
    /// Starts with the section view as the step before left it.
    pub keep_section: bool,
}

/// One thing done in the app: exactly one of `tool`, `button`, `key`, `click`
/// and `type`, and what it does to the model, if anything.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Move {
    /// Press the key of a tool, named as in the toolbar. A step starts with Select.
    pub tool: Option<String>,
    /// Click a button on the card below the toolbar (see [`CARDS`]).
    pub button: Option<String>,
    /// Press a key that is not a tool's, e.g. "O" or "Ctrl+Z".
    pub key: Option<String>,
    /// Click this point of the model.
    pub click: Option<[f64; 3]>,
    /// The click selects one more, with Ctrl held.
    pub ctrl: bool,
    /// Type this value and press Enter.
    #[serde(rename = "type")]
    pub typed: Option<String>,
    /// What to tell the reader; needed for `key` and `click`.
    pub say: Option<String>,
    /// The click sets a pin for the next cut, on the section plane.
    pub pin: bool,
    /// The snap marker the app shows at the clicked point, e.g. "Center".
    pub snap: Option<String>,

    /// A Command as agents send it. In place of an id, `"face@x,y,z"` means
    /// the Face at that point and `"body@x,y,z"` the Body that has it, or, in
    /// a section view, whose cut material is there (the innermost one).
    pub run: Option<Value>,
    /// Take back this many changes.
    pub undo: usize,
    /// Shows the model cut open from here to the end of the step, or until it is cut.
    pub section: Option<SectionAt>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SectionAt {
    pub point: [f64; 3],
    /// Towards the hidden side.
    pub normal: [f64; 3],
    /// The Bodies it opens, as `"body@x,y,z"`; the others stay whole. Without
    /// any, those of the section before, or the only one there is.
    #[serde(default)]
    pub bodies: Vec<String>,
}

/// A section view that is on, with the Bodies it opens.
type Opened = (SectionAt, Vec<EntityId>);

/// The card the app shows below the toolbar while a tool is in hand: its
/// buttons, and which of them is on at first, if any.
pub const CARDS: [(Icon, &[&str], &str); 7] = [
    (
        Icon::Boolean,
        &["Union", "Subtract", "Intersect"],
        "Subtract",
    ),
    (Icon::Scale, &["Whole", "Face"], "Whole"),
    (
        Icon::Section,
        &["Move", "Tilt", "Pins", "Flip", "Cut", "Keep open", "Close"],
        "Move",
    ),
    (
        Icon::Templates,
        &[
            "Hexagon",
            "Slot",
            "Rounded rectangle",
            "Teardrop",
            "Keyhole",
            "D shape",
        ],
        "",
    ),
    (Icon::Thread, &["Rod", "Hole"], "Rod"),
    (
        Icon::Edges,
        &["Chamfer", "Rounding", "Whole body", "Apply"],
        "Chamfer",
    ),
    (Icon::Rotate, &["Whole", "Face"], "Whole"),
];

/// A model as shown: `section` is the plane it was cut at, if any.
#[derive(Clone, Debug, Default)]
pub struct Shown {
    pub scene: Scene,
    pub section: Option<Section>,
    /// Pins set for the next cut.
    pub pins: Vec<DVec3>,
}

#[derive(Debug)]
pub struct Done {
    pub what: Move,
    /// What to tell the reader to do.
    pub say: String,
    /// The toolbar's entry for `what.tool`.
    pub tool: Option<Tool>,
    pub command: Option<Command>,
    /// The Body or Sketch Face a click with Select selects.
    pub selects: Option<EntityId>,
    /// The model afterwards.
    pub after: Shown,
}

#[derive(Debug)]
pub struct Step {
    pub title: String,
    /// Markdown.
    pub text: String,
    pub view: String,
    /// The whole model before the step.
    pub start: Scene,
    /// What is shown of it.
    pub start_shown: Shown,
    pub moves: Vec<Done>,
}

#[derive(Debug)]
pub struct Tour {
    pub title: String,
    /// Markdown before the first step.
    pub intro: String,
    pub steps: Vec<Step>,
}

/// Reads a tour and builds its model step by step.
pub fn load(source: &str) -> Result<Tour, String> {
    let raw = parse::<Plan>(source, "cadget")?;
    let mut doc = Document::new();
    let mut steps = Vec::with_capacity(raw.steps.len());
    let mut section = None;
    for (title, text, plan) in raw.steps {
        let start = doc.scene().clone();
        if !plan.keep_section {
            section = None;
        }
        let start_shown = show(&doc, &section, &[]).map_err(|e| format!("step '{title}': {e}"))?;
        let mut moves: Vec<Done> = Vec::new();
        let mut hand = Hand {
            tool: tool_with(Icon::Select),
            shown: start_shown.clone(),
            keep_open: plan.keep_section,
            ..Hand::default()
        };
        for (i, m) in plan.play.into_iter().enumerate() {
            let done = perform(&mut doc, m, &mut section, &mut hand)
                .map_err(|e| format!("step '{title}', move {}: {e}", i + 1))?;
            moves.push(done);
        }
        steps.push(Step {
            title,
            text,
            view: plan.view.unwrap_or_else(|| "iso".into()),
            start,
            start_shown,
            moves,
        });
    }
    Ok(Tour {
        title: raw.title,
        intro: raw.intro,
        steps,
    })
}

/// Puts the texts of `source` into `tour`: the same tour in the language
/// `lang`. It has a title, an introduction and as many steps as `tour`. What
/// the reader does is not repeated; a step only has a code block marked `say`,
/// a JSON object that translates each `say` of its moves.
pub fn translate(tour: &mut Tour, source: &str, lang: &Lang) -> Result<(), String> {
    let raw = parse::<BTreeMap<String, String>>(source, "say")?;
    if raw.steps.len() != tour.steps.len() {
        let (n, all) = (raw.steps.len(), tour.steps.len());
        return Err(format!("has {n} steps, but the English tour has {all}"));
    }
    let put = |old: &mut String, new: String| {
        if old.trim().is_empty() != new.trim().is_empty() {
            return Err("only one language has a text".to_string());
        }
        *old = new;
        Ok(())
    };
    put(&mut tour.title, raw.title)?;
    put(&mut tour.intro, raw.intro).map_err(|e| format!("introduction: {e}"))?;
    for (step, (title, text, says)) in tour.steps.iter_mut().zip(raw.steps) {
        let fail = |e: String| format!("step '{title}': {e}");
        put(&mut step.text, text).map_err(fail)?;
        for m in &mut step.moves {
            if let Some(typed) = &mut m.what.typed {
                *typed = lang.number(typed);
            }
            if let Some(snap) = &mut m.what.snap {
                *snap = lang.name(snap).map_err(fail)?;
            }
            m.say = match &m.what.say {
                Some(english) => (says.get(english).cloned())
                    .ok_or_else(|| fail(format!("no text for \"{english}\"")))?,
                None => say(&m.what, m.tool, lang).map_err(fail)?,
            };
        }
        let used = |text: &&String| {
            step.moves
                .iter()
                .any(|m| m.what.say.as_ref() == Some(*text))
        };
        if let Some(unknown) = says.keys().find(|text| !used(text)) {
            return Err(fail(format!("no move of it says \"{unknown}\"")));
        }
        put(&mut step.title, title)?;
    }
    Ok(())
}

/// What to tell the reader to do.
fn say(m: &Move, tool: Option<Tool>, lang: &Lang) -> Result<String, String> {
    Ok(match (&m.say, &m.button, tool, &m.typed) {
        (Some(text), ..) => text.clone(),
        (_, Some(button), ..) => {
            format!(
                "{} {}",
                lang.pick("Click", "Klicke auf"),
                lang.name(button)?
            )
        }
        (_, _, Some(t), _) => {
            let (key, name) = (t.key, lang.name(t.name)?);
            lang.pick(
                format!("Press {key} for {name}"),
                format!("Drücke {key} für {name}"),
            )
        }
        (.., Some(v)) => lang.pick(format!("Type {v}"), format!("Tippe {v} ein")),
        _ => String::new(),
    })
}

/// A tour as written: `T` is what the code block of a step has.
struct Raw<T> {
    title: String,
    intro: String,
    steps: Vec<(String, String, T)>,
}

/// `mark` is what the code blocks to read are marked with.
fn parse<T: DeserializeOwned + Default>(source: &str, mark: &str) -> Result<Raw<T>, String> {
    let mut title = None;
    let mut intro = String::new();
    let mut steps: Vec<(String, String, T)> = Vec::new();
    let fence = format!("```{mark}");
    // The content of the open block.
    let mut block: Option<String> = None;
    let mut has_block = false;
    for line in source.lines() {
        if let Some(json) = &mut block {
            if line.trim_end() != "```" {
                json.push_str(line);
                json.push('\n');
                continue;
            }
            let step = steps.last_mut().expect("a block opens only in a step");
            step.2 = serde_json::from_str(json).map_err(|e| format!("step '{}': {e}", step.0))?;
            block = None;
        } else if let Some(t) = line.strip_prefix("## ") {
            steps.push((t.trim().into(), String::new(), T::default()));
            has_block = false;
        } else if let (None, Some(t)) = (&title, line.strip_prefix("# ")) {
            title = Some(t.trim().to_string());
        } else if line.trim_end() == fence {
            let step = steps
                .last()
                .ok_or_else(|| format!("a {mark} block before the first step"))?;
            if std::mem::replace(&mut has_block, true) {
                return Err(format!("step '{}' has two {mark} blocks", step.0));
            }
            block = Some(String::new());
        } else {
            let text = steps.last_mut().map_or(&mut intro, |s| &mut s.1);
            text.push_str(line);
            text.push('\n');
        }
    }
    if block.is_some() {
        return Err(format!("a {mark} block is not closed"));
    }
    if steps.is_empty() {
        return Err("no steps (## headings)".into());
    }
    Ok(Raw {
        title: title.ok_or("no title (# heading)")?,
        intro,
        steps,
    })
}

/// What the reader has done so far, to check that the next move can follow.
#[derive(Default)]
struct Hand {
    /// The section view stays on with other tools.
    keep_open: bool,
    tool: Option<Tool>,
    clicked: Option<DVec3>,
    /// The button that is on, if it was clicked.
    button: Option<String>,
    pins: Vec<DVec3>,
    /// What the last move left to see.
    shown: Shown,
}

fn tool_with(icon: Icon) -> Option<Tool> {
    TOOLS.iter().find(|t| t.icon == icon).copied()
}

/// Does `m` in `doc` and checks that a reader could do it in the app.
fn perform(
    doc: &mut Document,
    m: Move,
    section: &mut Option<Opened>,
    hand: &mut Hand,
) -> Result<Done, String> {
    let kinds = [
        m.tool.is_some(),
        m.button.is_some(),
        m.key.is_some(),
        m.click.is_some(),
        m.typed.is_some(),
    ];
    if kinds.iter().filter(|k| **k).count() != 1 {
        return Err("needs exactly one of tool, button, key, click and type".into());
    }
    if (m.key.is_some() || m.click.is_some()) && m.say.is_none() {
        return Err("a key or click needs 'say'".into());
    }
    let tool = match &m.tool {
        Some(name) => {
            let t = TOOLS.iter().find(|t| t.name.eq_ignore_ascii_case(name));
            hand.tool = Some(*t.ok_or_else(|| format!("no tool '{name}'"))?);
            hand.button = None;
            if section.is_some()
                && !hand.keep_open
                && hand.tool.is_some_and(|t| t.icon != Icon::Section)
            {
                return Err(
                    "another tool ends the section view without the button Keep open".into(),
                );
            }
            hand.tool
        }
        None => None,
    };
    if let Some(name) = &m.button {
        let card = CARDS
            .iter()
            .find(|c| hand.tool.is_some_and(|t| t.icon == c.0));
        if !card.is_some_and(|c| c.1.contains(&name.as_str())) {
            return Err(format!("the tool in hand has no button '{name}'"));
        }
        if name == "Keep open" {
            hand.keep_open = !hand.keep_open;
        } else {
            hand.button = m.button.clone();
        }
    }
    if let Some(p) = m.click {
        hand.clicked = Some(DVec3::from_array(p));
    }
    if m.pin {
        let on = |(at, _): &Opened| {
            let off = DVec3::from_array(at.point) - hand.clicked.unwrap_or(DVec3::INFINITY);
            off.dot(DVec3::from_array(at.normal)).abs() < ON_FACE
        };
        if hand.button.as_deref() != Some("Pins") || !section.as_ref().is_some_and(on) {
            return Err("a pin needs the button Pins and a click on the section plane".into());
        }
        hand.pins.extend(hand.clicked);
    }
    let selecting = hand.tool.is_some_and(|t| t.icon == Icon::Select);
    // The Section tool selects what it opens with Ctrl, too.
    let adding = m.ctrl && hand.tool.is_some_and(|t| t.icon == Icon::Section);
    let selecting = selecting || adding;
    if m.ctrl && !(selecting && m.click.is_some()) {
        return Err("'ctrl' is for clicks with Select or Section".into());
    }
    let mut selects = None;
    if let (true, Some(p)) = (selecting, m.click) {
        let (face, body) = face_at(&hand.shown.scene, DVec3::from_array(p))?;
        selects = Some(body.unwrap_or(face));
    }
    if m.key.as_deref() == Some("Ctrl+V") {
        // The copy hangs on the cursor.
        hand.tool = tool_with(Icon::Move);
    }
    for _ in 0..m.undo {
        if !doc.undo() {
            return Err("nothing left to undo".into());
        }
    }
    let mut command = None;
    if let Some(raw) = &m.run {
        let cmd = resolve(raw, doc.scene(), &hand.shown)?;
        let cmd: Command = serde_json::from_value(cmd).map_err(|e| format!("{raw}: {e}"))?;
        if !hand.tool.is_some_and(|t| makes(t.icon, &cmd)) {
            return Err(format!("the tool in hand does not make {}", cmd.name()));
        }
        if let Some(typed) = &m.typed {
            match &cmd {
                Command::AddGuide(g) => check_guide(typed, g, hand.clicked)?,
                _ => check_typed(typed, raw)?,
            }
        }
        check_card(&cmd, hand)?;
        doc.execute(&cmd)
            .map_err(|e| format!("{}: {e}", cmd.name()))?;
        if matches!(cmd, Command::Cut(_)) {
            // As in the app, the section view ends.
            *section = None;
            hand.keep_open = false;
            hand.pins.clear();
            hand.tool = tool_with(Icon::Select);
        }
        command = Some(cmd);
    }
    let broken = |b: &&cadget_core::Body| !b.cached().report().is_manifold();
    if let Some(b) = doc.scene().bodies.iter().find(broken) {
        return Err(format!("'{}' is not manifold", b.name));
    }
    if let Some(at) = &m.section {
        let mut ids = Vec::new();
        for b in &at.bodies {
            match resolve(&Value::from(b.as_str()), doc.scene(), &Shown::default())?.as_u64() {
                Some(id) => ids.push(EntityId(id)),
                None => return Err(format!("section: '{b}' is no body")),
            }
        }
        if ids.is_empty() {
            ids = match (section.take(), &doc.scene().bodies[..]) {
                (Some((_, before)), _) => before,
                (None, [only]) => vec![only.id],
                _ => return Err("section: which bodies does it open?".into()),
            };
        }
        *section = Some((at.clone(), ids));
    }
    // Cutting a big model open takes a while.
    if m.run.is_some() || m.undo > 0 || m.section.is_some() || m.pin {
        hand.shown = show(doc, section, &hand.pins)?;
    }
    let after = hand.shown.clone();
    Ok(Done {
        say: say(&m, tool, &Lang::english())?,
        what: m,
        tool,
        command,
        selects,
        after,
    })
}

/// What is seen of `doc` with a section view, if it is on.
fn show(doc: &Document, section: &Option<Opened>, pins: &[DVec3]) -> Result<Shown, String> {
    let mut shown = match section {
        Some((at, ids)) => cut_open(doc, at, ids)?,
        None => Shown {
            scene: doc.scene().clone(),
            ..Shown::default()
        },
    };
    shown.pins = pins.to_vec();
    Ok(shown)
}

/// The buttons clicked and the pins set must be those of the Command.
fn check_card(cmd: &Command, hand: &Hand) -> Result<(), String> {
    let button = hand.button.as_deref();
    match cmd {
        Command::Boolean(b) => {
            let op = button.unwrap_or(CARDS[0].2);
            if !format!("{:?}", b.op).eq_ignore_ascii_case(op) {
                return Err(format!("the button {op} is on"));
            }
        }
        Command::Scale(_) | Command::ScaleFace(_) => {
            let on = if matches!(cmd, Command::Scale(_)) {
                "Whole"
            } else {
                "Face"
            };
            if button.unwrap_or(CARDS[1].2) != on {
                return Err(format!("the button {on} is not on"));
            }
        }
        Command::Rotate(_) | Command::RotateFace(_) => {
            let on = if matches!(cmd, Command::Rotate(_)) {
                "Whole"
            } else {
                "Face"
            };
            if button.unwrap_or(CARDS[6].2) != on {
                return Err(format!("the button {on} is not on"));
            }
        }
        Command::Cut(c) => {
            let pins = c.pins.iter().flat_map(|p| &p.at);
            if button != Some("Cut") || !pins.copied().eq(hand.pins.iter().map(|p| p.to_array())) {
                return Err("a cut needs the button Cut and a click for each pin".into());
            }
        }
        Command::DrawOutline(o) => {
            let shape = match o.outline {
                Outline::Hexagon { .. } => "Hexagon",
                Outline::Slot { .. } => "Slot",
                Outline::RoundedRectangle { .. } => "Rounded rectangle",
                Outline::Teardrop { .. } => "Teardrop",
                Outline::Keyhole { .. } => "Keyhole",
                Outline::DShape { .. } => "D shape",
            };
            if button != Some(shape) {
                return Err(format!("the button {shape} was not clicked"));
            }
        }
        Command::Thread(t) => {
            let on = if t.hole_in.is_some() { "Hole" } else { "Rod" };
            if button.unwrap_or(CARDS[4].2) != on {
                return Err(format!("the button {on} is not on"));
            }
        }
        Command::ChamferEdges(_) | Command::RoundEdges(_) => {
            let on = match cmd {
                Command::ChamferEdges(_) => "Chamfer",
                _ => "Rounding",
            };
            if button.unwrap_or(CARDS[5].2) != on {
                return Err(format!("the button {on} is not on"));
            }
        }
        _ => {}
    }
    Ok(())
}

/// Whether the tool with `icon` makes `cmd` in the app.
fn makes(icon: Icon, cmd: &Command) -> bool {
    matches!(
        (icon, cmd),
        (Icon::Line, Command::DrawLine(_))
            | (Icon::Rectangle, Command::DrawRectangle(_))
            | (Icon::Circle, Command::DrawCircle(_))
            | (Icon::Sphere, Command::DrawSphere(_))
            | (Icon::Thread, Command::Thread(_))
            | (Icon::Templates, Command::DrawOutline(_))
            | (Icon::PushPull, Command::PushPull(_))
            | (
                Icon::Edges,
                Command::ChamferEdges(_) | Command::RoundEdges(_)
            )
            | (Icon::Move, Command::Move(_))
            | (Icon::Rotate, Command::Rotate(_) | Command::RotateFace(_))
            | (Icon::Scale, Command::Scale(_) | Command::ScaleFace(_))
            | (Icon::Drop | Icon::LayFlat, Command::PlaceOnPlane(_))
            | (Icon::Tape, Command::AddGuide(_))
            | (Icon::Boolean, Command::Boolean(_))
            | (Icon::Section, Command::Cut(_))
            | (Icon::Select, Command::Delete(_))
    )
}

/// Every number typed (`30` or `60;40`) must be one the Command uses.
fn check_typed(typed: &str, command: &Value) -> Result<(), String> {
    fn numbers(v: &Value, out: &mut Vec<f64>) {
        match v {
            Value::Number(n) => out.extend(n.as_f64()),
            Value::Array(a) => a.iter().for_each(|v| numbers(v, out)),
            Value::Object(o) => o.values().for_each(|v| numbers(v, out)),
            _ => {}
        }
    }
    let mut used = Vec::new();
    numbers(command, &mut used);
    for t in typed.split(';') {
        let n: f64 = t.trim().parse().map_err(|_| format!("bad value '{t}'"))?;
        if !used.contains(&n) {
            return Err(format!("types {t}, but the command does not use it"));
        }
    }
    Ok(())
}

/// A guide lies as far from the clicked point as was typed.
fn check_guide(typed: &str, g: &AddGuide, clicked: Option<DVec3>) -> Result<(), String> {
    let from = clicked.ok_or("a guide starts with a click")? - DVec3::from_array(g.point);
    let along = g.direction.map_or(DVec3::ZERO, DVec3::from_array);
    let distance = from
        .reject_from_normalized(along.normalize_or_zero())
        .length();
    match typed.trim().parse::<f64>() {
        Ok(n) if (n.abs() - distance).abs() < ON_FACE => Ok(()),
        _ => Err(format!("types {typed}, but the guide is {distance} away")),
    }
}

/// The model with the Bodies `ids` cut at a plane, without their hidden side. Cutting a copy gives
/// closed Bodies with the cut material as Faces.
fn cut_open(doc: &Document, at: &SectionAt, ids: &[EntityId]) -> Result<Shown, String> {
    let (point, normal) = (DVec3::from_array(at.point), DVec3::from_array(at.normal));
    let section = Section::new(point, normal).ok_or("section: the normal is zero")?;
    let mut copy = doc.clone();
    let out = copy
        .execute(&Command::Cut(Cut {
            point: at.point,
            normal: Some(at.normal),
            ids: ids.to_vec(),
            ..Cut::default()
        }))
        .map_err(|e| format!("section: {e}"))?;
    let mut scene = copy.scene().clone();
    // Bodies the plane misses may lie wholly on the hidden side.
    scene.bodies.retain(|b| {
        !out.created.contains(&b.id)
            && (!ids.contains(&b.id)
                || (b.mesh.vertices.iter()).any(|v| section.height(*v) < -ON_FACE))
    });
    Ok(Shown {
        scene,
        section: Some(section),
        pins: Vec::new(),
    })
}

/// Replaces `"face@x,y,z"` and `"body@x,y,z"` by ids.
fn resolve(v: &Value, scene: &Scene, shown: &Shown) -> Result<Value, String> {
    Ok(match v {
        Value::String(s) => match s.split_once('@') {
            Some(("body", at)) if shown.section.is_some() => {
                let p = point(at)?;
                let here = shown.scene.bodies.iter().filter(|b| has_face_at(b, p));
                let inner = here.min_by(|a, b| a.cached().volume().total_cmp(&b.cached().volume()));
                Value::from(inner.ok_or_else(|| format!("'{s}': no body there"))?.id.0)
            }
            Some((kind @ ("face" | "body"), at)) => {
                let (face, body) = face_at(scene, point(at)?).map_err(|e| format!("'{s}': {e}"))?;
                let id = match kind {
                    "face" => face,
                    _ => body.ok_or_else(|| format!("'{s}': a sketch, not a body"))?,
                };
                Value::from(id.0)
            }
            _ => v.clone(),
        },
        Value::Array(a) => a
            .iter()
            .map(|v| resolve(v, scene, shown))
            .collect::<Result<_, _>>()?,
        Value::Object(o) => Value::Object(
            o.iter()
                .map(|(k, v)| Ok((k.clone(), resolve(v, scene, shown)?)))
                .collect::<Result<_, String>>()?,
        ),
        _ => v.clone(),
    })
}

fn point(s: &str) -> Result<DVec3, String> {
    let v: Vec<f64> = s
        .split(',')
        .map(|n| n.trim().parse().map_err(|_| format!("bad point '{s}'")))
        .collect::<Result<_, _>>()?;
    match v[..] {
        [x, y, z] => Ok(DVec3::new(x, y, z)),
        _ => Err(format!("bad point '{s}'")),
    }
}

fn faces_at(b: &Body, p: DVec3) -> impl Iterator<Item = &Face> {
    b.mesh.faces.iter().filter(move |f| {
        let holes: Vec<_> = f.holes.iter().map(|h| b.mesh.loop_points(h)).collect();
        contains(&b.mesh.loop_points(&f.outer), &holes, p)
    })
}

fn has_face_at(b: &Body, p: DVec3) -> bool {
    faces_at(b, p).next().is_some()
}

/// The one Face at `p`, and the Body it belongs to.
fn face_at(scene: &Scene, p: DVec3) -> Result<(EntityId, Option<EntityId>), String> {
    let sketch = scene
        .sketch
        .iter()
        .filter(|s| contains(&s.outline, &s.holes, p))
        .map(|s| (s.id, None));
    let faces = scene
        .bodies
        .iter()
        .flat_map(|b| faces_at(b, p).map(move |f| (f.id, Some(b.id))));
    let found: Vec<_> = sketch.chain(faces).collect();
    match found[..] {
        [one] => Ok(one),
        [] => Err("no face there".into()),
        _ => Err("more than one face there".into()),
    }
}

fn contains(outline: &[DVec3], holes: &[Vec<DVec3>], p: DVec3) -> bool {
    let n = polygon_normal(outline).normalize_or_zero();
    if (p - outline[0]).dot(n).abs() > ON_FACE {
        return false;
    }
    // Relative to `p`, so the point itself projects to zero.
    let (x, y) = plane_basis(n);
    let flat = |ring: &[DVec3]| -> Vec<_> {
        ring.iter()
            .map(|v| (*v - p).dot(x))
            .zip(ring.iter().map(|v| (*v - p).dot(y)))
            .map(Into::into)
            .collect()
    };
    let inside = |ring: &[DVec3]| point_in_polygon((0.0, 0.0).into(), &flat(ring));
    inside(outline) && !holes.iter().any(|h| inside(h))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLATE: &str = r#"# Plate
Intro.

## Draw
Text *one*.
```cadget
{ "play": [
  { "tool": "rectangle" },
  { "key": "O", "say": "Start at the origin" },
  { "type": "20;10", "run": { "command": "draw_rectangle", "corner": [0, 0, 0], "width": 20, "depth": 10 } }
] }
```
## Pull
```cadget
{ "play": [
  { "tool": "push/pull" },
  { "type": "4", "run": { "command": "push_pull", "face": "face@5,5,0", "distance": 4 } }
], "view": "top" }
```
More text.
"#;

    fn with(moves: &str) -> Result<Tour, String> {
        load(&format!(
            "{PLATE}## Next\n```cadget\n{{ \"play\": [{moves}] }}\n```\n"
        ))
    }

    fn last(t: &Tour) -> &Scene {
        &t.steps[2].moves.last().unwrap().after.scene
    }

    #[test]
    fn steps_build_on_each_other_and_keep_their_text() {
        let t = load(PLATE).unwrap();
        assert_eq!((t.title.as_str(), t.intro.trim()), ("Plate", "Intro."));
        assert_eq!(t.steps[0].text.trim(), "Text *one*.");
        // The rectangle is there only after its size was typed.
        let sketches: Vec<_> = t.steps[0]
            .moves
            .iter()
            .map(|m| m.after.scene.sketch.len())
            .collect();
        assert_eq!(sketches, [0, 0, 1]);
        let pull = &t.steps[1];
        assert_eq!(
            (pull.text.trim(), pull.view.as_str()),
            ("More text.", "top")
        );
        assert_eq!(pull.start.sketch.len(), 1);
        let after = &pull.moves[1].after.scene;
        assert!(after.sketch.is_empty());
        assert!((after.bodies[0].mesh.volume() - 800.0).abs() < 1e-6);
    }

    #[test]
    fn a_point_names_the_body_or_face_there() {
        let t = with(
            r#"{ "tool": "move" }, { "type": "0;0;1", "run": { "command": "move", "ids": ["body@5,5,4"], "offset": [0, 0, 1] } }"#,
        )
        .unwrap();
        assert_eq!(last(&t).bodies[0].mesh.bounds().0.z, 1.0);
        let e =
            with(r#"{ "tool": "select", "run": { "command": "delete", "id": "body@50,5,4" } }"#)
                .unwrap_err();
        assert!(e.contains("Next") && e.contains("no face there"), "{e}");
    }

    #[test]
    fn a_step_starts_with_select_and_clicks_select() {
        let t = with(
            r#"{ "click": [5, 5, 4], "say": "Click" }, { "key": "Ctrl+V", "say": "Paste" },
               { "type": "30;0;0", "run": { "command": "move", "ids": ["body@5,5,4"], "offset": [30, 0, 0], "copy": true } },
               { "click": [5, 5, 4], "say": "Click" }"#,
        )
        .unwrap();
        let moves = &t.steps[2].moves;
        assert_eq!(moves[0].selects, Some(last(&t).bodies[0].id));
        assert_eq!(moves[3].selects, None, "Move is in hand");
        let nothing = with(r#"{ "click": [50, 5, 4], "say": "Click" }"#);
        assert!(nothing.unwrap_err().contains("no face there"));
        let e = with(r#"{ "tool": "line" }, { "click": [5, 5, 4], "say": "Click", "ctrl": true }"#);
        assert!(e.unwrap_err().contains("ctrl"));
    }

    #[test]
    fn a_hole_is_not_part_of_the_face_around_it() {
        let t = with(
            r#"{ "tool": "circle", "run": { "command": "draw_circle", "center": [5, 5, 4], "radius": 2 } },
               { "tool": "push/pull", "run": { "command": "push_pull", "face": "face@5,5,4", "distance": -2 } },
               { "tool": "push/pull", "run": { "command": "push_pull", "face": "face@15,5,4", "distance": 1 } }"#,
        )
        .unwrap();
        assert_eq!(last(&t).bodies[0].mesh.bounds().1.z, 5.0);
    }

    #[test]
    fn a_section_shows_one_half_and_leaves_the_model_whole() {
        let t = load(&format!(
            "{PLATE}## Look\n```cadget\n{}\n```\n## After\n",
            r#"{ "play": [{ "tool": "section", "section": { "point": [0, 5, 0], "normal": [0, -1, 0] } }] }"#
        ))
        .unwrap();
        assert!(t.steps[2].moves[0].after.section.is_some());
        assert!((last(&t).bodies[0].mesh.volume() - 400.0).abs() < 1e-6);
        assert!((t.steps[3].start.bodies[0].mesh.volume() - 800.0).abs() < 1e-6);
    }

    #[test]
    fn undo_takes_back_changes_and_mistakes_are_reported() {
        let undo = |n: usize| {
            with(&format!(
                r#"{{ "key": "Ctrl+Z", "say": "Undo", "undo": {n} }}"#
            ))
        };
        let t = undo(1).unwrap();
        assert_eq!(*last(&t), t.steps[1].start);
        for (result, reason) in [
            (undo(3), "undo"),
            (with(r#"{ "tools": "circle" }"#), "tools"),
            (with(r#"{ "tool": "hammer" }"#), "hammer"),
            (with(r#"{ "key": "O" }"#), "say"),
            (with(r#"{ "tool": "circle", "type": "3" }"#), "exactly one"),
            (load("## Step\n"), "title"),
        ] {
            let e = result.unwrap_err();
            assert!(e.contains(reason), "{e}");
        }
    }

    #[test]
    fn a_translation_has_every_text_and_the_same_moves() {
        let names = [("Rectangle", "Rechteck"), ("Push/Pull", "Drücken/Ziehen")];
        let names = names.map(|(en, de)| (en.to_string(), de.to_string()));
        let german = Lang::with(names.into());
        let plate = r#"# Platte
Einleitung.
## Zeichnen
Der *Text*.
```say
{ "Start at the origin": "Beginne im Ursprung" }
```
## Ziehen
Mehr Text.
"#;
        let mut t = load(&PLATE.replace("20;10", "20.0;10")).unwrap();
        translate(&mut t, plate, &german).unwrap();
        assert_eq!(
            (t.title.as_str(), t.intro.trim()),
            ("Platte", "Einleitung.")
        );
        let titles: Vec<_> = t.steps.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(titles, ["Zeichnen", "Ziehen"]);
        assert_eq!(t.steps[1].text.trim(), "Mehr Text.");
        let says: Vec<_> = t.steps[0].moves.iter().map(|m| m.say.as_str()).collect();
        let expected = [
            "Drücke R für Rechteck",
            "Beginne im Ursprung",
            "Tippe 20,0;10 ein",
        ];
        assert_eq!(says, expected);
        assert!(t.steps[1].moves[1].command.is_some());

        for (old, new, reason) in [
            ("## Ziehen\nMehr Text.\n", "", "has 1 steps"),
            ("Mehr Text.\n", "", "only one language has a text"),
            ("Einleitung.\n", "", "introduction"),
            ("Start at", "Go to", "no text for \"Start at the origin\""),
            (
                "{ ",
                "{ \"Click\": \"Klicke\", ",
                "no move of it says \"Click\"",
            ),
        ] {
            assert!(plate.contains(old), "{old}");
            let e = translate(&mut load(PLATE).unwrap(), &plate.replace(old, new), &german);
            let e = e.unwrap_err();
            assert!(e.contains(reason), "{e}");
        }
        let e = translate(&mut load(PLATE).unwrap(), plate, &Lang::with([].into()));
        assert!(e.unwrap_err().contains("no German for \"Rectangle\""));
    }

    #[test]
    fn a_kept_section_takes_pins_until_the_cut() {
        let tour = |keep: bool, pins: &str, cut: &str| {
            load(&format!(
                r#"{PLATE}## Look
```cadget
{{ "play": [{{ "tool": "section", "section": {{ "point": [0, 0, 2], "normal": [0, 0, 1] }} }}] }}
```
## Cut
```cadget
{{ "play": [
  {{ "tool": "section" }}, {{ "button": "Pins" }}, {pins}
  {{ "button": "Cut", "run": {{ "command": "cut", "ids": ["body@5,5,2"], "point": [0, 0, 2]{cut} }} }}
], "keep_section": {keep} }}
```
"#
            ))
        };
        let pin = r#"{ "click": [10, 5, 2], "say": "Click", "pin": true },"#;
        let look = |keep: &str| {
            with(&format!(
                r#"{{ "tool": "section", "section": {{ "point": [0, 0, 2], "normal": [0, 0, 1] }} }}, {keep} {{ "tool": "move" }}"#
            ))
        };
        assert!(look(r#"{ "button": "Keep open" },"#).is_ok());
        assert!(look("").unwrap_err().contains("Keep open"));
        let sizes = r#", "pins": { "at": [[10, 5, 2]], "diameter": 2, "depth": 1 }"#;
        let t = tour(true, pin, sizes).unwrap();
        let cut = &t.steps[3];
        assert!(cut.start_shown.section.is_some());
        assert_eq!(cut.moves[2].after.pins.len(), 1);
        // Two parts and the pin, whole again.
        let end = &cut.moves[3].after;
        assert_eq!((end.scene.bodies.len(), end.pins.len()), (3, 0));
        assert!(end.section.is_none());
        for (t, reason) in [
            (tour(true, "", sizes), "for each pin"),
            (tour(false, pin, sizes), "section plane"),
            (
                with(r#"{ "tool": "move" }, { "button": "Cut" }"#),
                "no button",
            ),
        ] {
            let e = t.unwrap_err();
            assert!(e.contains(reason), "{e}");
        }
    }

    #[test]
    fn templates_and_threads_need_their_button() {
        let nut = |shape: &str, kind: &str| {
            load(&format!(
                r#"# Nut
## Draw
```cadget
{{ "play": [
  {{ "tool": "templates" }}, {{ "button": "{shape}" }},
  {{ "type": "17", "run": {{ "command": "draw_outline", "outline": {{ "shape": "hexagon", "across_flats": 17 }}, "center": [0, 0, 0] }} }},
  {{ "tool": "push/pull" }},
  {{ "type": "9", "run": {{ "command": "push_pull", "face": "face@0,0,0", "distance": 9 }} }},
  {{ "tool": "thread" }}, {{ "button": "{kind}" }},
  {{ "type": "9", "run": {{ "command": "thread", "center": [0, 0, 9], "diameter": 10, "length": 9, "hole_in": "body@0,0,9" }} }}
] }}
```
"#
            ))
        };
        let t = nut("Hexagon", "Hole").unwrap();
        let after = &t.steps[0].moves.last().unwrap().after.scene;
        assert!(after.bodies.len() == 1 && after.bodies[0].mesh.faces.len() > 100);
        for (t, reason) in [
            (nut("Slot", "Hole"), "button Hexagon"),
            (nut("Hexagon", "Rod"), "button Hole"),
            (nut("Star", "Hole"), "no button"),
        ] {
            let e = t.unwrap_err();
            assert!(e.contains(reason), "{e}");
        }
    }

    #[test]
    fn what_the_reader_does_must_match_the_command() {
        let circle = r#""run": { "command": "draw_circle", "center": [5, 5, 4], "radius": 2 }"#;
        let e = with(&format!(
            r#"{{ "tool": "line" }}, {{ "type": "2", {circle} }}"#
        ));
        assert!(e.unwrap_err().contains("does not make draw_circle"));
        let e = with(&format!(
            r#"{{ "tool": "circle" }}, {{ "type": "3", {circle} }}"#
        ));
        assert!(e.unwrap_err().contains("types 3"));
        let guide = |typed: &str| {
            with(&format!(
                r#"{{ "tool": "tape measure" }}, {{ "click": [0, 5, 4], "say": "Click the edge" }},
                   {{ "type": "{typed}", "run": {{ "command": "add_guide", "point": [6, 5, 4], "direction": [0, 1, 0] }} }}"#
            ))
        };
        assert_eq!(last(&guide("6").unwrap()).guides.len(), 1);
        assert!(guide("7").unwrap_err().contains("types 7"));
    }
}
