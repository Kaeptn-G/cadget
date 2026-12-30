//! Importing STL and 3MF files on another thread: reading, cleaning up and warming
//! the caches of a large mesh takes a while.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex};

use cadget_agent::Session;
use cadget_core::command::{Move, SetGroup};
use cadget_core::{Body, BodyKind, Command, CommandError, Document, EntityId, Scene};
use cadget_io::{Added, Import};
use eframe::egui;

use crate::lang::{message, tr};

/// Space between Bodies imported together, in mm.
const GAP: f64 = 10.0;

/// Whether the extension is one of a file that can be imported.
pub fn can_import(path: &Path) -> bool {
    has_extension(path, "stl") || has_extension(path, "3mf")
}

fn has_extension(path: &Path, extension: &str) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(extension))
}

/// An import that is running.
pub struct ImportJob {
    /// What it imports, for messages.
    pub what: String,
    /// The [`Session::id`] of the project it is for.
    pub project: u64,
    result: Receiver<Step>,
}

/// How far an import came by itself.
pub enum Step {
    /// Some files hold several parts: ask, then go on with [`ImportJob::finish`].
    Ask(Files),
    Done(Imported),
}

/// Files that were read and not added yet.
pub struct Files {
    /// The [`Session::id`] of the project they are for.
    project: u64,
    /// The name of each, and what it holds or why it could not be read.
    list: Vec<(String, Result<Import, String>)>,
    /// How many closed parts each holds; 1 if there is nothing to ask.
    parts: Vec<usize>,
}

/// What became of the files.
#[derive(Debug, Default)]
pub struct Imported {
    /// The new Bodies and Groups, without what is in a new Group.
    pub created: Vec<EntityId>,
    /// Negative volumes that were subtracted, and those that could not be.
    subtracted: usize,
    not_subtracted: usize,
    /// Hidden Bodies that are only for the slicer.
    aside: usize,
    /// Whether finely painted triangles have only their main color.
    simplified: bool,
    /// Name of each file that could not be imported, and why.
    pub failed: Vec<(String, String)>,
}

impl ImportJob {
    /// Imports `paths` as one undo step, into the Group `open` if there is
    /// one; but asks first if a file holds several parts.
    pub fn start(
        paths: Vec<PathBuf>,
        session: Arc<Mutex<Session>>,
        open: Option<EntityId>,
    ) -> Self {
        let names: Vec<String> = paths.iter().map(|p| body_name(p)).collect();
        // Now, as another project may be open once the files are read.
        let project = cadget_agent::lock_session(&session).id();
        Self::spawn(&names, project, move || {
            let list = paths.iter().map(|p| (body_name(p), read(p))).collect();
            let files = Files::new(project, list);
            // For a project that is gone there is nothing to ask; `import` says why.
            let gone = cadget_agent::lock_session(&session).id() != project;
            match !gone && files.parts.iter().any(|n| *n > 1) {
                true => Step::Ask(files),
                false => Step::Done(files.import(&session, open)),
            }
        })
    }

    /// Goes on after [`Step::Ask`]; with `separate` every part becomes a Body.
    pub fn finish(
        mut files: Files,
        separate: bool,
        session: Arc<Mutex<Session>>,
        open: Option<EntityId>,
    ) -> Self {
        let names: Vec<String> = files.list.iter().map(|(n, _)| n.clone()).collect();
        for file in files.list.iter_mut().filter_map(|(_, f)| f.as_mut().ok()) {
            file.set_separate(separate);
        }
        let project = files.project;
        Self::spawn(&names, project, move || {
            Step::Done(files.import(&session, open))
        })
    }

    fn spawn(names: &[String], project: u64, work: impl FnOnce() -> Step + Send + 'static) -> Self {
        let what = match names {
            [name] => name.clone(),
            _ => tr!("{n} files", n = names.len()),
        };
        let (tx, result) = channel();
        std::thread::Builder::new()
            .name("cadget import".into())
            .spawn(move || tx.send(work()))
            .expect("spawn a thread");
        ImportJob {
            what,
            project,
            result,
        }
    }

