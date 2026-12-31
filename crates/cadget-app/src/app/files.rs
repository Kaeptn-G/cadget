//! Files: opening, saving, importing and exporting, with their dialogs.

use std::io::ErrorKind;
use std::path::Path;

use super::*;

impl CadgetApp {
    pub(super) fn open_path(&mut self, path: PathBuf) {
        match std::fs::File::open(&path)
            .map_err(|e| e.to_string())
            .and_then(|f| cadget_io::load_project(f).map_err(|e| e.to_string()))
        {
            Ok(scene) => {
                self.switch_to(Session::opened(scene, Some(path.clone())));
                self.status = tr!("opened {file}", file = path.display());
            }
            Err(e) => self.status = tr!("open failed: {error}", error = lang::message(e)),
        }
    }

    /// File → New: an empty project, with everything as after the start. View
    /// settings and what is not about the project stay.
    pub(super) fn new_project(&mut self, ctx: &egui::Context) {
        if !self.dialog_open() {
            self.unless_unsaved(ctx, Next::New);
        }
    }

    pub(super) fn start_new(&mut self) {
        self.switch_to(Session::default());
        self.status = tr!("new project").into();
    }

    /// Goes on with another project; nothing that belongs to the old one stays.
    fn switch_to(&mut self, session: Session) {
        *self.session() = session;
        self.tools = Tools::default();
        self.tools.thread = self.settings.thread;
        // Ids and revisions mean something else now.
        self.preview_cache = None;
        self.cut_material = None;
        self.unrepaired = None;
        self.export_warning = None;
        self.parts_question = None;
        self.outliner = Outliner::default();
        self.drag_start = None;
        self.orbit_pivot = None;
        self.open_group = None;
        self.selection.clear();
        self.copied.clear();
        self.frame_all();
    }

