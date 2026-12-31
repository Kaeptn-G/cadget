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

/// The address of a page of the website in the language of the window.
fn documentation(page: &str) -> String {
    let language = match lang::get() {
        lang::Language::English => "",
        lang::Language::German => "de/",
    };
    format!("{DOCUMENTATION}{language}{page}")
}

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
        Icon::Thread => ToolKind::Thread,
        Icon::PushPull => ToolKind::PushPull,
        Icon::Edges => ToolKind::Edges,
        Icon::Move => ToolKind::Move,
        Icon::Rotate => ToolKind::Rotate,
        Icon::Scale => ToolKind::Scale,
        Icon::Drop => ToolKind::Drop,
        Icon::LayFlat => ToolKind::LayFlat,
        Icon::Tape => ToolKind::Tape,
        Icon::Boolean => ToolKind::Boolean,
        Icon::Section => ToolKind::Section,
        Icon::Color => ToolKind::Color,
        Icon::Templates => ToolKind::Templates,
        _ => ToolKind::Select,
    }
}

/// Puts what has no margin of its own, such as a label or a checkbox, in line with the entries of a menu.
pub(super) fn flush<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let margin = ui.spacing().button_padding.x as i8;
    let frame = egui::Frame::new().inner_margin(Margin::symmetric(margin, 0));
    frame.show(ui, add).inner
}