    /// Once per frame: the result, when it is there.
    pub fn poll(&self, ctx: &egui::Context) -> Option<Step> {
        match self.result.try_recv() {
            Ok(step) => Some(step),
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(50));
                None
            }
            Err(TryRecvError::Disconnected) => Some(Step::Done(Imported {
                failed: vec![(self.what.clone(), "the import stopped".into())],
                ..Default::default()
            })),
        }
    }
}

impl Files {
    fn new(project: u64, list: Vec<(String, Result<Import, String>)>) -> Self {
        let count = |f: &Result<Import, String>| f.as_ref().map_or(1, Import::part_count);
        let parts = list.iter().map(|(_, f)| count(f)).collect();
        Files {
            project,
            list,
            parts,
        }
    }

    fn import(&self, session: &Mutex<Session>, open: Option<EntityId>) -> Imported {
        let done = cadget_agent::run_detached_in(session, self.project, |s| {
            add(&mut s.doc, &self.list, open)
        });
        done.unwrap_or_else(|e| Imported {
            failed: (self.list.iter())
                .map(|(name, _)| (name.clone(), e.clone()))
                .collect(),
            ..Default::default()
        })
    }

    /// Which files hold how many parts.
    pub fn question(&self) -> String {
        let several: Vec<(&str, usize)> = (self.list.iter().zip(&self.parts))
            .filter(|(_, n)| **n > 1)
            .map(|((name, _), n)| (name.as_str(), *n))
            .collect();
        match several[..] {
            [(name, n)] => tr!("{name} holds {n} parts.", name = name, n = n),
            _ => {
                let mut list: Vec<String> = (several.iter().take(5))
                    .map(|(name, n)| format!("{name} ({n})"))
                    .collect();
                if several.len() > 5 {
                    list.push(tr!("{n} more", n = several.len() - 5));
                }
                let (some, all) = (several.len(), self.list.len());
                tr!(
                    "{some} of {all} files hold several parts: {list}.",
                    some = some,
                    all = all,
                    list = list.join(", ")
                )
            }
        }
    }
}

fn body_name(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Imported body".into())
}

fn read(path: &Path) -> Result<Import, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let (file, name) = (std::io::BufReader::new(file), body_name(path));
    let read = match has_extension(path, "3mf") {
        true => cadget_io::read_3mf(file, &name),
        false => cadget_io::import_stl(file, &name).map(Import::from),
    };
    read.map_err(|e| e.to_string())
}

/// Adds the Bodies and Groups of each of `files`. The first file stands
/// at the origin, the others in a row to its right, so that they do not overlap.
fn add(
    doc: &mut Document,
    files: &[(String, Result<Import, String>)],
    open: Option<EntityId>,
) -> Imported {
    let mut done = Imported::default();
    let mut right = None;
    let all = doc.transaction(|doc| {
        for (name, file) in files {
            let added = file.as_ref().map_err(String::clone).and_then(|f| {
                let added = add_one(doc, f, open, &mut right).map_err(|e| e.to_string())?;
                done.simplified |= f.simplified;
                Ok(added)
            });
            match added {
                Ok(added) => {
                    done.created.extend(added.top);
                    done.subtracted += added.subtracted;
                    done.not_subtracted += added.not_subtracted;
                    done.aside += added.aside;
                }
                Err(e) => done.failed.push((name.clone(), e)),
            }
        }
        Ok(())
    });
    all.expect("failures are collected");
    done
}

/// Adds one file, `GAP` to the right of `right`, which becomes its right end.
fn add_one(
    doc: &mut Document,
    file: &Import,
    open: Option<EntityId>,
    right: &mut Option<f64>,
) -> Result<Added, CommandError> {
    let (added, end) = doc.transaction(|doc| {
        let added = file.add(doc, false)?;
        let ids = added.top.clone();
        let bodies = seen(doc.scene(), &ids);
        let xs = bodies.iter().flat_map(|b| &b.mesh.vertices).map(|v| v.x);
        let (lo, hi) = xs.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), x| {
            (lo.min(x), hi.max(x))
        });
        if open.is_some() {
            doc.execute(&Command::SetGroup(SetGroup {
                ids: ids.clone(),
                group: open,
            }))?;
        }
        let shift = right.map_or(0.0, |r| r + GAP - lo);
        // A Move over nearly nothing is refused, and nobody would see it.
        if shift.abs() > 1e-4 {
            doc.execute(&Command::Move(Move {
                ids,
                offset: [shift, 0.0, 0.0],
                copy: false,
            }))?;
        }
        Ok((added, hi + shift))
    })?;
    *right = Some(end);
    Ok(added)
}

