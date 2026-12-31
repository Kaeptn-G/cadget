//! Find a command: a search over everything the app can do, on top of the
//! window. An operation in progress waits behind it, see [`Pause`].

use super::keys::tool_of;
use super::*;
use crate::hotkeys::Group;
use crate::icons::{Icon, PaintIcon};
use crate::templates::{Template, outline_name};
use crate::theme::Colors;
use cadget_core::outline::Outline;
use cadget_core::rounding::EdgeShape;
use cadget_render::TOOLS;
use egui::{Align2, Color32, Event, FontId, Id, Margin, vec2};

const WIDTH: f32 = 480.0;
const ROW: f32 = 28.0;
const HEADING: f32 = 24.0;
/// How many rows are visible at most.
const VISIBLE: usize = 10;
/// The room for the key at the end of a row.
const KEY: f32 = 88.0;
/// How many of the commands used last come first.
const LAST: usize = 5;
/// How far the mouse goes, in points, before an operation follows it again.
const MOVED: f32 = 4.0;

/// Something that can be found and chosen.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Item {
    Action(Action),
    Copy,
    Paste,
    Theme(ThemeChoice),
    Language(LanguageChoice),
    LetAgents,
    CopyCommand,
    CopyToken,
    NewToken,
    Licenses,
    // What the cards of the tools offer.
    Boolean(BooleanOp),
    Edges(EdgeShape),
    /// Whether it is a hole instead of a rod.
    Thread(bool),
    /// Whether it scales one Face instead of whole things.
    Scale(bool),
    /// The same for Rotate.
    Rotate(bool),
    Outline(Outline),
    /// One of the user's templates, by its name.
    Own(String),
}

/// The window of the search, while it is open.
#[derive(Default)]
pub(super) struct Palette {
    pub query: String,
    /// The row that Enter chooses.
    pub selected: usize,
    /// Brings that row into view.
    scroll: bool,
}

/// While the palette is open the operation in progress goes by the mouse and
/// the keys as they were before; and by the mouse also after that, until it
/// moves: it went to the palette and not to a new value.
pub(super) struct Pause {
    /// Where the mouse was in the viewport, and in the window.
    pointer: Option<Pos2>,
    mouse: Option<Pos2>,
    /// Only Alt and Shift: Ctrl belongs to the key of the palette.
    pub modifiers: Modifiers,
    /// Where the mouse was when the palette closed.
    closed: Option<Option<Pos2>>,
}

/// A row of the list, with what stands above it.
struct Row {
    item: Item,
    heading: Option<&'static str>,
}

impl Item {
    /// The tool it belongs to, for what the cards offer.
    fn option_of(&self) -> Option<Action> {
        Some(match self {
            Item::Boolean(_) => Action::Boolean,
            Item::Edges(_) => Action::Edges,
            Item::Thread(_) => Action::Thread,
            Item::Scale(_) => Action::Scale,
            Item::Rotate(_) => Action::Rotate,
            Item::Outline(_) | Item::Own(_) => Action::Templates,
            _ => return None,
        })
    }

    fn name(&self) -> String {
        match self {
            Item::Action(action) => action.title().into(),
            Item::Copy => tr!("Copy").into(),
            Item::Paste => tr!("Paste").into(),
            Item::Theme(choice) => tr!("Theme: {theme}", theme = choice.label()),
            Item::Language(choice) => tr!("Language: {language}", language = choice.label()),
            Item::LetAgents => tr!("Let agents connect").into(),
            Item::CopyCommand => tr!("Copy Claude Code command").into(),
            Item::CopyToken => tr!("Copy token").into(),
            Item::NewToken => tr!("New token").into(),
            Item::Licenses => tr!("Licenses").into(),
            Item::Boolean(op) => op_label(*op).into(),
            Item::Edges(EdgeShape::Chamfer) => tr!("Chamfer").into(),
            Item::Edges(EdgeShape::Rounding) => tr!("Rounding").into(),
            Item::Thread(false) => tr!("Rod").into(),
            Item::Thread(true) => tr!("Hole").into(),
            Item::Scale(false) => tr!("Scale whole bodies").into(),
            Item::Scale(true) => tr!("Scale one face").into(),
            Item::Rotate(false) => tr!("Rotate whole bodies").into(),
            Item::Rotate(true) => tr!("Rotate one face").into(),
            Item::Outline(outline) => outline_name(outline).into(),
            Item::Own(name) => name.clone(),
        }
    }

    /// The menu it is in, or the tool whose card has it.
    fn group(&self) -> &'static str {
        if let Some(tool) = self.option_of() {
            return tool.title();
        }
        match self {
            Item::Action(action) => action.group().title(),
            Item::Theme(_) | Item::Language(_) => Group::View.title(),
            Item::LetAgents | Item::CopyCommand | Item::CopyToken | Item::NewToken => tr!("Agent"),
            Item::Licenses => Group::Help.title(),
            _ => Group::Edit.title(),
        }
    }

    fn icon(&self) -> Option<Icon> {
        let action = match self {
            Item::Action(Action::SectionFlip | Action::SectionCut) => Action::Section,
            Item::Action(action) => *action,
            other => other.option_of()?,
        };
        let tool = TOOLS.iter().find(|t| t.name == action.name());
        tool.map(|t| t.icon)
    }

    /// Other words people may look for, by what they want to do.
    fn other_words(&self) -> &'static str {
        match self {
            Item::Action(action) => words_of(*action),
            Item::Copy => tr!("duplicate, clone"),
            Item::Paste => tr!("insert, duplicate, clone"),
            Item::Theme(ThemeChoice::System) => tr!("automatic, desktop, colors, appearance"),
            Item::Theme(ThemeChoice::Light) => tr!("bright, white, day, colors, appearance, mode"),
            Item::Theme(ThemeChoice::Dark) => tr!("night, black, colors, appearance, mode"),
            Item::Language(LanguageChoice::System) => tr!("automatic, translation"),
            Item::Language(LanguageChoice::English) => tr!("english, translation"),
            Item::Language(LanguageChoice::German) => tr!("german, translation"),
            Item::LetAgents => tr!("mcp, ai, server, allow, disconnect"),
            Item::CopyCommand => tr!("mcp, ai, agent, connect, terminal"),
            Item::CopyToken => tr!("mcp, ai, agent, connect, password"),
            Item::NewToken => tr!("mcp, ai, agent, disconnect, password"),
            Item::Licenses => tr!("about, open source, copyright, libraries"),
            Item::Boolean(BooleanOp::Union) => {
                tr!("join, merge, unite, combine, add, glue together")
            }
            Item::Boolean(BooleanOp::Subtract) => {
                tr!("cut out, remove, difference, minus, hole")
            }
            Item::Boolean(BooleanOp::Intersect) => tr!("common part, overlap"),
            Item::Edges(EdgeShape::Chamfer) => tr!("bevel, cut off edges, slope"),
            Item::Edges(EdgeShape::Rounding) => tr!("round off, fillet, radius, smooth"),
            Item::Thread(false) => tr!("screw, bolt, threaded rod, outside"),
            Item::Thread(true) => tr!("nut, threaded hole, screw, drill, inside"),
            Item::Scale(false) => {
                tr!("size, resize, bigger, smaller, enlarge, shrink, mirror, reflect")
            }
            Item::Scale(true) => tr!("cone, pyramid, taper, countersink, tip"),
            Item::Rotate(false) => tr!("turn, spin, tip over, angle, copy"),
            Item::Rotate(true) => tr!("tilt, slanted wall, slope, wedge, lean"),
            Item::Outline(outline) => match outline {
                Outline::Hexagon { .. } => tr!("nut, screw head, six sides"),
                Outline::Slot { .. } => tr!("long hole, screw, adjust, shift"),
                Outline::RoundedRectangle { .. } => tr!("case, lid, box, round corners"),
                Outline::Teardrop { .. } => tr!("hole without supports, wall"),
                Outline::Keyhole { .. } => tr!("hang up, wall, screw"),
                Outline::DShape { .. } => tr!("motor shaft, knob, axle"),
            },
            Item::Own(_) => "",
        }
    }

    /// Everything but what the cards offer, in the order of the menus.
    fn commands() -> Vec<Item> {
        let mut all = Vec::new();
        let menus = [Group::Tools, Group::File, Group::Edit, Group::View];
        let of = |group| Action::all().filter(move |a| a.group() == group);
        for action in menus.into_iter().flat_map(of) {
            all.push(Item::Action(action));
            if action == Action::Redo {
                all.extend([Item::Copy, Item::Paste]);
            }
        }
        let themes = [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark];
        all.extend(themes.map(Item::Theme));
        all.extend(LanguageChoice::ALL.map(Item::Language));
        all.extend([
            Item::LetAgents,
            Item::CopyCommand,
            Item::CopyToken,
            Item::NewToken,
        ]);
        // To find the search itself helps nobody.
        let help = of(Group::Help).filter(|a| *a != Action::FindCommand);
        all.extend(help.map(Item::Action));
        all.push(Item::Licenses);
        all
    }
}

