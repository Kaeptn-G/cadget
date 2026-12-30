//! Importing STL files on another thread: reading, cleaning up and warming
//! the caches of a large mesh takes a while.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex};

use cadget_agent::Session;
use cadget_core::command::Move;
use cadget_core::{BodyKind, Command, CommandError, Document, EntityId, Scene};
use eframe::egui;

use crate::app::execute_in;
use crate::lang::{message, tr};

/// Space between Bodies imported together, in mm.
const GAP: f64 = 10.0;

pub fn is_stl(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("stl"))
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
    /// The name of each, and the Command that adds it or why there is none.
    list: Vec<(String, Result<Command, String>)>,
    /// How many closed parts each holds.
    parts: Vec<usize>,
}

/// What became of the files.
#[derive(Debug, Default)]
pub struct Imported {
    /// The new Bodies, or the Group for each file separated into parts.
    pub created: Vec<EntityId>,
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
        for (_, command) in &mut files.list {
            if let Ok(Command::ImportMesh(m)) = command {
                m.separate = separate;
            }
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
    fn new(project: u64, list: Vec<(String, Result<Command, String>)>) -> Self {
        let count = |c: &Result<Command, String>| match c {
            Ok(Command::ImportMesh(m)) => m.part_count(),
            _ => 1,
        };
        let parts = list.iter().map(|(_, c)| count(c)).collect();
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

fn read(path: &Path) -> Result<Command, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    cadget_io::import_command(std::io::BufReader::new(file), &body_name(path))
        .map_err(|e| e.to_string())
}

/// Adds a Body, or a Group of several, for each of `files`. The first stands
/// at the origin, the others in a row to its right, so that they do not overlap.
fn add(
    doc: &mut Document,
    files: &[(String, Result<Command, String>)],
    open: Option<EntityId>,
) -> Imported {
    let mut done = Imported::default();
    let mut right = None;
    let all = doc.transaction(|doc| {
        for (name, command) in files {
            let added = command.clone().and_then(|c| {
                add_one(doc, &c, open, &mut right).map_err(|e: CommandError| e.to_string())
            });
            match added {
                Ok(ids) => done.created.extend(ids),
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
    command: &Command,
    open: Option<EntityId>,
    right: &mut Option<f64>,
) -> Result<Vec<EntityId>, CommandError> {
    let (ids, end) = doc.transaction(|doc| {
        let made = execute_in(doc, command, open)?.created;
        // Without what is in a Group that is new, too.
        let within = |id: &EntityId| doc.scene().ancestors(*id).iter().any(|g| made.contains(g));
        let ids: Vec<EntityId> = made.iter().copied().filter(|id| !within(id)).collect();
        let bodies = made.iter().filter_map(|id| doc.scene().body(*id));
        let xs = bodies.flat_map(|b| b.mesh.vertices.iter().map(|v| v.x));
        let (lo, hi) = xs.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), x| {
            (lo.min(x), hi.max(x))
        });
        let shift = right.map_or(0.0, |r| r + GAP - lo);
        if shift != 0.0 {
            doc.execute(&Command::Move(Move {
                ids: ids.clone(),
                offset: [shift, 0.0, 0.0],
                copy: false,
            }))?;
        }
        Ok((ids, hi + shift))
    })?;
    *right = Some(end);
    Ok(ids)
}

impl Imported {
    /// For the status line. `scene` has the new Bodies.
    pub fn describe(&self, scene: &Scene) -> String {
        let bodies = scene.bodies_in(&self.created);
        let bodies: Vec<_> = bodies.iter().filter_map(|id| scene.body(*id)).collect();
        let issue = |b: &&cadget_core::Body| b.cached().report().describe();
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadget_core::command::{ImportKind, ImportMesh, MakeGroup};

    /// A tetrahedron `size` wide.
    fn tetra(name: &str, size: f64) -> (String, Result<Command, String>) {
        let command = Command::ImportMesh(ImportMesh {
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
        });
        (name.into(), Ok(command))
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
    fn stl_files_are_known_by_their_extension() {
        assert!(is_stl(Path::new("/a/part.STL")) && is_stl(Path::new("b.stl")));
        assert!(!is_stl(Path::new("/a/stl")) && !is_stl(Path::new("part.cadget")));
    }
}
