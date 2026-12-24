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
                self.status = format!("opened {}", path.display());
                self.selection.clear();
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
                (Purpose::Open, Some(path)) => self.open_path(path),
                (Purpose::Save, Some(path)) => self.save_to(path),
                (Purpose::Export(mesh), Some(path)) => self.write_stl(&mesh, &path),
                _ => {}
            },
        }
    }

    pub(super) fn open_dialog(&mut self) {
        self.ask_for_file(Purpose::Open);
    }

    pub(super) fn save(&mut self, save_as: bool) {
        let current = self.session().path.clone();
        match current {
            Some(path) if !save_as => self.save_to(path),
            _ => self.ask_for_file(Purpose::Save),
        }
    }

    pub(super) fn save_to(&mut self, path: PathBuf) {
        let result = self.session().save(Some(path));
        self.status = match result {
            Ok(path) => format!("saved {}", path.display()),
            Err(e) => format!("save failed: {e}"),
        };
    }

    /// Ctrl+E: warns first if a visible Body is not Manifold.
    pub(super) fn export_stl(&mut self) {
        let problems = cadget_io::export_problems(self.session().doc.scene());
        if problems.is_empty() {
            self.ask_for_stl();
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
            self.ask_for_stl();
        }
    }

    /// Ctrl+I: asks for STL files to import as new Bodies.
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
        self.import.is_some()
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
    /// new Bodies and reports what became of the files.
    pub(super) fn poll_import(&mut self, ctx: &egui::Context) {
        let Some(done) = self.import.as_ref().and_then(|job| job.poll(ctx)) else {
            return;
        };
        self.import = None;
        let status = done.describe(self.session().doc.scene());
        self.status = status;
        if !done.created.is_empty() {
            self.selection = done.created;
            self.frame_all();
        }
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

    pub(super) fn ask_for_stl(&mut self) {
        let mesh = cadget_io::scene_to_mesh(self.session().doc.scene(), true);
        match mesh {
            Ok(mesh) => self.ask_for_file(Purpose::Export(mesh)),
            Err(e) => self.status = format!("export failed: {e}"),
        }
    }

    pub(super) fn write_stl(&mut self, mesh: &cadget_io::TriangleMesh, path: &std::path::Path) {
        let result = cadget_io::write_file(path, |w| cadget_io::write_stl_binary(mesh, w));
        self.status = match result {
            Ok(()) => format!(
                "exported {} triangles to {}",
                mesh.triangles.len(),
                path.display()
            ),
            Err(e) => format!("export failed: {e}"),
        };
    }
}