fn words_of(action: Action) -> &'static str {
    match action {
        Action::Select => tr!("pick, choose, mark, pointer, arrow"),
        Action::Line => tr!("draw, edge, split a face, polygon"),
        Action::Rectangle => tr!("draw, square, box, cube, plate"),
        Action::Circle => tr!("draw, round, disc, cylinder, tube, pipe"),
        Action::Sphere => tr!("ball, round"),
        Action::Thread => tr!("screw, bolt, nut, metric"),
        Action::PushPull => {
            tr!("hole, pocket, extrude, drill, raise, thickness, height, depth, solid")
        }
        Action::Edges => tr!("round off, fillet, bevel, chamfer, smooth corners"),
        Action::Move => tr!("shift, position, distance, copy"),
        Action::Rotate => tr!("turn, spin, tilt, angle, copy"),
        Action::Scale => {
            tr!("size, resize, bigger, smaller, enlarge, shrink, mirror, reflect")
        }
        Action::Drop => tr!("ground, floor, print bed, build plate, put down, place"),
        Action::LayFlat => tr!("ground, print bed, build plate, orient, face down"),
        Action::Tape => tr!("measure, distance, length, ruler, dimension, guide line"),
        Action::Boolean => tr!("combine, join, merge, unite, cut out, difference"),
        Action::Section => tr!("section view, slice, look inside, cut, split, pins"),
        Action::Color => tr!("paint, dye, red, blue, multicolor, filament, face"),
        Action::SectionFlip => tr!("flip, turn around"),
        Action::SectionCut => tr!("divide, split, slice, saw, in two, halves"),
        Action::Templates => tr!("shapes, outlines, library, reuse"),
        Action::Origin => tr!("zero, center, middle"),
        Action::Front | Action::Back | Action::Left | Action::Right => {
            tr!("view from, camera, side")
        }
        Action::Top => tr!("view from above, camera"),
        Action::Bottom => tr!("view from below, camera"),
        Action::Iso => tr!("view from the corner, camera, isometric"),
        Action::Orthographic => tr!("perspective, parallel, view, camera"),
        Action::ZoomAll => tr!("fit, frame, show everything, view, camera"),
        Action::Transparent => tr!("glass, see through, x-ray, look inside"),
        Action::Snap => tr!("snapping, magnet"),
        Action::Touchpad => tr!("mouse, trackpad, laptop, gestures, two fingers, pinch"),
        Action::Theme => tr!("dark, light, colors, appearance, mode"),
        Action::New => tr!("empty, start, project, file"),
        Action::Open => tr!("load, project, file"),
        Action::Save => tr!("keep, store, project, file"),
        Action::SaveAs => tr!("another name, rename, copy, project, file"),
        Action::Import => tr!("stl, 3mf, load, insert, add, mesh, model, file"),
        Action::Export => tr!("stl, 3mf, print, slicer, file"),
        Action::Quit => tr!("exit, close, end, leave, window"),
        Action::Undo => tr!("step back, revert"),
        Action::Redo => tr!("again, repeat, step forward"),
        Action::SelectAll => tr!("mark everything, pick"),
        Action::Delete => tr!("remove, erase, clear"),
        Action::Group => tr!("combine, bundle, put together"),
        Action::Ungroup => tr!("dissolve, take apart"),
        Action::Separate => tr!("split, divide, break apart, pieces"),
        Action::SaveTemplate => tr!("reuse, library, keep"),
        Action::TemplateFolder => tr!("directory, files, share"),
        Action::DeleteGuides => tr!("remove, clear, guide lines"),
        Action::Hotkeys => tr!("keyboard shortcuts, change keys, settings"),
        Action::CheckUpdates => tr!("new version, download"),
        Action::LookForUpdates => tr!("automatic, new version, settings"),
        Action::FindCommand => "",
    }
}

/// Lower case, and umlauts as they are typed without them: `ä` as `ae`, or as
/// `a` if `short`.
fn plain(text: &str, short: bool) -> String {
    let mut out = String::new();
    for c in text.chars().flat_map(char::to_lowercase) {
        let vowel = match c {
            'ä' => 'a',
            'ö' => 'o',
            'ü' => 'u',
            'ß' => 's',
            c => {
                out.push(c);
                continue;
            }
        };
        out.push(vowel);
        match (c, short) {
            ('ß', _) => out.push('s'),
            (_, false) => out.push('e'),
            _ => {}
        }
    }
    out
}

/// The words of a search.
fn words(query: &str) -> Vec<&str> {
    let words = query.split(|c: char| !c.is_alphanumeric());
    words.filter(|w| !w.is_empty()).collect()
}

/// How well `word` fits, 0 best: the beginning of `name`, the beginning of a
/// word in it, elsewhere in it, or among the `other` words.
fn fit(word: &str, name: &str, other: &str) -> Option<usize> {
    let umlauts = word.chars().any(|c| "äöüÄÖÜ".contains(c));
    let word = plain(word, false);
    let fit = |short: bool| {
        let name = plain(name, short);
        let starts = |(at, _): (usize, &str)| !name[..at].ends_with(char::is_alphanumeric);
        if name.starts_with(&word) {
            Some(0)
        } else if name.match_indices(&word).any(starts) {
            Some(1)
        } else if name.contains(&word) {
            Some(2)
        } else {
            plain(other, short).contains(&word).then_some(3)
        }
    };
    // Who types an umlaut means it.
    fit(false)
        .into_iter()
        .chain(fit(true).filter(|_| !umlauts))
        .min()
}

/// How well all `words` fit: by the worst of them, then by all.
fn rank(words: &[&str], name: &str, other: &str) -> Option<(usize, usize)> {
    let fits: Option<Vec<usize>> = words.iter().map(|w| fit(w, name, other)).collect();
    let fits = fits?;
    Some((*fits.iter().max()?, fits.iter().sum()))
}

/// Puts an option before its tool if no other option of the tool is meant as
/// well: who looks for "round off" wants Edges to round, not to do what it did last.
fn options_before_tools(found: &mut Vec<((usize, usize), Item)>) {
    let tools: Vec<_> = (found.iter())
        .filter_map(|(rank, item)| match item {
            Item::Action(action) => Some((rank.0, *action)),
            _ => None,
        })
        .collect();
    for (worst, tool) in tools {
        let mut meant = (found.iter().enumerate())
            .filter(|(_, (rank, item))| item.option_of() == Some(tool) && rank.0 <= worst)
            .map(|(i, _)| i);
        let (Some(option), None) = (meant.next(), meant.next()) else {
            continue;
        };
        let is_tool = |(_, item): &(_, Item)| *item == Item::Action(tool);
        if let Some(at) = found.iter().position(is_tool)
            && at < option
        {
            let row = found.remove(option);
            found.insert(at, row);
        }
    }
}

impl CadgetApp {
    /// Opens the search, unless a dialog waits for an answer.
    pub(super) fn open_palette(&mut self, ctx: &egui::Context) {
        let asks = self.unsaved.is_some()
            || self.parts_question.is_some()
            || self.template_question.is_some()
            || self.export_warning.is_some()
            || self.hotkeys_window.is_some()
            || self.asks_about_updates();
        if self.palette.is_some() || asks || self.dialog_open() {
            return;
        }
        egui::Popup::close_all(ctx);
        self.drag_start = None;
        let (mouse, m) = ctx.input(|i| (i.pointer.hover_pos(), i.modifiers));
        self.pause = Some(Pause {
            pointer: self.pointer,
            mouse,
            modifiers: Modifiers {
                alt: m.alt,
                shift: m.shift,
                ..Modifiers::NONE
            },
            closed: None,
        });
        self.palette = Some(Palette::default());
        // The user's own templates can be found, too.
        self.shelf.refresh();
    }