/// The Bodies in `ids` that are not hidden, or all if there are no others.
fn seen<'a>(scene: &'a Scene, ids: &[EntityId]) -> Vec<&'a Body> {
    let bodies = scene.bodies_in(ids);
    let mut bodies: Vec<&Body> = bodies.iter().filter_map(|id| scene.body(*id)).collect();
    if bodies.iter().any(|b| !b.hidden) {
        bodies.retain(|b| !b.hidden);
    }
    bodies
}

impl Imported {
    /// For the status line. `scene` has the new Bodies.
    pub fn describe(&self, scene: &Scene) -> String {
        let bodies = seen(scene, &self.created);
        let issue = |b: &&Body| b.cached().report().describe();
        let mut text = match &bodies[..] {
            [] => String::new(),
            [b] => {
                let faces = b.mesh.faces.len();
                let what = match b.kind {
                    BodyKind::Editable => tr!("Editable Body, {n} faces", n = faces),
                    BodyKind::Mesh => tr!("Mesh Body, {n} triangles", n = faces),
                };
                match issue(b) {
                    Some(issue) => tr!(
                        "imported {name} ({what}) · not manifold: {issue} · right click it in the outliner to repair",
                        name = b.name,
                        what = what,
                        issue = message(issue)
                    ),
                    None => tr!("imported {name} ({what}) ✔", name = b.name, what = what),
                }
            }
            _ => match bodies.iter().filter(|b| issue(b).is_some()).count() {
                0 => tr!("imported {n} bodies ✔", n = bodies.len()),
                bad => tr!(
                    "imported {n} bodies · {bad} not manifold: right click them in the outliner to repair",
                    n = bodies.len(),
                    bad = bad
                ),
            },
        };
        for note in self.notes() {
            text += " · ";
            text += &note;
        }
        if let Some((name, why)) = self.failed.first() {
            if !text.is_empty() {
                text += " · ";
            }
            text += &tr!(
                "import of {name} failed: {error}",
                name = name,
                error = message(why)
            );
            if self.failed.len() > 1 {
                text += " · ";
                text += &tr!("and {n} more", n = self.failed.len() - 1);
            }
        }
        text
    }

