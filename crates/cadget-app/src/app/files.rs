//! Files: opening, saving, importing and exporting, with their dialogs.

use super::*;

impl CadgetApp {
    pub(super) fn open_path(&mut self, path: PathBuf) {
        match std::fs::File::open(&path)
            .map_err(|e| e.to_string())
            .and_then(|f| cadget_io::load_project(f).map_err(|e| e.to_string()))
        {
            Ok(scene) => {
                *self.session() = Session::opened(scene, Some(path.clone()));
                self.close_section();
                // Ids and revisions mean something else now.
                self.preview_cache = None;
                self.open_group = None;
                self.status = format!("opened {}", path.display());
                self.selection.clear();
                self.copied.clear();
                self.frame_all();
            }
            Err(e) => self.status = format!("open failed: {e}"),
        }
    }

    /// Asks for a file; the answer arrives in [`Self::poll_dialog`].
    pub(super) fn ask_for_file(&mut self, purpose: Purpose) {
        if self.dialog.is_some() || self.ask.is_some() {
            self.status = "a file dialog is already open".into();
        } else {
            self.ask = Some(purpose);
        }
    }

    /// Shows a requested file dialog and acts on the file chosen in it.
    pub(super) fn poll_dialog(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        if let Some(purpose) = self.ask.take() {
            self.dialog = Some(FileDialog::show(purpose, frame));
        }
        let Some(dialog) = self.dialog.take() else {
            return;
        };
        match dialog.poll(ctx) {
            Err(open) => self.dialog = Some(open),
            Ok((Purpose::Import, paths)) => self.import_paths(paths),
            Ok((purpose, mut paths)) => match (purpose, paths.pop()) {
                (Purpose::Open, Some(path)) => {
                    self.unless_unsaved(ctx, Next::Open(path));
                }
                (Purpose::Save(next), Some(path)) => self.save_to(ctx, path, next),
                (Purpose::Export { scene, format }, Some(path)) => {
                    self.write_export(&scene, format, path);
                }
                _ => {}
            },
        }
    }

    pub(super) fn open_dialog(&mut self) {
        self.ask_for_file(Purpose::Open);
    }

    pub(super) fn save(&mut self, ctx: &egui::Context, save_as: bool) {
        self.save_then(ctx, save_as, None);
    }

    /// Saves, asking for a file if there is none or with `save_as`, and then
    /// does `next`. If nothing is saved after all, `next` is off.
    fn save_then(&mut self, ctx: &egui::Context, save_as: bool, next: Option<Next>) {
        let current = self.session().path.clone();
        match current {
            Some(path) if !save_as => self.save_to(ctx, path, next),
            _ => self.ask_for_file(Purpose::Save(next)),
        }
    }

    fn save_to(&mut self, ctx: &egui::Context, path: PathBuf, next: Option<Next>) {
        let result = self.session().save(Some(path));
        match result {
            Ok(path) => {
                self.status = format!("saved {}", path.display());
                if let Some(next) = next {
                    self.go_on(ctx, next);
                }
            }
            Err(e) => self.status = format!("save failed: {e}"),
        }
    }

    /// Does `next`, which gives up the project, but asks first if that would
    /// lose changes ([`Self::unsaved_ui`]).
    pub(super) fn unless_unsaved(&mut self, ctx: &egui::Context, next: Next) {
        if self.session().is_dirty() {
            self.unsaved = Some(next);
        } else {
            self.go_on(ctx, next);
        }
    }

    fn go_on(&mut self, ctx: &egui::Context, next: Next) {
        match next {
            Next::Open(path) => self.open_path(path),
            Next::Quit => {
                self.quit = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Next::Install => self.install_update(ctx),
        }
    }

    /// Keeps the window open while there are unsaved changes to ask about.
    pub(super) fn poll_close(&mut self, ctx: &egui::Context) {
        let closing = ctx.input(|i| i.viewport().close_requested());
        if closing && !self.quit && self.session().is_dirty() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.unsaved = Some(Next::Quit);
        }
    }

