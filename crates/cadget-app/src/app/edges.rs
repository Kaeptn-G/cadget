//! The Edges tool: its card, picking Edges, and how they are shown.

use super::chrome::divider;
use super::*;
use crate::theme::Colors;
use cadget_core::rounding::EdgeShape;
use egui::{Align2, Area, DragValue, Id, RichText, vec2};

impl CadgetApp {
    /// The sharp Edge of a Body at `p` on screen, while the Edges tool is in use.
    pub(super) fn sharp_edge_at(&self, rect: Rect, p: Pos2) -> Option<(EntityId, usize)> {
        if self.tools.tool != ToolKind::Edges {
            return None;
        }
        let (ray, project) = (self.ray_at(rect, p), self.projector(rect));
        let session = self.session();
        let scene = session.doc.scene();
        let section = self.tools.section.as_ref();
        let sight = Sight::new(scene, self.eye(), &project, &[], section);
        let (cursor, sees) = (on_screen(p), |p| sight.sees(p));
        sharp_edge_near(scene, &ray, &project, cursor, SNAP_RADIUS, section, &sees)
    }

    /// Ctrl+A with the Edges tool.
    pub(super) fn pick_all_edges(&mut self) {
        let cursor = self.cursor(self.viewport_rect, None);
        let step = self.tools.pick_all_edges(&cursor);
        self.take(step);
    }

    /// Runs `cmd` for the picked Edges, which stay picked if it fails.
    pub(super) fn shape_edges(&mut self, cmd: Command) {
        if self.execute(cmd).is_none() {
            return;
        }
        self.tools.edges_done();
        self.save_edge_settings();
    }

    /// Remembers shape and size for the next runs.
    fn save_edge_settings(&mut self) {
        let now = (self.tools.edge_shape, self.tools.edge_size);
        if now == (self.settings.edge_shape, self.settings.edge_size) {
            return;
        }
        (self.settings.edge_shape, self.settings.edge_size) = now;
        if let Err(e) = self.settings.save() {
            self.status = tr!(
                "the size for edges was not saved: {error}",
                error = lang::message(e)
            );
        }
    }

    /// Says why the picked Edges do not work out, or how to go on once they do
    /// again. `new` is the refusal of the preview now shown.
    pub(super) fn tell_refusal(&mut self, old: Option<&Refusal>, new: Option<&Refusal>) {
        match new {
            Some(r) if old != new => self.status = lang::message(&r.reason),
            None if old.is_some() => self.status = self.tools.picked_hint(),
            _ => {}
        }
    }

    pub(super) fn edges_card(&mut self, ctx: &egui::Context, c: &Colors, top: f32) {
        Area::new(Id::unique("cadget edges"))
            .anchor(Align2::CENTER_TOP, vec2(0.0, top))
            .show(ctx, |ui| {
                c.card().corner_radius(10).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for (label, shape, tip) in [
                            (
                                tr!("Chamfer"),
                                EdgeShape::Chamfer,
                                tr!("Cut the edges off flat (Ctrl switches)"),
                            ),
                            (
                                tr!("Rounding"),
                                EdgeShape::Rounding,
                                tr!("Make the edges round (Ctrl switches)"),
                            ),
                        ] {
                            let on = self.tools.edge_shape == shape;
                            let button = ui.selectable_label(on, label).on_hover_text(tip);
                            if button.clicked() {
                                let step = self.tools.set_edge_shape(shape);
                                self.take(step);
                            }
                        }
                        divider(ui, c, 20.0);
                        self.edge_size(ui, c);
                        divider(ui, c, 20.0);
                        let refused = self.edges_refusal().is_some();
                        let ready = self.tools.picked.is_some() && !refused;
                        let apply = ui.add_enabled(ready, egui::Button::new(tr!("Apply")));
                        if apply.on_hover_text("Enter").clicked() {
                            self.enter();
                        }
                    });
                });
            });
    }

    fn edge_size(&mut self, ui: &mut egui::Ui, c: &Colors) {
        let (label, tip) = match self.tools.edge_shape {
            EdgeShape::Chamfer => (
                tr!("Size"),
                tr!("How far from the edge the chamfer begins, on both faces"),
            ),
            EdgeShape::Rounding => (tr!("Radius"), tr!("Radius of the rounding")),
        };
        ui.label(RichText::new(label).color(c.muted));
        let mut size = self.tools.edge_size_now();
        let field = DragValue::new(&mut size)
            .range(0.01..=1000.0)
            .speed(0.05)
            .max_decimals(2)
            .suffix(" mm");
        let r = ui.add(field).on_hover_text(tip);
        if r.changed() {
            self.tools.edge_size = size;
            self.tools.measurement.clear();
        }
        if r.drag_stopped() || r.lost_focus() {
            self.save_edge_settings();
        }
    }

    /// Why the preview of the picked Edges is not there.
    fn edges_refusal(&self) -> Option<&Refusal> {
        let shown = self.preview_cache.as_ref()?;
        shown
            .refusal
            .as_ref()
            .filter(|_| self.tools.picked.is_some())
    }

    /// The picked Edges, red where they do not work out, and the one a click
    /// takes. What a Body hides is faint.
    pub(super) fn paint_edges(&self, ui: &egui::Ui, rect: Rect) {
        if self.tools.tool != ToolKind::Edges {
            return;
        }
        let colors = Colors::of(ui.ctx().theme());
        let painter = ui.painter_at(rect);
        let project = self.projector(rect);
        let session = self.session();
        let scene = session.doc.scene();
        let section = self.tools.section.as_ref();
        let sight = Sight::new(scene, self.eye(), &project, &[], section);
        let paint = |[a, b]: [DVec3; 2], width: f32, color: egui::Color32| {
            let ends = match section {
                Some(s) => s.clip_ring(&[a, b]),
                None => vec![a, b],
            };
            let pos = |p: &DVec3| project(*p).map(|s| Pos2::new(s.x as f32, s.y as f32));
            if let (Some(p), Some(q)) = (ends.first().and_then(pos), ends.get(1).and_then(pos)) {
                let seen = [0.5, 0.1, 0.9].iter().any(|t| sight.sees(a + (b - a) * *t));
                let color = if seen {
                    color
                } else {
                    color.gamma_multiply(0.3)
                };
                painter.line_segment([p, q], egui::Stroke::new(width, color));
            }
        };
        let bad = egui::Color32::from_rgb(217, 45, 45);
        if let Some(picked) = &self.tools.picked {
            let refusal = self.edges_refusal();
            for run in picked.lines() {
                let refused = refusal.is_some_and(|r| {
                    r.at.is_empty()
                        || run
                            .iter()
                            .any(|[a, b]| r.at.iter().any(|at| *at == [*a, *b] || *at == [*b, *a]))
                });
                let color = if refused { bad } else { colors.accent };
                run.iter().for_each(|e| paint(*e, 2.5, color));
            }
        }
        if let Some((id, edge)) = self.hover_sharp
            && let Some(body) = scene.body(id)
        {
            let cached = body.cached();
            let edges = cached.feature_edges().0;
            let run = cadget_core::rounding::SharpEdges::new(&body.mesh, edges).run(edge);
            for i in run {
                let ends = edges[i].map(|v| body.mesh.vertices[v as usize]);
                paint(ends, 4.0, colors.accent.gamma_multiply(0.5));
            }
        }
    }
}
