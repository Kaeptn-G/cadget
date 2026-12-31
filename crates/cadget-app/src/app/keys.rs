//! Keys: what they do, and the window that changes them.

use super::*;
use crate::hotkeys::{Group, Hotkey, is_modifier, is_value};
use crate::theme::Colors;
use egui::{Event, RichText};

/// The keys held down.
#[derive(Default)]
pub(super) struct Held {
    down: HashSet<Key>,
    /// Those that started something when they went down.
    acted: HashSet<Key>,
}

impl Held {
    /// Whether the key `id`, still held down, started something.
    pub fn goes_on(&self, id: Key) -> bool {
        self.acted.contains(&id)
    }
}

/// The window that lists the actions, while it is open.
#[derive(Default)]
pub(super) struct HotkeysWindow {
    /// The action the next key is for.
    pub capture: Option<Action>,
    /// What waits for the answer to a question.
    pub ask: Option<Ask>,
    /// What came of the last change.
    pub note: String,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Ask {
    /// Whether to give the action these keys, which others have.
    Move(Action, Vec<Hotkey>),
    ResetAll,
}

/// What the user did in the window.
enum Did {
    Capture(Action),
    Set(Action, Vec<Hotkey>),
    ResetAll,
    Answer(bool),
    GiveUp,
    Close,
}

impl CadgetApp {
    /// Marks the keys that repeat because they are held down. egui goes by
    /// what a key types, which is another when Shift is let go first.
    pub(super) fn track_keys(&mut self, ctx: &egui::Context) {
        ctx.input_mut(|i| {
            for event in &mut i.events {
                match event {
                    Event::Key {
                        key,
                        physical_key,
                        pressed,
                        repeat,
                        ..
                    } => {
                        let id = physical_key.unwrap_or(*key);
                        if *pressed {
                            *repeat = !self.held.down.insert(id);
                        } else {
                            self.held.down.remove(&id);
                        }
                    }
                    Event::WindowFocused(false) => self.held.down.clear(),
                    _ => {}
                }
            }
        });
    }

    /// Whether typed digits set the value of an operation. After Drop or Lay
    /// flat nothing waits for them.
    pub(super) fn in_progress(&self) -> bool {
        let pending = self.tools.pending;
        pending.is_some_and(|p| !matches!(p, Pending::Placed { .. }))
    }

    /// Whether a value has been begun, so that letters may belong to its unit.
    fn typing(&self) -> bool {
        self.in_progress() && !self.tools.measurement.is_empty()
    }

    pub(super) fn handle_keys(&mut self, ctx: &egui::Context) {
        let events = ctx.input_mut(|i| std::mem::take(&mut i.events));
        let mut left = Vec::with_capacity(events.len());
        let mut events = events.into_iter().peekable();
        // The last key did something, so what it types is no value.
        let mut used = false;
        while let Some(event) = events.next() {
            if self.palette.is_some() {
                // It just opened: the rest is for its field, but not what its key types.
                let own = std::mem::take(&mut used) && matches!(event, Event::Text(_));
                left.extend((!own).then_some(event));
                continue;
            }
            match &event {
                // These come instead of the keys C and V.
                Event::Copy => self.copy_selection(ctx),
                Event::Paste(_) | Event::PasteImage(_) => self.paste(),
                Event::Text(t) => {
                    if !used && self.in_progress() && is_value(t, self.typing()) {
                        self.tools.measurement.push_str(t);
                    }
                    used = false;
                }
                Event::Key { pressed: true, .. } => {
                    let text = match events.peek() {
                        Some(Event::Text(t)) => Some(t.as_str()),
                        _ => None,
                    };
                    used = self.key_pressed(ctx, &event, text);
                    if used {
                        continue;
                    }
                }
                _ => {}
            }
            left.push(event);
        }
        ctx.input_mut(|i| i.events = left);
    }