    /// Closes the search; an operation in progress goes on where it was.
    pub(super) fn close_palette(&mut self, ctx: &egui::Context) {
        if self.palette.take().is_none() {
            return;
        }
        ctx.memory_mut(|m| m.surrender_focus(field()));
        if let Some(pause) = &mut self.pause {
            pause.closed = Some(ctx.input(|i| i.pointer.latest_pos()));
        }
    }

    /// Ends the pause once the palette is closed and the mouse moves.
    pub(super) fn end_pause(&mut self, ctx: &egui::Context) {
        let Some(Pause {
            pointer,
            closed: Some(then),
            ..
        }) = self.pause
        else {
            return;
        };
        let (now, scrolls) = ctx.input(|i| {
            let scrolls = i.smooth_scroll_delta != Vec2::ZERO;
            (i.pointer.latest_pos(), scrolls)
        });
        let moved = match (then, now) {
            (Some(then), Some(now)) => then.distance(now) > MOVED,
            (then, now) => then != now,
        };
        if moved || scrolls || pointer.is_none() || self.tools.pending.is_none() {
            self.pause = None;
        }
    }

    /// Where the mouse is in the viewport, for the tools; `now` if nothing is paused.
    pub(super) fn paused_pointer(&self, now: Option<Pos2>) -> Option<Pos2> {
        self.pause.as_ref().map_or(now, |p| p.pointer)
    }

    /// Where the mouse is in the window, for what is painted beside it.
    pub(super) fn mouse(&self, ui: &egui::Ui) -> Option<Pos2> {
        match &self.pause {
            Some(pause) => pause.mouse,
            None => ui.input(|i| i.pointer.hover_pos()),
        }
    }

    /// Remembers that `item` was used; an option counts as its tool.
    pub(super) fn used(&mut self, item: Item) {
        let item = item.option_of().map_or(item, Item::Action);
        self.last_used.retain(|i| *i != item);
        self.last_used.insert(0, item);
        self.last_used.truncate(LAST);
    }