/// A thin vertical divider inside a horizontal card.
pub(super) fn divider(ui: &mut egui::Ui, c: &Colors, height: f32) {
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

/// The width of the header card without the name of the file, in points.
const HEADER_REST: f32 = 240.0;

/// `text` with at most `max` characters, the middle left out if it has more.
fn shortened(text: &str, max: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max {
        return text.into();
    }
    let end = max / 2;
    let (start, end) = (&chars[..max - end - 1], &chars[chars.len() - end..]);
    start.iter().chain(&['…']).chain(end).collect()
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
                    let text =
                        RichText::new(tr!("Drop STL and 3MF files to import them")).size(16.0);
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
                .unwrap_or_else(|| tr!("untitled").into());
            (name, s.is_dirty(), s.doc.can_undo(), s.doc.can_redo())
        };
        // A long name must not push the tools under the agent card.
        let width = |id| {
            let card = ctx.memory(|m| m.area_rect(Id::unique(id)));
            card.map_or(0.0, |r| r.width())
        };
        let others = width("cadget tools") + width("cadget agent") + 2.0 * (INSET + 8.0);
        let room = (ctx.content_rect().width() - others - HEADER_REST).clamp(60.0, 360.0);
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
                            let font = egui::TextStyle::Body.resolve(ui.style());
                            let mut job = egui::text::LayoutJob::simple_singleline(
                                name.clone(),
                                font,
                                c.muted,
                            );
                            job.wrap = egui::text::TextWrapping::truncate_at_width(room);
                            let text = ui.painter().layout_job(job);
                            let cut = text.elided;
                            let label = ui.add(egui::Label::new(text).extend());
                            if cut {
                                label.on_hover_text(name);
                            }
                            if dirty {
                                ui.label(RichText::new("•").color(c.accent))
                                    .on_hover_text(tr!("Unsaved changes"));
                            }
                            divider(ui, c, 32.0);
                            let menu = icons::button(ui, Icon::Menu, 32.0, 18.0, c.icon, None)
                                .on_hover_text(tr!("Menu"));
                            if menu.clicked() {
                                self.recent.refresh();
                            }
                            egui::Popup::menu(&menu).show(|ui| {
                                ui.set_min_width(180.0);
                                self.menus(ui);
                            });
                            let undo = ui
                                .add_enabled_ui(can_undo, |ui| {
                                    icons::button(ui, Icon::Undo, 32.0, 18.0, c.icon, None)
                                })
                                .inner
                                .on_hover_text(self.hotkeys.label(tr!("Undo"), Action::Undo));
                            if undo.clicked() {
                                self.used(Item::Action(Action::Undo));
                                self.cancel();
                                self.session().doc.undo();
                            }
                            let redo = ui
                                .add_enabled_ui(can_redo, |ui| {
                                    icons::button(ui, Icon::Redo, 32.0, 18.0, c.icon, None)
                                })
                                .inner
                                .on_hover_text(self.hotkeys.label(tr!("Redo"), Action::Redo));
                            if redo.clicked() {
                                self.used(Item::Action(Action::Redo));
                                self.session().doc.redo();
                            }
                        });
                    });
            });
        let below = r.response.rect.bottom() + 10.0;
        let view = if self.camera.ortho {
            tr!("Orthographic")
        } else {
            tr!("Perspective")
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
                if self.tools.section.is_some() {
                    text += &format!(
                        " · {}",
                        self.hotkeys.fill(tr!("section view[ ({section})]"))
                    );
                }
                if let Some(g) = group {
                    text += &format!(" · {}", tr!("editing {group}", group = g));
                }
                let text = RichText::new(text).size(12.0).color(c.muted);
                ui.add(egui::Label::new(text).extend());
            });
    }

    /// The menus that used to be the menu bar: File, Edit, View, Agent, Help.
    fn menus(&mut self, ui: &mut egui::Ui) {
        self.item(ui, Action::FindCommand);
        ui.separator();
        ui.menu_button(tr!("File"), |ui| {
            self.item(ui, Action::New);
            self.item(ui, Action::Open);
            self.recent_menu(ui);
            self.item(ui, Action::Save);
            self.item(ui, Action::SaveAs);
            ui.separator();
            self.item(ui, Action::Import);
            self.item(ui, Action::Export);
            ui.separator();
            self.item(ui, Action::Quit);
        });
        ui.menu_button(tr!("Edit"), |ui| {
            let (can_undo, can_redo) = {
                let s = self.session();
                (s.doc.can_undo(), s.doc.can_redo())
            };
            ui.add_enabled_ui(can_undo, |ui| self.item(ui, Action::Undo));
            ui.add_enabled_ui(can_redo, |ui| self.item(ui, Action::Redo));
            ui.separator();
            if ui.button(format!("{}  Ctrl+C", tr!("Copy"))).clicked() {
                self.do_item(Item::Copy, ui.ctx());
            }
            if ui.button(format!("{}  Ctrl+V", tr!("Paste"))).clicked() {
                self.do_item(Item::Paste, ui.ctx());
            }
            self.item(ui, Action::SaveTemplate);
            self.item(ui, Action::TemplateFolder);
            ui.separator();
            self.item(ui, Action::Drop);
            self.item(ui, Action::LayFlat);
            ui.separator();
            self.item(ui, Action::Group);
            self.item(ui, Action::Ungroup);
            self.item(ui, Action::Separate).on_hover_text(tr!(
                "Make a body of each closed part of the selected bodies"
            ));
            ui.separator();
            self.item(ui, Action::DeleteGuides);
            ui.separator();
            self.item(ui, Action::Hotkeys);
        });
        ui.menu_button(tr!("View"), |ui| {
            for view in [
                Action::Front,
                Action::Back,
                Action::Left,
                Action::Right,
                Action::Top,
                Action::Bottom,
                Action::Iso,
            ] {
                self.item(ui, view);
            }
            ui.separator();
            let label = (self.hotkeys).label(tr!("Orthographic"), Action::Orthographic);
            if flush(ui, |ui| ui.checkbox(&mut self.camera.ortho, label)).clicked() {
                self.used(Item::Action(Action::Orthographic));
            }
            let mut transparent = self.transparent;
            let label = (self.hotkeys).label(tr!("Transparent bodies"), Action::Transparent);
            if flush(ui, |ui| ui.checkbox(&mut transparent, label)).clicked() {
                self.act(Action::Transparent, ui.ctx());
            }
            let mut section = self.tools.section.is_some();
            let label = self.hotkeys.label(tr!("Section view"), Action::Section);
            if flush(ui, |ui| ui.checkbox(&mut section, label)).clicked() {
                self.do_item(Item::Action(Action::Section), ui.ctx());
            }
            let mut snap = self.settings.auto_snap;
            let label = self.hotkeys.label(tr!("Auto-snap"), Action::Snap);
            if flush(ui, |ui| ui.checkbox(&mut snap, label)).clicked() {
                self.act(Action::Snap, ui.ctx());
            }
            let mut touchpad = self.settings.touchpad;
            let label = self.hotkeys.label(tr!("Touchpad"), Action::Touchpad);
            if flush(ui, |ui| ui.checkbox(&mut touchpad, label)).clicked() {
                self.act(Action::Touchpad, ui.ctx());
            }
            self.item(ui, Action::ZoomAll);
            ui.separator();
            flush(ui, |ui| ui.label(RichText::new(tr!("Theme")).small()));
            for choice in [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark] {
                let picked = self.settings.theme == choice;
                if flush(ui, |ui| ui.radio(picked, choice.label())).clicked() {
                    self.do_item(Item::Theme(choice), ui.ctx());
                }
            }
            ui.separator();
            flush(ui, |ui| ui.label(RichText::new(tr!("Language")).small()));
            for choice in LanguageChoice::ALL {
                let picked = self.settings.language == choice;
                if flush(ui, |ui| ui.radio(picked, choice.label())).clicked() {
                    self.do_item(Item::Language(choice), ui.ctx());
                }
            }
        });
        ui.menu_button(tr!("Agent"), |ui| self.agent_menu(ui));
        ui.menu_button(tr!("Help"), |ui| {
            for (label, page) in [
                (tr!("Get started"), "get-started.html"),
                (tr!("Tours"), "index.html#tours"),
                (tr!("Tools and keys"), "tools.html"),
                (tr!("AI agents"), "agents.html"),
            ] {
                if ui.button(label).clicked() {
                    (ui.ctx()).open_url(egui::OpenUrl::new_tab(documentation(page)));
                }
            }
            ui.separator();
            self.item(ui, Action::CheckUpdates);
            let mut daily = self.updates.automatic();
            let action = Action::LookForUpdates;
            let label = self.hotkeys.label(action.title(), action);
            if flush(ui, |ui| ui.checkbox(&mut daily, label)).clicked() {
                self.act(action, ui.ctx());
            }
            ui.separator();
            if ui.button(tr!("Licenses")).clicked() {
                self.do_item(Item::Licenses, ui.ctx());
            }
            let version = concat!("Cadget ", env!("CARGO_PKG_VERSION"));
            flush(ui, |ui| ui.label(RichText::new(version).small()));
        });
    }

    /// The projects opened or saved last, each with its folder.
    fn recent_menu(&mut self, ui: &mut egui::Ui) {
        let files = self.recent.files().to_vec();
        ui.add_enabled_ui(!files.is_empty(), |ui| {
            ui.menu_button(tr!("Open recent"), |ui| {
                for file in files {
                    let name = |p: &std::path::Path| {
                        let name = p.file_name().unwrap_or(p.as_os_str());
                        shortened(&name.to_string_lossy(), 40)
                    };
                    let folder = file.parent().map(name).unwrap_or_default();
                    let button = egui::Button::new(name(&file)).shortcut_text(folder);
                    let button = ui.add(button).on_hover_text(file.display().to_string());
                    if button.clicked() {
                        self.open_recent(ui.ctx(), file);
                    }
                }
                ui.separator();
                if ui.button(tr!("Clear the list")).clicked() {
                    self.clear_recent();
                }
            });
        });
    }

    /// A menu entry that does `action`, with its key.
    fn item(&mut self, ui: &mut egui::Ui, action: Action) -> egui::Response {
        let label = self.hotkeys.label(action.title(), action);
        let button = ui.button(label);
        if button.clicked() {
            self.act(action, ui.ctx());
        }
        button
    }

    /// The licenses of the libraries in the program.
    pub(super) fn licenses_ui(&mut self, ctx: &egui::Context) {
        if !self.show_licenses {
            return;
        }
        egui::Window::new(tr!("Licenses"))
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

    pub(super) fn set_theme(&mut self, ctx: &egui::Context, choice: ThemeChoice) {
        self.settings.theme = choice;
        ctx.set_theme(choice.preference());
        self.status = match self.settings.save() {
            Ok(()) => match choice {
                ThemeChoice::System => tr!("theme: system"),
                ThemeChoice::Light => tr!("theme: light"),
                ThemeChoice::Dark => tr!("theme: dark"),
            }
            .into(),
            Err(e) => tr!(
                "theme changed, but the setting was not saved: {error}",
                error = lang::message(e)
            ),
        };
    }

    pub(super) fn set_language(&mut self, choice: LanguageChoice) {
        self.settings.language = choice;
        lang::set(choice.language());
        self.status = match self.settings.save() {
            Ok(()) => tr!("language: {language}", language = choice.label()),
            Err(e) => tr!(
                "language changed, but the setting was not saved: {error}",
                error = lang::message(e)
            ),
        };
    }

    fn tools_card(&mut self, ctx: &egui::Context, c: &Colors) {
        // In the middle, but beside the header where a narrow window has no room.
        let card = |id| ctx.memory(|m| m.area_rect(Id::unique(id)));
        let aside = match (card("cadget header"), card("cadget tools")) {
            (Some(header), Some(tools)) => {
                let left = ctx.content_rect().center().x - tools.width() / 2.0;
                (header.right() + 8.0 - left).max(0.0)
            }
            _ => 0.0,
        };
        // The window can only be narrower than its minimum on a small screen.
        let side = match ctx.content_rect().width() < MIN_WINDOW[0] {
            true => 36.0,
            false => 39.0,
        };
        let r = Area::new(Id::unique("cadget tools"))
            .anchor(Align2::CENTER_TOP, vec2(aside, INSET))
            .show(ctx, |ui| {
                c.card().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 1.0;
                        for t in TOOLS {
                            let (icon, tool) = (t.icon, tool_of(t.icon));
                            if t.divide {
                                divider(ui, c, side);
                            }
                            let active = self.tools.tool == tool;
                            let (fg, bg) = if active {
                                (c.accent, Some(c.accent_soft))
                            } else {
                                (c.icon, None)
                            };
                            let button = icons::button(ui, icon, side, 20.0, fg, bg);
                            let action = Action::all().find(|a| a.name() == t.name);
                            let action = action.expect("every tool is an action");
                            let key = ui.painter().layout_no_wrap(
                                self.hotkeys.text(action),
                                egui::FontId::proportional(9.5),
                                if active { c.accent_text } else { c.muted },
                            );
                            // A longer key only shows in the tooltip.
                            if key.size().x <= button.rect.width() {
                                let at = button.rect.right_bottom() - vec2(3.0, 1.0) - key.size();
                                ui.painter().galley(at, key, c.muted);
                            }
                            let tip = self.hotkeys.label(action.title(), action);
                            if button.on_hover_text(tip).clicked() {
                                self.used(Item::Action(action));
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
        match self.tools.tool {
            ToolKind::Boolean => self.boolean_card(ctx, c, below),
            ToolKind::Color => self.color_card(ctx, c, below),
            ToolKind::Thread => self.thread_card(ctx, c, below),
            ToolKind::Edges => self.edges_card(ctx, c, below),
            ToolKind::Rotate | ToolKind::Scale => self.whole_or_face_card(ctx, c, below),
            ToolKind::Section if self.tools.section.is_some() => self.section_card(ctx, c, below),
            ToolKind::Templates => self.templates_card(ctx, c, below),
            _ => {}
        }
        self.unrepaired_card(ctx, c, below);
    }

    /// Turns the section view on or off, from the View menu.
    pub(super) fn toggle_section(&mut self) {
        if self.tools.section.is_some() || self.tools.tool == ToolKind::Section {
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
                            (
                                tr!("Move"),
                                SectionMode::Move,
                                tr!("Move the plane (Alt switches)"),
                            ),
                            (
                                tr!("Tilt"),
                                SectionMode::Tilt,
                                tr!("Tilt the plane (Alt switches)"),
                            ),
                            (
                                tr!("Pins"),
                                SectionMode::Pins,
                                tr!("Set loose pins that join the parts after a cut"),
                            ),
                        ] {
                            if ui
                                .selectable_label(self.tools.section_mode == mode, label)
                                .on_hover_text(tip)
                                .clicked()
                            {
                                let step = self.tools.set_section_mode(mode);
                                self.take(step);
                            }
                        }
                        divider(ui, c, 20.0);
                        if ui
                            .button(tr!("Flip"))
                            .on_hover_text(tr!("Show the other side"))
                            .clicked()
                        {
                            self.flip_section();
                        }
                        let tip = tr!("Cut the selected bodies in two along the plane");
                        if ui.button(tr!("Cut")).on_hover_text(tip).clicked() {
                            self.cut_at_section();
                        }
                        ui.toggle_value(&mut self.tools.section_kept, tr!("Keep open"))
                            .on_hover_text(tr!(
                                "Leave the section view on with other tools, to work inside"
                            ));
                        if ui
                            .button(tr!("Close"))
                            .on_hover_text(self.hotkeys.fill(tr!("Section view off[ ({section})]")))
                            .clicked()
                        {
                            self.close_section();
                        }
                    });
                    if self.tools.section_mode == SectionMode::Pins {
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
            ("Ø", &mut size.diameter, 1.0..=50.0, tr!("Pin diameter")),
            (
                tr!("Depth"),
                &mut size.depth,
                1.0..=100.0,
                tr!("How deep a pin reaches into each part"),
            ),
            (
                tr!("Clearance"),
                &mut size.clearance,
                0.0..=2.0,
                tr!("How much wider the hole is than the pin"),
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
            self.status = tr!(
                "the pin size was not saved: {error}",
                error = lang::message(e)
            );
        }
        let n = self.tools.section_pins.len();
        if ui
            .add_enabled(n > 0, egui::Button::new(tr!("Clear {n}", n = n)))
            .on_hover_text(tr!("Take all pins away"))
            .clicked()
        {
            self.tools.section_pins.clear();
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
                                .selectable_label(self.tools.boolean_op == op, op_label(op))
                                .clicked()
                            {
                                self.tools.boolean_op = op;
                                self.set_tool(ToolKind::Boolean);
                            }
                        }
                    });
                    if self.boolean_colors_differ() {
                        ui.add_space(4.0);
                        ui.horizontal(|ui| self.boolean_colors(ui));
                    }
                });
            });
    }

    /// Whether Scale or Rotate works on whole things or on one Face.
    fn whole_or_face_card(&mut self, ctx: &egui::Context, c: &Colors, top: f32) {
        let tool = self.tools.tool;
        let (on, tips) = match tool {
            ToolKind::Rotate => (
                self.tools.rotate_faces,
                [
                    tr!("Rotate bodies and shapes[ ({rotate} switches)]"),
                    tr!("Rotate one face of a body: slanted walls, wedges[ ({rotate} switches)]"),
                ],
            ),
            _ => (
                self.tools.scale_faces,
                [
                    tr!("Scale bodies and shapes[ ({scale} switches)]"),
                    tr!(
                        "Scale one face of a body: cones, pyramids, countersinks[ ({scale} switches)]"
                    ),
                ],
            ),
        };
        Area::new(Id::unique("cadget whole or face"))
            .anchor(Align2::CENTER_TOP, vec2(0.0, top))
            .show(ctx, |ui| {
                c.card().corner_radius(10).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let labels = [(tr!("Whole"), false), (tr!("Face"), true)];
                        for ((label, faces), tip) in labels.into_iter().zip(tips) {
                            if ui
                                .selectable_label(on == faces, label)
                                .on_hover_text(self.hotkeys.fill(tip))
                                .clicked()
                            {
                                match tool {
                                    ToolKind::Rotate => self.tools.rotate_faces = faces,
                                    _ => self.tools.scale_faces = faces,
                                }
                                self.set_tool(tool);
                            }
                        }
                    });
                });
            });
    }

    fn agent_card(&mut self, ctx: &egui::Context, c: &Colors) {
        // A dot only where something is not as usual.
        let (dot, label) = match &self.mcp.server {
            Some(Ok(_)) => (None, tr!("Connect an agent").to_string()),
            Some(Err(_)) => (Some(c.warn), format!("     {}", tr!("Agent error"))),
            None => (Some(c.disabled), format!("     {}", tr!("Agent off"))),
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
                                    egui::Button::new(RichText::new(label).color(c.text))
                                        .frame_when_inactive(false)
                                        .min_size(vec2(0.0, 32.0)),
                                )
                                .on_hover_text(tr!("Connect an agent over MCP"));
                            if let Some(dot) = dot {
                                // In the room the leading spaces leave.
                                let at = agent.rect.left_center() + vec2(12.5, 0.0);
                                ui.painter().circle_filled(at, 4.5, dot);
                            }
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
                            let tip = match (self.settings.theme, theme) {
                                (ThemeChoice::System, egui::Theme::Dark) => tr!(
                                    "Theme: System (dark). Click for {next}",
                                    next = next.label()
                                ),
                                (ThemeChoice::System, egui::Theme::Light) => tr!(
                                    "Theme: System (light). Click for {next}",
                                    next = next.label()
                                ),
                                (picked, _) => tr!(
                                    "Theme: {theme}. Click for {next}",
                                    theme = picked.label(),
                                    next = next.label()
                                ),
                            };
                            if icons::button(ui, icon, 32.0, 18.0, c.icon, None)
                                .on_hover_text(tip)
                                .clicked()
                            {
                                self.do_item(Item::Theme(next), ui.ctx());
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
                            ui.label(RichText::new(tr!("Outliner")).strong());
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if self.open_group.is_some() {
                                    if ui
                                        .small_button(tr!("Close group"))
                                        .on_hover_text("Esc")
                                        .clicked()
                                    {
                                        self.leave_group();
                                    }
                                } else {
                                    let n = self.session().doc.scene().bodies.len();
                                    let text = if n == 1 {
                                        tr!("1 body").to_string()
                                    } else {
                                        tr!("{n} bodies", n = n)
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
                    BodyKind::Editable => tr!("Editable · {n} faces", n = b.mesh.faces.len()),
                    BodyKind::Mesh => tr!("Mesh · {n} triangles", n = cached.triangles().len()),
                };
                let size = cadget_core::measure::bounds(scene, &[b.id]).map(|(lo, hi)| hi - lo);
                (
                    b.name.clone(),
                    kind,
                    size,
                    cached.volume(),
                    cached.report_so_far().map(|r| r.describe()),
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
                    ui.label(RichText::new(tr!("{n} selected", n = count)).color(c.muted));
                });
                return;
            };
            ui.horizontal(|ui| {
                ui.add_space(6.0);
                ui.label(RichText::new(name).strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(4.0);
                    let (icon, color, text) = match &issue {
                        Some(None) => (Icon::Check, c.ok_text, tr!("Manifold")),
                        Some(Some(_)) => (Icon::Warning, c.warn, tr!("Not manifold")),
                        // A large mesh, on another thread.
                        None => {
                            let text = RichText::new(tr!("Checking…")).size(12.0);
                            ui.label(text.color(c.muted));
                            return;
                        }
                    };
                    let r = ui.label(RichText::new(text).size(12.0).color(color));
                    if let Some(Some(issue)) = &issue {
                        r.on_hover_text(lang::message(issue));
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
                    key(ui, tr!("Kind"));
                    ui.label(RichText::new(kind).size(12.0));
                    ui.end_row();
                    if let Some(size) = size {
                        key(ui, tr!("Size"));
                        ui.label(RichText::new(fmt_size(size)).size(12.0).monospace());
                        ui.end_row();
                    }
                    key(ui, tr!("Volume"));
                    ui.label(RichText::new(fmt_volume(volume)).size(12.0).monospace());
                    ui.end_row();
                });
        })
    }

    /// The axes above the measurement pill, `above` the lower edge: the one
    /// the section plane is bound to is lit, a click picks another. Returns
    /// the height.
    fn section_axes(&mut self, ctx: &egui::Context, c: &Colors, above: f32) -> f32 {
        let active = self.tools.section_axis();
        let tilt = self.tools.section_mode == SectionMode::Tilt;
        // As with the arrow keys.
        let picks =
            tilt || self.tools.pending.is_none() && self.tools.section_mode != SectionMode::Pins;
        let card = Area::new(Id::unique("cadget section axes"))
            .anchor(Align2::RIGHT_BOTTOM, vec2(-INSET, -above))
            .show(ctx, |ui| {
                c.card()
                    .corner_radius(18)
                    .inner_margin(Margin {
                        left: 14,
                        right: 5,
                        top: 4,
                        bottom: 4,
                    })
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.set_height(26.0);
                            ui.spacing_mut().item_spacing.x = 4.0;
                            ui.label(RichText::new(tr!("Lock")).color(c.muted));
                            ui.add_space(4.0);
                            for (axis, name, color) in [
                                (Axis::X, "X", c.axes[0]),
                                (Axis::Y, "Y", c.axes[1]),
                                (Axis::Z, "Z", c.axes[2]),
                            ] {
                                let (fg, bg) = if active == Some(axis) {
                                    (color, color.gamma_multiply(0.15))
                                } else {
                                    (c.disabled, egui::Color32::TRANSPARENT)
                                };
                                let tip = if tilt {
                                    tr!("Tilt about the {axis} axis", axis = axis_name(axis))
                                } else {
                                    tr!("Section across the {axis} axis", axis = axis_name(axis))
                                };
                                let button =
                                    egui::Button::new(RichText::new(name).strong().color(fg))
                                        .fill(bg)
                                        .corner_radius(13)
                                        .min_size(vec2(28.0, 26.0))
                                        .sense(if picks {
                                            Sense::click()
                                        } else {
                                            Sense::hover()
                                        });
                                if ui.add(button).on_hover_text(tip).clicked() {
                                    self.toggle_axis_lock(axis);
                                }
                            }
                        });
                    });
            });
        card.response.rect.height()
    }

    fn measure_pill(&mut self, ctx: &egui::Context, c: &Colors) {
        let (name, value) = self.tools.readout();
        let typing = !self.tools.measurement.is_empty();
        let live = typing || !value.is_empty();
        // On a small screen there is only room for the icons.
        let narrow = ctx.content_rect().width() < MIN_WINDOW[0];
        let name_of = |name| if narrow { "" } else { name };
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
                                    name_of(tr!("Snap")),
                                    self.settings.auto_snap,
                                    &self.hotkeys.fill(tr!("Auto-snap to points, edges and axes ([{snap}; ]hold Alt to suspend)")),
                                ) {
                                    self.toggle_snap();
                                }
                                if toggle(
                                    ui,
                                    c,
                                    Icon::Body,
                                    name_of(tr!("Glass")),
                                    self.transparent,
                                    &self.hotkeys.fill(tr!("Transparent bodies, to see what is inside[ ({transparent})]")),
                                ) {
                                    self.toggle_transparent();
                                }
                                if toggle(
                                    ui,
                                    c,
                                    Icon::Touchpad,
                                    name_of(tr!("Touchpad")),
                                    self.settings.touchpad,
                                    &self.hotkeys.fill(tr!("Two fingers shift the view, pull apart to zoom, turn to turn it; with Shift they tilt it too[ ({touchpad})]")),
                                ) {
                                    self.toggle_touchpad();
                                }
                                let lock = match (self.tools.axis_lock, self.tools.shift_lock) {
                                    // The Section tool has its own above.
                                    _ if self.tools.tool == ToolKind::Section => None,
                                    (Some(a), _) => Some((
                                        tr!("Lock {axis}", axis = axis_name(a)),
                                        c.axes[match a {
                                            Axis::X => 0,
                                            Axis::Y => 1,
                                            Axis::Z => 2,
                                        }],
                                    )),
                                    (None, Some(_)) => Some((tr!("Lock ⇧").to_string(), c.accent_text)),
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
                                        RichText::new(tr!("{n} selected", n = self.selection.len()))
                                            .color(c.muted),
                                    );
                                }
                                ui.add_space(4.0);
                            });
                        });
            });
        let mut above = pill.response.rect.height() + 20.0 + 6.0;
        if self.tools.tool == ToolKind::Section && self.tools.section.is_some() {
            above += self.section_axes(ctx, c, above) + 6.0;
        }
        if !self.status.is_empty() {
            Area::new(Id::unique("cadget hint"))
                .anchor(Align2::RIGHT_BOTTOM, vec2(-INSET - 8.0, -above))
                .interactable(false)
                .show(ctx, |ui| {
                    // The area remembers its last size: a long text after a
                    // short one would be squeezed into that.
                    ui.set_max_width((ctx.content_rect().width() * 0.6).min(640.0));
                    ui.label(
                        RichText::new(self.hotkeys.fill(&self.status))
                            .size(12.0)
                            .color(c.muted),
                    );
                });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_names_lose_their_middle() {
        assert_eq!(shortened("Gehäuse", 7), "Gehäuse");
        assert_eq!(shortened("Gehäusedeckel", 9), "Gehä…ckel");
    }

    #[test]
    fn help_opens_the_website_in_the_language_of_the_window() {
        let tours = "https://kaeptn-g.github.io/cadget/index.html#tours";
        assert_eq!(documentation("index.html#tours"), tours);
        lang::set(lang::Language::German);
        let tours = "https://kaeptn-g.github.io/cadget/de/index.html#tours";
        assert_eq!(documentation("index.html#tours"), tours);
    }

    #[test]
    fn sizes_and_volumes_read_like_the_design() {
        assert_eq!(fmt_size(DVec3::new(60.0, 40.0, 20.5)), "60 × 40 × 20.5 mm");
        assert_eq!(fmt_volume(44800.0), "44\u{2009}800 mm³");
        assert_eq!(fmt_volume(999.4), "999 mm³");
        assert_eq!(fmt_volume(1234567.0), "1\u{2009}234\u{2009}567 mm³");
    }
}