    /// Does what the key in `event` is for; `text` is what it types. Returns
    /// whether it is for anything here.
    fn key_pressed(&mut self, ctx: &egui::Context, event: &Event, text: Option<&str>) -> bool {
        let &Event::Key {
            key,
            physical_key,
            repeat,
            modifiers: m,
            ..
        } = event
        else {
            return false;
        };
        let id = physical_key.unwrap_or(key);
        // Held down, it goes on as what it was.
        let acted = repeat && self.held.acted.contains(&id);
        self.held.acted.remove(&id);
        let plain = !m.command && !m.ctrl && !m.alt;
        let typing = self.typing();
        let value = match text {
            Some(t) => is_value(t, typing),
            None => Hotkey::new(key, m).is_some_and(|k| k.is_value(typing)),
        };
        if plain && !acted && self.in_progress() && value {
            return false;
        }
        if !(plain && self.fixed_key(key, repeat)) {
            let Some(action) = self.hotkeys.find(key, m) else {
                return false;
            };
            // A held key must not start and end one operation after another.
            if (!repeat || action.repeats()) && self.may_run(action) {
                self.act(action, ctx);
            }
        }
        self.held.acted.insert(id);
        true
    }

    /// The keys that cannot be changed. Returns whether `key` is one that
    /// does something now.
    fn fixed_key(&mut self, key: Key, repeat: bool) -> bool {
        let in_progress = self.in_progress();
        match key {
            Key::Backspace if in_progress => {
                self.tools.measurement.pop();
            }
            Key::Enter if !in_progress => return false,
            Key::Backspace | Key::Enter | Key::Escape if repeat => {}
            Key::ArrowRight | Key::ArrowLeft | Key::ArrowUp if repeat => {}
            Key::Backspace => self.delete_selected(),
            Key::Enter => self.enter(),
            Key::ArrowRight => self.toggle_axis_lock(Axis::X),
            Key::ArrowLeft => self.toggle_axis_lock(Axis::Y),
            Key::ArrowUp => self.toggle_axis_lock(Axis::Z),
            Key::Escape => {
                if self.tools.pending.is_some() {
                    self.cancel();
                } else if !self.selection.is_empty() {
                    self.select(&[], Modifiers::NONE);
                } else if self.open_group.is_some() {
                    self.leave_group();
                } else {
                    self.set_tool(ToolKind::Select);
                }
            }
            _ => return false,
        }
        true
    }

    /// Whether the key of `action` may start it now.
    fn may_run(&self, action: Action) -> bool {
        // Once a value is typed, only the key of the tool itself ends the operation.
        let other_tool = tool_of(action).is_some_and(|t| t != self.tools.tool);
        !(action.waits() && self.in_progress() || other_tool && self.typing())
    }

    /// Does what `action` is, from its key or a menu.
    pub(super) fn act(&mut self, action: Action, ctx: &egui::Context) {
        if action == Action::FindCommand {
            return self.open_palette(ctx);
        }
        self.used(Item::Action(action));
        if let Some(tool) = tool_of(action) {
            return self.tool_key(tool);
        }
        match action {
            Action::Drop => self.start_drop(),
            Action::Section => self.section_key(),
            Action::SectionFlip | Action::SectionCut if self.tools.section.is_none() => {
                self.status = tr!("turn the section view on first[ ({section})]").into();
            }
            Action::SectionFlip => self.flip_section(),
            Action::SectionCut => self.cut_at_section(),
            Action::Origin => self.origin_point(),
            Action::Front => self.camera.set_view(StandardView::Front),
            Action::Back => self.camera.set_view(StandardView::Back),
            Action::Left => self.camera.set_view(StandardView::Left),
            Action::Right => self.camera.set_view(StandardView::Right),
            Action::Top => self.camera.set_view(StandardView::Top),
            Action::Bottom => self.camera.set_view(StandardView::Bottom),
            Action::Iso => self.camera.set_view(StandardView::Iso),
            Action::Orthographic => self.camera.ortho = !self.camera.ortho,
            Action::ZoomAll => self.frame_all(),
            Action::Transparent => self.toggle_transparent(),
            Action::Snap => self.toggle_snap(),
            Action::Touchpad => self.toggle_touchpad(),
            Action::Theme => self.set_theme(ctx, self.settings.theme.next()),
            Action::New => self.new_project(ctx),
            Action::Open => self.open_dialog(),
            Action::Save => self.save(ctx, false),
            Action::SaveAs => self.save(ctx, true),
            Action::Import => self.ask_for_import(),
            Action::Export => self.export(),
            Action::Quit => self.unless_unsaved(ctx, Next::Quit),
            Action::Undo => {
                self.cancel();
                let undone = self.session().doc.undo();
                self.status = if undone {
                    tr!("undo")
                } else {
                    tr!("nothing to undo")
                }
                .into();
            }
            Action::Redo => {
                let redone = self.session().doc.redo();
                self.status = if redone {
                    tr!("redo")
                } else {
                    tr!("nothing to redo")
                }
                .into();
            }
            Action::SelectAll if self.tools.tool == ToolKind::Edges => self.pick_all_edges(),
            Action::SelectAll => self.select_all(),
            Action::Delete => self.delete_selected(),
            Action::Group => self.group_selection(),
            Action::Ungroup => self.ungroup_selection(),
            Action::Separate => self.separate_selection(),
            Action::SaveTemplate => self.ask_to_save_template(),
            Action::TemplateFolder => self.open_template_folder(),
            Action::DeleteGuides => self.delete_guides(),
            Action::Hotkeys => self.open_hotkeys(),
            Action::CheckUpdates => self.check_for_updates(ctx),
            Action::LookForUpdates => self.allow_updates(!self.updates.automatic()),
            Action::FindCommand
            | Action::Select
            | Action::Line
            | Action::Rectangle
            | Action::Circle
            | Action::Sphere
            | Action::Thread
            | Action::PushPull
            | Action::Edges
            | Action::Move
            | Action::Rotate
            | Action::Scale
            | Action::LayFlat
            | Action::Tape
            | Action::Boolean
            | Action::Color
            | Action::Templates => {}
        }
    }

