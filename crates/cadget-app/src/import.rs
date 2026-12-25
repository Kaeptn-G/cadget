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
    result: Receiver<Imported>,
}

/// What became of the files.
#[derive(Debug, Default)]
pub struct Imported {
    pub created: Vec<EntityId>,
    /// Name of each file that could not be imported, and why.
    pub failed: Vec<(String, String)>,
}

impl ImportJob {
    /// Imports `paths` as one undo step, into the Group `open` if there is one.
    pub fn start(
        paths: Vec<PathBuf>,
        session: Arc<Mutex<Session>>,
        open: Option<EntityId>,
    ) -> Self {
        let what = match &paths[..] {
            [path] => body_name(path),
            _ => format!("{} files", paths.len()),
        };
        let (tx, result) = channel();
        std::thread::Builder::new()
            .name("cadget import".into())
            .spawn(move || {
                let files: Vec<_> = paths.iter().map(|p| (body_name(p), read(p))).collect();
                let done = cadget_agent::run_detached(&session, |s| add(&mut s.doc, &files, open));
                let _ = tx.send(done.unwrap_or_else(|e| {
                    Imported {
                        failed: files
                            .into_iter()
                            .map(|(name, _)| (name, e.clone()))
                            .collect(),
                        ..Default::default()
                    }
                }));
            })
            .expect("spawn a thread");
        ImportJob { what, result }
    }

    /// Once per frame: the result, when it is there.
    pub fn poll(&self, ctx: &egui::Context) -> Option<Imported> {
        match self.result.try_recv() {
            Ok(done) => Some(done),
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(50));
                None
            }
            Err(TryRecvError::Disconnected) => Some(Imported {
                failed: vec![(self.what.clone(), "the import stopped".into())],
                ..Default::default()
            }),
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

/// Adds a Body for each of `files`. The first stands at the origin, the
/// others in a row to its right, so that they do not overlap.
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

/// Adds one Body, `GAP` to the right of `right`, which becomes its right end.
fn add_one(
    doc: &mut Document,
    command: &Command,
    open: Option<EntityId>,
    right: &mut Option<f64>,
) -> Result<Vec<EntityId>, CommandError> {
    let (ids, end) = doc.transaction(|doc| {
        let ids = execute_in(doc, command, open)?.created;
        let bodies = ids.iter().filter_map(|id| doc.scene().body(*id));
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
        let bodies: Vec<_> = self
            .created
            .iter()
            .filter_map(|id| scene.body(*id))
            .collect();
        let issue = |b: &&cadget_core::Body| b.cached().report().describe();
        let mut text = match &bodies[..] {
            [] => String::new(),
            [b] => {
                let faces = b.mesh.faces.len();
                let what = match b.kind {
                    BodyKind::Editable => format!("Editable Body, {faces} faces"),
                    BodyKind::Mesh => format!("Mesh Body, {faces} triangles"),
                };
                match issue(b) {
                    Some(issue) => format!(
                        "imported {} ({what}) · not manifold: {issue} · right click it in the outliner to repair",
                        b.name
                    ),
                    None => format!("imported {} ({what}) ✔", b.name),
                }
            }
            _ => match bodies.iter().filter(|b| issue(b).is_some()).count() {
                0 => format!("imported {} bodies ✔", bodies.len()),
                bad => format!(
                    "imported {} bodies · {bad} not manifold: right click them in the outliner to repair",
                    bodies.len()
                ),
            },
        };
        if let Some((name, why)) = self.failed.first() {
            if !text.is_empty() {
                text += " · ";
            }
            text += &format!("import of {name} failed: {why}");
            if self.failed.len() > 1 {
                text += &format!(" · and {} more", self.failed.len() - 1);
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