    /// Asks what to do with unsaved changes: save, discard or stay.
    pub(super) fn unsaved_ui(&mut self, ctx: &egui::Context) {
        let Some(next) = self.unsaved.clone() else {
            return;
        };
        let name = {
            let session = self.session();
            let name = session.path.as_ref().and_then(|p| p.file_name());
            name.map_or("this project".into(), |n| n.to_string_lossy().into_owned())
        };
        let (mut save, mut discard, mut cancel) = (false, false, false);
        let modal = egui::Modal::new(egui::Id::unique("cadget unsaved")).show(ctx, |ui| {
            ui.set_max_width(360.0);
            ui.heading("Unsaved changes");
            ui.add_space(4.0);
            ui.label(match &next {
                Next::Open(_) => format!("Save the changes to {name} before opening another?"),
                Next::Quit | Next::Install => format!("Save the changes to {name} before closing?"),
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                save = ui.button("Save").clicked();
                discard = ui.button("Discard").clicked();
                cancel = ui.button("Cancel").clicked();
            });
        });
        // Escape and a click beside it cancel, Enter saves unless a button has the focus.
        cancel |= modal.should_close();
        save |= ctx.memory(|m| m.focused().is_none()) && ctx.input(|i| i.key_pressed(Key::Enter));
        if save || discard || cancel {
            self.unsaved = None;
        }
        if save {
            self.save_then(ctx, false, Some(next));
        } else if discard {
            self.go_on(ctx, next);
        }
    }

    /// Export: warns first if a visible Body is not Manifold.
    pub(super) fn export(&mut self) {
        let problems = cadget_io::export_problems(self.session().doc.scene());
        if problems.is_empty() {
            self.ask_for_export();
        } else {
            self.export_warning = Some(problems);
        }
    }

