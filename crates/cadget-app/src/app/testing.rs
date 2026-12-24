//! The app without a window, for tests: runs frames with made-up input.

use super::*;
use eframe::App as _;

pub(super) struct Harness {
    pub app: CadgetApp,
    pub ctx: egui::Context,
    frame: eframe::Frame,
    /// The commands the last frame sent to the window.
    pub sent: Vec<egui::ViewportCommand>,
}

impl Harness {
    pub fn new() -> Self {
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mcp = McpOptions {
            enabled: false,
            ..Default::default()
        };
        let mut h = Harness {
            app: CadgetApp::new(&cc, None, mcp),
            ctx,
            frame: eframe::Frame::_new_kittest(),
            sent: Vec::new(),
        };
        h.run(Vec::new()); // the first frame only lays things out
        h
    }

    pub fn run(&mut self, events: Vec<egui::Event>) {
        self.run_with(events, false);
    }

    /// One frame; with `close` the user has asked to close the window.
    pub fn run_with(&mut self, events: Vec<egui::Event>, close: bool) {
        let mut input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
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
        let window = out.viewport_output.remove(&egui::ViewportId::ROOT);
        self.sent = window.map(|w| w.commands).unwrap_or_default();
    }

    pub fn key(&mut self, key: Key) {
        self.run(vec![egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]);
    }

    /// Draws a square, as an agent could.
    pub fn draw(&mut self, x: f64) {
        let plane = DrawPlane::new(DVec3::Z);
        let square = rectangle(DVec3::X * x, plane, 10.0, 10.0);
        self.app.session().doc.execute(&square).unwrap();
    }
}
