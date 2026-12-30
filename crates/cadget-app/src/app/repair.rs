//! Repairing Bodies and taking them apart, on another thread because a large
//! mesh takes a while; and what a repair had to leave: marked red in the
//! view, with a card that leads from place to place.

use super::*;
use crate::icons::{Icon, PaintIcon};
use crate::theme::Colors;
use cadget_core::command::{Repair, Separate};
use cadget_core::{CommandError, FaceMesh, Outcome};
use egui::{Align2, Area, Color32, Id, RichText, Stroke, vec2};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

const PROBLEM: Color32 = Color32::from_rgb(217, 45, 45);

/// No more edges or rings than this are drawn over the view.
const MAX_EDGES: usize = 20_000;
const MAX_RINGS: usize = 500;

/// A Command running on another thread.
pub(super) struct Work {
    cmd: Command,
    /// The mesh a Repair started from.
    before: Option<Arc<FaceMesh>>,
    result: Receiver<Result<Outcome, String>>,
}

/// A Body a repair could not mend completely.
pub(super) struct Unrepaired {
    pub body: EntityId,
    /// The mesh the repair left; any other means the Body has changed since.
    mesh: Arc<FaceMesh>,
    /// Where it is not Manifold.
    pub places: Vec<[DVec3; 2]>,
    /// The place shown last.
    pub at: Option<usize>,
}

impl CadgetApp {
    pub(super) fn repair(&mut self, id: EntityId) {
        let before = (self.session().doc.scene().body(id)).map(|b| b.mesh.clone());
        self.start_work(Command::Repair(Repair { id }), before);
    }

    /// Edit → Separate into parts: every Body in the selection.
    pub(super) fn separate_selection(&mut self) {
        self.separate(self.selection.clone());
    }

    pub(super) fn separate(&mut self, mut ids: Vec<EntityId>) {
        {
            let session = self.session();
            let scene = session.doc.scene();
            ids.retain(|id| scene.body(*id).is_some() || scene.group(*id).is_some());
        }
        if ids.is_empty() {
            self.status = tr!("select a body to separate into its parts").into();
            return;
        }
        self.start_work(Command::Separate(Separate { ids }), None);
    }

    /// Runs `cmd` as one undo step on another thread; the window stays usable
    /// meanwhile ([`Self::poll_work`] picks up the result).
    fn start_work(&mut self, cmd: Command, before: Option<Arc<FaceMesh>>) {
        if let Some(w) = &self.work {
            self.status = match w.cmd {
                Command::Repair(_) => tr!("still repairing…"),
                _ => tr!("still separating…"),
            }
            .into();
            return;
        }
        let (tx, result) = channel();
        let (session, command) = (self.session.clone(), cmd.clone());
        let project = self.session().id();
        std::thread::Builder::new()
            .name(format!("cadget {}", cmd.name()))
            .spawn(move || {
                let done =
                    cadget_agent::run_detached_in(&session, project, |s| s.doc.execute(&command));
                let _ = tx.send(done.and_then(|r| {
                    r.map_err(|e| match e {
                        CommandError::Invalid(why) => why,
                        e => e.to_string(),
                    })
                }));
            })
            .expect("spawn a thread");
        self.status = match cmd {
            Command::Repair(_) => tr!("repairing…"),
            _ => tr!("separating…"),
        }
        .into();
        self.work = Some(Work {
            cmd,
            before,
            result,
        });
    }

