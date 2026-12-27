//! The card of the Templates tool, and saving, renaming and deleting the
//! user's own templates.

use super::*;
use crate::icons::PaintIcon;
use crate::templates::{Item, PICTURE, Template, outline_help, outline_name};
use crate::theme::Colors;
use cadget_core::outline::Outline;
use cadget_io::TemplateFile;
use cadget_render::Icon;
use egui::{Align2, Area, Color32, FontId, Id, RichText, Stroke, vec2};

const TILE: Vec2 = vec2(98.0, 74.0);
const GAP: f32 = 4.0;
const PER_ROW: usize = 6;

/// A question about a template, on top of the window.
pub(super) struct Question {
    about: About,
    /// The name typed so far.
    name: String,
    /// Why the last answer did not work.
    problem: String,
}

enum About {
    /// Its content as it was when the user asked.
    Save(Scene),
    Rename(TemplateFile),
    Delete(TemplateFile),
}

/// What was clicked in the card.
enum Did {
    Take(Template),
    Say(String),
    Ask(Question),
    Save,
    OpenFolder,
}

impl CadgetApp {
    /// The templates to pick from: those of Cadget, and the user's own below.
    /// Once one is picked, the card only says what it is for, out of the way.
    pub(super) fn templates_card(&mut self, ctx: &egui::Context, c: &Colors, top: f32) {
        if ctx.input(|i| i.events.contains(&egui::Event::WindowFocused(true))) {
            // Back from the folder, maybe.
            self.shelf.refresh();
        }
        let read = self.shelf.poll();
        for item in self.shelf.items.iter_mut().filter(|i| i.texture.is_none()) {
            if let Some(image) = item.picture.take() {
                let name = format!("template {}", item.file.name);
                item.texture = Some(ctx.load_texture(name, image, Default::default()));
            }
        }
        if let Some(template) = &self.tools.template {
            let text = match template {
                Template::Outline(outline) => outline_help(outline).to_string(),
                Template::Saved { name, .. } => {
                    tr!("{name}, in the size it was saved in", name = name)
                }
            };
            return self.picked_card(ctx, c, top, text);
        }
        let width = PER_ROW as f32 * (TILE.x + GAP) - GAP;
        let mut did = None;
        Area::new(Id::unique("cadget templates"))
            .anchor(Align2::CENTER_TOP, vec2(0.0, top))
            .show(ctx, |ui| {
                c.card().corner_radius(10).show(ui, |ui| {
                    ui.set_width(width);
                    ui.spacing_mut().item_spacing = Vec2::splat(GAP);
                    let small = |text: &str| RichText::new(text).size(12.0).color(c.muted);
                    ui.horizontal(|ui| {
                        for outline in Outline::ALL {
                            let template = Template::Outline(outline);
                            let name = outline_name(&outline);
                            let (tile, area) = tile(ui, c, name, true);
                            paint_outline(ui, c, area, &outline);
                            if tile.on_hover_text(outline_help(&outline)).clicked() {
                                did = Some(Did::Take(template));
                            }
                        }
                    });
                    ui.separator();
                    ui.label(small(tr!("Your own")));
                    if let Some(problem) = &self.shelf.problem {
                        let text = tr!("the folder cannot be read: {error}", error = lang::message(problem));
                        ui.colored_label(c.warn, text);
                    } else if self.shelf.items.is_empty() && read {
                        ui.label(small(tr!(
                            "None yet. Select a body, a group or a drawing and save it as a template."
                        )));
                    }
                    let room = (ctx.content_rect().height() - top - 330.0).max(TILE.y);
                    egui::ScrollArea::vertical()
                        .max_height(room)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            for row in self.shelf.items.chunks(PER_ROW) {
                                ui.horizontal(|ui| {
                                    for item in row {
                                        did = own_tile(ui, c, item).or(did.take());
                                    }
                                });
                            }
                        });
                    ui.horizontal(|ui| {
                        let save = egui::Button::new(tr!("Save selection as template…"));
                        if ui.add_enabled(!self.selection.is_empty(), save).clicked() {
                            did = Some(Did::Save);
                        }
                        if ui.button(tr!("Open folder")).clicked() {
                            did = Some(Did::OpenFolder);
                        }
                    });
                });
            });
        match did {
            Some(Did::Take(template)) => self.status = self.tools.take_template(template),
            Some(Did::Say(text)) => self.status = text,
            Some(Did::Ask(question)) => self.template_question = Some(question),
            Some(Did::Save) => self.ask_to_save_template(),
            Some(Did::OpenFolder) => self.open_template_folder(),
            None => {}
        }
    }

    /// What is to know about the template in hand, and the way back to the others.
    fn picked_card(&mut self, ctx: &egui::Context, c: &Colors, top: f32, text: String) {
        let mut back = false;
        Area::new(Id::unique("cadget template in hand"))
            .anchor(Align2::CENTER_TOP, vec2(0.0, top))
            .show(ctx, |ui| {
                c.card().corner_radius(10).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        back = ui.button(tr!("All templates")).clicked();
                        ui.scope(|ui| {
                            ui.set_max_width(440.0);
                            let text = RichText::new(text).size(12.0).color(c.muted);
                            ui.add(egui::Label::new(text).wrap());
                        });
                    });
                });
            });
        if back {
            self.set_tool(ToolKind::Templates);
        }
    }

    /// Save as template: keeps the selection as it is now and asks for a name.
    pub(super) fn ask_to_save_template(&mut self) {
        let scene = self.session().doc.scene().clone();
        let Some(content) = cadget_core::template_of(&scene, &self.selection) else {
            self.status =
                tr!("select a body, a group or a drawing first, then save it as a template").into();
            return;
        };
        // Its own name, if it is one thing that has one.
        let name = match self.selection.as_slice() {
            [id] => (scene.body(*id).map(|b| &b.name))
                .or(scene.group(*id).map(|g| &g.name))
                .cloned()
                .unwrap_or_default(),
            _ => String::new(),
        };
        self.template_question = Some(Question::new(About::Save(content), name));
    }

    pub(super) fn open_template_folder(&mut self) {
        let Some(folder) = &self.shelf.folder else {
            self.status = tr!("there is no folder for templates").into();
            return;
        };
        let path = folder.path().to_path_buf();
        let shown = path.display();
        let opened = std::fs::create_dir_all(&path).and_then(|()| show_folder(&path));
        self.status = match opened {
            Ok(()) => tr!("templates are in {folder}", folder = shown),
            Err(e) => tr!(
                "cannot open {folder}: {error}",
                folder = shown,
                error = lang::message(e)
            ),
        };
    }

    /// Asks for a name, or whether to delete a template.
    pub(super) fn template_question_ui(&mut self, ctx: &egui::Context) {
        let Some(q) = &mut self.template_question else {
            return;
        };
        let c = Colors::of(ctx.theme());
        let (mut yes, mut no) = (false, false);
        let modal = egui::Modal::new(Id::unique("cadget template question")).show(ctx, |ui| {
            ui.set_width(320.0);
            let (heading, button) = match &q.about {
                About::Save(_) => (tr!("Save as template"), tr!("Save")),
                About::Rename(_) => (tr!("Rename template"), tr!("Rename")),
                About::Delete(_) => (tr!("Delete template"), tr!("Delete")),
            };
            ui.heading(heading);
            ui.add_space(4.0);
            if let About::Delete(file) = &q.about {
                let text = tr!(
                    "Delete {name}? This cannot be undone. What you have placed with it stays.",
                    name = file.name
                );
                ui.label(text);
                yes = ui.ctx().memory(|m| m.focused().is_none())
                    && ui.input(|i| i.key_pressed(Key::Enter));
            } else {
                let edit = egui::TextEdit::singleline(&mut q.name)
                    .hint_text(tr!("Name"))
                    .desired_width(f32::INFINITY);
                let edit = ui.add(edit);
                yes = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if !edit.has_focus() && ui.memory(|m| m.focused().is_none()) {
                    edit.request_focus();
                }
            }
            if !q.problem.is_empty() {
                ui.colored_label(c.warn, &q.problem);
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let named = matches!(q.about, About::Delete(_)) || !q.name.trim().is_empty();
                yes |= ui.add_enabled(named, egui::Button::new(button)).clicked();
                yes &= named;
                no = ui.button(tr!("Cancel")).clicked();
            });
        });
        no |= modal.should_close();
        if yes {
            self.answer_template_question();
        } else if no {
            self.template_question = None;
        }
    }

    /// Does what the open question is about; it stays open if that fails.
    fn answer_template_question(&mut self) {
        let (Some(q), Some(folder)) = (&mut self.template_question, &self.shelf.folder) else {
            self.template_question = None;
            self.status = tr!("there is no folder for templates").into();
            return;
        };
        let done = match &q.about {
            About::Save(content) => (folder.save(&q.name, content))
                .map(|name| tr!("saved as template {name}", name = name)),
            About::Rename(file) => (folder.rename(file, &q.name))
                .map(|name| tr!("the template is now called {name}", name = name)),
            About::Delete(file) => (folder.delete(file).map_err(Into::into))
                .map(|()| tr!("deleted template {name}", name = file.name)),
        };
        match done {
            Ok(status) => {
                self.status = status;
                self.template_question = None;
            }
            Err(cadget_io::IoError::Io(e)) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                q.problem = tr!("There is already a template with this name.").into();
            }
            Err(cadget_io::IoError::Io(e)) if e.kind() == std::io::ErrorKind::InvalidInput => {
                q.problem = tr!("This cannot be a name.").into();
            }
            Err(e) => q.problem = tr!("That did not work: {error}", error = lang::message(e)),
        }
        self.shelf.refresh();
    }
}