    /// Takes up `tool`. If it is in use, its operation ends with the value it
    /// has, or the tool switches to its other way to work.
    fn tool_key(&mut self, tool: ToolKind) {
        if tool == self.tools.tool {
            let scene = self.session().doc.scene().clone();
            if let Some(step) = self.tools.confirm(&scene) {
                return self.take(step);
            }
            if !self.tools.measurement.is_empty() {
                return;
            }
            match tool {
                ToolKind::Boolean => self.tools.boolean_op = next_op(self.tools.boolean_op),
                // With a selection it starts on that again.
                ToolKind::Scale => {
                    self.tools.scale_faces = !self.tools.scale_faces && self.selection.is_empty()
                }
                ToolKind::Rotate => {
                    self.tools.rotate_faces = !self.tools.rotate_faces && self.selection.is_empty()
                }
                _ => {}
            }
        }
        self.set_tool(tool)
    }

    pub(super) fn open_hotkeys(&mut self) {
        self.hotkeys.refresh();
        self.hotkeys_window = Some(HotkeysWindow::default());
    }

    /// The window gets the keys first: the one it waits for, or the answer
    /// to its question. No action runs while it is open.
    pub(super) fn capture_key(&mut self, ctx: &egui::Context) {
        let Some(window) = &self.hotkeys_window else {
            return;
        };
        let (capture, asking) = (window.capture, window.ask.is_some());
        if capture.is_none() && !asking {
            return;
        }
        let mut pressed = None;
        ctx.input_mut(|i| {
            i.events.retain(|event| {
                let (key, m) = match event {
                    Event::Key {
                        key,
                        pressed: true,
                        repeat,
                        modifiers,
                        ..
                    } => {
                        if *repeat || is_modifier(*key) {
                            return false;
                        }
                        (*key, *modifiers)
                    }
                    Event::Copy => (Key::C, Modifiers::COMMAND),
                    Event::Cut => (Key::X, Modifiers::COMMAND),
                    Event::Paste(_) | Event::PasteImage(_) => (Key::V, Modifiers::COMMAND),
                    Event::Text(_) => return false,
                    _ => return true,
                };
                pressed = pressed.or(Some((key, m)));
                false
            });
        });
        let Some((key, m)) = pressed else { return };
        if asking {
            match key {
                Key::Escape => self.hotkeys_did(Did::Answer(false), ctx),
                Key::Enter => self.hotkeys_did(Did::Answer(true), ctx),
                _ => {}
            }
            return;
        }
        let hotkey = Hotkey::new(key, m);
        let (Some(action), Some(hotkey)) = (capture, hotkey) else {
            return;
        };
        if key == Key::Escape && !m.any() {
            self.hotkeys_did(Did::GiveUp, ctx);
        } else if let Some(why) = hotkey.refused() {
            self.hotkeys_note(why.into());
        } else {
            self.hotkeys_did(Did::Set(action, vec![hotkey]), ctx);
        }
    }