    /// What is not as in the file.
    fn notes(&self) -> Vec<String> {
        let mut notes = Vec::new();
        match self.subtracted {
            0 => {}
            1 => notes.push(tr!("1 negative volume subtracted").into()),
            n => notes.push(tr!("{n} negative volumes subtracted", n = n)),
        }
        match self.not_subtracted {
            0 => {}
            1 => notes.push(tr!("1 negative volume could not be subtracted and is hidden").into()),
            n => notes.push(tr!(
                "{n} negative volumes could not be subtracted and are hidden",
                n = n
            )),
        }
        match self.aside {
            0 => {}
            1 => notes.push(tr!("1 part only for the slicer is hidden").into()),
            n => notes.push(tr!("{n} parts only for the slicer are hidden", n = n)),
        }
        if self.simplified {
            notes.push(tr!("finely painted triangles have their main color").into());
        }
        notes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadget_core::command::{ImportKind, ImportMesh, MakeGroup};

    /// A tetrahedron `size` wide.
    fn tetra(name: &str, size: f64) -> (String, Result<Import, String>) {
        let mesh = ImportMesh {
            name: Some(name.into()),
            vertices: vec![
                [0.0, 0.0, 0.0],
                [size, 0.0, 0.0],
                [0.0, size, 0.0],
                [0.0, 0.0, size],
            ],
            triangles: vec![[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]],
            keep_position: false,
            kind: ImportKind::Auto,
            separate: false,
            ..Default::default()
        };
        (name.into(), Ok(mesh.into()))
    }

    #[test]
    fn several_files_stand_side_by_side_and_are_one_undo_step() {
        let mut doc = Document::new();
        let broken = ("broken".to_string(), Err("not an STL file".to_string()));
        let done = add(
            &mut doc,
            &[tetra("a", 20.0), broken, tetra("b", 30.0)],
            None,
        );
        let spans: Vec<(f64, f64)> = (doc.scene().bodies.iter())
            .map(|b| {
                let x = || b.mesh.vertices.iter().map(|v| v.x);
                (x().fold(f64::MAX, f64::min), x().fold(f64::MIN, f64::max))
            })
            .collect();
        assert_eq!(spans, [(-10.0, 10.0), (20.0, 50.0)]);
        assert_eq!(done.created.len(), 2);
        assert_eq!(
            done.describe(doc.scene()),
            "imported 2 bodies ✔ · import of broken failed: not an STL file"
        );
        assert!(doc.undo());
        assert!(doc.scene().bodies.is_empty() && !doc.can_undo());
    }

    #[test]
    fn a_file_that_is_nearly_in_its_place_is_not_moved() {
        let mut doc = Document::new();
        let (_, file) = tetra("a", 20.0);
        // It starts at -10.
        let mut right = Some(-10.0 - GAP + 1e-12);
        add_one(&mut doc, &file.unwrap(), None, &mut right).unwrap();
        assert_eq!(right.map(f64::round), Some(10.0));
    }

    #[test]
    fn nothing_changes_if_every_file_fails() {
        let mut doc = Document::new();
        let done = add(&mut doc, &[("x".into(), Err("no".into()))], None);
        assert_eq!(done.describe(doc.scene()), "import of x failed: no");
        assert!(!doc.can_undo());
    }

    #[test]
    fn imports_go_into_the_open_group() {
        let mut doc = Document::new();
        let first = add(&mut doc, &[tetra("a", 20.0)], None).created;
        let group = Command::Group(MakeGroup {
            ids: first,
            name: None,
        });
        let group = doc.execute(&group).unwrap().created[0];
        let done = add(&mut doc, &[tetra("b", 20.0), tetra("c", 20.0)], Some(group));
        for id in done.created {
            assert_eq!(doc.scene().parent(id), Some(group));
        }
    }

    #[test]
    fn a_3mf_file_is_one_whole_beside_the_others() {
        // Two tetrahedra in a Group, one of them hidden from the export.
        let mut doc = Document::new();
        let made = add(&mut doc, &[tetra("a", 20.0), tetra("b", 20.0)], None).created;
        let group = Command::Group(MakeGroup {
            ids: made,
            name: Some("Both".into()),
        });
        doc.execute(&group).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pair.3MF");
        cadget_io::write_file(&path, |w| {
            cadget_io::write_3mf(doc.scene(), true, w).map(|_| ())
        })
        .unwrap();

        let mut doc = Document::new();
        let files = [tetra("first", 20.0), ("pair".into(), read(&path))];
        let done = add(&mut doc, &files, None);
        let scene = doc.scene();
        assert_eq!(scene.group(done.created[1]).unwrap().name, "Both");
        let left = |name: &str| {
            let b = scene.bodies.iter().find(|b| b.name == name).unwrap();
            b.mesh.vertices.iter().map(|v| v.x).fold(f64::MAX, f64::min)
        };
        assert_eq!(["first", "a", "b"].map(left), [-10.0, 20.0, 50.0]);
        assert_eq!(done.describe(scene), "imported 3 bodies ✔");
    }

    #[test]
    fn the_status_says_what_is_not_as_in_the_file() {
        let mut doc = Document::new();
        let mut done = add(&mut doc, &[tetra("a", 20.0)], None);
        done.subtracted = 2;
        done.not_subtracted = 1;
        done.aside = 3;
        done.simplified = true;
        assert_eq!(
            done.describe(doc.scene()),
            "imported a (Mesh Body, 4 triangles) ✔ · 2 negative volumes subtracted · \
             1 negative volume could not be subtracted and is hidden · \
             3 parts only for the slicer are hidden · \
             finely painted triangles have their main color"
        );
    }

    #[test]
    fn files_to_import_are_known_by_their_extension() {
        for yes in ["/a/part.STL", "b.stl", "c.3mf", "d.3MF"] {
            assert!(can_import(Path::new(yes)), "{yes}");
        }
        for no in ["/a/stl", "/a/3mf", "part.cadget"] {
            assert!(!can_import(Path::new(no)), "{no}");
        }
    }
}