    /// The export warning: which Bodies may not print, and the choice to go on.
    pub(super) fn export_warning_ui(&mut self, ctx: &egui::Context) {
        let Some(problems) = &self.export_warning else {
            return;
        };
        let (mut go, mut cancel) = (false, false);
        egui::Window::new("Not manifold")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label("These bodies are not closed solids and may not print:");
                ui.add_space(4.0);
                for p in problems {
                    ui.label(format!("⚠ {}: {}", p.body, p.issue));
                }
                ui.add_space(4.0);
                ui.label("Repair them from the outliner (right click), or export anyway.");
                ui.horizontal(|ui| {
                    go = ui.button("Export anyway").clicked();
                    cancel = ui.button("Cancel").clicked();
                });
            });
        if go || cancel {
            self.export_warning = None;
        }
        if go {
            self.ask_for_export();
        }
    }

    /// Import STL: asks for STL files to import as new Bodies.
    pub(super) fn import_stl(&mut self) {
        if !self.still_importing() {
            self.ask_for_file(Purpose::Import);
        }
    }

    /// Whether an import is running; says so if it is.
    pub(super) fn still_importing(&mut self) -> bool {
        if let Some(job) = &self.import {
            self.status = format!("still importing {}…", job.what);
        }
        self.import.is_some() || self.parts_question.is_some()
    }

    /// Imports STL files on another thread; the window stays usable
    /// meanwhile ([`Self::poll_import`] picks up the result).
    pub(super) fn import_paths(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() || self.still_importing() {
            return;
        }
        let job = ImportJob::start(paths, self.session.clone(), self.open_group);
        self.status = format!("importing {}…", job.what);
        self.import = Some(job);
    }

    /// Finishes an import once its thread is done: selects and frames the
    /// new Bodies and reports what became of the files. If some of them hold
    /// several parts it asks first ([`Self::parts_question_ui`]).
    pub(super) fn poll_import(&mut self, ctx: &egui::Context) {
        let Some(done) = self.import.as_ref().and_then(|job| job.poll(ctx)) else {
            return;
        };
        self.import = None;
        let done = match done {
            ImportStep::Ask(files) => {
                self.status = "waiting for your answer".into();
                self.parts_question = Some(files);
                return;
            }
            ImportStep::Done(done) => done,
        };
        let status = done.describe(self.session().doc.scene());
        self.status = status;
        if !done.created.is_empty() {
            self.selection = done.created;
            self.frame_all();
        }
    }

    /// Asks what to do with the parts in the files being imported, once for
    /// all of them.
    pub(super) fn parts_question_ui(&mut self, ctx: &egui::Context) {
        // The window for the hotkeys needs the keys itself.
        if self.hotkeys_window.is_some() {
            return;
        }
        let Some(text) = self.parts_question.as_ref().map(Files::question) else {
            return;
        };
        let (mut separate, mut one, mut cancel) = (false, false, false);
        let modal = egui::Modal::new(egui::Id::unique("cadget parts")).show(ctx, |ui| {
            ui.set_max_width(380.0);
            ui.heading("Several parts");
            ui.add_space(4.0);
            ui.label(text);
            ui.label(
                "Separated, every part is a body of its own, in a group with the file's name.",
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                separate = ui.button("Separate").clicked();
                one = ui.button("Keep as one body").clicked();
                cancel = ui.button("Cancel").clicked();
            });
        });
        // Escape and a click beside it cancel, Enter separates unless a button has the focus.
        cancel |= modal.should_close();
        separate |=
            ctx.memory(|m| m.focused().is_none()) && ctx.input(|i| i.key_pressed(Key::Enter));
        if cancel {
            self.parts_question = None;
            self.status = "import cancelled".into();
        } else if (separate || one)
            && let Some(files) = self.parts_question.take()
        {
            self.finish_import(files, separate);
        }
    }

    pub(super) fn finish_import(&mut self, files: Files, separate: bool) {
        let job = ImportJob::finish(files, separate, self.session.clone(), self.open_group);
        self.status = format!("importing {}…", job.what);
        self.import = Some(job);
    }

    /// Imports the STL files dragged into the window. While some hover over
    /// it, says what letting go will do.
    pub(super) fn poll_drop(&mut self, ctx: &egui::Context) {
        #[allow(unused_mut)]
        let (mut hovering, mut paths) = ctx.input(|i| {
            let dropped = i.raw.dropped_files.iter();
            let paths: Vec<PathBuf> = dropped.map(|f| f.path().to_path_buf()).collect();
            (!i.raw.hovered_files.is_empty(), paths)
        });
        #[cfg(target_os = "linux")]
        if let Some(drop) = &mut self.wayland_drop {
            paths.extend(drop.take());
            hovering |= drop.hovering();
        }
        if hovering {
            self.drop_hint(ctx);
        }
        if paths.is_empty() {
            return;
        }
        paths.retain(|p| is_stl(p));
        if paths.is_empty() {
            self.status = "only STL files can be dropped here".into();
        }
        self.import_paths(paths);
    }

    fn ask_for_export(&mut self) {
        let scene = Box::new(self.session().doc.scene().clone());
        if scene.visible_bodies().next().is_none() {
            self.status = format!("export failed: {}", cadget_io::IoError::Empty);
            return;
        }
        let format = self.settings.export_format;
        self.ask_for_file(Purpose::Export { scene, format });
    }

    /// Writes `scene` to `path`, in the format its extension names. Without
    /// one it is `format`, whose extension is added.
    fn write_export(&mut self, scene: &Scene, format: ExportFormat, mut path: PathBuf) {
        let named = ExportFormat::of(&path);
        let format = named.unwrap_or(format);
        if named.is_none() {
            let mut name = path.into_os_string();
            name.push(format!(".{}", format.extension()));
            path = name.into();
            // The dialog has not asked about replacing this one.
            if path.exists() {
                self.status = format!(
                    "export failed: {} exists already; type the full name to replace it",
                    path.display()
                );
                return;
            }
        }
        // The user has seen the warning about Bodies that are not Manifold.
        let mut triangles = 0;
        let result = match format {
            ExportFormat::ThreeMf => cadget_io::write_file(&path, |w| {
                triangles = cadget_io::write_3mf(scene, true, w)?.triangles;
                Ok(())
            }),
            ExportFormat::Stl => cadget_io::scene_to_mesh(scene, true).and_then(|mesh| {
                triangles = mesh.triangles.len();
                cadget_io::write_file(&path, |w| Ok(cadget_io::write_stl_binary(&mesh, w)?))
            }),
        };
        if let Err(e) = result {
            self.status = format!("export failed: {e}");
            return;
        }
        self.status = format!("exported {triangles} triangles to {}", path.display());
        if self.settings.export_format != format {
            self.settings.export_format = format;
            // Tests must not change the settings of whoever runs them.
            if !cfg!(test)
                && let Err(e) = self.settings.save()
            {
                self.status += &format!(", but its format was not remembered: {e}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::Harness;
    use super::*;
    use crate::tools::rectangle;
    use egui::ViewportCommand::{CancelClose, Close};

    /// An app with unsaved changes to a file, and the file.
    fn changed() -> (Harness, tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("part.cadget");
        let mut h = Harness::new();
        h.app.session().save(Some(path.clone())).unwrap();
        h.draw(0.0);
        (h, dir, path)
    }

    fn sketches(path: &std::path::Path) -> usize {
        let file = std::fs::File::open(path).unwrap();
        cadget_io::load_project(file).unwrap().sketch.len()
    }

    #[test]
    fn closing_without_changes_does_not_ask() {
        let mut h = Harness::new();
        h.run_with(Vec::new(), true);
        assert!(h.app.unsaved.is_none() && !h.sent.contains(&CancelClose));
    }

    #[test]
    fn closing_with_changes_asks_and_escape_stays() {
        let (mut h, _dir, path) = changed();
        h.run_with(Vec::new(), true);
        assert!(h.sent.contains(&CancelClose));
        assert_eq!(h.app.unsaved, Some(Next::Quit));
        h.key(Key::Escape);
        assert!(h.app.unsaved.is_none() && !h.sent.contains(&Close));
        assert_eq!(sketches(&path), 0);
        assert!(h.app.session().is_dirty());
    }

    #[test]
    fn enter_saves_and_closes() {
        let (mut h, _dir, path) = changed();
        h.run_with(Vec::new(), true);
        h.key(Key::Enter);
        assert!(h.sent.contains(&Close));
        assert_eq!(sketches(&path), 1);
        // The window closes now, even if an agent changes something again.
        h.draw(20.0);
        h.sent.clear();
        h.run_with(Vec::new(), true);
        assert!(!h.sent.contains(&CancelClose));
    }

    #[test]
    fn a_failed_save_keeps_the_window_open() {
        let (mut h, dir, _) = changed();
        h.app.session().path = Some(dir.path().join("no folder").join("part.cadget"));
        h.run_with(Vec::new(), true);
        h.key(Key::Enter);
        assert!(!h.sent.contains(&Close) && !h.app.quit);
        assert!(h.app.status.starts_with("save failed"));
    }

    #[test]
    fn opening_another_file_asks_first() {
        let (mut h, dir, _) = changed();
        let other = dir.path().join("other.cadget");
        Session::default().save(Some(other.clone())).unwrap();
        let ctx = h.ctx.clone();
        h.app.unless_unsaved(&ctx, Next::Open(other.clone()));
        assert_eq!(h.app.session().doc.scene().sketch.len(), 1, "still there");
        h.key(Key::Enter);
        assert_eq!(h.app.session().path, Some(other));
        assert!(h.app.session().doc.scene().sketch.is_empty());
    }

    #[test]
    fn a_new_project_is_asked_for_a_file_before_it_closes() {
        let mut h = Harness::new();
        h.draw(0.0);
        h.app.unsaved = Some(Next::Quit);
        let ctx = h.ctx.clone();
        h.app.save_then(&ctx, false, Some(Next::Quit));
        assert!(matches!(h.app.ask, Some(Purpose::Save(Some(Next::Quit)))));
        assert!(!h.app.quit);
    }

    #[test]
    fn a_preview_follows_changes_from_elsewhere() {
        let mut h = Harness::new();
        let plane = DrawPlane::new(DVec3::Z);
        h.app.tools.preview = Some(rectangle(DVec3::ZERO, plane, 5.0, 5.0));
        let shown = |h: &mut Harness| {
            let ctx = h.ctx.clone();
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                h.app
                    .paint(ui, Rect::from_min_size(Pos2::ZERO, Vec2::splat(500.0)));
            });
            out.textures_delta.clear();
            h.app.preview_cache.as_ref().unwrap().scene.sketch.len()
        };
        assert_eq!(shown(&mut h), 1);
        h.draw(50.0);
        assert_eq!(shown(&mut h), 2);
    }

    /// An app with one box, and a folder to export it to.
    fn with_a_box() -> (Harness, tempfile::TempDir) {
        let mut h = Harness::new();
        h.draw(0.0);
        let face = h.app.session().doc.scene().sketch[0].id;
        let distance = 5.0;
        let pull = Command::PushPull(cadget_core::command::PushPull { face, distance });
        h.app.session().doc.execute(&pull).unwrap();
        (h, tempfile::tempdir().unwrap())
    }

    /// Ctrl+E, and `path` as the answer of the dialog.
    fn export(h: &mut Harness, path: PathBuf) -> ExportFormat {
        h.app.export();
        let Some(Purpose::Export { scene, format }) = h.app.ask.take() else {
            panic!("no dialog: {}", h.app.status);
        };
        h.app.write_export(&scene, format, path);
        format
    }

    fn is_zip(path: &std::path::Path) -> bool {
        std::fs::read(path).unwrap().starts_with(b"PK")
    }

    #[test]
    fn the_extension_decides_the_format_and_it_is_remembered() {
        let (mut h, dir) = with_a_box();
        let file = |name: &str| dir.path().join(name);
        assert_eq!(export(&mut h, file("a.3mf")), ExportFormat::ThreeMf);
        assert!(is_zip(&file("a.3mf")), "{}", h.app.status);
        // Offered 3MF, typed STL.
        assert_eq!(export(&mut h, file("a.STL")), ExportFormat::ThreeMf);
        let stl = std::fs::File::open(file("a.STL")).unwrap();
        assert_eq!(cadget_io::read_stl(stl).unwrap().triangles.len(), 12);
        // From now on STL, also for a name without a known extension.
        assert_eq!(export(&mut h, file("bracket 1.5")), ExportFormat::Stl);
        assert!(!is_zip(&file("bracket 1.5.stl")));
        assert!(!file("bracket 1.5").exists());
    }

    #[test]
    fn an_added_extension_replaces_no_file() {
        let (mut h, dir) = with_a_box();
        let there = dir.path().join("part.3mf");
        std::fs::write(&there, "old").unwrap();
        export(&mut h, dir.path().join("part"));
        assert!(h.app.status.contains("exists already"), "{}", h.app.status);
        assert_eq!(std::fs::read(&there).unwrap(), b"old");
        // Chosen by its full name, the dialog has asked.
        export(&mut h, there.clone());
        assert!(is_zip(&there));
    }

    #[test]
    fn a_failed_export_is_reported_and_not_remembered() {
        let (mut h, dir) = with_a_box();
        export(&mut h, dir.path().join("no folder").join("part.stl"));
        assert!(h.app.status.starts_with("export failed"));
        assert_eq!(h.app.settings.export_format, ExportFormat::ThreeMf);
        let mut empty = Harness::new();
        empty.draw(0.0); // a Sketch is not exported
        empty.app.export();
        assert!(empty.app.ask.is_none());
        assert!(empty.app.status.contains("nothing to export"));
    }
}
