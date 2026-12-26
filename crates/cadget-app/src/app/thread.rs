//! The card of the Thread tool: rod or hole, and the size.

use super::chrome::divider;
use super::*;
use crate::theme::Colors;
use cadget_core::thread::{METRIC, ThreadSize};
use egui::{Align2, Area, DragValue, Id, RichText, vec2};

/// Below this diameter, in mm, a printed thread hardly holds.
const WEAK: f64 = 6.0;

/// The sizes to pick from: what they are called, diameter and pitch.
fn sizes() -> impl Iterator<Item = (String, f64, f64)> {
    METRIC.iter().flat_map(|&(d, coarse, fine)| {
        let name = move |p: f64| match p == coarse {
            true => format!("M{d}"),
            false => tr!("M{d} × {pitch} fine", d = d, pitch = p),
        };
        (std::iter::once(coarse).chain(fine.iter().copied())).map(move |p| (name(p), d, p))
    })
}

impl CadgetApp {
    pub(super) fn thread_card(&mut self, ctx: &egui::Context, c: &Colors, top: f32) {
        Area::new(Id::unique("cadget thread"))
            .anchor(Align2::CENTER_TOP, vec2(0.0, top))
            .show(ctx, |ui| {
                c.card().corner_radius(10).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for (label, hole, tip) in [
                            (
                                tr!("Rod"),
                                false,
                                tr!("Make a threaded rod (Ctrl switches)"),
                            ),
                            (
                                tr!("Hole"),
                                true,
                                tr!("Cut a threaded hole into a body (Ctrl switches)"),
                            ),
                        ] {
                            let on = self.tools.thread_hole == hole;
                            let button = ui.selectable_label(on, label).on_hover_text(tip);
                            if button.clicked() {
                                let step = self.tools.set_thread_hole(hole);
                                self.take(step);
                            }
                        }
                        divider(ui, c, 20.0);
                        self.thread_size(ui, c);
                    });
                    if self.tools.thread.diameter < WEAK {
                        let hint = tr!("Below M6 a heat-set insert usually holds better.");
                        ui.label(RichText::new(hint).size(12.0).color(c.muted));
                    }
                });
            });
    }

    /// The size of the next thread, remembered in the settings.
    fn thread_size(&mut self, ui: &mut egui::Ui, c: &Colors) {
        let size = &mut self.tools.thread;
        let mut done = false;
        let current = sizes().find(|(_, d, p)| (*d, *p) == (size.diameter, size.pitch));
        let current = current.map_or(tr!("Own size").into(), |(name, ..)| name);
        egui::ComboBox::from_id_salt("cadget thread size")
            .selected_text(current)
            .height(420.0)
            .show_ui(ui, |ui| {
                for (name, d, p) in sizes() {
                    let on = (d, p) == (size.diameter, size.pitch);
                    if ui.selectable_label(on, name).clicked() {
                        (size.diameter, size.pitch) = (d, p);
                        done = true;
                    }
                }
            });
        let mut field = |ui: &mut egui::Ui, label, value: &mut f64, range, tip| {
            ui.label(RichText::new(label).color(c.muted));
            let r = ui
                .add(
                    DragValue::new(value)
                        .range(range)
                        .speed(0.05)
                        .max_decimals(2)
                        .suffix(" mm"),
                )
                .on_hover_text(tip);
            done |= r.drag_stopped() || r.lost_focus();
        };
        let tip = tr!("Outer diameter of the screw");
        field(ui, "Ø", &mut size.diameter, 1.0..=500.0, tip);
        // Rounded down, so that what the field shows is allowed.
        let hundredths = |v: f64| (v * 100.0 - 1e-6).floor() / 100.0;
        let steepest = hundredths(ThreadSize::max_pitch(size.diameter));
        let tip = tr!("How far the screw moves in one turn");
        field(ui, tr!("Pitch"), &mut size.pitch, 0.2..=steepest, tip);
        let loosest = hundredths(ThreadSize::loose(size.pitch));
        if self.tools.thread_hole {
            let tip = tr!("How much wider in diameter the hole is than the screw");
            let label = tr!("Clearance");
            field(ui, label, &mut size.clearance, 0.0..=loosest, tip);
        }
        size.clearance = size.clearance.min(loosest);
        if done {
            self.settings.thread = *size;
            if let Err(e) = self.settings.save() {
                self.status = tr!(
                    "the size of the thread was not saved: {error}",
                    error = lang::message(e)
                );
            }
        }
    }
}
