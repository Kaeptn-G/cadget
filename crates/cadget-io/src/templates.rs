//! The folder with the user's own templates: a `.cadget` file for each, whose
//! name is that of the template.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use cadget_core::{EntityId, Scene, template_of};

use crate::{IoError, load_project, save_project, write_file};

const EXTENSION: &str = "cadget";

/// Longest name, in bytes: file systems allow 255, and [`write_file`] adds some.
const LONGEST: usize = 120;

#[derive(Clone, Debug)]
pub struct TemplateFolder(PathBuf);

/// A template in the folder. Its file may be broken; [`Self::load`] tells.
#[derive(Clone, Debug, PartialEq)]
pub struct TemplateFile {
    pub name: String,
    pub path: PathBuf,
}

impl TemplateFile {
    /// What is in it, ready to be placed. Any project will do.
    pub fn load(&self) -> Result<Scene, IoError> {
        let scene = load_project(io::BufReader::new(fs::File::open(&self.path)?))?;
        let all: Vec<EntityId> = (scene.groups.iter().map(|g| g.id))
            .chain(scene.bodies.iter().map(|b| b.id))
            .chain(scene.sketch.iter().map(|s| s.id))
            .chain(scene.edges.iter().map(|e| e.id))
            .chain(scene.guides.iter().map(|g| g.id))
            .collect();
        template_of(&scene, &all).ok_or_else(|| IoError::Format("it is empty".into()))
    }
}

impl TemplateFolder {
    /// The folder need not exist yet.
    pub fn new(path: PathBuf) -> Self {
        TemplateFolder(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// The templates by name. Other files are left out.
    pub fn files(&self) -> io::Result<Vec<TemplateFile>> {
        let entries = match fs::read_dir(&self.0) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            entries => entries?,
        };
        let mut found: Vec<TemplateFile> = entries
            .filter_map(|e| {
                let path = e.ok()?.path();
                let name = path.file_stem()?.to_string_lossy().into_owned();
                let extension = path.extension()?;
                // What starts with a dot is hidden, or still being written.
                (extension.eq_ignore_ascii_case(EXTENSION)
                    && !name.starts_with('.')
                    && path.is_file())
                .then_some(TemplateFile { name, path })
            })
            .collect();
        found.sort_by_cached_key(|f| (f.name.to_lowercase(), f.name.clone()));
        Ok(found)
    }

    /// The template called `name`, whether or not its capitals are right.
    pub fn find(&self, name: &str) -> io::Result<Option<TemplateFile>> {
        let mut files = self.files()?;
        let exact = files.iter().position(|f| f.name == name);
        let found = exact.or_else(|| files.iter().position(|f| same(&f.name, name)));
        Ok(found.map(|i| files.swap_remove(i)))
    }

    /// Saves `content` as a new template and returns its name: `name` as far
    /// as a file can have it, with a number if there is one already.
    pub fn save(&self, name: &str, content: &Scene) -> Result<String, IoError> {
        let name = file_name(name).ok_or_else(no_name)?;
        fs::create_dir_all(&self.0)?;
        let taken = self.taken()?;
        let free = (1..)
            .map(|n| match n {
                1 => name.clone(),
                n => format!("{name} {n}"),
            })
            .find(|n| !taken.iter().any(|t| same(t, n)))
            .expect("unbounded");
        write_file(&self.file(&free), |w| save_project(content, w))?;
        Ok(free)
    }

    /// Gives `template` another name and returns it as [`Self::save`] does.
    /// Fails if another template has that name.
    pub fn rename(&self, template: &TemplateFile, name: &str) -> Result<String, IoError> {
        let name = file_name(name).ok_or_else(no_name)?;
        if name == template.name {
            return Ok(name);
        }
        let taken = self.taken()?;
        if !same(&name, &template.name) && taken.iter().any(|t| same(t, &name)) {
            let e = format!("there is already a template called {name}");
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, e).into());
        }
        fs::rename(&template.path, self.file(&name))?;
        Ok(name)
    }

    pub fn delete(&self, template: &TemplateFile) -> io::Result<()> {
        fs::remove_file(&template.path)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(format!("{name}.{EXTENSION}"))
    }

    /// The names something in the folder has, be it a template or not.
    fn taken(&self) -> io::Result<Vec<String>> {
        let names = fs::read_dir(&self.0)?.filter_map(|e| {
            let name = e.ok()?.file_name().to_string_lossy().into_owned();
            let (stem, extension) = name.rsplit_once('.')?;
            (extension.eq_ignore_ascii_case(EXTENSION)).then(|| stem.to_string())
        });
        Ok(names.collect())
    }
}

fn no_name() -> IoError {
    io::Error::new(io::ErrorKind::InvalidInput, "the name is empty").into()
}