    fn hotkeys_note(&mut self, note: String) {
        if let Some(window) = &mut self.hotkeys_window {
            window.note = note;
        }
    }

    fn hotkeys_did(&mut self, did: Did, ctx: &egui::Context) {
        let Some(window) = &mut self.hotkeys_window else {
            return;
        };
        window.note.clear();
        window.capture = None;
        let asked = window.ask.take();
        match did {
            Did::Capture(action) => window.capture = Some(action),
            Did::Set(action, keys) if !self.hotkeys.holders(action, &keys).is_empty() => {
                window.ask = Some(Ask::Move(action, keys));
            }
            Did::Set(action, keys) => self.set_hotkeys(action, keys),
            Did::ResetAll => window.ask = Some(Ask::ResetAll),
            Did::Answer(true) => match asked {
                Some(Ask::Move(action, keys)) => self.set_hotkeys(action, keys),
                Some(Ask::ResetAll) => {
                    self.hotkeys.reset_all();
                    self.save_hotkeys(tr!("all keys are the default again").into());
                }
                None => {}
            },
            Did::Answer(false) | Did::GiveUp => {}
            Did::Close => self.hotkeys_window = None,
        }
        ctx.request_repaint();
    }

    fn set_hotkeys(&mut self, action: Action, keys: Vec<Hotkey>) {
        let name = action.title();
        let mut note = match keys.first() {
            Some(key) => format!("{name}: {key}"),
            None => tr!("{name} has no key", name = name),
        };
        if let Some(key) = keys.first().filter(|_| !action.waits()) {
            if key.is_value(false) {
                note += &format!(
                    " · {}",
                    tr!(
                        "while an operation runs, {key} is typed as part of its value",
                        key = key
                    )
                );
            } else if key.is_value(true) {
                note += &format!(
                    " · {}",
                    tr!("after a number, {key} belongs to the value", key = key)
                );
            }
        }
        self.hotkeys.set(action, keys);
        self.save_hotkeys(note);
    }

    fn save_hotkeys(&mut self, note: String) {
        let note = match self.hotkeys.save() {
            Ok(()) => note,
            Err(e) => tr!(
                "{note} · only until Cadget closes, it was not saved: {error}",
                note = note,
                error = lang::message(e)
            ),
        };
        self.hotkeys_note(note);
    }

    /// The window that lists the actions and changes their keys.
    pub(super) fn hotkeys_ui(&mut self, ctx: &egui::Context) {
        let Some(window) = &self.hotkeys_window else {
            return;
        };
        let c = Colors::of(ctx.theme());
        let hotkeys = &self.hotkeys;
        let mut did = None;
        let height = (ctx.content_rect().height() - 260.0).max(120.0);
        let modal = egui::Modal::new(egui::Id::unique("cadget hotkeys")).show(ctx, |ui| {
            ui.set_width(440.0);
            ui.heading(tr!("Hotkeys"));
            ui.label(tr!("Click a key, then press the new one."));
            for problem in &hotkeys.problems {
                ui.colored_label(c.warn, format!("hotkeys.json: {problem}"));
            }
            ui.add_space(4.0);
            egui::ScrollArea::vertical()
                .max_height(height)
                // Else the window grows to its size over several frames.
                .min_scrolled_height(height)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for group in Group::ALL {
                        ui.add_space(4.0);
                        ui.label(RichText::new(group.title()).strong());
                        for action in Action::all().filter(|a| a.group() == group) {
                            did = hotkey_row(ui, &c, hotkeys, window, action).or(did.take());
                        }
                    }
                    ui.add_space(8.0);
                    let fixed = tr!("Always the same: Esc, Enter, Backspace, the arrow keys, Ctrl on its own, Ctrl+C to copy, Ctrl+V to paste, and the mouse.");
                    ui.label(RichText::new(fixed).size(12.0).color(c.muted));
                });
            ui.separator();
            if let Some(ask) = &window.ask {
                let (question, yes) = question(hotkeys, ask);
                ui.label(question);
                ui.horizontal(|ui| {
                    if ui.button(yes).clicked() {
                        did = Some(Did::Answer(true));
                    }
                    if ui.button(tr!("Cancel")).clicked() {
                        did = Some(Did::Answer(false));
                    }
                });
                return;
            }
            ui.label(RichText::new(&window.note).color(c.muted));
            ui.horizontal(|ui| {
                let changed = Action::all().any(|a| hotkeys.changed(a));
                let reset = egui::Button::new(tr!("Reset all"));
                if ui.add_enabled(changed, reset).clicked() {
                    did = Some(Did::ResetAll);
                }
                if ui.button(tr!("Close")).clicked() {
                    did = Some(Did::Close);
                }
            });
        });
        if modal.should_close() {
            did = did.or(Some(Did::Close));
        }
        if let Some(did) = did {
            self.hotkeys_did(did, ctx);
        }
    }
}

