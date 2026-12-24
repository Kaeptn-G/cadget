//! The UI around the viewport: floating cards over a viewport that fills
//! the window (design direction "C2"). The file chip with the menu sits top
//! left, the tools top centre, the agent and theme chip top right, the
//! outliner bottom left and the measurement pill bottom right.

use super::*;
use crate::icons::{self, Icon, PaintIcon};
use crate::theme::Colors;
use cadget_render::TOOLS;
use egui::{Align, Align2, Area, Id, Layout, Margin, RichText, Stroke, vec2};

/// Where the documentation site is published.
const DOCUMENTATION: &str = "https://kaeptn-g.github.io/cadget/";

/// Distance of the cards from the window edge.
const INSET: f32 = 16.0;
const OUTLINER_WIDTH: f32 = 256.0;

/// What a click on `icon` in the toolbar selects.
fn tool_of(icon: Icon) -> ToolKind {
    match icon {
        Icon::Line => ToolKind::Line,
        Icon::Rectangle => ToolKind::Rectangle,
        Icon::Circle => ToolKind::Circle,
        Icon::Sphere => ToolKind::Sphere,
        Icon::PushPull => ToolKind::PushPull,
        Icon::Move => ToolKind::Move,
        Icon::Rotate => ToolKind::Rotate,
        Icon::Scale => ToolKind::Scale,
        Icon::Drop => ToolKind::Drop,
        Icon::LayFlat => ToolKind::LayFlat,
        Icon::Tape => ToolKind::Tape,
        Icon::Boolean => ToolKind::Boolean,
        Icon::Section => ToolKind::Section,
        _ => ToolKind::Select,
    }
}

/// A thin vertical divider inside a horizontal card.
fn divider(ui: &mut egui::Ui, c: &Colors, height: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(9.0, height), Sense::hover());
    ui.painter().vline(
        rect.center().x,
        rect.y_range().shrink(height * 0.15),
        Stroke::new(1.0, c.line),
    );
}

/// A switch in the measurement pill: icon and `label`, lit while `on`.
/// Returns whether it was clicked.
fn toggle(ui: &mut egui::Ui, c: &Colors, icon: Icon, label: &str, on: bool, tip: &str) -> bool {
    let (fg, bg) = if on {
        (c.accent_text, c.accent_soft)
    } else {
        (c.muted, c.card)
    };
    // The leading spaces leave room for the icon.
    let button = ui
        .add(
            egui::Button::new(RichText::new(format!("      {label}")).color(fg))
                .fill(bg)
                .corner_radius(15)
                .min_size(vec2(0.0, 30.0)),
        )
        .on_hover_text(tip);
    let at = button.rect.left_center() + vec2(18.0, 0.0);
    icon.paint(
        ui.painter(),
        Rect::from_center_size(at, Vec2::splat(15.0)),
        fg,
        1.8,
    );
    button.clicked()
}

/// `[x, y, z]` sizes as "60 × 40 × 20 mm".
fn fmt_size(d: DVec3) -> String {
    let n = |v: f64| {
        let s = format!("{v:.2}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    };
    format!("{} × {} × {} mm", n(d.x), n(d.y), n(d.z))
}

/// A volume in mm³ with thin spaces between thousands: "44 800 mm³".
fn fmt_volume(v: f64) -> String {
    let digits = format!("{:.0}", v.abs());
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push('\u{2009}');
        }
        out.push(ch);
    }
    let sign = if v < -0.5 { "−" } else { "" };
    format!("{sign}{out} mm³")
}

impl CadgetApp {
    /// Draws the cards. Call after the viewport, so they lie on top of it.
    pub(super) fn chrome(&mut self, ctx: &egui::Context) {
        let c = Colors::of(ctx.theme());
        self.header_card(ctx, &c);
        self.tools_card(ctx, &c);
        self.agent_card(ctx, &c);
        self.outliner_card(ctx, &c);
        self.measure_pill(ctx, &c);
    }

