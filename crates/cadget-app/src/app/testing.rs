//! The app without a window, for tests: runs frames with made-up input.

use super::*;
use crate::tools::rectangle;
use cadget_core::command::PushPull;
use eframe::App as _;

pub(super) struct Harness {
    pub app: CadgetApp,
    pub ctx: egui::Context,
    frame: eframe::Frame,
    /// The commands sent to the window so far.
    pub sent: Vec<egui::ViewportCommand>,
    pub modifiers: Modifiers,
    /// The texts on screen after the last frame, and where they are.
    pub texts: Vec<(String, Rect)>,
    /// Of the window.
    pub size: Vec2,
    time: f64,
}

impl Harness {
    pub fn new() -> Self {
        Self::with(McpOptions {
            enabled: false,
            ..Default::default()
        })
    }

    pub fn with(mcp: McpOptions) -> Self {
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut h = Harness {
            app: CadgetApp::new(&cc, None, mcp),
            ctx,
            frame: eframe::Frame::_new_kittest(),
            sent: Vec::new(),
            modifiers: Modifiers::NONE,
            texts: Vec::new(),
            size: Vec2::new(1280.0, 800.0),
            time: 0.0,
        };
        h.run(Vec::new()); // the first frame only lays things out
        h
    }

    pub fn run(&mut self, events: Vec<egui::Event>) {
        self.run_with(events, false);
    }

    /// One frame; with `close` the user has asked to close the window.
    pub fn run_with(&mut self, mut events: Vec<egui::Event>, close: bool) {
        events.insert(0, egui::Event::ModifiersChanged(self.modifiers));
        self.time += 0.05;
        let mut input = egui::RawInput {
            time: Some(self.time),
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            events,
            ..Default::default()
        };
        if close {
            let window = input.viewports.entry(egui::ViewportId::ROOT).or_default();
            window.events.push(egui::ViewportEvent::Close);
        }
        let mut out = self
            .ctx
            .clone()
            .run_ui(input, |ui| self.app.ui(ui, &mut self.frame));
        out.textures_delta.clear();
        self.texts.clear();
        for shape in &out.shapes {
            collect_texts(&shape.shape, &mut self.texts);
        }
        let window = out.viewport_output.remove(&egui::ViewportId::ROOT);
        self.sent
            .extend(window.map(|w| w.commands).unwrap_or_default());
    }

    /// Whether a text with `part` in it is on screen.
    pub fn shows(&self, part: &str) -> bool {
        self.texts.iter().any(|(t, _)| t.contains(part))
    }

    /// Moves the mouse to `pos` on screen and clicks.
    pub fn click_at(&mut self, pos: Pos2) {
        self.time += 1.0;
        self.run(vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            self.run(vec![egui::Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: self.modifiers,
            }]);
        }
        self.run(Vec::new());
    }

    /// Clicks the button that says `text`, the one drawn last.
    pub fn press(&mut self, text: &str) {
        let at = self.texts.iter().rfind(|(t, _)| t == text);
        let at = at.unwrap_or_else(|| panic!("no '{text}' in {:?}", self.texts));
        self.click_at(at.1.center());
    }

    /// Presses `key` as a keyboard does: with the text it types.
    pub fn type_key(&mut self, key: Key, text: &str) {
        for pressed in [true, false] {
            let mut events = vec![egui::Event::Key {
                key,
                physical_key: Some(key),
                pressed,
                repeat: false,
                modifiers: self.modifiers,
            }];
            events.extend(pressed.then(|| egui::Event::Text(text.into())));
            self.run(events);
        }
    }

    /// Presses and releases `key`.
    pub fn key(&mut self, key: Key) {
        for pressed in [true, false] {
            self.run(vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: self.modifiers,
            }]);
        }
    }

    /// Where `p` is on screen.
    pub fn at(&self, p: DVec3) -> Pos2 {
        let at = self.app.view(self.app.viewport_rect).to_screen(p);
        Pos2::new(at.x as f32, at.y as f32)
    }

    /// Moves the mouse to where `p` is on screen.
    pub fn point(&mut self, p: DVec3) {
        let at = self.at(p);
        self.run(vec![egui::Event::PointerMoved(at)]);
    }

    /// Moves the mouse to where `p` is on screen and clicks there.
    pub fn click(&mut self, p: DVec3) {
        self.time += 1.0; // not a double click
        self.point(p);
        let pos = self.at(p);
        for pressed in [true, false] {
            self.run(vec![egui::Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: self.modifiers,
            }]);
        }
    }

    /// Types `text` into the measurement box and presses Enter.
    pub fn enter(&mut self, text: &str) {
        for c in text.chars() {
            self.run(vec![egui::Event::Text(c.into())]);
        }
        self.key(Key::Enter);
    }

    /// Presses and releases Ctrl.
    pub fn ctrl_tap(&mut self) {
        self.modifiers = Modifiers::COMMAND;
        self.run(Vec::new());
        self.modifiers = Modifiers::NONE;
        self.run(Vec::new());
    }

    /// Ctrl and C or V, which egui reports as `event`, then lets go of Ctrl.
    pub fn ctrl(&mut self, event: egui::Event) {
        self.modifiers = Modifiers::COMMAND;
        self.run(Vec::new());
        self.run(vec![event]);
        self.run(Vec::new());
        self.modifiers = Modifiers::NONE;
        self.run(Vec::new());
    }

    pub fn copy(&mut self) {
        self.ctrl(egui::Event::Copy);
    }

    pub fn paste(&mut self) {
        self.ctrl(egui::Event::Paste("Cadget".into()));
    }

    /// Selects by click, as [`Self::click`]; more than one with Ctrl held.
    pub fn select(&mut self, points: &[DVec3]) {
        self.key(Key::Space);
        for (i, p) in points.iter().enumerate() {
            if i > 0 {
                self.modifiers = Modifiers::COMMAND;
            }
            self.click(*p);
        }
        self.modifiers = Modifiers::NONE;
        self.run(Vec::new());
    }

    /// A box with a corner at `corner`, as an agent could make it.
    pub fn boxed(&mut self, corner: DVec3, size: DVec3) -> EntityId {
        let mut session = self.app.session();
        let sketch = rectangle(corner, DrawPlane::new(DVec3::Z), size.x, size.y);
        let face = session.doc.execute(&sketch).unwrap().created[0];
        let distance = size.z;
        let pull = Command::PushPull(PushPull { face, distance });
        session.doc.execute(&pull).unwrap().created[0]
    }

    /// The corners of the box around `id`.
    pub fn bounds(&self, id: EntityId) -> [[f64; 3]; 2] {
        let session = self.app.session();
        let (lo, hi) = cadget_core::measure::bounds(session.doc.scene(), &[id]).unwrap();
        [lo, hi].map(|p| p.to_array().map(|c| (c * 1e6).round() / 1e6 + 0.0))
    }

    pub fn scene(&self) -> Scene {
        self.app.session().doc.scene().clone()
    }

    /// Draws a square, as an agent could.
    pub fn draw(&mut self, x: f64) {
        let plane = DrawPlane::new(DVec3::Z);
        let square = rectangle(DVec3::X * x, plane, 10.0, 10.0);
        self.app.session().doc.execute(&square).unwrap();
    }
}

fn collect_texts(shape: &egui::Shape, texts: &mut Vec<(String, Rect)>) {
    match shape {
        egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| collect_texts(s, texts)),
        egui::Shape::Text(t) => {
            texts.push((
                t.galley.text().into(),
                t.galley.rect.translate(t.pos.to_vec2()),
            ));
        }
        _ => {}
    }
}
