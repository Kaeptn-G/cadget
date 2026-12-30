//! The Color tool: its card and what a click colors. Also the colors of the
//! result in the card of the Boolean tool.

use super::*;
use crate::color_choice;
use crate::theme::Colors;
use cadget_core::boolean::BooleanColors;
use cadget_core::{Body, Color};
use egui::{Align2, Area, Id, vec2};

impl CadgetApp {
    pub(super) fn color_card(&mut self, ctx: &egui::Context, c: &Colors, top: f32) {
        let picked = Area::new(Id::unique("cadget color"))
            .anchor(Align2::CENTER_TOP, vec2(0.0, top))
            .show(ctx, |ui| {
                let card = c.card().corner_radius(10);
                card.show(ui, |ui| color_choice::choice(ui, &[self.tools.color]))
                    .inner
            });
        if let Some(color) = picked.inner {
            self.choose_color(color);
        }
    }

    /// The next clicks give `color`; what is selected gets it at once.
    fn choose_color(&mut self, color: Option<Color>) {
        self.tools.color = color;
        self.color_all(self.selection.clone(), color);
    }

    /// Gives the Bodies and Groups among `ids` this color, unless all have it.
    pub(super) fn color_all(&mut self, mut ids: Vec<EntityId>, color: Option<Color>) {
        let new = {
            let session = self.session();
            let scene = session.doc.scene();
            // Drawings and guides have no color.
            ids.retain(|id| scene.body(*id).is_some() || scene.group(*id).is_some());
            let bodies = scene.bodies_in(&ids);
            let mut bodies = scene.bodies.iter().filter(|b| bodies.contains(&b.id));
            bodies.any(|b| b.color != color || b.mesh.has_face_colors())
        };
        if new {
            self.execute(Command::SetColor(SetColor { ids, color }));
        }
    }

    /// The Body that a click of the Color tool takes as a whole.
    pub(super) fn body_to_color(&self) -> Option<EntityId> {
        let id = self.hover?.body?;
        let session = self.session();
        let mesh = session.doc.scene().body(id)?.kind == BodyKind::Mesh;
        (mesh || self.takes_whole_body()).then_some(id)
    }

    /// Whether the Bodies that Boolean works on may differ in color: those
    /// selected, or the target and any that can be clicked next.
    pub(super) fn boolean_colors_differ(&self) -> bool {
        let session = self.session();
        let scene = session.doc.scene();
        let bodies: Vec<&Body> = match self.tools.pending {
            Some(Pending::BooleanBase) => {
                let ids = self.tools.targets.iter();
                ids.filter_map(|id| scene.body(*id)).collect()
            }
            Some(Pending::Boolean { .. }) => scene.visible_bodies().collect(),
            _ => return false,
        };
        (bodies.iter()).any(|b| b.color != bodies[0].color || b.mesh.has_face_colors())
    }

    /// Which colors the result of Boolean gets.
    pub(super) fn boolean_colors(&mut self, ui: &mut egui::Ui) {
        // Of several others none is "the other".
        let selected = matches!(self.tools.pending, Some(Pending::BooleanBase));
        let several = selected && self.tools.targets.len() > 2;
        for (label, colors, tip) in [
            (
                tr!("Keep colors"),
                BooleanColors::Keep,
                tr!("Each part keeps its color, cut faces get that of the base"),
            ),
            (
                tr!("All like the base"),
                BooleanColors::Target,
                tr!("The whole result in the color of the base"),
            ),
            (
                tr!("All like the other"),
                BooleanColors::Tool,
                tr!("The whole result in the color of the other body"),
            ),
        ] {
            if several && colors == BooleanColors::Tool {
                continue;
            }
            let on = self.tools.boolean_colors == colors;
            if ui.selectable_label(on, label).on_hover_text(tip).clicked() {
                self.tools.boolean_colors = colors;
            }
        }
    }
}