    /// Why `item` cannot be chosen now.
    fn refusal(&self, item: &Item) -> Option<&'static str> {
        let nothing = tr!("nothing selected");
        let session = self.session();
        let scene = session.doc.scene();
        let selected = |body: bool, group: bool| {
            let mut ids = self.selection.iter();
            ids.any(|id| body && scene.body(*id).is_some() || group && scene.group(*id).is_some())
        };
        // Drop is a tool: like the others it ends what is in progress.
        let waits = |a: &Action| a.waits() && *a != Action::Drop && self.in_progress();
        let agents = || match &self.mcp.server {
            _ if !self.mcp.options.enabled => Some(tr!("off by --no-mcp")),
            None => Some(tr!("Agent off")),
            Some(Err(_)) => Some(tr!("Agent error")),
            Some(Ok(_)) => None,
        };
        let when = |refused: bool, why: &'static str| refused.then_some(why);
        match item {
            Item::Action(a) if waits(a) => Some(tr!("an operation is in progress")),
            Item::Action(a) => match a {
                Action::Undo => when(!session.doc.can_undo(), tr!("nothing to undo")),
                Action::Redo => when(!session.doc.can_redo(), tr!("nothing to redo")),
                Action::Delete | Action::SaveTemplate => when(self.selection.is_empty(), nothing),
                Action::Group => when(!selected(true, true), tr!("no body selected")),
                Action::Ungroup => when(!selected(false, true), tr!("no group selected")),
                Action::Separate => when(!selected(true, true), tr!("no body selected")),
                Action::DeleteGuides => when(scene.guides.is_empty(), tr!("no guides")),
                Action::Export => {
                    let none = scene.visible_bodies().next().is_none();
                    when(none, tr!("no visible body"))
                }
                Action::Section => {
                    let none = scene.visible_bodies().next().is_none();
                    when(none && !self.section_on(), tr!("no visible body"))
                }
                Action::SectionFlip | Action::SectionCut => {
                    when(self.tools.section.is_none(), tr!("no section view"))
                }
                Action::Origin => when(!self.tools.takes_point(), tr!("no point is needed now")),
                Action::Import => when(self.import.is_some(), tr!("still importing")),
                _ => None,
            },
            Item::Copy => when(self.selection.is_empty(), nothing),
            Item::Paste => {
                let there = self.copied.iter().any(|id| scene.contains(*id));
                when(!there, tr!("nothing copied"))
            }
            Item::LetAgents => agents().filter(|_| !self.mcp.options.enabled),
            Item::CopyCommand | Item::CopyToken => agents(),
            // It may help after an error.
            Item::NewToken => agents().filter(|_| !matches!(self.mcp.server, Some(Err(_)))),
            Item::Own(name) => {
                let item = self.shelf.items.iter().find(|i| i.file.name == *name);
                let good = item.is_some_and(|i| i.content.is_ok());
                when(!good, tr!("cannot be used"))
            }
            _ => None,
        }
    }

    fn section_on(&self) -> bool {
        self.tools.section.is_some() || self.tools.tool == ToolKind::Section
    }

    /// Whether `item` is a switch that is on, or the choice that holds.
    fn is_on(&self, item: &Item) -> bool {
        match item {
            Item::Action(Action::Snap) => self.settings.auto_snap,
            Item::Action(Action::Touchpad) => self.settings.touchpad,
            Item::Action(Action::Transparent) => self.transparent,
            Item::Action(Action::Orthographic) => self.camera.ortho,
            Item::Action(Action::Section) => self.section_on(),
            Item::Action(Action::LookForUpdates) => self.updates.automatic(),
            Item::Theme(choice) => self.settings.theme == *choice,
            Item::Language(choice) => self.settings.language == *choice,
            Item::LetAgents => self.mcp.options.enabled && self.settings.mcp,
            _ => false,
        }
    }

    /// The key of `item` as it is shown, empty if it has none.
    fn key_of(&self, item: &Item) -> String {
        match item {
            Item::Action(action) => self.hotkeys.text(*action),
            Item::Copy => "Ctrl+C".into(),
            Item::Paste => "Ctrl+V".into(),
            _ => String::new(),
        }
    }

    /// What the cards of the tools offer, with the user's templates.
    fn options(&self) -> Vec<Item> {
        let mut all = vec![
            Item::Boolean(BooleanOp::Union),
            Item::Boolean(BooleanOp::Subtract),
            Item::Boolean(BooleanOp::Intersect),
            Item::Edges(EdgeShape::Chamfer),
            Item::Edges(EdgeShape::Rounding),
            Item::Thread(false),
            Item::Thread(true),
            Item::Scale(false),
            Item::Scale(true),
            Item::Rotate(false),
            Item::Rotate(true),
        ];
        all.extend(Outline::ALL.map(Item::Outline));
        let own = self.shelf.items.iter().map(|i| i.file.name.clone());
        all.extend(own.map(Item::Own));
        all
    }

    /// The rows for `query`: what matches, the best first. Without one, what
    /// was used last and below that everything else as in the menus.
    fn rows(&self, query: &str) -> Vec<Row> {
        let words = words(query);
        if words.is_empty() {
            let last = self.last_used.clone();
            let mut all = Item::commands();
            all.retain(|i| !last.contains(i));
            let mut above = "";
            let mut row = |heading, item| Row {
                item,
                heading: (std::mem::replace(&mut above, heading) != heading).then_some(heading),
            };
            let mut rows: Vec<Row> = (last.into_iter())
                .map(|i| row(tr!("Last used"), i))
                .collect();
            rows.extend(all.into_iter().map(|i| row(i.group(), i)));
            return rows;
        }
        let mut found: Vec<_> = (Item::commands().into_iter().chain(self.options()))
            .filter_map(|item| {
                // An option is also found by its tool.
                let tool = item.option_of().map_or("", Action::title);
                let other = format!("{}, {tool}", item.other_words());
                Some((rank(&words, &item.name(), &other)?, item))
            })
            .collect();
        found.sort_by_key(|(rank, _)| *rank); // stable
        options_before_tools(&mut found);
        let row = |(_, item)| Row {
            item,
            heading: None,
        };
        found.into_iter().map(row).collect()
    }

    /// The keys while the search is open. Its field gets those that are left.
    pub(super) fn palette_keys(&mut self, ctx: &egui::Context) {
        let events = ctx.input_mut(|i| std::mem::take(&mut i.events));
        let mut left = Vec::with_capacity(events.len());
        // The key that opened it is still down and types nothing.
        let mut opener = false;
        for event in events {
            if self.palette.is_none() {
                left.push(event);
                continue;
            }
            match event {
                Event::Key {
                    key,
                    physical_key,
                    pressed: true,
                    repeat,
                    modifiers,
                    ..
                } => {
                    let id = physical_key.unwrap_or(key);
                    opener = repeat && self.held.goes_on(id);
                    if opener || self.palette_key(ctx, key, modifiers, repeat) {
                        continue;
                    }
                }
                Event::Text(_) if std::mem::take(&mut opener) => continue,
                _ => {}
            }
            left.push(event);
        }
        ctx.input_mut(|i| i.events = left);
    }

    /// Returns whether `key` is for the list and not for the field.
    pub(super) fn palette_key(
        &mut self,
        ctx: &egui::Context,
        key: Key,
        m: Modifiers,
        repeat: bool,
    ) -> bool {
        let Some(palette) = &self.palette else {
            return false;
        };
        let page = VISIBLE as isize - 1;
        let step = match key {
            Key::ArrowDown => 1,
            Key::ArrowUp => -1,
            Key::PageDown => page,
            Key::PageUp => -page,
            // There is nothing else to go to.
            Key::Tab => return true,
            Key::Escape if repeat => return true,
            Key::Escape => {
                self.close_palette(ctx);
                return true;
            }
            Key::Enter if repeat || m.any() => return true,
            Key::Enter => {
                let mut rows = self.rows(&palette.query);
                if palette.selected < rows.len() {
                    let item = rows.swap_remove(palette.selected).item;
                    self.choose(item, ctx);
                }
                return true;
            }
            _ => return false,
        };
        let last = self.rows(&palette.query).len().saturating_sub(1);
        if let Some(palette) = &mut self.palette {
            palette.selected = palette.selected.saturating_add_signed(step).min(last);
            palette.scroll = true;
        }
        true
    }

    /// Closes the search and does what `item` is, if it can be done now.
    fn choose(&mut self, item: Item, ctx: &egui::Context) {
        if self.refusal(&item).is_none() {
            self.close_palette(ctx);
            self.do_item(item, ctx);
        }
    }

    /// Does what `item` is, for the search and the menus.
    pub(super) fn do_item(&mut self, item: Item, ctx: &egui::Context) {
        self.used(item.clone());
        match item {
            Item::Action(Action::Section) => self.toggle_section(),
            Item::Action(action) => match tool_of(action) {
                Some(tool) => self.take_up(tool),
                None => self.act(action, ctx),
            },
            Item::Copy => self.copy_selection(ctx),
            Item::Paste => self.paste(),
            Item::Theme(choice) => self.set_theme(ctx, choice),
            Item::Language(choice) => self.set_language(choice),
            Item::LetAgents => self.let_agents_connect(!self.settings.mcp),
            Item::CopyCommand => self.copy_agent_command(ctx),
            Item::CopyToken => self.copy_agent_token(ctx),
            Item::NewToken => self.new_agent_token(),
            Item::Licenses => self.show_licenses = true,
            Item::Boolean(op) => {
                self.tools.boolean_op = op;
                self.set_tool(ToolKind::Boolean);
            }
            // As in their cards: what is in progress goes on with the other one.
            Item::Edges(shape) if self.tools.tool == ToolKind::Edges => {
                let step = self.tools.set_edge_shape(shape);
                self.take(step);
            }
            Item::Edges(shape) => {
                self.tools.edge_shape = shape;
                self.set_tool(ToolKind::Edges);
            }
            Item::Thread(hole) if self.tools.tool == ToolKind::Thread => {
                let step = self.tools.set_thread_hole(hole);
                self.take(step);
            }
            Item::Thread(hole) => {
                self.tools.thread_hole = hole;
                self.set_tool(ToolKind::Thread);
            }
            Item::Scale(faces) => {
                self.tools.scale_faces = faces;
                self.set_tool(ToolKind::Scale);
            }
            Item::Rotate(faces) => {
                self.tools.rotate_faces = faces;
                self.set_tool(ToolKind::Rotate);
            }
            Item::Outline(outline) => self.take_template(Template::Outline(outline)),
            Item::Own(name) => {
                let item = self.shelf.items.iter().find(|i| i.file.name == name);
                if let Some(Ok(content)) = item.map(|i| i.content.clone()) {
                    self.take_template(Template::Saved { name, content });
                }
            }
        }
    }

    /// Takes up `tool`. If it is in use, its operation ends with the value it
    /// has, as with its key; but it does not switch to its other way to work.
    fn take_up(&mut self, tool: ToolKind) {
        if tool == self.tools.tool {
            let scene = self.session().doc.scene().clone();
            if let Some(step) = self.tools.confirm(&scene) {
                return self.take(step);
            }
        }
        self.set_tool(tool);
    }

    fn take_template(&mut self, template: Template) {
        self.set_tool(ToolKind::Templates);
        self.status = self.tools.take_template(template);
    }

    /// Takes over the user's templates once they are read. What is selected
    /// stays so if they come before it.
    fn poll_templates(&mut self, palette: &mut Palette, ctx: &egui::Context) {
        let selected = (self.rows(&palette.query).into_iter()).nth(palette.selected);
        if !self.shelf.poll() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        // Who has not moved yet wants the best.
        if let (Some(row), true) = (selected, palette.selected > 0) {
            let mut rows = self.rows(&palette.query).into_iter();
            palette.selected = rows.position(|r| r.item == row.item).unwrap_or(0);
        }
    }

    pub(super) fn palette_ui(&mut self, ctx: &egui::Context) {
        let Some(mut palette) = self.palette.take() else {
            return;
        };
        self.poll_templates(&mut palette, ctx);
        let c = Colors::of(ctx.theme());
        let toolbar = ctx.memory(|m| m.area_rect(Id::unique("cadget tools")));
        let top = toolbar.map_or(80.0, |r| r.bottom() + 12.0);
        let id = Id::unique("cadget palette");
        let area = egui::Modal::default_area(id).anchor(Align2::CENTER_TOP, vec2(0.0, top));
        let mut chosen = None;
        let modal = egui::Modal::new(id)
            .area(area)
            .frame(c.card())
            .backdrop_color(Color32::from_black_alpha(128))
            .show(ctx, |ui| {
                ui.set_width(WIDTH - 12.0);
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                ui.memory_mut(|m| m.request_focus(field()));
                let edit = egui::TextEdit::singleline(&mut palette.query)
                    .id(field())
                    .hint_text(tr!("Find a command…"))
                    .font(FontId::proportional(16.0))
                    .margin(Margin::symmetric(10, 7))
                    .desired_width(f32::INFINITY);
                if ui.add(edit).changed() {
                    palette.selected = 0;
                    palette.scroll = true;
                }
                ui.add_space(6.0);
                let rows = self.rows(&palette.query);
                // An agent may have changed what there is.
                palette.selected = palette.selected.min(rows.len().saturating_sub(1));
                if rows.is_empty() {
                    let (rect, _) = ui.allocate_exact_size(vec2(WIDTH - 12.0, ROW), Sense::hover());
                    let at = rect.left_center() + vec2(10.0, 0.0);
                    let font = FontId::proportional(13.0);
                    let text = tr!("Nothing found. Try another word.");
                    (ui.painter()).text(at, Align2::LEFT_CENTER, text, font, c.muted);
                    return;
                }
                let height = VISIBLE as f32 * ROW;
                egui::ScrollArea::vertical()
                    .max_height(height)
                    // Else it keeps the size of a shorter list.
                    .min_scrolled_height(height)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        let moves = ui.input(|i| i.pointer.delta() != Vec2::ZERO);
                        for (i, row) in rows.into_iter().enumerate() {
                            let start = ui.next_widget_position();
                            if let Some(heading) = row.heading {
                                paint_heading(ui, &c, heading);
                            }
                            let on = palette.selected == i;
                            let named = self.palette_row(ui, &c, &row.item, on);
                            if on && palette.scroll {
                                let all = Rect::from_min_max(start, named.rect.max);
                                ui.scroll_to_rect(all, None);
                            }
                            if named.hovered() && moves {
                                palette.selected = i;
                            }
                            if named.clicked() {
                                chosen = Some(row.item);
                            }
                        }
                        palette.scroll = false;
                    });
            });
        self.palette = Some(palette);
        if modal.should_close() {
            self.close_palette(ctx);
        } else if let Some(item) = chosen {
            self.choose(item, ctx);
        }
    }

    fn palette_row(&self, ui: &mut egui::Ui, c: &Colors, item: &Item, lit: bool) -> egui::Response {
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
        let (name, refusal) = (item.name(), self.refusal(item));
        response.widget_info(|| {
            let kind = egui::Role::ListBoxOption;
            egui::WidgetInfo::selected(kind, refusal.is_none(), lit, &name)
        });
        if !ui.is_rect_visible(rect) {
            return response;
        }
        let painter = ui.painter();
        if lit {
            let fill = if refusal.is_some() {
                c.hover
            } else {
                c.sel_row
            };
            painter.rect_filled(rect, 6.0, fill);
        }
        let (fg, icon) = match refusal {
            Some(_) => (c.disabled, c.disabled),
            None => (c.text, c.icon),
        };
        let middle = |x: f32, size: f32| {
            Rect::from_center_size(Pos2::new(x, rect.center().y), Vec2::splat(size))
        };
        if let Some(shape) = item.icon() {
            shape.paint(painter, middle(rect.left() + 19.0, 18.0), icon, 1.7);
        }
        // Right to left, so that the name gets what is left.
        let text = |text: String, size: f32, color: Color32, room: f32| {
            let font = FontId::proportional(size);
            let mut job = egui::text::LayoutJob::simple_singleline(text, font, color);
            job.wrap = egui::text::TextWrapping::truncate_at_width(room.max(0.0));
            painter.layout_job(job)
        };
        let place = |galley: Arc<egui::Galley>, x: f32| {
            let at = Pos2::new(x, rect.center().y - galley.size().y / 2.0);
            painter.galley(at, galley, fg);
        };
        let key = text(self.key_of(item), 12.0, c.muted, KEY);
        let key_at = rect.right() - 10.0 - key.size().x;
        place(key, key_at);
        let left = rect.left() + 38.0;
        let right = rect.right() - 10.0 - KEY - 8.0;
        let about = refusal.unwrap_or_else(|| item.group());
        // The reason stays readable.
        let about = text(about.into(), 12.0, c.muted, (right - left) * 0.6);
        let about_at = right - about.size().x;
        place(about, about_at);
        let check = if self.is_on(item) { 20.0 } else { 0.0 };
        let name = text(name, 13.0, fg, about_at - left - 10.0 - check);
        if check > 0.0 {
            let at = middle(left + name.size().x + 14.0, 14.0);
            let color = refusal.map_or(c.accent, |_| c.disabled);
            Icon::Check.paint(painter, at, color, 2.4);
        }
        place(name, left);
        response
    }
}

