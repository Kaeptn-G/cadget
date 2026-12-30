//! Choosing a color: the dot that shows that of an entry, and the colors to pick from.

use cadget_core::Color;
use eframe::egui::{self, Color32, Rect, Sense, Stroke, vec2};

use crate::lang::tr;
use crate::theme::Colors;

/// The colors offered at once.
fn swatches() -> [(Color, &'static str); 12] {
    [
        (Color([0xFF, 0xFF, 0xFF]), tr!("White")),
        (Color([0x8E, 0x93, 0x9B]), tr!("Gray")),
        (Color([0x00, 0x00, 0x00]), tr!("Black")),
        (Color([0x8A, 0x5A, 0x34]), tr!("Brown")),
        (Color([0xD9, 0x2B, 0x2B]), tr!("Red")),
        (Color([0xF2, 0x7A, 0x1A]), tr!("Orange")),
        (Color([0xF2, 0xC2, 0x30]), tr!("Yellow")),
        (Color([0x2F, 0xA8, 0x4F]), tr!("Green")),
        (Color([0x1F, 0xB5, 0xB0]), tr!("Turquoise")),
        (Color([0x2B, 0x6F, 0xD9]), tr!("Blue")),
        (Color([0x7E, 0x4F, 0xC9]), tr!("Purple")),
        (Color([0xE8, 0x6A, 0xA6]), tr!("Pink")),
    ]
}

fn shown(c: Color) -> Color32 {
    let [r, g, b] = c.0;
    Color32::from_rgb(r, g, b)
}

/// A dot in the color of an entry, to click: a ring without one, two halves
/// if there are different ones.
pub fn dot(ui: &mut egui::Ui, colors: &[Option<Color>]) -> egui::Response {
    let c = Colors::of(ui.ctx().theme());
    let (rect, response) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::click());
    let around = Rect::from_center_size(rect.center(), vec2(12.0, 12.0));
    let (left, right) = around.split_left_right_at_fraction(0.5);
    let halves = match colors {
        [first, second, ..] => vec![(left, *first), (right, *second)],
        [one] => vec![(around, *one)],
        [] => Vec::new(),
    };
    for (part, color) in halves {
        if let Some(color) = color {
            let painter = ui.painter().with_clip_rect(part.intersect(ui.clip_rect()));
            painter.circle_filled(around.center(), 5.5, shown(color));
        }
    }
    let ring = if response.hovered() { c.icon } else { c.faint };
    ui.painter()
        .circle_stroke(around.center(), 5.5, Stroke::new(1.0, ring));
    response.on_hover_text(tr!("Color"))
}

/// Offers the colors and marks `colors`, those there are. Returns the one
/// the user picked, `Some(None)` for no color.
pub fn choice(ui: &mut egui::Ui, colors: &[Option<Color>]) -> Option<Option<Color>> {
    const SIDE: f32 = 26.0;
    let c = Colors::of(ui.ctx().theme());
    let mut picked = None;
    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
    for row in swatches().chunks(6) {
        ui.horizontal(|ui| {
            for (color, name) in row {
                let (rect, r) = ui.allocate_exact_size(vec2(SIDE, SIDE), Sense::click());
                let on = colors == [Some(*color)];
                ui.painter().rect_filled(rect, 6.0, shown(*color));
                let (width, line) = match (on, r.hovered()) {
                    (true, _) => (2.5, c.accent),
                    (false, true) => (2.0, c.icon),
                    (false, false) => (1.0, c.line),
                };
                ui.painter().rect_stroke(
                    rect,
                    6.0,
                    Stroke::new(width, line),
                    egui::StrokeKind::Outside,
                );
                if r.on_hover_text(*name).clicked() {
                    picked = Some(Some(*color));
                }
            }
        });
    }
    if (ui.selectable_label(colors == [None], tr!("No color"))).clicked() {
        picked = Some(None);
    }
    // Every other color, taken over only on a click: else each move of the
    // mouse in it would be an undo step.
    ui.collapsing(tr!("Other color"), |ui| {
        let start = colors.iter().flatten().next().copied();
        // Another color in hand, another start.
        let id = ui.scope_id().with(("other", start));
        let mut other = ui.data(|d| d.get_temp(id)).unwrap_or_else(|| {
            let first = start.unwrap_or(Color([0xD9, 0x2B, 0x2B]));
            shown(first)
        });
        ui.spacing_mut().slider_width = 6.0 * SIDE + 5.0 * 6.0;
        egui::color_picker::color_picker_color32(ui, &mut other, egui::color_picker::Alpha::Opaque);
        ui.data_mut(|d| d.insert_temp(id, other));
        if ui.button(tr!("Use this color")).clicked() {
            let [r, g, b, _] = other.to_array();
            picked = Some(Some(Color([r, g, b])));
        }
    });
    picked
}