    /// Shown while files are held over the window.
    pub(super) fn drop_hint(&self, ctx: &egui::Context) {
        let c = Colors::of(ctx.theme());
        Area::new(Id::unique("cadget drop hint"))
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .order(egui::Order::Foreground)
            .interactable(false)
            .show(ctx, |ui| {
                c.card().inner_margin(Margin::same(20)).show(ui, |ui| {
                    let text = RichText::new("Drop STL files to import them").size(16.0);
                    ui.add(egui::Label::new(text.strong()).extend());
                });
            });
    }

    fn header_card(&mut self, ctx: &egui::Context, c: &Colors) {
        let (name, dirty, can_undo, can_redo) = {
            let s = self.session();
            let name = s
                .path
                .as_ref()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "untitled".into());
            (name, s.is_dirty(), s.doc.can_undo(), s.doc.can_redo())
        };
        let r = Area::new(Id::unique("cadget header"))
            .anchor(Align2::LEFT_TOP, vec2(INSET, INSET))
            .show(ctx, |ui| {
                c.card()
                    .corner_radius(10)
                    .inner_margin(Margin {
                        left: 12,
                        right: 4,
                        top: 4,
                        bottom: 4,
                    })
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.set_height(32.0);
                            let (logo, _) =
                                ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                            Icon::Body.paint(ui.painter(), logo, c.accent, 2.0);
                            ui.add_space(2.0);
                            ui.label(RichText::new("Cadget").strong());
                            ui.add_space(4.0);
                            ui.label(RichText::new(name).color(c.muted));
                            if dirty {
                                ui.label(RichText::new("•").color(c.accent))
                                    .on_hover_text("Unsaved changes");
                            }
                            divider(ui, c, 32.0);
                            let menu = icons::button(ui, Icon::Menu, 32.0, 18.0, c.icon, None)
                                .on_hover_text("Menu");
                            egui::Popup::menu(&menu).show(|ui| {
                                ui.set_min_width(180.0);
                                self.menus(ui);
                            });
                            let undo = ui
                                .add_enabled_ui(can_undo, |ui| {
                                    icons::button(ui, Icon::Undo, 32.0, 18.0, c.icon, None)
                                })
                                .inner
                                .on_hover_text("Undo  Ctrl+Z");
                            if undo.clicked() {
                                self.cancel();
                                self.session().doc.undo();
                            }
                            let redo = ui
                                .add_enabled_ui(can_redo, |ui| {
                                    icons::button(ui, Icon::Redo, 32.0, 18.0, c.icon, None)
                                })
                                .inner
                                .on_hover_text("Redo  Ctrl+Shift+Z");
                            if redo.clicked() {
                                self.session().doc.redo();
                            }
                        });
                    });
            });
        let below = r.response.rect.bottom() + 10.0;
        let view = if self.camera.ortho {
            "Orthographic"
        } else {
            "Perspective"
        };
        let group = self.open_group.map(|g| {
            let s = self.session();
            s.doc
                .scene()
                .group(g)
                .map(|g| g.name.clone())
                .unwrap_or_default()
        });
        Area::new(Id::unique("cadget view label"))
            .anchor(Align2::LEFT_TOP, vec2(INSET + 4.0, below))
            .interactable(false)
            .show(ctx, |ui| {
                let mut text = view.to_string();
                if self.section.is_some() {
                    text += " · section view (X)";
                }
                if let Some(g) = group {
                    text += &format!(" · editing {g}");
                }
                let text = RichText::new(text).size(12.0).color(c.muted);
                ui.add(egui::Label::new(text).extend());
            });
    }

    /// The menus that used to be the menu bar: File, Edit, View, Agent, Help.
    fn menus(&mut self, ui: &mut egui::Ui) {
        ui.menu_button("File", |ui| {
            if ui.button("Open…  Ctrl+O").clicked() {
                self.open_dialog();
            }
            if ui.button("Save  Ctrl+S").clicked() {
                self.save(ui.ctx(), false);
            }
            if ui.button("Save as…  Ctrl+Shift+S").clicked() {
                self.save(ui.ctx(), true);
            }
            ui.separator();
            if ui.button("Import STL…  Ctrl+I").clicked() {
                self.import_stl();
            }
            if ui.button("Export STL…  Ctrl+E").clicked() {
                self.export_stl();
            }
        });
        ui.menu_button("Edit", |ui| {
            let (can_undo, can_redo) = {
                let s = self.session();
                (s.doc.can_undo(), s.doc.can_redo())
            };
            if ui
                .add_enabled(can_undo, egui::Button::new("Undo  Ctrl+Z"))
                .clicked()
            {
                self.cancel();
                self.session().doc.undo();
            }
            if ui
                .add_enabled(can_redo, egui::Button::new("Redo  Ctrl+Shift+Z"))
                .clicked()
            {
                self.session().doc.redo();
            }
            ui.separator();
            if ui.button("Drop  G").clicked() {
                self.start_drop();
            }
            if ui.button("Lay flat  D").clicked() {
                self.set_tool(ToolKind::LayFlat);
            }
            ui.separator();
            if ui.button("Group  Ctrl+G").clicked() {
                self.group_selection();
            }
            if ui.button("Ungroup  Ctrl+Shift+G").clicked() {
                self.ungroup_selection();
            }
            ui.separator();
            if ui.button("Delete all guides").clicked() {
                self.delete_guides();
            }
        });
        ui.menu_button("View", |ui| {
            for (label, v) in [
                ("Front  1", StandardView::Front),
                ("Back  2", StandardView::Back),
                ("Left  3", StandardView::Left),
                ("Right  4", StandardView::Right),
                ("Top  5", StandardView::Top),
                ("Bottom  6", StandardView::Bottom),
                ("Iso  7", StandardView::Iso),
            ] {
                if ui.button(label).clicked() {
                    self.camera.set_view(v);
                }
            }
            ui.separator();
            ui.checkbox(&mut self.camera.ortho, "Orthographic  0");
            let mut transparent = self.transparent;
            if ui
                .checkbox(&mut transparent, "Transparent bodies  V")
                .clicked()
            {
                self.toggle_transparent();
            }
            let mut section = self.section.is_some();
            if ui.checkbox(&mut section, "Section view  X").clicked() {
                self.toggle_section();
            }
            let mut snap = self.settings.auto_snap;
            if ui.checkbox(&mut snap, "Auto-snap  Shift+S").clicked() {
                self.toggle_snap();
            }
            if ui.button("Zoom to all  F").clicked() {
                self.frame_all();
            }
            ui.separator();
            ui.label(RichText::new("Theme").small());
            for choice in [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark] {
                if ui
                    .radio(self.settings.theme == choice, choice.label())
                    .clicked()
                {
                    self.set_theme(ui.ctx(), choice);
                }
            }
        });
        ui.menu_button("Agent", |ui| self.agent_menu(ui));
        ui.menu_button("Help", |ui| {
            for (label, page) in [
                ("Get started", "get-started.html"),
                ("Tours", "index.html#tours"),
                ("Tools and keys", "tools.html"),
                ("AI agents", "agents.html"),
            ] {
                if ui.button(label).clicked() {
                    let url = format!("{DOCUMENTATION}{page}");
                    ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                }
            }
            ui.separator();
            if ui.button("Licenses").clicked() {
                self.show_licenses = true;
            }
            let version = concat!("Cadget ", env!("CARGO_PKG_VERSION"));
            ui.label(RichText::new(version).small());
        });
    }

    /// The licenses of the libraries in the program.
    pub(super) fn licenses_ui(&mut self, ctx: &egui::Context) {
        if !self.show_licenses {
            return;
        }
        egui::Window::new("Licenses")
            .open(&mut self.show_licenses)
            .collapsible(false)
            .default_size([680.0, 480.0])
            .pivot(Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center())
            .show(ctx, |ui| {
                ui.label("Cadget: Copyright 2026 Kaeptn-G, Apache License 2.0");
                ui.separator();
                let lines: Vec<&str> = crate::LICENSES.lines().collect();
                let height = ui.text_style_height(&egui::TextStyle::Monospace);
                egui::ScrollArea::both().auto_shrink(false).show_rows(
                    ui,
                    height,
                    lines.len(),
                    |ui, rows| {
                        for line in &lines[rows] {
                            ui.add(egui::Label::new(RichText::new(*line).monospace()).extend());
                        }
                    },
                );
            });
    }

    fn set_theme(&mut self, ctx: &egui::Context, choice: ThemeChoice) {
        self.settings.theme = choice;
        ctx.set_theme(choice.preference());
        self.status = match self.settings.save() {
            Ok(()) => format!("theme: {}", choice.label().to_lowercase()),
            Err(e) => format!("theme changed, but the setting was not saved: {e}"),
        };
    }

    fn tools_card(&mut self, ctx: &egui::Context, c: &Colors) {
        let r = Area::new(Id::unique("cadget tools"))
            .anchor(Align2::CENTER_TOP, vec2(0.0, INSET))
            .show(ctx, |ui| {
                c.card().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        for t in TOOLS {
                            let (icon, tool) = (t.icon, tool_of(t.icon));
                            if t.divide {
                                divider(ui, c, 40.0);
                            }
                            let active = self.tool == tool;
                            let (fg, bg) = if active {
                                (c.accent, Some(c.accent_soft))
                            } else {
                                (c.icon, None)
                            };
                            let button = icons::button(ui, icon, 40.0, 20.0, fg, bg);
                            ui.painter().text(
                                button.rect.right_bottom() - vec2(3.0, 1.0),
                                Align2::RIGHT_BOTTOM,
                                t.key,
                                egui::FontId::proportional(9.5),
                                if active { c.accent_text } else { c.muted },
                            );
                            let tip = format!("{}  {}", t.name, t.key);
                            if button.on_hover_text(tip).clicked() {
                                match tool {
                                    ToolKind::Drop => self.start_drop(),
                                    ToolKind::Section => self.start_section(),
                                    _ => self.set_tool(tool),
                                }
                            }
                        }
                    });
                });
            });
        let below = r.response.rect.bottom() + 8.0;
        match self.tool {
            ToolKind::Boolean => self.boolean_card(ctx, c, below),
            ToolKind::Scale => self.scale_card(ctx, c, below),
            ToolKind::Section if self.section.is_some() => self.section_card(ctx, c, below),
            _ => {}
        }
    }

    /// Turns the section view on or off, from the View menu.
    fn toggle_section(&mut self) {
        if self.section.is_some() {
            self.close_section();
        } else {
            self.start_section();
        }
    }

    /// What the Section tool can do besides following the mouse.
    fn section_card(&mut self, ctx: &egui::Context, c: &Colors, top: f32) {
        Area::new(Id::unique("cadget section"))
            .anchor(Align2::CENTER_TOP, vec2(0.0, top))
            .show(ctx, |ui| {
                c.card().corner_radius(10).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for (label, mode, tip) in [
                            ("Move", SectionMode::Move, "Move the plane (Ctrl switches)"),
                            ("Tilt", SectionMode::Tilt, "Tilt the plane (Ctrl switches)"),
                            (
                                "Pins",
                                SectionMode::Pins,
                                "Set loose pins that join the parts after a cut",
                            ),
                        ] {
                            if ui
                                .selectable_label(self.section_mode == mode, label)
                                .on_hover_text(tip)
                                .clicked()
                            {
                                self.set_section_mode(mode);
                            }
                        }
                        divider(ui, c, 20.0);
                        if ui
                            .button("Flip")
                            .on_hover_text("Show the other side")
                            .clicked()
                        {
                            self.flip_section();
                        }
                        let tip = if self.selection.is_empty() {
                            "Cut all visible bodies in two along the plane"
                        } else {
                            "Cut the selected bodies in two along the plane"
                        };
                        if ui.button("Cut").on_hover_text(tip).clicked() {
                            self.cut_at_section();
                        }
                        if ui
                            .button("Close")
                            .on_hover_text("Section view off (X)")
                            .clicked()
                        {
                            self.close_section();
                        }
                    });
                    if self.section_mode == SectionMode::Pins {
                        ui.add_space(4.0);
                        ui.horizontal(|ui| self.pin_sizes(ui, c));
                    }
                });
            });
    }

    /// The pins' sizes, remembered in the settings, and how many are set.
    fn pin_sizes(&mut self, ui: &mut egui::Ui, c: &Colors) {
        let size = &mut self.settings.pins;
        let mut done = false;
        for (label, value, range, tip) in [
            ("Ø", &mut size.diameter, 1.0..=50.0, "Pin diameter"),
            (
                "Depth",
                &mut size.depth,
                1.0..=100.0,
                "How deep a pin reaches into each part",
            ),
            (
                "Clearance",
                &mut size.clearance,
                0.0..=2.0,
                "How much wider the hole is than the pin",
            ),
        ] {
            ui.label(RichText::new(label).color(c.muted));
            let r = ui
                .add(
                    egui::DragValue::new(value)
                        .range(range)
                        .speed(0.05)
                        .max_decimals(2)
                        .suffix(" mm"),
                )
                .on_hover_text(tip);
            done |= r.drag_stopped() || r.lost_focus();
        }
        if done && let Err(e) = self.settings.save() {
            self.status = format!("the pin size was not saved: {e}");
        }
        let n = self.section_pins.len();
        if ui
            .add_enabled(n > 0, egui::Button::new(format!("Clear {n}")))
            .on_hover_text("Take all pins away")
            .clicked()
        {
            self.section_pins.clear();
        }
    }

    fn boolean_card(&mut self, ctx: &egui::Context, c: &Colors, top: f32) {
        Area::new(Id::unique("cadget boolean ops"))
            .anchor(Align2::CENTER_TOP, vec2(0.0, top))
            .show(ctx, |ui| {
                c.card().corner_radius(10).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for op in [BooleanOp::Union, BooleanOp::Subtract, BooleanOp::Intersect] {
                            if ui
                                .selectable_label(self.boolean_op == op, op_label(op))
                                .clicked()
                            {
                                self.boolean_op = op;
                                self.set_tool(ToolKind::Boolean);
                            }
                        }
                    });
                });
            });
    }

    /// Whether Scale works on whole things or on one Face.
    fn scale_card(&mut self, ctx: &egui::Context, c: &Colors, top: f32) {
        Area::new(Id::unique("cadget scale"))
            .anchor(Align2::CENTER_TOP, vec2(0.0, top))
            .show(ctx, |ui| {
                c.card().corner_radius(10).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for (label, faces, tip) in [
                            ("Whole", false, "Scale bodies and shapes (S switches)"),
                            (
                                "Face",
                                true,
                                "Scale one face of a body: cones, pyramids, countersinks (S switches)",
                            ),
                        ] {
                            if ui
                                .selectable_label(self.scale_faces == faces, label)
                                .on_hover_text(tip)
                                .clicked()
                            {
                                self.scale_faces = faces;
                                self.set_tool(ToolKind::Scale);
                            }
                        }
                    });
                });
            });
    }

    fn agent_card(&mut self, ctx: &egui::Context, c: &Colors) {
        let (dot, label) = match &self.mcp {
            Some(McpState { server: Ok(_), .. }) => (c.ok, "Agent ready"),
            Some(_) => (c.warn, "Agent error"),
            None => (c.disabled, "Agent off"),
        };
        Area::new(Id::unique("cadget agent"))
            .anchor(Align2::RIGHT_TOP, vec2(-INSET, INSET))
            .show(ctx, |ui| {
                c.card()
                    .corner_radius(10)
                    .inner_margin(Margin {
                        left: 6,
                        right: 4,
                        top: 4,
                        bottom: 4,
                    })
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.set_height(32.0);
                            let agent = ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(format!("     {label}")).color(c.text),
                                    )
                                    .frame_when_inactive(false)
                                    .min_size(vec2(0.0, 32.0)),
                                )
                                .on_hover_text("Connect an agent over MCP");
                            // The status dot, in the room the leading spaces leave.
                            let at = agent.rect.left_center() + vec2(12.5, 0.0);
                            ui.painter().circle_filled(at, 4.5, dot);
                            egui::Popup::menu(&agent).show(|ui| {
                                ui.set_min_width(240.0);
                                self.agent_menu(ui);
                            });
                            divider(ui, c, 32.0);
                            let theme = ui.ctx().theme();
                            let icon = match theme {
                                egui::Theme::Dark => Icon::Moon,
                                egui::Theme::Light => Icon::Sun,
                            };
                            let next = self.settings.theme.next();
                            let tip = format!(
                                "Theme: {}{}. Click for {}",
                                self.settings.theme.label(),
                                if self.settings.theme == ThemeChoice::System {
                                    format!(
                                        " ({})",
                                        if theme == egui::Theme::Dark {
                                            "dark"
                                        } else {
                                            "light"
                                        }
                                    )
                                } else {
                                    String::new()
                                },
                                next.label()
                            );
                            if icons::button(ui, icon, 32.0, 18.0, c.icon, None)
                                .on_hover_text(tip)
                                .clicked()
                            {
                                self.set_theme(ui.ctx(), next);
                            }
                        });
                    });
            });
    }

    fn outliner_card(&mut self, ctx: &egui::Context, c: &Colors) {
        let screen = ctx.content_rect();
        // Leave room for the header and view label above.
        let max_height = (screen.height() - 140.0).max(160.0);
        Area::new(Id::unique("cadget outliner"))
            .anchor(Align2::LEFT_BOTTOM, vec2(INSET, -20.0))
            .show(ctx, |ui| {
                c.card()
                    .inner_margin(Margin {
                        left: 8,
                        right: 8,
                        top: 10,
                        bottom: 12,
                    })
                    .show(ui, |ui| {
                        ui.set_width(OUTLINER_WIDTH - 16.0);
                        ui.set_max_height(max_height);
                        let nodes = outliner::tree(self.session().doc.scene());
                        ui.horizontal(|ui| {
                            ui.add_space(6.0);
                            ui.label(RichText::new("Outliner").strong());
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if self.open_group.is_some() {
                                    if ui
                                        .small_button("Close group")
                                        .on_hover_text("Esc")
                                        .clicked()
                                    {
                                        self.leave_group();
                                    }
                                } else {
                                    let n = self.session().doc.scene().bodies.len();
                                    let text = if n == 1 {
                                        "1 body".to_string()
                                    } else {
                                        format!("{n} bodies")
                                    };
                                    ui.label(RichText::new(text).size(12.0).color(c.muted));
                                }
                            });
                        });
                        ui.add_space(4.0);
                        let details = self.selection_details(c);
                        let reserve = if details.is_some() { 120.0 } else { 0.0 };
                        let actions = self.outliner.show(
                            ui,
                            &nodes,
                            &self.selection,
                            self.open_group,
                            (max_height - 40.0 - reserve).max(80.0),
                        );
                        for a in actions {
                            self.outliner_action(a);
                        }
                        if let Some(details) = details {
                            details(ui);
                        }
                    });
            });
    }

    /// What to show under the outliner for the selection: the Body's size,
    /// volume and whether it is printable; or how many things are selected.
    fn selection_details(&self, c: &Colors) -> Option<impl FnOnce(&mut egui::Ui) + use<>> {
        if self.selection.is_empty() {
            return None;
        }
        let c = *c;
        let session = self.session();
        let scene = session.doc.scene();
        let single = match self.selection.as_slice() {
            [id] => scene.body(*id).map(|b| {
                let cached = b.cached();
                let kind = match b.kind {
                    BodyKind::Editable => format!("Editable · {} faces", b.mesh.faces.len()),
                    BodyKind::Mesh => format!("Mesh · {} triangles", cached.triangles().len()),
                };
                let size = cadget_core::measure::bounds(scene, &[b.id]).map(|(lo, hi)| hi - lo);
                (
                    b.name.clone(),
                    kind,
                    size,
                    cached.volume(),
                    cached.report().describe(),
                )
            }),
            _ => None,
        };
        let count = self.selection.len();
        Some(move |ui: &mut egui::Ui| {
            ui.add_space(6.0);
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 9.0), Sense::hover());
            ui.painter().hline(
                rect.x_range().shrink(6.0),
                rect.center().y,
                Stroke::new(1.0, c.line),
            );
            let Some((name, kind, size, volume, issue)) = single else {
                ui.horizontal(|ui| {
                    ui.add_space(6.0);
                    ui.label(RichText::new(format!("{count} selected")).color(c.muted));
                });
                return;
            };
            ui.horizontal(|ui| {
                ui.add_space(6.0);
                ui.label(RichText::new(name).strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(4.0);
                    let (icon, color, text) = match &issue {
                        None => (Icon::Check, c.ok_text, "Manifold"),
                        Some(_) => (Icon::Warning, c.warn, "Not manifold"),
                    };
                    let r = ui.label(RichText::new(text).size(12.0).color(color));
                    if let Some(issue) = &issue {
                        r.on_hover_text(issue);
                    }
                    let (rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                    icon.paint(ui.painter(), rect, color, 2.2);
                });
            });
            ui.add_space(2.0);
            egui::Grid::new("cadget selection")
                .num_columns(2)
                .spacing(vec2(12.0, 4.0))
                .show(ui, |ui| {
                    let key = |ui: &mut egui::Ui, k: &str| {
                        ui.horizontal(|ui| {
                            ui.add_space(6.0);
                            ui.label(RichText::new(k).size(12.0).color(c.muted));
                        });
                    };
                    key(ui, "Kind");
                    ui.label(RichText::new(kind).size(12.0));
                    ui.end_row();
                    if let Some(size) = size {
                        key(ui, "Size");
                        ui.label(RichText::new(fmt_size(size)).size(12.0).monospace());
                        ui.end_row();
                    }
                    key(ui, "Volume");
                    ui.label(RichText::new(fmt_volume(volume)).size(12.0).monospace());
                    ui.end_row();
                });
        })
    }

    /// What the measurement box shows: a name and the value typed or measured.
    fn measurement(&self) -> (&'static str, String) {
        let name = match (&self.preview, self.tool) {
            (Some(Command::DrawRectangle(_)), _) | (None, ToolKind::Rectangle) => "Size",
            (Some(Command::DrawCircle(_) | Command::DrawSphere(_)), _)
            | (None, ToolKind::Circle | ToolKind::Sphere) => "Radius",
            (Some(Command::Rotate(_)), _) | (None, ToolKind::Rotate) => "Angle",
            (Some(Command::Scale(_) | Command::ScaleFace(_)), _) | (None, ToolKind::Scale) => {
                "Scale"
            }
            (Some(Command::DrawLine(_)), _) | (None, ToolKind::Line | ToolKind::Tape) => "Length",
            (None, ToolKind::Section) if self.section_mode == SectionMode::Tilt => "Angle",
            (Some(Command::PushPull(_) | Command::Move(_)), _)
            | (None, ToolKind::PushPull | ToolKind::Move | ToolKind::Section) => "Distance",
            _ => "Value",
        };
        if !self.measurement.is_empty() {
            return (name, self.measurement.clone());
        }
        if let Some(Pending::Section { tilt, value, .. }) = self.pending {
            let unit = if tilt { "°" } else { "" };
            return (name, format!("{value:.2}{unit}"));
        }
        let value = match &self.preview {
            Some(Command::DrawRectangle(r)) => format!("{:.2}; {:.2}", r.width, r.depth),
            Some(Command::PushPull(p)) => format!("{:.2}", p.distance),
            Some(Command::DrawLine(l)) => format!(
                "{:.2}",
                DVec3::from_array(l.points[0]).distance(DVec3::from_array(l.points[1]))
            ),
            Some(Command::Move(m)) => format!("{:.2}", DVec3::from_array(m.offset).length()),
            Some(Command::Rotate(r)) => format!("{:.1}°", r.angle),
            Some(Command::Scale(sc)) => fmt_factors(sc.factors),
            Some(Command::ScaleFace(s)) => fmt_factors([s.factor; 3]),
            Some(Command::DrawCircle(c)) => format!("{:.2}", c.radius),
            Some(Command::DrawSphere(c)) => format!("{:.2}", c.radius),
            _ => match self.tape {
                Some((a, b)) => format!("{:.2}", a.distance(b)),
                None => String::new(),
            },
        };
        (name, value)
    }

    fn measure_pill(&mut self, ctx: &egui::Context, c: &Colors) {
        let (name, value) = self.measurement();
        let typing = !self.measurement.is_empty();
        let live = typing || !value.is_empty();
        // Pinned to the right edge: its width changes as coordinates come
        // and go, and a centred pill would jump.
        let pill = Area::new(Id::unique("cadget measure"))
            .anchor(Align2::RIGHT_BOTTOM, vec2(-INSET, -20.0))
            .show(ctx, |ui| {
                    c.card()
                        .corner_radius(22)
                        .inner_margin(Margin {
                            left: 16,
                            right: 6,
                            top: 6,
                            bottom: 6,
                        })
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.set_height(30.0);
                                ui.spacing_mut().item_spacing.x = 10.0;
                                ui.label(RichText::new(name).color(c.muted));
                                let border = if live { c.accent } else { c.line };
                                egui::Frame::new()
                                    .fill(c.field)
                                    .stroke(Stroke::new(1.0, border))
                                    .corner_radius(11)
                                    .inner_margin(Margin::symmetric(10, 3))
                                    .show(ui, |ui| {
                                        ui.set_min_width(76.0);
                                        let text = if value.is_empty() { "—".into() } else { value };
                                        let color = if live { c.text } else { c.faint };
                                        ui.label(RichText::new(text).monospace().color(color));
                                    });
                                if let Some(i) = self.inference {
                                    ui.label(
                                        RichText::new(format!(
                                            "x {:.2}  y {:.2}  z {:.2}",
                                            i.point.x, i.point.y, i.point.z
                                        ))
                                        .monospace()
                                        .size(12.0)
                                        .color(c.icon),
                                    );
                                }
                                if toggle(
                                    ui,
                                    c,
                                    Icon::Snap,
                                    "Snap",
                                    self.settings.auto_snap,
                                    "Auto-snap to points, edges and axes (Shift+S; hold Alt to suspend)",
                                ) {
                                    self.toggle_snap();
                                }
                                if toggle(
                                    ui,
                                    c,
                                    Icon::Body,
                                    "Glass",
                                    self.transparent,
                                    "Transparent bodies, to see what is inside (V)",
                                ) {
                                    self.toggle_transparent();
                                }
                                let lock = match (self.axis_lock, self.shift_lock) {
                                    (Some(a), _) => Some((
                                        format!("Lock {}", axis_name(a)),
                                        c.axes[match a {
                                            Axis::X => 0,
                                            Axis::Y => 1,
                                            Axis::Z => 2,
                                        }],
                                    )),
                                    (None, Some(_)) => Some(("Lock ⇧".to_string(), c.accent_text)),
                                    _ => None,
                                };
                                if let Some((text, color)) = lock {
                                    egui::Frame::new()
                                        .fill(color.gamma_multiply(0.15))
                                        .corner_radius(15)
                                        .inner_margin(Margin::symmetric(10, 6))
                                        .show(ui, |ui| {
                                            ui.label(RichText::new(text).strong().color(color));
                                        });
                                }
                                if !self.selection.is_empty() {
                                    ui.label(
                                        RichText::new(format!("{} selected", self.selection.len()))
                                            .color(c.muted),
                                    );
                                }
                                ui.add_space(4.0);
                            });
                        });
            });
        if !self.status.is_empty() {
            let above = pill.response.rect.height() + 20.0 + 6.0;
            Area::new(Id::unique("cadget hint"))
                .anchor(Align2::RIGHT_BOTTOM, vec2(-INSET - 8.0, -above))
                .interactable(false)
                .show(ctx, |ui| {
                    // The area remembers its last size: a long text after a
                    // short one would be squeezed into that.
                    ui.set_max_width((ctx.content_rect().width() * 0.6).min(640.0));
                    ui.label(RichText::new(&self.status).size(12.0).color(c.muted));
                });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_volumes_read_like_the_design() {
        assert_eq!(fmt_size(DVec3::new(60.0, 40.0, 20.5)), "60 × 40 × 20.5 mm");
        assert_eq!(fmt_volume(44800.0), "44\u{2009}800 mm³");
        assert_eq!(fmt_volume(999.4), "999 mm³");
        assert_eq!(fmt_volume(1234567.0), "1\u{2009}234\u{2009}567 mm³");
    }
}