/// The tool that the key of `action` takes up, confirms or switches.
pub(super) fn tool_of(action: Action) -> Option<ToolKind> {
    Some(match action {
        Action::Select => ToolKind::Select,
        Action::Line => ToolKind::Line,
        Action::Rectangle => ToolKind::Rectangle,
        Action::Circle => ToolKind::Circle,
        Action::Sphere => ToolKind::Sphere,
        Action::Thread => ToolKind::Thread,
        Action::PushPull => ToolKind::PushPull,
        Action::Edges => ToolKind::Edges,
        Action::Move => ToolKind::Move,
        Action::Rotate => ToolKind::Rotate,
        Action::Scale => ToolKind::Scale,
        Action::LayFlat => ToolKind::LayFlat,
        Action::Tape => ToolKind::Tape,
        Action::Boolean => ToolKind::Boolean,
        Action::Color => ToolKind::Color,
        Action::Templates => ToolKind::Templates,
        _ => return None,
    })
}

/// One action of the window: its name, its keys and what can be done with them.
fn hotkey_row(
    ui: &mut egui::Ui,
    c: &Colors,
    hotkeys: &Hotkeys,
    window: &HotkeysWindow,
    action: Action,
) -> Option<Did> {
    let mut did = None;
    ui.horizontal(|ui| {
        let (name, _) = ui.allocate_exact_size(egui::vec2(190.0, 22.0), Sense::hover());
        ui.painter().text(
            name.left_center() + egui::vec2(8.0, 0.0),
            egui::Align2::LEFT_CENTER,
            action.title(),
            egui::FontId::proportional(13.0),
            c.text,
        );
        if window.capture == Some(action) {
            ui.label(RichText::new(tr!("press a key…")).color(c.accent_text));
            if ui.button(tr!("No key")).clicked() {
                did = Some(Did::Set(action, Vec::new()));
            }
            if ui.button(tr!("Cancel")).on_hover_text("Esc").clicked() {
                did = Some(Did::GiveUp);
            }
            return;
        }
        let keys: Vec<String> = hotkeys.keys(action).iter().map(Hotkey::to_string).collect();
        let text = match keys.len() {
            0 => "—".into(),
            _ => either(&keys),
        };
        let button = egui::Button::new(text).min_size(egui::vec2(120.0, 22.0));
        let button = ui.push_id(action.id(), |ui| ui.add(button)).inner;
        if button.clicked() {
            did = Some(Did::Capture(action));
        }
        if hotkeys.changed(action) {
            let default: Vec<String> = (hotkeys.defaults(action).iter())
                .map(Hotkey::to_string)
                .collect();
            let tip = match default.len() {
                0 => tr!("By default it has no key").into(),
                _ => tr!("Back to {keys}", keys = either(&default)),
            };
            if ui.button(tr!("Reset")).on_hover_text(tip).clicked() {
                did = Some(Did::Set(action, hotkeys.defaults(action)));
            }
        }
    });
    did
}

/// What to ask, and the button that agrees.
fn question(hotkeys: &Hotkeys, ask: &Ask) -> (String, &'static str) {
    let Ask::Move(action, keys) = ask else {
        return (
            tr!("Give every action its default key again?").into(),
            tr!("Reset all"),
        );
    };
    let mut text = String::new();
    for holder in hotkeys.holders(*action, keys) {
        let name = holder.title();
        let held = hotkeys.keys(holder);
        let taken: Vec<String> = (held.iter().filter(|k| keys.contains(k)))
            .map(Hotkey::to_string)
            .collect();
        let taken = either(&taken);
        text += &match held.iter().find(|k| !keys.contains(k)) {
            Some(key) => tr!(
                "{keys} is the key of {name}, which then only has {key}.",
                keys = taken,
                name = name,
                key = key
            ),
            None => tr!(
                "{keys} is the key of {name}, which then has no key.",
                keys = taken,
                name = name
            ),
        };
        text.push(' ');
    }
    text += &tr!("Move it to {name}?", name = action.title());
    (text, tr!("Move"))
}