/// Whether file systems that ignore capitals take the names for one.
fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// `name` as every system takes it for a file, Windows too; `None` if nothing
/// is left of it.
fn file_name(name: &str) -> Option<String> {
    let mut name: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '-',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let mut end = name.len().min(LONGEST);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    name.truncate(end);
    // A dot in front hides a file, and Windows drops dots and spaces at the end.
    let name = name
        .trim_start_matches(|c: char| c == '.' || c.is_whitespace())
        .trim_end_matches(|c: char| c == '.' || c.is_whitespace());
    // Windows keeps these for devices, whatever comes after a dot.
    let device = name.split('.').next().unwrap_or_default().trim_end();
    let device = device.to_ascii_uppercase();
    let numbered = ["COM", "LPT"].iter().any(|d| {
        let number = device.strip_prefix(d).unwrap_or_default();
        number.chars().count() == 1 && "0123456789¹²³".contains(number)
    });
    match name {
        "" => None,
        _ if numbered || ["CON", "PRN", "AUX", "NUL"].contains(&device.as_str()) => {
            Some(format!("_{name}"))
        }
        _ => Some(name.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadget_core::command::{DrawCircle, DrawRectangle, PushPull};
    use cadget_core::{Command, Document};

    fn content() -> Scene {
        let mut doc = Document::new();
        let square = Command::DrawRectangle(DrawRectangle {
            corner: [5.0, 5.0, 5.0],
            width: 10.0,
            depth: 10.0,
            ..Default::default()
        });
        let face = doc.execute(&square).unwrap().created[0];
        let pull = Command::PushPull(PushPull {
            face,
            distance: 2.0,
        });
        let ids = doc.execute(&pull).unwrap().created;
        template_of(doc.scene(), &ids).unwrap()
    }

    fn folder() -> (tempfile::TempDir, TemplateFolder) {
        let dir = tempfile::tempdir().unwrap();
        let folder = TemplateFolder::new(dir.path().join("templates"));
        (dir, folder)
    }

    fn names(folder: &TemplateFolder) -> Vec<String> {
        let files = folder.files().unwrap().into_iter();
        files.map(|f| f.name).collect()
    }

    #[test]
    fn names_become_file_names() {
        for (name, file) in [
            ("Clip", Some("Clip")),
            ("  Clip für M3 ", Some("Clip für M3")),
            ("../x", Some("-x")),
            ("..\\..\\x", Some("-..-x")),
            ("/etc/passwd", Some("-etc-passwd")),
            ("a<b>c:d\"e|f?g*", Some("a-b-c-d-e-f-g-")),
            ("two\nlines", Some("two lines")),
            ("v1.2", Some("v1.2")),
            ("dots...", Some("dots")),
            (".hidden", Some("hidden")),
            ("con", Some("_con")),
            ("NUL.txt", Some("_NUL.txt")),
            ("Com1", Some("_Com1")),
            ("com10", Some("com10")),
            ("console", Some("console")),
            ("", None),
            (" . ", None),
            ("..", None),
        ] {
            assert_eq!(file_name(name).as_deref(), file, "{name:?}");
        }
        let long = file_name(&"ü".repeat(1000)).unwrap();
        assert_eq!(long, "ü".repeat(60));
    }

    #[test]
    fn a_template_comes_back_as_it_was_saved() {
        let (_dir, folder) = folder();
        assert!(names(&folder).is_empty());
        assert_eq!(folder.save("../Clip", &content()).unwrap(), "-Clip");
        let clip = folder.find("-CLIP").unwrap().unwrap();
        assert_eq!(clip.path, folder.path().join("-Clip.cadget"));
        assert_eq!(clip.load().unwrap(), content());
        assert_eq!(folder.find("../templates/-Clip").unwrap(), None);
        // No name is too long for its file, also while it is written.
        let long = folder.save(&"ü".repeat(1000), &content()).unwrap();
        assert!(folder.find(&long).unwrap().is_some());
    }

    #[test]
    fn saving_and_renaming_never_replace_another_template() {
        let (_dir, folder) = folder();
        for name in ["Clip", "clip", "CLIP"] {
            folder.save(name, &content()).unwrap();
        }
        assert_eq!(names(&folder), ["Clip", "clip 2", "CLIP 3"]);
        let clip = folder.find("Clip").unwrap().unwrap();
        let taken = folder.rename(&clip, "CLIP 2").unwrap_err();
        assert!(taken.to_string().contains("already a template"));
        assert_eq!(folder.rename(&clip, "CLIP").unwrap(), "CLIP");
        let clip = folder.find("CLIP").unwrap().unwrap();
        assert_eq!(folder.rename(&clip, "a/b").unwrap(), "a-b");
        assert!(folder.rename(&clip, "gone").is_err());
        assert!(folder.save(" ", &content()).is_err());
        folder.delete(&folder.files().unwrap()[0]).unwrap();
        assert_eq!(names(&folder), ["clip 2", "CLIP 3"]);
    }

    #[test]
    fn other_and_broken_files_do_no_harm() {
        let (_dir, folder) = folder();
        folder.save("good", &content()).unwrap();
        let write = |name: &str, bytes: &[u8]| fs::write(folder.path().join(name), bytes).unwrap();
        write("broken.CADGET", b"no zip");
        write("notes.txt", b"");
        write(".half.cadget", b"");
        write(".good.cadget.1-0.tmp", b"");
        fs::create_dir(folder.path().join("sub.cadget")).unwrap();
        let mut empty = Vec::new();
        save_project(&Scene::default(), io::Cursor::new(&mut empty)).unwrap();
        write("empty.cadget", &empty);
        assert_eq!(names(&folder), ["broken", "empty", "good"]);
        let files = folder.files().unwrap();
        assert!(files[0].load().is_err() && files[2].load().is_ok());
        assert!(files[1].load().unwrap_err().to_string().contains("empty"));
        assert_eq!(folder.save("SUB", &content()).unwrap(), "SUB 2");
    }

    /// A whole project copied into the folder is a template as well.
    #[test]
    fn a_project_is_moved_to_the_middle() {
        let (dir, folder) = folder();
        let mut doc = Document::new();
        let circle = DrawCircle {
            center: [50.0, 60.0, 70.0],
            radius: 5.0,
            ..Default::default()
        };
        doc.execute(&Command::DrawCircle(circle)).unwrap();
        let path = dir.path().join("part.cadget");
        write_file(&path, |w| save_project(doc.scene(), w)).unwrap();
        fs::create_dir_all(folder.path()).unwrap();
        fs::copy(&path, folder.path().join("part.cadget")).unwrap();
        let scene = folder.files().unwrap()[0].load().unwrap();
        assert!(scene.sketch[0].outline.iter().all(|p| p.length() < 5.1));
    }
}