impl Question {
    fn new(about: About, name: String) -> Self {
        Question {
            about,
            name,
            problem: String::new(),
        }
    }
}

/// Shows `path` in the file manager of the desktop.
fn show_folder(path: &std::path::Path) -> std::io::Result<()> {
    if cfg!(test) {
        return Ok(());
    }
    let program = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let mut child = std::process::Command::new(program).arg(path).spawn()?;
    // Waited for, so that nothing of it is left behind.
    std::thread::Builder::new()
        .name("cadget file manager".into())
        .spawn(move || child.wait())?;
    Ok(())
}

/// A template to click: its `name`, and the room for its picture above.
fn tile(ui: &mut egui::Ui, c: &Colors, name: &str, usable: bool) -> (egui::Response, Rect) {
    let (rect, response) = ui.allocate_exact_size(TILE, Sense::click());
    let fill = match response.hovered() {
        true => c.hover,
        false => c.card,
    };
    ui.painter().rect_filled(rect, 8.0, fill);
    let color = match usable {
        true => c.text,
        false => c.muted,
    };
    let mut job =
        egui::text::LayoutJob::simple_singleline(name.into(), FontId::proportional(11.0), color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(TILE.x - 4.0);
    let text = ui.painter().layout_job(job);
    let at = rect.center_bottom() - vec2(text.size().x / 2.0, text.size().y + 4.0);
    ui.painter().galley(at, text, color);
    let picture = Rect::from_min_max(rect.min + vec2(8.0, 5.0), rect.max - vec2(8.0, 21.0));
    (response, picture)
}

fn paint_outline(ui: &egui::Ui, c: &Colors, area: Rect, outline: &Outline) {
    let points = outline.points().expect("common sizes are sound");
    let (lo, hi) = (points.iter()).fold((DVec2::INFINITY, DVec2::NEG_INFINITY), |(lo, hi), p| {
        (lo.min(*p), hi.max(*p))
    });
    let room = area.shrink(3.0);
    let scale = (f64::from(room.width()) / (hi - lo).x).min(f64::from(room.height()) / (hi - lo).y);
    let place = |p: &DVec2| {
        let q = (*p - (lo + hi) / 2.0) * scale;
        room.center() + vec2(q.x as f32, -q.y as f32)
    };
    let line = points.iter().map(place).collect();
    let stroke = Stroke::new(1.6, c.icon);
    ui.painter().add(egui::Shape::closed_line(line, stroke));
}

/// One of the user's templates, with a button for what can be done to it.
fn own_tile(ui: &mut egui::Ui, c: &Colors, item: &Item) -> Option<Did> {
    let mut did = None;
    let name = &item.file.name;
    let (tile, area) = tile(ui, c, name, item.content.is_ok());
    if let Some(texture) = &item.texture {
        let [w, h] = PICTURE.map(|n| n as f32);
        let size = vec2(w, h) * (area.width() / w).min(area.height() / h);
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        // Light in both themes: the picture is shaded already.
        let [r, g, b, _] = cadget_render::Palette::light().body;
        let tint = Color32::from_rgb((r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8);
        let at = Rect::from_center_size(area.center(), size);
        ui.painter().image(texture.id(), at, uv, tint);
    } else if item.content.is_err() {
        let at = Rect::from_center_size(area.center(), Vec2::splat(22.0));
        Icon::Warning.paint(ui.painter(), at, c.warn, 1.7);
    }
    let mut menu = |ui: &mut egui::Ui| {
        ui.set_min_width(120.0);
        let about = match () {
            _ if ui.button(tr!("Rename…")).clicked() => About::Rename(item.file.clone()),
            _ if ui.button(tr!("Delete…")).clicked() => About::Delete(item.file.clone()),
            _ => return,
        };
        did = Some(Did::Ask(Question::new(about, name.clone())));
        ui.close();
    };
    tile.context_menu(&mut menu);
    let corner = Rect::from_min_size(tile.rect.right_top() + vec2(-20.0, 2.0), Vec2::splat(18.0));
    let id = ui.scope_id().with(("template menu", name));
    let button = ui.interact(corner, id, Sense::click());
    let color = match button.hovered() {
        true => c.text,
        false => c.muted,
    };
    Icon::Menu.paint(ui.painter(), corner.shrink(3.0), color, 2.0);
    let button = button.on_hover_text(tr!("Rename or delete"));
    egui::Popup::menu(&button).show(&mut menu);
    let tip = match &item.content {
        Ok(_) => name.clone(),
        Err(e) => tr!(
            "{name} cannot be used: {error}",
            name = name,
            error = lang::message(e)
        ),
    };
    if tile.on_hover_text(&tip).clicked() {
        did = Some(match &item.content {
            Ok(content) => Did::Take(Template::Saved {
                name: name.clone(),
                content: content.clone(),
            }),
            Err(_) => Did::Say(tip),
        });
    }
    did
}

#[cfg(test)]
mod tests {
    use super::super::testing::Harness;
    use super::*;
    use cadget_io::TemplateFolder;

    fn v(x: f64, y: f64, z: f64) -> DVec3 {
        DVec3::new(x, y, z)
    }

    /// An app with a folder for templates of its own.
    fn with_folder() -> (Harness, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let mut h = Harness::new();
        let folder = TemplateFolder::new(dir.path().join("templates"));
        h.app.shelf = Shelf::new(Some(folder));
        (h, dir)
    }

    /// Lets the app read the folder and lays out the card.
    fn settle(h: &mut Harness) {
        while !h.app.shelf.poll() {
            std::thread::yield_now();
        }
        for _ in 0..3 {
            h.run(Vec::new());
        }
    }

    /// Opens the card and picks `name` there.
    fn pick(h: &mut Harness, name: &str) {
        h.key(Key::E);
        settle(h);
        h.press(name);
        assert!(h.app.status.starts_with(name), "{}", h.app.status);
    }

    fn save(h: &mut Harness, name: &str) {
        h.app.act(Action::SaveTemplate, &h.ctx.clone());
        h.run(Vec::new());
        h.app.template_question.as_mut().expect("asks").name = name.into();
        h.run(Vec::new());
        h.press("Save");
        settle(h);
    }

    fn undo_steps(h: &Harness) -> usize {
        let mut doc = h.app.session().doc.clone();
        std::iter::from_fn(|| doc.undo().then_some(())).count()
    }

    #[test]
    fn a_hexagon_by_typed_size_makes_a_pocket_in_one_step() {
        let mut h = Harness::new();
        let id = h.boxed(v(10.0, 10.0, 0.0), v(40.0, 40.0, 10.0));
        let before = undo_steps(&h);
        pick(&mut h, "Hexagon");
        h.click(v(33.0, 22.0, 10.0));
        h.enter("10,3");
        assert_eq!(undo_steps(&h), before + 1, "{}", h.app.status);
        let scene = h.scene();
        assert!(scene.sketch.is_empty() && scene.body(id).unwrap().mesh.faces.len() == 7);
        let volume = |h: &Harness| h.scene().body(id).unwrap().cached().volume();
        h.key(Key::P);
        h.click(v(33.0, 22.0, 10.0));
        h.enter("-2");
        // Exactly what was typed: nothing is added for the print.
        let hexagon = 10.3 * 10.3 * 3f64.sqrt() / 2.0;
        assert!((volume(&h) - 16000.0 + 2.0 * hexagon).abs() < 1e-6);
        // The tool's key shows the card again.
        h.key(Key::E);
        settle(&mut h);
        assert!(h.shows("Hexagon") && h.shows("Your own"));
    }

    /// The website starts with this part (`docs/site/tours/long-nut.md`).
    #[test]
    fn the_long_nut_of_the_first_tour() {
        let mut h = Harness::new();
        pick(&mut h, "Hexagon");
        h.type_key(Key::O, "o");
        h.enter("17");
        h.select(&[DVec3::ZERO]);
        h.key(Key::P);
        h.enter("30");
        h.key(Key::H);
        h.run(Vec::new());
        h.press("Hole");
        let top = v(0.0, 0.0, 30.0);
        h.point(top);
        h.run(Vec::new());
        let snap = h.app.inference.expect("snaps");
        assert_eq!(snap.kind.label(), Some("On blue axis"));
        assert!(snap.point.distance(top) < 1e-3);
        h.click(top);
        h.enter("30");
        let scene = h.scene();
        assert_eq!(scene.bodies.len(), 1, "{}", h.app.status);
        let nut = &scene.bodies[0];
        assert!(nut.mesh.faces.len() > 100 && nut.cached().report().is_manifold());
        assert_eq!(h.bounds(nut.id)[1][2], 30.0);
        h.key(Key::X);
        h.click(v(7.0, 0.0, 30.0));
        h.key(Key::ArrowRight);
        let section = h.app.tools.section.expect("a section view");
        assert_eq!(section.normal, DVec3::X);
    }

    #[test]
    fn the_mouse_pulls_size_and_direction_and_typed_sizes_keep_the_direction() {
        let mut h = Harness::new();
        h.app.camera.set_view(StandardView::Top);
        pick(&mut h, "Slot");
        let center = v(0.0, -20.0, 0.0);
        h.click(center);
        h.point(center + v(15.0, 0.4, 0.0));
        let Some(Command::DrawOutline(o)) = h.app.tools.preview.clone() else {
            panic!("no preview");
        };
        // Along the x axis, although the mouse is a little beside it.
        assert_eq!(o.x_axis, Some([0.0, -1.0, 0.0]));
        let sizes = o.outline.sizes();
        assert!((sizes[1].1 - 30.0).abs() < 1.5 && (sizes[0].1 - 9.0).abs() < 0.5);
        h.enter("5;20");
        let scene = h.scene();
        let (lo, hi) = cadget_core::measure::bounds(&scene, &[scene.sketch[0].id]).unwrap();
        assert!(
            (hi - lo).abs_diff_eq(v(20.0, 5.0, 0.0), 0.02),
            "{}",
            hi - lo
        );

        // By two clicks, with the same shape still in hand.
        h.click(v(0.0, -35.0, 0.0));
        h.click(v(0.0, -30.0, 0.0));
        assert_eq!(h.scene().sketch.len(), 2, "{}", h.app.status);
    }

    #[test]
    fn typed_at_once_a_teardrop_points_up_on_a_wall() {
        let mut h = Harness::new();
        let id = h.boxed(v(-20.0, 0.0, 0.0), v(40.0, 10.0, 30.0));
        h.app.camera.set_view(StandardView::Front);
        pick(&mut h, "Teardrop");
        h.click(v(0.0, 0.0, 9.0));
        h.enter("8");
        let mesh = h.scene().body(id).unwrap().mesh.clone();
        let tip = mesh.vertices.iter().any(|p| {
            p.x.abs() < 0.02 && p.y == 0.0 && (p.z - 9.0 - 4.0 * 2f64.sqrt()).abs() < 0.02
        });
        assert!(tip, "{}", h.app.status);
    }

    #[test]
    fn wrong_sizes_say_why_and_can_be_corrected() {
        let mut h = Harness::new();
        pick(&mut h, "Rounded rectangle");
        h.click(DVec3::ZERO);
        h.enter("20;10");
        assert!(
            h.app.status.contains("width;length;radius"),
            "{}",
            h.app.status
        );
        h.enter(";9");
        assert!(h.app.status.contains("shorter side, 5.00 mm"));
        h.key(Key::Backspace);
        h.enter("3");
        assert_eq!(h.scene().sketch.len(), 1, "{}", h.app.status);
        lang::set(lang::Language::German);
        h.click(v(30.0, 0.0, 0.0));
        h.enter("5;4;9");
        assert!(h.app.status.contains("kürzeren Seite"), "{}", h.app.status);
    }

    #[test]
    fn save_a_body_and_put_it_onto_another_twice() {
        let (mut h, _dir) = with_folder();
        let id = h.boxed(v(30.0, -5.0, 0.0), v(10.0, 10.0, 4.0));
        let plate = h.boxed(v(-20.0, -20.0, 0.0), v(40.0, 40.0, 10.0));
        h.app.act(Action::SaveTemplate, &h.ctx.clone());
        assert!(h.app.status.starts_with("select a body"));
        h.app.selection = vec![id];
        save(&mut h, "../Foot: M3");
        assert_eq!(h.app.status, "saved as template -Foot- M3");

        let before = undo_steps(&h);
        pick(&mut h, "-Foot- M3");
        let at = v(-8.0, -8.0, 10.0);
        h.point(at);
        assert!(matches!(
            h.app.tools.preview,
            Some(Command::PlaceTemplate(_))
        ));
        h.click(at);
        let first = h.app.selection.clone();
        let [lo, hi] = h.bounds(first[0]);
        assert_eq!([lo[2], hi[2]], [10.0, 14.0]);
        // Not a second one in the same place, but one beside it.
        h.click(at);
        assert_eq!(h.scene().bodies.len(), 3);
        h.click(v(8.0, -8.0, 10.0));
        assert_eq!(h.scene().bodies.len(), 4);
        assert_ne!(h.app.selection, first);
        assert_eq!(undo_steps(&h), before + 2);
        assert_eq!(h.bounds(plate)[1][2], 10.0);
        h.key(Key::Escape);
        assert!(h.app.tools.template.is_none() && h.app.tools.pending.is_none());
        h.click(v(-8.0, 8.0, 10.0));
        assert_eq!(h.scene().bodies.len(), 4);
    }

    #[test]
    fn a_saved_drawing_divides_the_face_turned_by_typed_degrees() {
        let (mut h, _dir) = with_folder();
        let strip =
            crate::tools::rectangle(v(-40.0, 0.0, 0.0), DrawPlane::new(DVec3::Z), 12.0, 2.0);
        let strip = h.app.session().doc.execute(&strip).unwrap().created;
        let id = h.boxed(v(10.0, 10.0, 0.0), v(40.0, 40.0, 10.0));
        h.app.selection = strip;
        save(&mut h, "Strip");
        pick(&mut h, "Strip");
        h.point(v(33.0, 22.0, 10.0));
        h.enter("90");
        let scene = h.scene();
        let mesh = &scene.body(id).unwrap().mesh;
        assert_eq!(mesh.faces.len(), 7, "{}", h.app.status);
        let (lo, hi) = (mesh.face_points(&mesh.faces[6]).into_iter())
            .fold((DVec3::MAX, DVec3::MIN), |(lo, hi), p| {
                (lo.min(p), hi.max(p))
            });
        assert!((hi - lo).abs_diff_eq(v(2.0, 12.0, 0.0), 1e-9));
        // Enter without a value puts it down as well, turned as before.
        h.point(v(18.0, 22.0, 10.0));
        h.key(Key::Enter);
        assert_eq!(h.scene().body(id).unwrap().mesh.faces.len(), 8);
    }

    #[test]
    fn what_is_put_down_goes_into_the_open_group() {
        let (mut h, _dir) = with_folder();
        let id = h.boxed(v(0.0, 0.0, 0.0), v(5.0, 5.0, 5.0));
        h.app.selection = vec![id];
        save(&mut h, "Cube");
        h.app.selection = vec![id];
        h.app.group_selection();
        let group = h.app.selection[0];
        h.app.open(Some(group));
        pick(&mut h, "Cube");
        h.click(v(-20.0, -20.0, 0.0));
        assert_eq!(h.scene().bodies_in(&[group]).len(), 2);
    }

    #[test]
    fn rename_delete_and_broken_files_in_the_card() {
        let (mut h, dir) = with_folder();
        let id = h.boxed(DVec3::ZERO, v(5.0, 5.0, 5.0));
        for name in ["Peg", "Clip"] {
            h.app.selection = vec![id];
            save(&mut h, name);
        }
        let broken = dir.path().join("templates/Broken.cadget");
        std::fs::write(&broken, "nothing").unwrap();
        h.key(Key::E);
        settle(&mut h);
        h.press("Broken");
        assert!(h.app.status.starts_with("Broken cannot be used"));
        assert!(h.app.tools.pending.is_none());

        let menu = |h: &mut Harness, name: &str, entry: &str| {
            let at = h.texts.iter().rfind(|(t, _)| t == name).unwrap().1;
            // The button in the corner of the tile.
            let tile = Pos2::new(at.center().x, at.bottom() + 4.0 - TILE.y);
            h.click_at(tile + vec2(TILE.x / 2.0 - 11.0, 11.0));
            h.press(entry);
            h.run(Vec::new());
        };
        menu(&mut h, "Clip", "Rename…");
        h.app.template_question.as_mut().unwrap().name = "peg".into();
        h.run(Vec::new());
        h.press("Rename");
        assert!(
            h.app
                .template_question
                .as_ref()
                .unwrap()
                .problem
                .contains("already")
        );
        h.app.template_question.as_mut().unwrap().name = "Bracket".into();
        h.run(Vec::new());
        h.key(Key::Enter);
        settle(&mut h);
        assert!(h.shows("Bracket") && !h.shows("Clip"), "{}", h.app.status);

        menu(&mut h, "Broken", "Delete…");
        h.press("Cancel");
        assert!(broken.exists() && h.app.template_question.is_none());
        menu(&mut h, "Broken", "Delete…");
        h.press("Delete");
        settle(&mut h);
        assert!(!broken.exists());
        assert_eq!(h.app.shelf.items.len(), 2);
    }

    #[test]
    fn keys_typed_into_the_name_start_no_tool() {
        let (mut h, _dir) = with_folder();
        let id = h.boxed(DVec3::ZERO, v(5.0, 5.0, 5.0));
        h.app.selection = vec![id];
        h.app.act(Action::SaveTemplate, &h.ctx.clone());
        h.run(Vec::new());
        h.run(Vec::new());
        h.type_key(Key::R, "r");
        assert_eq!(
            h.app.tools.tool,
            ToolKind::Rectangle,
            "the one at the start"
        );
        let name = |h: &Harness| h.app.template_question.as_ref().map(|q| q.name.clone());
        assert_eq!(name(&h).as_deref(), Some("Body 1r"));
        h.key(Key::Escape);
        assert_eq!(name(&h), None);
        assert_eq!(h.app.selection, [id], "Esc only closed the question");
    }
}