/// The field to type into.
fn field() -> Id {
    Id::unique("cadget palette query")
}

fn paint_heading(ui: &mut egui::Ui, c: &Colors, text: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEADING), Sense::hover());
    let at = rect.left_bottom() + vec2(10.0, -4.0);
    let font = FontId::proportional(11.0);
    (ui.painter()).text(at, Align2::LEFT_BOTTOM, text, font, c.muted);
}

#[cfg(test)]
mod tests {
    use super::super::testing::Harness;
    use super::*;
    use crate::hotkeys::Hotkey;
    use crate::lang::Language;

    fn v(x: f64, y: f64, z: f64) -> DVec3 {
        DVec3::new(x, y, z)
    }

    /// An app with `tool` and a 20 × 20 × 10 box at the origin.
    fn with_box(tool: ToolKind) -> (Harness, EntityId) {
        let mut h = Harness::new();
        let id = h.boxed(DVec3::ZERO, v(20.0, 20.0, 10.0));
        h.app.set_tool(tool);
        (h, id)
    }

    fn settle(h: &mut Harness) {
        for _ in 0..4 {
            h.run(Vec::new());
        }
    }

    fn open(h: &mut Harness) {
        h.modifiers = Modifiers::COMMAND;
        h.key(Key::F);
        h.modifiers = Modifiers::NONE;
        settle(h);
        assert!(h.app.palette.is_some());
    }

    /// Opens it and types `query`.
    fn find(h: &mut Harness, query: &str) {
        open(h);
        for c in query.chars() {
            h.run(vec![Event::Text(c.into())]);
        }
        settle(h);
        assert_eq!(h.app.palette.as_ref().unwrap().query, query);
    }

    /// Finds `query` and takes the first.
    fn take(h: &mut Harness, query: &str) {
        find(h, query);
        h.key(Key::Enter);
        assert!(h.app.palette.is_none(), "{query}");
    }

    fn names(h: &Harness, query: &str) -> Vec<String> {
        let rows = h.app.rows(query);
        rows.iter().map(|r| r.item.name()).collect()
    }

    fn row(h: &Harness, name: &str) -> Rect {
        let at = h.texts.iter().rfind(|(t, _)| t == name);
        at.unwrap_or_else(|| panic!("no '{name}'")).1
    }

    fn card(h: &Harness) -> Rect {
        let shown = |t: &str| ["Find a command…", "Befehl suchen…"].contains(&t);
        let field = h.texts.iter().rfind(|(t, _)| shown(t)).unwrap().1;
        Rect::from_min_size(field.min - vec2(16.0, 13.0), vec2(WIDTH, 332.0))
    }

    #[test]
    fn its_key_opens_it_and_what_is_typed_goes_into_the_field() {
        let mut h = Harness::new();
        assert_eq!(h.app.hotkeys.text(Action::FindCommand), "Ctrl+F");
        find(&mut h, "l5");
        assert_eq!(h.app.tools.tool, ToolKind::Rectangle, "no tool has started");
        h.key(Key::Backspace);
        assert_eq!(h.app.palette.as_ref().unwrap().query, "l");
        // Nor does what is copied and pasted reach the model.
        h.ctrl(Event::Paste("ine".into()));
        assert_eq!(h.app.palette.as_ref().unwrap().query, "line");
        h.key(Key::Escape);
        assert!(h.app.palette.is_none());
        assert_eq!(h.app.tools.tool, ToolKind::Rectangle);
        // The keys work again at once.
        h.key(Key::L);
        assert_eq!(h.app.tools.tool, ToolKind::Line);
    }

    #[test]
    fn a_click_beside_it_closes_it_and_does_nothing_else() {
        let (mut h, id) = with_box(ToolKind::Select);
        open(&mut h);
        h.click_at(row(&h, "Circle").center() + vec2(-40.0, 0.0));
        assert_eq!(
            h.app.tools.tool,
            ToolKind::Circle,
            "a click on a row takes it"
        );
        h.app.set_tool(ToolKind::Select);
        open(&mut h);
        let at = h.at(v(12.0, 0.0, 1.0));
        assert!(!card(&h).contains(at));
        h.click_at(at);
        assert!(h.app.palette.is_none() && h.app.selection.is_empty());
        h.click_at(at);
        assert_eq!(h.app.selection, [id]);
    }

    #[test]
    fn it_is_on_top_of_the_menu() {
        let mut h = Harness::new();
        h.run(Vec::new());
        let at = row(&h, "untitled").right_center();
        let mut menu = at;
        while !h.shows("Help") && menu.x < at.x + 60.0 {
            menu.x += 8.0;
            h.click_at(menu);
        }
        let entry = "Find a command…  Ctrl+F";
        assert!(row(&h, entry).bottom() < row(&h, "File").top());
        h.press(entry);
        settle(&mut h);
        assert!(h.app.palette.is_some() && h.shows("Rectangle"));
        assert!(!h.shows(entry), "the menu is closed");
    }