/// "Ctrl+Y or F5".
fn either(keys: &[String]) -> String {
    let mut keys = keys.iter();
    let first = keys.next().cloned().unwrap_or_default();
    keys.fold(first, |all, key| {
        tr!("{keys} or {key}", keys = all, key = key)
    })
}

#[cfg(test)]
mod tests {
    use super::super::testing::Harness;
    use super::*;

    fn key(text: &str) -> Hotkey {
        Hotkey::parse(text).unwrap()
    }

    /// An app that keeps its keys in a file of its own, which starts with `text`.
    fn with_file(text: &str) -> (Harness, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hotkeys.json");
        std::fs::write(&path, text).unwrap();
        let mut h = Harness::new();
        h.app.hotkeys = Hotkeys::load(Some(path));
        (h, dir)
    }

    fn saved(dir: &tempfile::TempDir) -> String {
        std::fs::read_to_string(dir.path().join("hotkeys.json")).unwrap()
    }

    /// The window with a selected 20 × 20 × 10 box behind it.
    fn with_box(text: &str) -> (Harness, tempfile::TempDir, EntityId) {
        let (mut h, dir) = with_file(text);
        let id = h.boxed(DVec3::ZERO, DVec3::new(20.0, 20.0, 10.0));
        h.select(&[DVec3::new(10.0, 10.0, 10.0)]);
        (h, dir, id)
    }

    /// Opens the window, which then waits for a key for `action`.
    fn capture(h: &mut Harness, action: Action) {
        h.app.open_hotkeys();
        for _ in 0..3 {
            h.run(Vec::new());
        }
        let did = Did::Capture(action);
        let ctx = h.ctx.clone();
        h.app.hotkeys_did(did, &ctx);
        h.run(Vec::new());
        assert!(h.shows("press a key…"));
    }

    fn window(h: &Harness) -> &HotkeysWindow {
        h.app.hotkeys_window.as_ref().unwrap()
    }