    /// Finishes what [`Self::start_work`] began, once its thread is done.
    pub(super) fn poll_work(&mut self, ctx: &egui::Context) {
        let Some(w) = &self.work else { return };
        let result = match w.result.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(50));
                return;
            }
            Err(TryRecvError::Disconnected) => Err("stopped by an error in Cadget".into()),
        };
        let Some(w) = self.work.take() else { return };
        match (result, w.cmd) {
            (Err(e), cmd) => self.status = failed(&cmd, e),
            (Ok(_), Command::Repair(r)) => self.repaired(r.id, w.before),
            (Ok(out), _) => self.separated(out),
        }
    }

    /// Says how a repair went, and what it had to leave.
    fn repaired(&mut self, id: EntityId, before: Option<Arc<FaceMesh>>) {
        let Some(body) = self.session().doc.scene().body(id).cloned() else {
            return;
        };
        let places_left = body.cached().problem_places().to_vec();
        self.status = match places_left.len() {
            0 if before.is_some_and(|b| Arc::ptr_eq(&b, &body.mesh)) => {
                tr!("nothing to repair ✔ manifold").into()
            }
            0 => tr!("repaired ✔ manifold").into(),
            1 => tr!("repaired what is clear · 1 place left, marked red").into(),
            n => tr!(
                "repaired what is clear · {n} places left, marked red",
                n = n
            ),
        };
        self.unrepaired = (!places_left.is_empty()).then(|| Unrepaired {
            body: id,
            mesh: body.mesh,
            places: places_left,
            at: None,
        });
    }

    fn separated(&mut self, out: Outcome) {
        let (groups, bodies): (Vec<EntityId>, Vec<EntityId>) = {
            let session = self.session();
            let scene = session.doc.scene();
            (out.created.iter()).partition(|id| scene.group(**id).is_some())
        };
        self.status = tr!("separated into {n} bodies ✔", n = bodies.len());
        let context = |s: &Self, g: &EntityId| s.session().doc.scene().parent(*g);
        if groups.iter().all(|g| context(self, g) == self.open_group) {
            self.selection = groups;
        }
    }

    /// Forgets what a repair left once the Body is changed or gone.
    pub(super) fn check_unrepaired(&mut self) {
        let Some(u) = &self.unrepaired else { return };
        let same = {
            let session = self.session();
            let body = session.doc.scene().body(u.body);
            body.is_some_and(|b| Arc::ptr_eq(&b.mesh, &u.mesh))
        };
        if !same {
            self.unrepaired = None;
        }
    }

    /// Zooms to the next place a repair left.
    pub(super) fn next_place(&mut self) {
        let Some(u) = &mut self.unrepaired else {
            return;
        };
        let i = u.at.map_or(0, |i| (i + 1) % u.places.len());
        u.at = Some(i);
        let [lo, hi] = u.places[i];
        let (all_lo, all_hi) = u.mesh.bounds();
        // Some of the Body around it, to tell where it is.
        let margin = (hi - lo).length() * 0.25 + (all_hi - all_lo).length() * 0.03;
        let margin = DVec3::splat(margin);
        self.camera.frame(lo - margin, hi + margin);
        self.status = tr!("place {i} of {n}", i = i + 1, n = u.places.len());
    }

    /// Under the toolbar, or under the card of the tool there.
    pub(super) fn unrepaired_card(&mut self, ctx: &egui::Context, c: &Colors, below: f32) {
        let Some(u) = &self.unrepaired else { return };
        let n = u.places.len();
        let tool_card = match self.tools.tool {
            ToolKind::Boolean => Some("cadget boolean ops"),
            ToolKind::Scale => Some("cadget scale"),
            ToolKind::Color => Some("cadget color"),
            ToolKind::Section if self.tools.section.is_some() => Some("cadget section"),
            ToolKind::Templates if self.tools.template.is_some() => Some("cadget template in hand"),
            ToolKind::Templates => Some("cadget templates"),
            _ => None,
        };
        let card = tool_card.and_then(|id| ctx.memory(|m| m.area_rect(Id::unique(id))));
        let top = card.map_or(below, |r| r.bottom() + 8.0);
        let text = match n {
            1 => tr!("1 place could not be repaired").into(),
            n => tr!("{n} places could not be repaired", n = n),
        };
        let button = match u.at {
            None if n == 1 => tr!("Show").to_string(),
            None => tr!("Show 1 of {n}", n = n),
            Some(_) if n == 1 => tr!("Show again").to_string(),
            Some(i) => tr!("Next: {i} of {n}", i = (i + 1) % n + 1, n = n),
        };
        let (mut next, mut close) = (false, false);
        Area::new(Id::unique("cadget unrepaired"))
            .anchor(Align2::CENTER_TOP, vec2(0.0, top))
            .show(ctx, |ui| {
                c.card().corner_radius(10).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                        Icon::Warning.paint(ui.painter(), rect.shrink(1.0), c.warn, 2.0);
                        ui.label(RichText::new(text).color(c.text))
                            .on_hover_text(tr!("There is more than one way to mend it. \
                             The place is marked red, also through the body"));
                        next = ui.button(button).on_hover_text(tr!("Zoom to it")).clicked();
                        close = ui.button(tr!("Close")).clicked();
                    });
                });
            });
        if next {
            self.next_place();
        }
        if close {
            self.unrepaired = None;
        }
    }

    /// The places a repair left, over everything else in the view: the
    /// problem edges, lines where the surface passes through itself, and a ring where they are too small to see.
    pub(super) fn paint_unrepaired(&self, ui: &egui::Ui, rect: Rect) {
        let Some(u) = &self.unrepaired else { return };
        let body = {
            let session = self.session();
            let scene = session.doc.scene();
            scene
                .body(u.body)
                .filter(|b| scene.is_visible(b.id))
                .cloned()
        };
        let Some(body) = body else { return };
        let painter = ui.painter_at(rect);
        let to_screen = self.projector(rect);
        let pos = |p: DVec3| to_screen(p).map(|s| Pos2::new(s.x as f32, s.y as f32));
        let cached = body.cached();
        let (_, edges) = cached.feature_edges();
        let line = Stroke::new(2.5, PROBLEM);
        painter.extend(edges.iter().take(MAX_EDGES).filter_map(|e| {
            let [a, b] = e.map(|i| pos(body.mesh.vertices[i as usize]));
            Some(egui::Shape::line_segment([a?, b?], line))
        }));
        let crossings = cached.crossing_lines().iter().take(MAX_EDGES);
        painter.extend(
            crossings
                .filter_map(|&[a, b]| Some(egui::Shape::line_segment([pos(a)?, pos(b)?], line))),
        );
        for (i, [lo, hi]) in u.places.iter().enumerate().take(MAX_RINGS) {
            let middle = (*lo + *hi) / 2.0;
            let size = (*hi - *lo).length() / self.mm_per_px(rect, middle);
            if let Some(p) = pos(middle).filter(|_| size < 20.0) {
                let width = if u.at == Some(i) { 3.0 } else { 1.5 };
                painter.circle_stroke(p, 14.0, Stroke::new(width, PROBLEM));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::Harness;
    use super::*;
    use cadget_core::command::{ImportKind, ImportMesh};
    use std::io::Write;

    /// The triangles of a cube `size` wide with a corner at `at`, without
    /// those of its top if it is `open`.
    fn cube(at: DVec3, size: f64, open: bool) -> Vec<[DVec3; 3]> {
        let corner =
            |i: usize| at + DVec3::new((i & 1) as f64, (i >> 1 & 1) as f64, (i >> 2) as f64) * size;
        let sides = [
            [0, 2, 3, 1],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 4, 6, 2],
            [1, 3, 7, 5],
            [4, 5, 7, 6],
        ];
        (sides.iter().take(if open { 5 } else { 6 }))
            .flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]])
            .map(|t| t.map(corner))
            .collect()
    }

    /// Two sheets and a cube: a repair has to leave the sheets.
    fn with_sheets() -> Vec<[DVec3; 3]> {
        let sheet = |x: f64| [0.0, 5.0, 10.0].map(|k| DVec3::new(x + k, k * k / 10.0, 0.0));
        let mut all = cube(DVec3::ZERO, 10.0, false);
        all.extend([sheet(20.0), sheet(40.0)]);
        all
    }

    fn add(h: &mut Harness, triangles: &[[DVec3; 3]]) -> EntityId {
        let n = triangles.len() as u32;
        let cmd = Command::ImportMesh(ImportMesh {
            name: Some("thing".into()),
            vertices: triangles.iter().flatten().map(|p| p.to_array()).collect(),
            triangles: (0..n).map(|i| [3 * i, 3 * i + 1, 3 * i + 2]).collect(),
            keep_position: true,
            kind: ImportKind::Auto,
            separate: false,
            ..Default::default()
        });
        h.app.session().doc.execute(&cmd).unwrap().created[0]
    }

    /// An STL file in `dir`.
    fn stl(dir: &std::path::Path, name: &str, triangles: &[[DVec3; 3]]) -> PathBuf {
        let path = dir.join(name);
        let mut f = std::fs::File::create(&path).unwrap();
        f.write_all(&[0; 80]).unwrap();
        f.write_all(&(triangles.len() as u32).to_le_bytes())
            .unwrap();
        for t in triangles {
            let numbers = std::iter::once(&DVec3::ZERO).chain(t);
            for x in numbers.flat_map(|p| p.to_array()) {
                f.write_all(&(x as f32).to_le_bytes()).unwrap();
            }
            f.write_all(&[0, 0]).unwrap();
        }
        path
    }

    /// Frames until nothing runs in the background any more.
    fn wait(h: &mut Harness) {
        for _ in 0..1000 {
            h.run(Vec::new());
            if h.app.work.is_none() && h.app.import.is_none() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("still busy: {}", h.app.status);
    }

    #[test]
    fn a_repair_that_mends_everything_only_says_so() {
        let mut h = Harness::new();
        let id = add(&mut h, &cube(DVec3::ZERO, 10.0, true));
        h.app.outliner_action(outliner::Action::Repair(id));
        wait(&mut h);
        assert_eq!(h.app.status, "repaired ✔ manifold");
        assert!(h.app.unrepaired.is_none());
        assert!((h.scene().body(id).unwrap().mesh.volume() - 1000.0).abs() < 1e-6);
        h.app.repair(id);
        wait(&mut h);
        assert_eq!(h.app.status, "nothing to repair ✔ manifold");
    }

    #[test]
    fn what_is_left_is_shown_place_by_place_until_the_body_changes() {
        let mut h = Harness::new();
        let id = add(&mut h, &with_sheets());
        h.app.repair(id);
        wait(&mut h);
        assert_eq!(
            h.app.status,
            "repaired what is clear · 2 places left, marked red"
        );
        assert_eq!(h.app.unrepaired.as_ref().unwrap().places.len(), 2);
        let mut seen = Vec::new();
        for _ in 0..3 {
            h.app.next_place();
            h.run(Vec::new());
            seen.push(h.app.camera.target.x);
        }
        assert!((seen[0] - 25.0).abs() < 1e-6 && (seen[1] - 45.0).abs() < 1e-6);
        assert_eq!(seen[0], seen[2], "the first one again");

        // Another Body does not matter, this one does.
        h.draw(80.0);
        h.run(Vec::new());
        assert!(h.app.unrepaired.is_some());
        let mut deleted = h.app.session().doc.clone();
        deleted.execute(&Command::Delete(Delete { id })).unwrap();
        h.app.session().doc = deleted;
        h.run(Vec::new());
        assert!(h.app.unrepaired.is_none());
    }

    #[test]
    fn overlapping_parts_warn_everywhere_until_they_are_united() {
        let mut h = Harness::new();
        let at = |x: f64| cube(DVec3::new(x, x / 5.0, x / 5.0), 10.0, false);
        let id = add(&mut h, &[at(0.0), at(5.0)].concat());
        let issue = |h: &Harness| outliner::tree(&h.scene())[0].issue.clone();
        let why = "1 place where the surface passes through itself";
        assert_eq!(issue(&h).as_deref(), Some(why));
        h.app.export();
        let warning = h.app.export_warning.take().unwrap();
        assert_eq!(warning[0].issue, why);
        h.app.repair(id);
        wait(&mut h);
        assert_eq!(h.app.status, "repaired ✔ manifold");
        assert_eq!(issue(&h), None);
        let volume = h.scene().body(id).unwrap().mesh.volume();
        assert!((volume - (2000.0 - 5.0 * 9.0 * 9.0)).abs() < 1e-6);

        // By a hair only: nothing changes, and the card leads there.
        let id = add(&mut h, &[at(50.0), at(59.999)].concat());
        h.app.repair(id);
        wait(&mut h);
        assert_eq!(
            h.app.status,
            "repaired what is clear · 1 place left, marked red"
        );
        h.app.next_place();
        h.run(Vec::new());
        assert_eq!(h.app.status, "place 1 of 1");
        assert!((h.app.camera.target.x - 60.0).abs() < 0.01);
    }

    #[test]
    fn a_warning_and_a_repair_in_german() {
        lang::set(lang::Language::German);
        let mut h = Harness::new();
        let at = |x: f64| cube(DVec3::new(x, x / 5.0, x / 5.0), 10.0, false);
        let id = add(&mut h, &[at(0.0), at(5.0)].concat());
        h.app.export();
        for _ in 0..3 {
            h.run(Vec::new());
        }
        assert!(h.shows("Diese Körper sind nicht sauber geschlossen"));
        assert!(h.shows("⚠ thing: 1 Stelle, an der die Oberfläche durch sich selbst geht"));
        h.press("Abbrechen");
        h.app.repair(id);
        assert_eq!(h.app.status, "wird repariert…");
        h.app.repair(id);
        assert_eq!(h.app.status, "wird noch repariert…");
        wait(&mut h);
        assert_eq!(h.app.status, "repariert ✔ manifold");

        let id = add(&mut h, &with_sheets());
        h.app.repair(id);
        wait(&mut h);
        let left = "repariert, was eindeutig ist · 2 Stellen bleiben, rot markiert";
        assert_eq!(h.app.status, left);
        h.run(Vec::new());
        assert!(h.shows("2 Stellen ließen sich nicht reparieren"));
        h.press("1 von 2 anzeigen");
        assert_eq!(h.app.status, "Stelle 1 von 2");
        assert!(h.shows("Nächste: 2 von 2"));
        h.app.separate(vec![h.scene().bodies[0].id]);
        wait(&mut h);
        assert_eq!(
            h.app.status,
            "Trennen: kein Körper hier enthält mehrere geschlossene Teile \
             (repariere Teile mit Löchern zuerst)"
        );
    }

    #[test]
    fn the_selection_is_separated_as_one_step() {
        let mut h = Harness::new();
        h.app.separate_selection();
        assert!(h.app.status.starts_with("select a body"));
        let two = [
            cube(DVec3::ZERO, 10.0, false),
            cube(DVec3::X * 10.0, 10.0, false),
        ];
        let id = add(&mut h, &two.concat());
        h.app.selection = vec![id];
        h.app.separate_selection();
        wait(&mut h);
        assert_eq!(h.app.status, "separated into 2 bodies ✔");
        let scene = h.scene();
        assert_eq!(h.app.selection, [scene.groups[0].id]);
        assert_eq!(scene.groups[0].name, "thing");
        assert_eq!(scene.bodies.len(), 2);

        h.app.separate_selection();
        wait(&mut h);
        assert!(h.app.status.starts_with("separate: "), "{}", h.app.status);
        assert!(h.app.session().doc.undo());
        assert_eq!(h.scene().bodies.len(), 1);
    }

    #[test]
    fn importing_several_parts_asks_once_for_all_files() {
        let dir = tempfile::tempdir().unwrap();
        let one = cube(DVec3::ZERO, 10.0, false);
        let two = [one.clone(), cube(DVec3::X * 10.0, 10.0, false)].concat();
        let paths = [("a.stl", &one), ("b.stl", &two), ("c.stl", &two)];
        let paths: Vec<PathBuf> = (paths.iter())
            .map(|(name, t)| stl(dir.path(), name, t))
            .collect();

        // One part: no question.
        let mut h = Harness::new();
        h.app.import_paths(paths[..1].to_vec());
        wait(&mut h);
        assert!(h.app.parts_question.is_none());
        assert_eq!(h.scene().bodies.len(), 1);

        // Escape gives the import up.
        h.app.import_paths(paths.clone());
        wait(&mut h);
        let question = h.app.parts_question.as_ref().unwrap().question();
        assert_eq!(question, "2 of 3 files hold several parts: b (2), c (2).");
        h.key(Key::Escape);
        assert!(h.app.parts_question.is_none() && h.app.import.is_none());
        assert_eq!(h.scene().bodies.len(), 1);

        // Into an open Group, side by side, as one step.
        let inside = vec![h.scene().bodies[0].id];
        let group = Command::Group(MakeGroup {
            ids: inside,
            name: None,
        });
        let open = h.app.session().doc.execute(&group).unwrap().created[0];
        h.app.open_group = Some(open);
        h.app.import_paths(paths.clone());
        wait(&mut h);
        h.key(Key::Enter);
        wait(&mut h);
        assert_eq!(h.app.status, "imported 5 bodies ✔");
        let scene = h.scene();
        assert_eq!(scene.bodies.len(), 1 + 5);
        assert_eq!(h.app.selection.len(), 3, "a Body and two Groups");
        for id in &h.app.selection {
            assert_eq!(scene.parent(*id), Some(open));
        }
        let spans = h.app.selection.iter().map(|id| {
            let (lo, hi) = cadget_core::measure::bounds(&scene, &[*id]).unwrap();
            (lo.x, hi.x)
        });
        let spans: Vec<(f64, f64)> = spans.collect();
        assert_eq!(spans, [(-5.0, 5.0), (15.0, 35.0), (45.0, 65.0)]);
        assert!(h.app.session().doc.undo());
        assert_eq!(h.scene().bodies.len(), 1);

        // Kept as one Body each.
        h.app.import_paths(paths[1..].to_vec());
        wait(&mut h);
        let files = h.app.parts_question.take().unwrap();
        h.app.finish_import(files, false);
        wait(&mut h);
        assert_eq!(h.scene().bodies.len(), 1 + 2);
        assert!(h.app.status.contains("2 not manifold"), "{}", h.app.status);
    }

    #[test]
    fn an_import_does_not_reach_a_project_opened_meanwhile() {
        let dir = tempfile::tempdir().unwrap();
        let one = cube(DVec3::ZERO, 10.0, false);
        let two = [one.clone(), cube(DVec3::X * 10.0, 10.0, false)].concat();
        let one = stl(dir.path(), "one.stl", &one);
        let two = stl(dir.path(), "two.stl", &two);
        let mut h = Harness::new();
        let ctx = h.ctx.clone();
        // While the files are being read, and when they were just read but the
        // window does not know yet.
        for (path, pause) in [(&one, 0), (&two, 0), (&one, 300), (&two, 300)] {
            h.app.import_paths(vec![path.clone()]);
            std::thread::sleep(std::time::Duration::from_millis(pause));
            // Without the question about changes: the import may be one.
            h.app.start_new();
            wait(&mut h);
            assert!(h.app.parts_question.is_none());
            assert!(h.app.selection.is_empty());
            assert_eq!(h.scene(), Scene::default());
        }
        // After they were read.
        h.app.import_paths(vec![two]);
        wait(&mut h);
        let files = h.app.parts_question.take().unwrap();
        h.app.new_project(&ctx);
        h.app.finish_import(files, true);
        wait(&mut h);
        assert_eq!(h.scene(), Scene::default());
        assert!(h.app.status.contains("another project"), "{}", h.app.status);
    }

    #[test]
    fn a_sphere_goes_into_the_open_group() {
        let mut h = Harness::new();
        let id = h.boxed(DVec3::ZERO, DVec3::splat(5.0));
        h.app.selection = vec![id];
        h.app.group_selection();
        let group = h.app.selection[0];
        h.app.open_group = Some(group);
        let sphere = cadget_core::command::DrawSphere {
            center: [30.0, 0.0, 5.0],
            radius: 5.0,
            segments: None,
        };
        h.app.execute(Command::DrawSphere(sphere)).unwrap();
        assert_eq!(h.scene().bodies_in(&[group]).len(), 2);
        assert!(h.app.session().doc.undo());
        assert_eq!(h.scene().bodies.len(), 1, "one step");
    }

    #[test]
    fn the_question_about_parts_keeps_the_keys_to_itself() {
        let dir = tempfile::tempdir().unwrap();
        let two = [
            cube(DVec3::ZERO, 10.0, false),
            cube(DVec3::X * 10.0, 10.0, false),
        ];
        let path = stl(dir.path(), "pair.stl", &two.concat());
        let mut h = Harness::new();
        h.app.import_paths(vec![path]);
        // It waits until the window for the hotkeys is closed.
        h.app.open_hotkeys();
        wait(&mut h);
        h.key(Key::Enter);
        assert!(h.app.parts_question.is_some() && h.app.import.is_none());
        h.app.hotkeys_window = None;
        h.run(Vec::new());
        let before = h.app.tools.tool;
        assert_ne!(before, ToolKind::Line);
        h.key(Key::L);
        assert_eq!(h.app.tools.tool, before);
        h.key(Key::Enter);
        wait(&mut h);
        assert_eq!(h.scene().bodies.len(), 2);
        h.key(Key::L);
        assert_eq!(h.app.tools.tool, ToolKind::Line);
    }

    #[test]
    fn separate_can_have_a_key() {
        let mut h = Harness::new();
        let two = [
            cube(DVec3::ZERO, 10.0, false),
            cube(DVec3::X * 10.0, 10.0, false),
        ];
        h.app.selection = vec![add(&mut h, &two.concat())];
        let key = crate::hotkeys::Hotkey::parse("J").unwrap();
        h.app.hotkeys.set(Action::Separate, vec![key]);
        h.key(Key::J);
        wait(&mut h);
        assert_eq!(h.app.status, "separated into 2 bodies ✔");
    }
}
