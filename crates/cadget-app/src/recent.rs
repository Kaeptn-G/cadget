//! The projects opened or saved last, the newest first. They are kept in
//! `recent.json` in the config directory, apart from the settings, and the file
//! is read again before every change, so that several running Cadgets share it.

use std::io::Write;
use std::path::{Path, PathBuf};

/// How many projects are remembered.
const MAX: usize = 10;

#[derive(Default)]
pub struct Recent {
    files: Vec<PathBuf>,
    /// `recent.json`; `None` keeps the list for this run only.
    path: Option<PathBuf>,
}

impl Recent {
    /// The list in the file `path`; empty if there is none or it is unreadable.
    pub fn load(path: Option<PathBuf>) -> Self {
        let mut recent = Recent {
            files: Vec::new(),
            path,
        };
        recent.refresh();
        recent
    }

    /// Takes over what other running Cadgets changed.
    pub fn refresh(&mut self) {
        let Some(path) = &self.path else { return };
        let text = std::fs::read_to_string(path).unwrap_or_default();
        self.files = serde_json::from_str(&text).unwrap_or_default();
        self.files.truncate(MAX);
    }

    pub fn files(&self) -> &[PathBuf] {
        &self.files
    }

    /// Puts `file` first. If it is in the list already, maybe by another path
    /// such as a link, that entry goes.
    pub fn add(&mut self, file: &Path) -> std::io::Result<()> {
        let file = std::path::absolute(file)?;
        // JSON has no place for such a name; the list does without it.
        if file.to_str().is_none() {
            return Ok(());
        }
        self.refresh();
        if self.files.first() == Some(&file) {
            return Ok(());
        }
        let real = |p: &Path| std::fs::canonicalize(p).ok();
        let same = real(&file);
        (self.files).retain(|f| *f != file && (same.is_none() || real(f) != same));
        self.files.insert(0, file);
        self.files.truncate(MAX);
        self.save()
    }

    pub fn remove(&mut self, file: &Path) -> std::io::Result<()> {
        self.refresh();
        self.files.retain(|f| f != file);
        self.save()
    }

    pub fn clear(&mut self) -> std::io::Result<()> {
        self.files.clear();
        self.save()
    }

    fn save(&self) -> std::io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = serde_json::to_string_pretty(&self.files)? + "\n";
        cadget_io::write_file(path, |w| w.write_all(text.as_bytes()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder with the projects `names`, and an empty list kept in it.
    fn with_files(names: &[&str]) -> (Recent, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        for name in names {
            std::fs::write(dir.path().join(name), "").unwrap();
        }
        let list = dir.path().join("config").join("recent.json");
        (Recent::load(Some(list)), dir)
    }

    fn names(r: &Recent) -> Vec<&str> {
        (r.files().iter())
            .map(|f| f.file_name().unwrap().to_str().unwrap())
            .collect()
    }

    #[test]
    fn the_newest_is_first_once_and_the_list_survives_a_restart() {
        let (mut r, dir) = with_files(&["a", "b"]);
        assert!(r.files().is_empty() && !dir.path().join("config").exists());
        for name in ["a", "b", "a", "a"] {
            r.add(&dir.path().join(name)).unwrap();
        }
        assert_eq!(names(&r), ["a", "b"]);
        assert_eq!(names(&Recent::load(r.path.clone())), ["a", "b"]);
        r.remove(&dir.path().join("a")).unwrap();
        assert_eq!(names(&Recent::load(r.path.clone())), ["b"]);
        r.clear().unwrap();
        assert!(Recent::load(r.path.clone()).files().is_empty());
    }

    #[test]
    fn only_so_many_are_kept() {
        let (mut r, dir) = with_files(&[]);
        for i in 0..MAX + 3 {
            r.add(&dir.path().join(i.to_string())).unwrap();
        }
        assert_eq!(r.files().len(), MAX);
        assert_eq!(names(&r)[0], (MAX + 2).to_string());
    }

    #[test]
    fn one_file_by_several_paths_is_one_entry() {
        let (mut r, dir) = with_files(&["a", "b"]);
        r.add(&dir.path().join("a")).unwrap();
        r.add(&dir.path().join("b")).unwrap();
        let detour = dir.path().join("config").join("..").join("a");
        r.add(&detour).unwrap();
        assert_eq!(names(&r), ["a", "b"]);
        #[cfg(unix)]
        {
            let link = dir.path().join("link");
            std::os::unix::fs::symlink(dir.path().join("b"), &link).unwrap();
            r.add(&link).unwrap();
            assert_eq!(names(&r), ["link", "a"]);
        }
        // Files that are gone are not taken for one another.
        r.add(&dir.path().join("gone")).unwrap();
        r.add(&dir.path().join("gone too")).unwrap();
        assert_eq!(names(&r)[..2], ["gone too", "gone"]);
        // As from the command line.
        r.add(Path::new("part.cadget")).unwrap();
        assert!(r.files()[0].is_absolute());
    }

    #[test]
    fn two_running_cadgets_share_the_list() {
        let (mut one, dir) = with_files(&["a", "b"]);
        let mut other = Recent::load(one.path.clone());
        one.add(&dir.path().join("a")).unwrap();
        other.add(&dir.path().join("b")).unwrap();
        assert_eq!(names(&other), ["b", "a"]);
        one.refresh();
        assert_eq!(names(&one), ["b", "a"]);
    }

    #[test]
    fn a_broken_file_is_an_empty_list() {
        let (mut r, dir) = with_files(&["a"]);
        std::fs::create_dir(dir.path().join("config")).unwrap();
        for text in ["[\"x\"", "{}", "[1]"] {
            std::fs::write(dir.path().join("config").join("recent.json"), text).unwrap();
            r.refresh();
            assert!(r.files().is_empty(), "{text}");
            r.add(&dir.path().join("a")).unwrap();
            assert_eq!(names(&r), ["a"]);
        }
    }
}