    #[test]
    fn a_changed_key_works_and_shows_everywhere() {
        let (mut h, _dir, _) = with_box(r#"{"move": "W", "undo": "F2", "scale": null}"#);
        h.run(Vec::new());
        // Scale has no key, so what names it is left out.
        let line = |h: &Harness, part: &str| h.texts.iter().any(|(t, _)| t == part);
        assert!(line(&h, "1 selected · Delete removes it"));
        assert!(line(&h, "W") && !line(&h, "M"), "in the toolbar");
        h.key(Key::M);
        assert_eq!(h.app.tools.tool, ToolKind::Select);
        h.key(Key::W);
        assert_eq!(h.app.tools.tool, ToolKind::Move);
        h.run(Vec::new());
        assert!(h.shows("click, W or Enter: done"));
        h.key(Key::Escape);
        // In the menu, right of the name of the file.
        let name = h.texts.iter().find(|(t, _)| t == "untitled" || t == "•");
        let at = name.unwrap().1.right_center();
        let mut menu = at;
        while !h.shows("Help") && menu.x < at.x + 60.0 {
            menu.x += 8.0;
            h.click_at(menu);
        }
        h.press("Edit");
        assert!(h.shows("Undo  F2") && h.shows("Redo  Ctrl+Shift+Z"));
        assert!(h.shows("Copy  Ctrl+C"));
        h.press("Hotkeys…");
        assert!(h.app.hotkeys_window.is_some());
    }

    #[test]
    fn no_hint_is_left_with_a_gap() {
        let mut h = Harness::new();
        let none = Action::all().map(|a| (a, Vec::new()));
        let digits = Action::all().map(|a| (a, vec![key("5")]));
        for keys in [None, Some(none.collect()), Some(digits.collect::<Vec<_>>())] {
            for (a, k) in keys.unwrap_or_default() {
                h.app.hotkeys.set(a, k);
            }
            for a in Action::all().filter_map(tool_of) {
                for faces in [false, true] {
                    h.app.tools.scale_faces = faces;
                    h.app.tools.rotate_faces = faces;
                    h.app.set_tool(a);
                    let hint = h.app.hotkeys.fill(&h.app.status);
                    assert!(!hint.contains(['{', '}', '[', ']']), "{hint}");
                    assert!(!hint.contains("·  "), "{hint}");
                }
            }
        }
    }

    #[test]
    fn a_tool_on_a_digit_or_a_unit_starts_but_leaves_values_alone() {
        let (mut h, _dir, id) = with_box(r#"{"move": "5", "rotate": "C"}"#);
        h.type_key(Key::Num5, "5");
        assert_eq!(h.app.tools.tool, ToolKind::Move);
        assert!(h.app.tools.pending.is_some());
        assert_eq!(h.app.tools.measurement, "", "the key is not typed as well");
        h.key(Key::ArrowRight);
        h.type_key(Key::Num5, "5");
        h.type_key(Key::C, "c");
        h.type_key(Key::M, "m");
        assert_eq!(h.app.tools.measurement, "5cm");
        h.key(Key::Enter);
        assert_eq!(h.bounds(id)[0][0], 50.0);
        // Without a number yet, C is the key of Rotate.
        h.type_key(Key::Num5, "5");
        h.type_key(Key::C, "c");
        assert_eq!(h.app.tools.tool, ToolKind::Rotate);
    }

    #[test]
    fn a_digit_held_down_starts_a_tool_and_types_nothing() {
        let (mut h, _dir, _) = with_box(r#"{"move": "5"}"#);
        let press = |physical_key| {
            vec![
                Event::Key {
                    key: Key::Num5,
                    physical_key,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                },
                Event::Text("5".into()),
            ]
        };
        for _ in 0..4 {
            h.run(press(Some(Key::Num5)));
        }
        assert!(h.app.tools.pending.is_some());
        assert_eq!(h.app.tools.measurement, "");
    }

    #[test]
    fn a_key_typed_with_shift_works_again_if_shift_is_let_go_first() {
        let (mut h, _dir) = with_file(r#"{"transparent": "/"}"#);
        for on in [true, false, true] {
            // On a German keyboard / is Shift+7.
            for (key, pressed, modifiers) in [
                (Key::Slash, true, Modifiers::SHIFT),
                (Key::Num7, false, Modifiers::NONE),
            ] {
                h.run(vec![Event::Key {
                    key,
                    physical_key: Some(Key::Num7),
                    pressed,
                    repeat: false,
                    modifiers,
                }]);
            }
            assert_eq!(h.app.transparent, on);
        }
    }

    #[test]
    fn the_same_key_ends_an_operation_wherever_it_is() {
        let (mut h, _dir, id) = with_box(r#"{"move": "W"}"#);
        h.type_key(Key::W, "w");
        h.key(Key::ArrowRight);
        h.type_key(Key::Num7, "7");
        h.type_key(Key::R, "r"); // another tool, which does nothing now
        assert_eq!(h.app.tools.tool, ToolKind::Move);
        h.type_key(Key::W, "w");
        assert_eq!(h.bounds(id)[0][0], 7.0);
        assert!(h.app.tools.pending.is_none());
    }

    #[test]
    fn undo_goes_on_while_its_key_is_held() {
        let mut h = Harness::new();
        h.draw(0.0);
        h.draw(20.0);
        h.modifiers = Modifiers::COMMAND;
        let event = Event::Key {
            key: Key::Z,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: h.modifiers,
        };
        h.run(vec![event.clone()]);
        h.run(vec![event]);
        assert!(h.scene().sketch.is_empty());
        h.key(Key::Y);
        assert_eq!(h.scene().sketch.len(), 1);
        h.modifiers = Modifiers::COMMAND | Modifiers::SHIFT;
        h.key(Key::Z);
        assert_eq!(h.scene().sketch.len(), 2, "redo, not undo");
    }

    #[test]
    fn the_window_takes_a_free_key_and_saves_it() {
        let (mut h, dir) = with_file("{}");
        h.app.open_hotkeys();
        for _ in 0..3 {
            h.run(Vec::new());
        }
        // The keys are listed in the order of the actions.
        h.press("Space");
        assert_eq!(window(&h).capture, Some(Action::Select));
        let button = h.texts.iter().rfind(|(t, _)| t == "L").unwrap().1;
        h.click_at(button.center());
        assert_eq!(window(&h).capture, Some(Action::Line));
        h.type_key(Key::W, "w");
        assert_eq!(h.app.hotkeys.text(Action::Line), "W");
        assert_eq!(saved(&dir), "{\n  \"line\": \"W\"\n}\n");
        assert_eq!(h.app.tools.tool, ToolKind::Rectangle, "nothing has started");
        assert!(h.shows("Line: W"));
        h.press("Reset");
        assert_eq!(h.app.hotkeys.text(Action::Line), "L");
        assert_eq!(saved(&dir), "{}\n");
        h.press("Close");
        assert!(h.app.hotkeys_window.is_none());
        h.key(Key::L);
        assert_eq!(h.app.tools.tool, ToolKind::Line);
    }

    #[test]
    fn a_taken_key_is_moved_only_if_the_user_agrees() {
        let (mut h, dir) = with_file("{}");
        capture(&mut h, Action::Line);
        h.type_key(Key::R, "r");
        h.run(Vec::new());
        assert!(h.shows("R is the key of Rectangle, which then has no key. Move it to Line?"));
        assert_eq!(h.app.hotkeys.text(Action::Line), "L");
        h.key(Key::Escape);
        assert!(window(&h).ask.is_none(), "but the window stays");
        assert_eq!(saved(&dir), "{}");
        capture(&mut h, Action::Line);
        h.type_key(Key::R, "r");
        h.run(Vec::new());
        h.press("Move");
        assert_eq!(h.app.hotkeys.text(Action::Line), "R");
        assert_eq!(h.app.hotkeys.text(Action::Rectangle), "");
        // The default of Rectangle is taken now, so that is asked, too.
        let ctx = h.ctx.clone();
        let back = Did::Set(Action::Rectangle, vec![key("R")]);
        h.app.hotkeys_did(back, &ctx);
        h.key(Key::Enter);
        assert_eq!(h.app.hotkeys.text(Action::Rectangle), "R");
        assert_eq!(h.app.hotkeys.text(Action::Line), "");
        h.run(Vec::new());
        h.press("Reset all");
        assert_eq!(window(&h).ask, Some(Ask::ResetAll));
        h.key(Key::Enter);
        assert_eq!(saved(&dir), "{}\n");
    }

    #[test]
    fn while_the_window_waits_no_action_runs() {
        let (mut h, dir, id) = with_box("{}");
        capture(&mut h, Action::Line);
        for event in [Event::Copy, Event::Cut, Event::Paste("x".into())] {
            h.ctrl(event);
            assert!(h.shows("Ctrl+C, Ctrl+V and Ctrl+X are fixed"));
        }
        h.key(Key::Backspace);
        h.key(Key::Enter);
        h.key(Key::ArrowUp);
        h.alt_tap();
        assert_eq!(window(&h).capture, Some(Action::Line), "still waiting");
        h.key(Key::Escape);
        assert_eq!(window(&h).capture, None);
        h.key(Key::Delete);
        assert!(h.scene().body(id).is_some() && h.app.copied.is_empty());
        h.key(Key::Escape);
        assert!(h.app.hotkeys_window.is_none());
        assert_eq!(h.app.selection, [id], "Esc only closed the window");
        assert_eq!(saved(&dir), "{}");
        assert!(!h.app.tools.copy);
    }

    #[test]
    fn an_action_can_have_no_key() {
        let (mut h, dir) = with_file("{}");
        capture(&mut h, Action::Rectangle);
        h.press("No key");
        assert_eq!(saved(&dir), "{\n  \"rectangle\": null\n}\n");
        h.press("Close");
        h.key(Key::L);
        h.key(Key::R);
        assert_eq!(h.app.tools.tool, ToolKind::Line);
    }

    #[test]
    fn problems_with_the_file_are_told() {
        let (mut h, _dir) = with_file(r#"{"circle": "L", "line": "L", "fly": "W"}"#);
        h.app.report_hotkeys();
        h.run(Vec::new());
        assert!(h.shows("hotkeys.json: there is no action \"fly\" · 1 more, see Edit → Hotkeys…"));
        h.app.open_hotkeys();
        for _ in 0..2 {
            h.run(Vec::new());
        }
        assert!(h.shows("L is the key of Line, so Circle has no key"));
    }
}