    /// File → Open recent: opens `path` from the list. If it is gone, says so
    /// without asking about unsaved changes first.
    pub(super) fn open_recent(&mut self, ctx: &egui::Context, path: PathBuf) {
        if self.dialog_open() {
            return;
        }
        let gone = std::fs::metadata(&path)
            .is_err_and(|e| matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory));
        if !gone {
            return self.unless_unsaved(ctx, Next::Open(path));
        }
        let file = path.display();
        // Without its folder it may be on a drive that is not connected now.
        if !path.parent().is_some_and(Path::is_dir) {
            self.status = tr!("{file} is not there, nor is its folder", file = file);
            return;
        }
        self.status = tr!(
            "{file} is not there any more, so it was taken off the list",
            file = file
        );
        let result = self.recent.remove(&path);
        self.list_saved(result);
    }

    pub(super) fn clear_recent(&mut self) {
        let result = self.recent.clear();
        self.list_saved(result);
    }

    /// Puts the project's file into the list of recent files when it has
    /// another one than before, however it came to it: opened here or from the
    /// command line, or saved, also by an agent.
    pub(super) fn remember_file(&mut self) {
        let path = self.session().path.clone();
        if path == self.remembered {
            return;
        }
        if let Some(path) = &path {
            let result = self.recent.add(path);
            self.list_saved(result);
        }
        self.remembered = path;
    }

    /// Adds to the status if the list of recent files could not be written.
    fn list_saved(&mut self, result: std::io::Result<()>) {
        if let Err(e) = result {
            let why = tr!(
                "the list of recent files was not saved: {error}",
                error = lang::message(e)
            );
            self.status = format!("{} · {why}", self.status);
        }
    }

    /// Whether a file dialog is open; says so if it is.
    pub(super) fn dialog_open(&mut self) -> bool {
        let open = self.dialog.is_some() || self.ask.is_some();
        if open {
            self.status = tr!("a file dialog is already open").into();
        }
        open
    }

    /// Asks for a file; the answer arrives in [`Self::poll_dialog`].
    pub(super) fn ask_for_file(&mut self, purpose: Purpose) {
        if !self.dialog_open() {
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
                self.status = tr!("saved {file}", file = path.display());
                if let Some(next) = next {
                    self.go_on(ctx, next);
                }
            }
            Err(e) => self.status = tr!("save failed: {error}", error = lang::message(e)),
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
            Next::New => self.start_new(),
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
        let file = {
            let session = self.session();
            let name = session.path.as_ref().and_then(|p| p.file_name());
            name.map(|n| n.to_string_lossy().into_owned())
        };
        let (mut save, mut discard, mut cancel) = (false, false, false);
        let modal = egui::Modal::new(egui::Id::unique("cadget unsaved")).show(ctx, |ui| {
            ui.set_max_width(360.0);
            ui.heading(tr!("Unsaved changes"));
            ui.add_space(4.0);
            ui.label(match (&next, &file) {
                (Next::Open(_), Some(file)) => tr!(
                    "Save the changes to {file} before opening another?",
                    file = file
                ),
                (Next::Open(_), None) => {
                    tr!("Save the changes to this project before opening another?").into()
                }
                (Next::New, Some(file)) => tr!(
                    "Save the changes to {file} before starting a new project?",
                    file = file
                ),
                (Next::New, None) => {
                    tr!("Save the changes to this project before starting a new one?").into()
                }
                (Next::Quit | Next::Install, Some(file)) => {
                    tr!("Save the changes to {file} before closing?", file = file)
                }
                (Next::Quit | Next::Install, None) => {
                    tr!("Save the changes to this project before closing?").into()
                }
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                save = ui.button(tr!("Save")).clicked();
                discard = ui.button(tr!("Discard")).clicked();
                cancel = ui.button(tr!("Cancel")).clicked();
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
        egui::Window::new(tr!("Not manifold"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label(tr!("These bodies are not closed solids and may not print:"));
                ui.add_space(4.0);
                for p in problems {
                    ui.label(format!("⚠ {}: {}", p.body, lang::message(&p.issue)));
                }
                ui.add_space(4.0);
                ui.label(tr!(
                    "Repair them from the outliner (right click), or export anyway."
                ));
                ui.horizontal(|ui| {
                    go = ui.button(tr!("Export anyway")).clicked();
                    cancel = ui.button(tr!("Cancel")).clicked();
                });
            });
        if go || cancel {
            self.export_warning = None;
        }
        if go {
            self.ask_for_export();
        }
    }

    /// Import: asks for STL and 3MF files to add to the project.
    pub(super) fn ask_for_import(&mut self) {
        if !self.still_importing() {
            self.ask_for_file(Purpose::Import);
        }
    }

    /// Whether an import is running; says so if it is.
    pub(super) fn still_importing(&mut self) -> bool {
        if let Some(job) = &self.import {
            self.status = tr!("still importing {what}…", what = job.what);
        }
        self.import.is_some() || self.parts_question.is_some()
    }

    /// Imports STL and 3MF files on another thread; the window stays usable
    /// meanwhile ([`Self::poll_import`] picks up the result).
    pub(super) fn import_paths(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() || self.still_importing() {
            return;
        }
        let job = ImportJob::start(paths, self.session.clone(), self.open_group);
        self.status = tr!("importing {what}…", what = job.what);
        self.import = Some(job);
    }

    /// Finishes an import once its thread is done: selects and frames the
    /// new Bodies and reports what became of the files. If some of them hold
    /// several parts it asks first ([`Self::parts_question_ui`]).
    pub(super) fn poll_import(&mut self, ctx: &egui::Context) {
        let Some(done) = self.import.as_ref().and_then(|job| job.poll(ctx)) else {
            return;
        };
        let job = self.import.take();
        // It may have been done just before another project was opened.
        let gone = job.is_some_and(|job| job.project != self.session().id());
        let done = match done {
            // Nothing to ask: this only tells why the files are not added.
            ImportStep::Ask(files) if gone => return self.finish_import(files, false),
            ImportStep::Ask(files) => {
                self.status = tr!("waiting for your answer").into();
                self.parts_question = Some(files);
                return;
            }
            // What was added went away with the project.
            ImportStep::Done(done) if gone && !done.created.is_empty() => return,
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
        // The window for the hotkeys and the search need the keys themselves.
        if self.hotkeys_window.is_some() || self.palette.is_some() {
            return;
        }
        let Some(text) = self.parts_question.as_ref().map(Files::question) else {
            return;
        };
        let (mut separate, mut one, mut cancel) = (false, false, false);
        let modal = egui::Modal::new(egui::Id::unique("cadget parts")).show(ctx, |ui| {
            ui.set_max_width(380.0);
            ui.heading(tr!("Several parts"));
            ui.add_space(4.0);
            ui.label(text);
            ui.label(tr!(
                "Separated, every part is a body of its own, in a group with the name of the file or object."
            ));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                separate = ui.button(tr!("Separate")).clicked();
                one = ui.button(tr!("Keep as one body")).clicked();
                cancel = ui.button(tr!("Cancel")).clicked();
            });
        });
        // Escape and a click beside it cancel, Enter separates unless a button has the focus.
        cancel |= modal.should_close();
        separate |=
            ctx.memory(|m| m.focused().is_none()) && ctx.input(|i| i.key_pressed(Key::Enter));
        if cancel {
            self.parts_question = None;
            self.status = tr!("import cancelled").into();
        } else if (separate || one)
            && let Some(files) = self.parts_question.take()
        {
            self.finish_import(files, separate);
        }
    }

    pub(super) fn finish_import(&mut self, files: Files, separate: bool) {
        let job = ImportJob::finish(files, separate, self.session.clone(), self.open_group);
        self.status = tr!("importing {what}…", what = job.what);
        self.import = Some(job);
    }

    /// Imports the STL and 3MF files dragged into the window. While some hover over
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
        paths.retain(|p| can_import(p));
        if paths.is_empty() {
            self.status = tr!("only STL and 3MF files can be dropped here").into();
        }
        self.import_paths(paths);
    }

    fn ask_for_export(&mut self) {
        let scene = Box::new(self.session().doc.scene().clone());
        if scene.visible_bodies().next().is_none() {
            self.status = tr!(
                "export failed: {error}",
                error = lang::message(cadget_io::IoError::Empty)
            );
            return;
        }
        let format = self.settings.export_format;
        self.ask_for_file(Purpose::Export { scene, format });
    }

    /// Writes `scene` to `path`, in the format its extension names. Without
    /// one it is `format`, whose extension is added.
    pub(super) fn write_export(&mut self, scene: &Scene, format: ExportFormat, mut path: PathBuf) {
        let named = ExportFormat::of(&path);
        let format = named.unwrap_or(format);
        if named.is_none() {
            let mut name = path.into_os_string();
            name.push(format!(".{}", format.extension()));
            path = name.into();
            // The dialog has not asked about replacing this one.
            if path.exists() {
                self.status = tr!(
                    "export failed: {file} exists already; type the full name to replace it",
                    file = path.display()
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
            self.status = tr!("export failed: {error}", error = lang::message(e));
            return;
        }
        let loses_colors =
            format == ExportFormat::Stl && scene.visible_bodies().any(|b| b.colors() != [None]);
        self.status = match loses_colors {
            true => tr!(
                "exported {n} triangles to {file} · STL has no colors, 3MF keeps them",
                n = triangles,
                file = path.display()
            ),
            false => tr!(
                "exported {n} triangles to {file}",
                n = triangles,
                file = path.display()
            ),
        };
        if self.settings.export_format != format {
            self.settings.export_format = format;
            // Tests must not change the settings of whoever runs them.
            if !cfg!(test)
                && let Err(e) = self.settings.save()
            {
                self.status = tr!(
                    "exported {n} triangles to {file}, but its format was not remembered: {error}",
                    n = triangles,
                    file = path.display(),
                    error = lang::message(e)
                );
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
    fn quit_closes_at_once_or_asks_about_changes() {
        let mut h = Harness::new();
        h.modifiers = Modifiers::COMMAND;
        h.key(Key::Q);
        assert!(h.sent.contains(&Close) && h.app.unsaved.is_none());

        let (mut h, _dir, _) = changed();
        h.modifiers = Modifiers::COMMAND;
        h.key(Key::Q);
        assert_eq!(h.app.unsaved, Some(Next::Quit));
        h.modifiers = Modifiers::NONE;
        h.key(Key::Escape);
        assert!(h.app.unsaved.is_none() && !h.sent.contains(&Close));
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

    /// Ctrl+N.
    fn new(h: &mut Harness) {
        h.modifiers = Modifiers::COMMAND;
        h.key(Key::N);
        h.modifiers = Modifiers::NONE;
        h.run(Vec::new());
    }

    /// Clicks Menu → File → Open recent.
    fn open_recent_menu(h: &mut Harness, project: &str) {
        let name = h.texts.iter().find(|(t, _)| t == project).unwrap().1;
        h.click_at(name.right_center() + Vec2::new(33.0, 0.0));
        h.press("File");
        h.press("Open recent");
    }

    #[test]
    fn new_starts_empty_and_saved_and_forgets_the_old_project() {
        let (mut h, _dir, path) = changed();
        let body = h.boxed(DVec3::ZERO, DVec3::splat(20.0));
        h.app.session().save(None).unwrap();
        h.app.selection = vec![body];
        h.app.copied = vec![body];
        h.app.group_selection();
        h.app.session().save(None).unwrap();
        h.app.open_group = Some(h.scene().groups[0].id);
        h.app.export_warning = Some(Vec::new());
        h.app.set_tool(ToolKind::Boolean);
        h.app.start_section();
        assert!(h.app.tools.section.is_some());
        h.app.settings.thread.diameter = 8.0;
        let shared = h.app.session.clone();

        new(&mut h);
        assert!(h.app.unsaved.is_none(), "everything was saved");
        assert_eq!(h.scene(), Scene::default());
        assert_eq!(h.app.session().path, None);
        assert!(!h.app.session().is_dirty() && !h.app.session().doc.can_undo());
        assert!(h.app.selection.is_empty() && h.app.copied.is_empty());
        assert!(h.app.open_group.is_none() && h.app.export_warning.is_none());
        assert!(h.app.tools.section.is_none() && h.app.tools.pending.is_none());
        assert_eq!(h.app.tools.tool, Tools::default().tool);
        assert_eq!(h.app.tools.thread.diameter, 8.0);
        assert_eq!(h.app.status, "new project");
        assert!(h.shows("untitled"));
        assert!(
            Arc::ptr_eq(&shared, &h.app.session),
            "agents stay connected"
        );
        assert_eq!(sketches(&path), 1);
        // It closes without a question.
        h.run_with(Vec::new(), true);
        assert!(!h.sent.contains(&CancelClose));
    }

    #[test]
    fn opening_forgets_the_old_project_like_new() {
        let (mut h, dir, path) = changed();
        let body = h.boxed(DVec3::ZERO, DVec3::splat(20.0));
        h.app.session().save(None).unwrap();
        let other = dir.path().join("other.cadget");
        Session::default().save(Some(other.clone())).unwrap();
        h.app.selection = vec![body];
        h.app.copied = vec![body];
        h.app.export_warning = Some(Vec::new());
        h.app.outliner.rename(body, "Lid");
        h.app.set_tool(ToolKind::Boolean);
        h.app.start_section();

        h.app.open_path(other.clone());
        assert_eq!(h.app.session().path, Some(other));
        assert!(h.app.export_warning.is_none() && !h.app.outliner.is_renaming());
        assert!(h.app.selection.is_empty() && h.app.copied.is_empty());
        assert!(h.app.tools.section.is_none() && h.app.tools.pending.is_none());
        assert!(h.app.status.starts_with("opened "), "{}", h.app.status);

        // A file that does not open changes nothing.
        h.app.open_path(path);
        h.app.outliner.rename(body, "Lid");
        h.app.open_path(dir.path().join("missing.cadget"));
        assert!(h.app.outliner.is_renaming());
    }

    #[test]
    fn new_asks_about_unsaved_changes() {
        let (mut h, _dir, path) = changed();
        new(&mut h);
        assert!(h.shows("Save the changes to part.cadget before starting a new project?"));
        h.key(Key::Escape);
        assert_eq!(h.scene().sketch.len(), 1);
        new(&mut h);
        h.press("Discard");
        assert!(h.scene().sketch.is_empty());
        assert_eq!((h.app.session().path.clone(), sketches(&path)), (None, 0));

        // Without a file it asks for one, and only a save goes on.
        h.draw(0.0);
        new(&mut h);
        assert!(h.shows("Save the changes to this project before starting a new one?"));
        let ctx = h.ctx.clone();
        h.app.unsaved = None;
        h.app.save_then(&ctx, false, Some(Next::New));
        assert!(matches!(h.app.ask, Some(Purpose::Save(Some(Next::New)))));
        h.app.ask = None;
        assert_eq!(h.scene().sketch.len(), 1);
        h.app.save_to(&ctx, path.clone(), Some(Next::New));
        assert!(h.scene().sketch.is_empty());
        assert_eq!(sketches(&path), 1);
    }

    #[test]
    fn an_open_file_dialog_keeps_the_project() {
        let (mut h, _dir, path) = changed();
        let ctx = h.ctx.clone();
        // Its answer would otherwise save the new project over the old one.
        h.app.ask = Some(Purpose::Save(None));
        h.app.new_project(&ctx);
        assert!(h.app.unsaved.is_none() && h.app.status.contains("already open"));
        h.app.status.clear();
        h.app.open_recent(&ctx, path);
        assert!(h.app.unsaved.is_none() && h.app.status.contains("already open"));
        assert_eq!(h.scene().sketch.len(), 1);
    }

    #[test]
    fn a_repair_that_is_running_changes_nothing_in_the_new_project() {
        let mut h = Harness::new();
        let body = h.boxed(DVec3::ZERO, DVec3::splat(20.0));
        let path = tempfile::tempdir().unwrap().path().join("a.cadget");
        h.app.session().path = Some(path);
        h.app.repair(body);
        h.app.start_new();
        for _ in 0..1000 {
            h.run(Vec::new());
            if h.app.work.is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(h.app.work.is_none() && h.app.unrepaired.is_none());
        assert_eq!(h.scene(), Scene::default());
        assert!(!h.app.session().is_dirty() && h.app.session().path.is_none());
    }

    #[test]
    fn what_is_opened_or_saved_is_in_the_menu() {
        let (mut h, dir, part) = changed();
        let ctx = h.ctx.clone();
        let other = dir.path().join("other.cadget");
        h.run(Vec::new());
        assert_eq!(h.app.recent.files(), std::slice::from_ref(&part));
        h.app.save_to(&ctx, other.clone(), None); // Save as
        h.run(Vec::new());
        assert_eq!(h.app.recent.files(), [other.clone(), part.clone()]);
        // A file that does not open is not in the list.
        let broken = dir.path().join("broken.cadget");
        std::fs::write(&broken, "?").unwrap();
        h.app.open_path(broken);
        h.run(Vec::new());
        assert_eq!(h.app.recent.files().len(), 2);

        h.draw(30.0);
        h.run(Vec::new());
        open_recent_menu(&mut h, "other.cadget");
        h.press("part.cadget");
        assert_eq!(h.app.unsaved, Some(Next::Open(part.clone())), "asks first");
        h.press("Discard");
        assert_eq!(h.app.session().path, Some(part.clone()));
        assert_eq!(h.app.recent.files(), [part, other]);

        open_recent_menu(&mut h, "part.cadget");
        h.press("Clear the list");
        assert!(h.app.recent.files().is_empty());
    }

    #[test]
    fn a_file_that_is_gone_leaves_the_list_but_not_with_its_folder() {
        let (mut h, dir, part) = changed();
        let ctx = h.ctx.clone();
        let away = dir.path().join("stick").join("away.cadget");
        h.app.recent.add(&away).unwrap();
        h.app.recent.add(&part).unwrap();
        std::fs::remove_file(&part).unwrap();
        h.app.open_recent(&ctx, part);
        assert!(h.app.status.contains("taken off the list"));
        h.app.open_recent(&ctx, away.clone());
        assert!(h.app.status.contains("nor is its folder"));
        assert_eq!(h.app.recent.files(), [away]);
        // Nothing was given up for them.
        assert!(h.app.unsaved.is_none());
        assert_eq!(h.scene().sketch.len(), 1);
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