    #[test]
    fn a_key_held_down_types_nothing_even_if_it_is_a_letter() {
        let mut h = Harness::new();
        let key = Hotkey::parse("W").unwrap();
        h.app.hotkeys.set(Action::FindCommand, vec![key]);
        let press = || {
            let key = Event::Key {
                key: Key::W,
                physical_key: Some(Key::W),
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            };
            vec![key, Event::Text("w".into())]
        };
        for _ in 0..6 {
            h.run(press());
        }
        assert_eq!(h.app.palette.as_ref().unwrap().query, "");
        h.run(vec![Event::Key {
            key: Key::W,
            physical_key: Some(Key::W),
            pressed: false,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]);
        h.run(press());
        assert_eq!(h.app.palette.as_ref().unwrap().query, "w");
    }

    #[test]
    fn everything_is_found_by_its_name_in_both_languages() {
        for language in [Language::English, Language::German] {
            lang::set(language);
            let h = Harness::new();
            let all = Item::commands();
            for a in Action::all().filter(|a| *a != Action::FindCommand) {
                assert!(all.contains(&Item::Action(a)), "{a:?}");
            }
            for item in all.into_iter().chain(h.app.options()) {
                let name = item.name();
                let best = h.app.rows(&name).swap_remove(0).item;
                assert_eq!(best.name(), name);
            }
            // Neither recent files nor the pages of the website.
            for page in [
                tr!("Get started"),
                tr!("Tools and keys"),
                tr!("Open recent"),
            ] {
                assert!(names(&h, page).is_empty(), "{page}");
            }
        }
    }

    #[test]
    fn words_match_in_parts_in_any_order_and_without_umlauts() {
        let mut h = Harness::new();
        assert_eq!(names(&h, "TEMPL fold"), ["Open the template folder"]);
        assert_eq!(names(&h, "fold templ"), ["Open the template folder"]);
        assert!(names(&h, "retcangle").is_empty(), "no typos");
        assert!(names(&h, "rechteck").is_empty(), "only this language");
        lang::set(Language::German);
        for query in ["löschen", "loeschen", "loschen", "LÖSCH"] {
            assert_eq!(names(&h, query)[0], "Löschen", "{query}");
        }
        for query in ["maßband", "massband"] {
            assert_eq!(names(&h, query), ["Maßband"], "{query}");
        }
        assert!(names(&h, "rectangle").is_empty());
        assert_eq!(fit("ö", "Kopieren", "Schrott"), None, "an umlaut is meant");
        h.run(Vec::new());
    }

    #[test]
    fn the_beginning_of_a_name_comes_first_then_of_a_word_then_the_rest() {
        assert_eq!(fit("re", "Rectangle", ""), Some(0));
        assert_eq!(fit("re", "Rounded rectangle", ""), Some(1));
        assert_eq!(fit("re", "Move, scale; more", "re"), Some(2));
        assert_eq!(fit("re", "Scale", "bigger, resize"), Some(3));
        assert_eq!(fit("re", "Scale", ""), None);
        let h = Harness::new();
        assert_eq!(
            names(&h, "hole"),
            [
                "Hole",
                "Scale whole bodies",
                "Rotate whole bodies",
                "Keyhole",
                "Push/Pull",
                "Subtract",
                "Slot",
                "Teardrop"
            ]
        );
        assert_eq!(names(&h, "save")[..2], ["Save", "Save as…"]);
        assert_eq!(names(&h, "sub"), ["Subtract"]);
    }

    #[test]
    fn what_people_want_to_do_finds_the_command() {
        let cases = [
            (
                Language::English,
                [
                    ("hole", vec!["Hole", "Push/Pull"]),
                    ("round off", vec!["Edges", "Rounding"]),
                    ("measure", vec!["Tape measure"]),
                    ("mirror", vec!["Scale", "Scale whole bodies"]),
                    ("shortcut", vec!["Hotkeys…"]),
                    ("print", vec!["Export…"]),
                ],
            ),
            (
                Language::German,
                [
                    ("Loch", vec!["Loch", "Drücken/Ziehen"]),
                    ("abrunden", vec!["Kanten", "Rundung"]),
                    ("messen", vec!["Maßband"]),
                    ("spiegeln", vec!["Skalieren", "Ganze Körper skalieren"]),
                    ("tastatur", vec!["Tastenkürzel…"]),
                    ("drucken", vec!["Exportieren…"]),
                ],
            ),
        ];
        for (language, cases) in cases {
            lang::set(language);
            let h = Harness::new();
            for (query, wanted) in cases {
                let found = names(&h, query);
                for name in wanted {
                    assert!(found.iter().any(|f| f == name), "{query}: {found:?}");
                }
            }
        }
    }

    #[test]
    fn an_option_that_is_meant_comes_before_its_tool() {
        let cases = [
            (Language::English, "round off", "Rounding"),
            (Language::English, "bevel", "Chamfer"),
            (Language::German, "abrunden", "Rundung"),
            (Language::German, "kanten abrunden", "Rundung"),
            (Language::German, "anfasen", "Fase"),
            (Language::German, "neigen", "Eine Fläche drehen"),
            (Language::German, "keil", "Eine Fläche drehen"),
            (Language::English, "tilt", "Rotate one face"),
            // The tool itself, and what both of its options do.
            (Language::German, "kanten", "Kanten"),
            (Language::German, "schraube", "Gewinde"),
        ];
        for (language, query, first) in cases {
            lang::set(language);
            let h = Harness::new();
            assert_eq!(names(&h, query)[0], first, "{query}");
        }
    }

    /// What "mirror" leads to.
    #[test]
    fn scale_mirrors_with_a_negative_factor() {
        let mut h = Harness::new();
        let id = h.boxed(DVec3::ZERO, v(20.0, 20.0, 10.0));
        h.app.set_tool(ToolKind::Scale);
        h.app.selection = vec![id];
        h.click(DVec3::ZERO);
        h.enter("-1;1;1");
        assert_eq!(h.bounds(id), [[-20.0, 0.0, 0.0], [0.0, 20.0, 10.0]]);
        assert!(h.scene().body(id).unwrap().cached().volume() > 0.0);
    }

    #[test]
    fn the_last_five_come_first_and_options_only_if_they_match() {
        let (mut h, _) = with_box(ToolKind::Select);
        open(&mut h);
        assert!(!h.shows("Last used") && h.shows("Tools"));
        assert!(!h.shows("Union") && !h.shows("Hexagon"));
        let options = h.app.options();
        assert!(h.app.rows("").iter().all(|r| !options.contains(&r.item)));
        h.key(Key::Escape);

        // By key, toolbar, the clipboard's keys, a menu and the search.
        h.key(Key::L);
        h.key(Key::V);
        h.key(Key::V);
        h.copy();
        let ctx = h.ctx.clone();
        h.app.do_item(Item::Licenses, &ctx);
        h.app.show_licenses = false;
        take(&mut h, "circle");
        take(&mut h, "intersect");
        let first = |h: &Harness| names(h, "")[..LAST].to_vec();
        let now = [
            "Boolean",
            "Circle",
            "Licenses",
            "Copy",
            "Transparent bodies",
        ];
        assert_eq!(first(&h), now);
        let toolbar = h.ctx.memory(|m| m.area_rect(Id::unique("cadget tools")));
        h.click_at(toolbar.unwrap().left_center() + vec2(26.0, 0.0));
        assert_eq!(first(&h)[..2], ["Select", "Boolean"]);
        open(&mut h);
        assert!(h.shows("Last used"));
        // Nothing is there twice, and the rest is in the order of the menus.
        let all = names(&h, "");
        assert_eq!(all.len(), Item::commands().len());
        assert_eq!(all.iter().filter(|n| *n == "Boolean").count(), 1);
        let headings: Vec<_> = h.app.rows("").iter().filter_map(|r| r.heading).collect();
        let menus = ["Tools", "File", "Edit", "View", "Agent", "Help"];
        assert_eq!(headings[0], "Last used");
        assert_eq!(headings[1..], menus);
    }

    #[test]
    fn what_cannot_be_done_now_says_why_and_is_not_chosen() {
        let mut h = Harness::new();
        for (query, why) in [
            ("undo", "nothing to undo"),
            ("redo", "nothing to redo"),
            ("ungroup", "no group selected"),
            ("group", "no body selected"),
            ("delete", "nothing selected"),
            ("copy", "nothing selected"),
            ("paste", "nothing copied"),
            ("export", "no visible body"),
            ("section: cut", "no section view"),
            ("delete all guides", "no guides"),
            ("let agents", "off by --no-mcp"),
        ] {
            find(&mut h, query);
            assert!(h.shows(why), "{query}: {why}");
            let status = h.app.status.clone();
            h.key(Key::Enter);
            settle(&mut h);
            h.press(why);
            assert!(h.app.palette.is_some(), "{query}");
            assert_eq!(h.app.status, status, "{query}");
            h.key(Key::Escape);
        }
        h.draw(0.0);
        take(&mut h, "undo");
        assert!(h.scene().sketch.is_empty());
        take(&mut h, "redo");
        assert_eq!(h.scene().sketch.len(), 1);
    }

    #[test]
    fn arrows_go_through_the_list_and_the_mouse_lights_a_row() {
        let mut h = Harness::new();
        open(&mut h);
        let selected = |h: &Harness| h.app.palette.as_ref().unwrap().selected;
        h.key(Key::ArrowUp);
        assert_eq!(selected(&h), 0);
        for _ in 0..12 {
            h.key(Key::ArrowDown);
        }
        settle(&mut h);
        settle(&mut h);
        assert_eq!(selected(&h), 12);
        let last = names(&h, "")[12].clone();
        assert!(card(&h).contains_rect(row(&h, &last)), "it scrolls there");
        let other = row(&h, "Move").center();
        h.run(vec![Event::PointerMoved(other)]);
        h.run(vec![Event::PointerMoved(other + vec2(3.0, 0.0))]);
        assert_eq!(names(&h, "")[selected(&h)], "Move");
        // A mouse that rests there does not hold it.
        h.key(Key::ArrowDown);
        settle(&mut h);
        assert_eq!(names(&h, "")[selected(&h)], "Rotate");
        h.key(Key::Enter);
        assert_eq!(h.app.tools.tool, ToolKind::Rotate);
    }

    #[test]
    fn a_pull_waits_behind_it_and_goes_on_with_its_value() {
        let (mut h, id) = with_box(ToolKind::PushPull);
        h.click(v(10.0, 10.0, 10.0));
        h.point(v(10.0, 10.0, 17.0));
        h.run(Vec::new());
        let value = |h: &Harness| h.app.tools.readout().1;
        let before = value(&h);
        assert!(!before.is_empty());
        find(&mut h, "xy12");
        h.run(vec![Event::PointerMoved(Pos2::new(300.0, 500.0))]);
        h.run(vec![Event::PointerMoved(Pos2::new(900.0, 300.0))]);
        h.key(Key::ArrowDown);
        h.alt_tap();
        assert_eq!(value(&h), before, "neither the mouse nor the keys reach it");
        assert_eq!(h.app.tools.measurement, "");
        h.key(Key::Escape);
        settle(&mut h);
        assert!(matches!(
            h.app.tools.pending,
            Some(Pending::PushPull { .. })
        ));
        assert_eq!(value(&h), before, "until the mouse moves");
        // A click where the mouse is now takes what is shown.
        let click = |pressed| Event::PointerButton {
            pos: Pos2::new(900.0, 300.0),
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        h.run(vec![click(true)]);
        h.run(vec![click(false)]);
        assert!(h.app.tools.pending.is_none());
        let height: f64 = before.replace(',', ".").trim().parse().unwrap();
        assert!(
            (h.bounds(id)[1][2] - 10.0 - height).abs() < 0.02,
            "{before}"
        );
    }

    #[test]
    fn after_it_a_pull_follows_the_mouse_again() {
        let (mut h, _) = with_box(ToolKind::PushPull);
        h.click(v(10.0, 10.0, 10.0));
        h.point(v(10.0, 10.0, 17.0));
        h.run(Vec::new());
        let before = h.app.tools.readout().1;
        open(&mut h);
        h.key(Key::Escape);
        h.point(v(10.0, 10.0, 25.0));
        h.run(Vec::new());
        assert_ne!(h.app.tools.readout().1, before);
        assert!(h.app.pause.is_none());
    }

    #[test]
    fn a_typed_value_waits_and_only_a_tool_ends_the_operation() {
        let (mut h, id) = with_box(ToolKind::PushPull);
        h.click(v(10.0, 10.0, 10.0));
        h.point(v(10.0, 10.0, 17.0));
        for c in "12".chars() {
            h.run(vec![Event::Text(c.into())]);
        }
        find(&mut h, "snap 99");
        h.key(Key::Backspace);
        h.key(Key::Escape);
        assert_eq!(h.app.tools.measurement, "12");
        // Views have to wait, a switch does not disturb it.
        find(&mut h, "iso");
        assert!(h.shows("an operation is in progress"));
        h.key(Key::Enter);
        assert!(h.app.palette.is_some());
        h.key(Key::Escape);
        take(&mut h, "transparent");
        assert!(h.app.transparent && h.app.tools.measurement == "12");
        h.key(Key::Enter);
        assert_eq!(h.bounds(id)[1][2], 22.0);

        h.click(v(10.0, 10.0, 22.0));
        h.run(vec![Event::Text("5".into())]);
        take(&mut h, "circle");
        assert_eq!(h.app.tools.tool, ToolKind::Circle);
        assert!(h.app.tools.pending.is_none() && h.app.tools.measurement.is_empty());
        assert_eq!(h.bounds(id)[1][2], 22.0);
    }

    #[test]
    fn a_move_by_a_typed_distance_keeps_its_direction() {
        let (mut h, id) = with_box(ToolKind::Move);
        h.click(v(10.0, 10.0, 10.0));
        // Without a locked axis it goes where the mouse went.
        h.point(v(30.0, 15.0, 10.0));
        h.run(vec![Event::Text("7".into())]);
        h.run(Vec::new());
        let before = h.app.tools.preview.clone();
        assert!(matches!(before, Some(Command::Move(_))));
        open(&mut h);
        h.run(vec![Event::PointerMoved(Pos2::new(200.0, 300.0))]);
        h.key(Key::Escape);
        settle(&mut h);
        assert_eq!(h.app.tools.preview, before);
        h.key(Key::Enter);
        assert_ne!(h.bounds(id)[0], [0.0, 0.0, 0.0]);
    }

    #[test]
    fn a_section_plane_on_the_move_waits_too() {
        let (mut h, id) = with_box(ToolKind::Select);
        h.app.selection = vec![id];
        h.key(Key::X);
        h.click(v(10.0, 10.0, 5.0));
        h.point(v(10.0, 10.0, 8.0));
        h.run(Vec::new());
        assert!(matches!(h.app.tools.pending, Some(Pending::Section { .. })));
        let before = h.app.tools.section;
        find(&mut h, "zz");
        h.run(vec![Event::PointerMoved(Pos2::new(200.0, 200.0))]);
        h.run(Vec::new());
        assert_eq!(h.app.tools.section, before);
        h.key(Key::Escape);
        settle(&mut h);
        assert_eq!(h.app.tools.section, before);
        assert!(matches!(h.app.tools.pending, Some(Pending::Section { .. })));
        h.key(Key::Escape);
        assert!(
            h.app.tools.pending.is_none(),
            "Esc is that of the tool again"
        );
        assert_ne!(h.app.tools.section, before);
    }

    #[test]
    fn picked_edges_survive_it() {
        let (mut h, _) = with_box(ToolKind::Edges);
        h.click(v(20.0, 10.0, 10.0));
        let runs = |h: &Harness| h.app.tools.picked.as_ref().map(|p| p.runs.len());
        let picked = runs(&h);
        assert!(picked.is_some());
        open(&mut h);
        h.key(Key::Escape);
        assert_eq!(runs(&h), picked);
        // As a click in the card.
        h.app.tools.edge_shape = EdgeShape::Chamfer;
        take(&mut h, "rounding");
        assert_eq!(runs(&h), picked);
        assert_eq!(h.app.tools.edge_shape, EdgeShape::Rounding);
    }

    #[test]
    fn switches_show_their_state_and_change_it() {
        let mut h = Harness::new();
        for (query, item) in [
            ("auto-snap", Item::Action(Action::Snap)),
            ("trackpad", Item::Action(Action::Touchpad)),
            ("transparent", Item::Action(Action::Transparent)),
            ("orthographic", Item::Action(Action::Orthographic)),
        ] {
            let before = h.app.is_on(&item);
            take(&mut h, query);
            assert_ne!(h.app.is_on(&item), before, "{query}");
        }
        take(&mut h, "theme: dark");
        assert!(h.app.settings.theme == ThemeChoice::Dark);
        assert!(h.app.is_on(&Item::Theme(ThemeChoice::Dark)));
        assert!(!h.app.is_on(&Item::Theme(ThemeChoice::System)));
        take(&mut h, "deutsch");
        assert!(h.app.is_on(&Item::Language(LanguageChoice::German)));
        find(&mut h, "englisch");
        assert!(h.shows("Sprache: English"));
        h.key(Key::Escape);
        lang::set(Language::English);
        let (mut h, id) = with_box(ToolKind::Select);
        h.app.selection = vec![id];
        for on in [true, false] {
            take(&mut h, "section");
            assert_eq!(h.app.is_on(&Item::Action(Action::Section)), on);
        }
    }

    #[test]
    fn the_entries_about_agents_work() {
        let mut h = Harness::with(McpOptions {
            enabled: true,
            port: 0, // any that is free
        });
        assert!(h.app.is_on(&Item::LetAgents));
        take(&mut h, "claude code");
        assert!(h.app.status.starts_with("copied: run it in a terminal"));
        take(&mut h, "copy token");
        assert_eq!(h.app.status, "token copied");
        let token = h.app.mcp.token.clone();
        take(&mut h, "new token");
        assert!(h.app.mcp.token.is_some() && h.app.mcp.token != token);
        take(&mut h, "let agents");
        assert!(!h.app.settings.mcp && h.app.mcp.server.is_none());
        for item in [Item::CopyCommand, Item::CopyToken, Item::NewToken] {
            assert_eq!(h.app.refusal(&item), Some("Agent off"), "{item:?}");
        }
        assert_eq!(h.app.refusal(&Item::LetAgents), None);
    }

    #[test]
    fn an_option_opens_its_tool_with_it_turned_on() {
        let mut h = Harness::new();
        h.app.tools.boolean_op = BooleanOp::Union;
        take(&mut h, "subtract");
        assert_eq!(h.app.tools.tool, ToolKind::Boolean);
        assert!(h.app.tools.boolean_op == BooleanOp::Subtract);
        // The tool itself does not go on to the next operation.
        take(&mut h, "boolean");
        assert!(h.app.tools.boolean_op == BooleanOp::Subtract);
        for (query, hole) in [("hole", true), ("rod", false), ("hole", true)] {
            take(&mut h, query);
            assert_eq!(h.app.tools.tool, ToolKind::Thread);
            assert_eq!(h.app.tools.thread_hole, hole);
        }
        for (query, face) in [("one face", true), ("whole", false)] {
            take(&mut h, query);
            assert_eq!(h.app.tools.tool, ToolKind::Scale);
            assert_eq!(h.app.tools.scale_faces, face);
        }
        for (query, face) in [("wedge", true), ("rotate whole", false)] {
            take(&mut h, query);
            assert_eq!(h.app.tools.tool, ToolKind::Rotate);
            assert_eq!(h.app.tools.rotate_faces, face);
        }
        take(&mut h, "chamfer");
        assert_eq!(h.app.tools.tool, ToolKind::Edges);
        take(&mut h, "hexagon");
        assert_eq!(h.app.tools.tool, ToolKind::Templates);
        assert!(matches!(
            h.app.tools.template,
            Some(Template::Outline(Outline::Hexagon { .. }))
        ));
        assert!(h.app.status.starts_with("Hexagon: click"));
    }

    #[test]
    fn own_templates_are_found_without_opening_their_tool() {
        let dir = tempfile::tempdir().unwrap();
        let (mut h, id) = with_box(ToolKind::Select);
        let folder = cadget_io::TemplateFolder::new(dir.path().join("templates"));
        let content = cadget_core::template_of(&h.scene(), &[id]).unwrap();
        folder.save("Größe M5", &content).unwrap();
        h.app.shelf = Shelf::new(Some(folder));
        assert!(names(&h, "groesse").is_empty());
        find(&mut h, "o");
        // The second row stays selected when the template comes.
        h.key(Key::ArrowDown);
        let chosen = |h: &Harness| {
            let palette = h.app.palette.as_ref().unwrap();
            names(h, &palette.query)[palette.selected].clone()
        };
        let before = chosen(&h);
        let start = std::time::Instant::now();
        while names(&h, "groesse").is_empty() {
            assert!(start.elapsed().as_secs() < 10, "not read");
            h.run(Vec::new());
        }
        assert_eq!(chosen(&h), before);
        h.key(Key::Escape);
        take(&mut h, "m5 grosse");
        assert_eq!(h.app.tools.tool, ToolKind::Templates);
        assert!(matches!(h.app.tools.pending, Some(Pending::Template)));
    }

    #[test]
    fn it_does_not_open_over_a_question() {
        let (mut h, _) = with_box(ToolKind::Select);
        let press = |h: &mut Harness| {
            h.modifiers = Modifiers::COMMAND;
            h.key(Key::F);
            h.modifiers = Modifiers::NONE;
            let ctx = h.ctx.clone();
            h.app.open_palette(&ctx);
            h.app.palette.is_some()
        };
        h.app.open_hotkeys();
        assert!(!press(&mut h));
        h.app.hotkeys_window = None;
        h.app.unsaved = Some(Next::Quit);
        assert!(!press(&mut h));
        h.app.unsaved = None;
        h.app.export_warning = Some(Vec::new());
        assert!(!press(&mut h));
        h.app.export_warning = None;
        h.app.ask = Some(Purpose::Open);
        let ctx = h.ctx.clone();
        h.app.open_palette(&ctx);
        assert!(h.app.palette.is_none());
        h.app.ask = None;
        // Closing the window asks in its place.
        open(&mut h);
        h.run_with(Vec::new(), true);
        settle(&mut h);
        assert!(h.app.unsaved.is_some() && h.app.palette.is_none());
        assert!(h.shows("Unsaved changes"));
    }

    #[test]
    fn it_fits_the_smallest_window_with_at_most_ten_rows() {
        for language in [Language::English, Language::German] {
            lang::set(language);
            let (mut h, id) = with_box(ToolKind::Move);
            h.size = Vec2::from(MIN_WINDOW);
            h.app.selection = vec![id];
            open(&mut h);
            let card = card(&h);
            assert!((card.center().x - h.size.x / 2.0).abs() < 2.0, "{card}");
            let toolbar = h.ctx.memory(|m| m.area_rect(Id::unique("cadget tools")));
            assert!(card.top() > toolbar.unwrap().bottom());
            assert!(card.bottom() < h.size.y);
            // Of all names, groups and reasons none is cut short or touches the next.
            let ctx = h.ctx.clone();
            let width = |text: &str, size: f32| {
                let font = FontId::proportional(size);
                let color = Color32::BLACK;
                ctx.fonts_mut(|f| f.layout_no_wrap(text.into(), font, color).size().x)
            };
            h.app.tools.pending = Some(Pending::Template);
            for item in Item::commands().into_iter().chain(h.app.options()) {
                let about = h.app.refusal(&item).unwrap_or_else(|| item.group());
                let name = item.name();
                let used = width(&name, 13.0) + width(about, 12.0) + 30.0;
                let room = WIDTH - 12.0 - 38.0 - 10.0 - KEY - 8.0;
                assert!(used <= room, "{name} · {about}: {used} of {room}");
                assert!(width(&h.app.key_of(&item), 12.0) <= KEY, "{name}");
            }
        }
    }
}
