//! Writing files so that a failure leaves the old one alone.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};

/// Writes the file `path` with `write`. The content goes to a temporary file
/// in the same folder, which takes the place of `path` only once it is
/// complete and on the disk; on an error `path` is as it was before.
///
/// Where a file cannot be replaced (a device, or a folder in which no file
/// may be created) it is written in place.
pub fn write_file<E: From<io::Error>>(
    path: &Path,
    write: impl FnOnce(&mut BufWriter<File>) -> Result<(), E>,
) -> Result<(), E> {
    // Replace the file a link points to, not the link.
    let path = &fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let old = match fs::metadata(path) {
        Ok(m) => {
            // A write-protected file must not be replaced either.
            OpenOptions::new().write(true).open(path)?;
            Some(m)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    if old.as_ref().is_some_and(|m| !m.is_file()) {
        return fill(File::create(path)?, write).map(drop);
    }
    let (temp, file) = match create_temp(path) {
        Ok(created) => created,
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied && old.is_some() => {
            let file = fill(File::create(path)?, write)?;
            return Ok(file.sync_all()?);
        }
        Err(e) => return Err(e.into()),
    };
    let replace = || {
        let file = fill(file, write)?;
        if let Some(old) = old {
            file.set_permissions(old.permissions())?;
        }
        file.sync_all()?;
        drop(file); // Windows renames only closed files.
        Ok(fs::rename(&temp, path)?)
    };
    let result = replace();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

fn fill<E: From<io::Error>>(
    file: File,
    write: impl FnOnce(&mut BufWriter<File>) -> Result<(), E>,
) -> Result<File, E> {
    let mut w = BufWriter::new(file);
    write(&mut w)?;
    w.flush()?;
    Ok(w.into_inner().map_err(|e| e.into_error())?)
}

/// Creates a new hidden file next to `path`.
fn create_temp(path: &Path) -> io::Result<(PathBuf, File)> {
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "not a file name"))?;
    let mut n = 0;
    loop {
        let mut temp = std::ffi::OsString::from(".");
        temp.push(name);
        temp.push(format!(".{}-{n}.tmp", std::process::id()));
        let temp = path.with_file_name(temp);
        match OpenOptions::new().write(true).create_new(true).open(&temp) {
            Ok(file) => return Ok((temp, file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && n < 100 => n += 1,
            Err(e) => return Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &'static str) -> impl FnOnce(&mut BufWriter<File>) -> io::Result<()> {
        move |w| w.write_all(s.as_bytes())
    }

    fn names(dir: &Path) -> Vec<String> {
        let entries = fs::read_dir(dir).unwrap();
        entries
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect()
    }

    #[test]
    fn a_failed_write_keeps_the_old_file_and_leaves_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("part.cadget");
        write_file(&path, text("old")).unwrap();
        let failed = write_file(&path, |w| {
            w.write_all(b"half")?;
            w.flush()?;
            Err(io::Error::other("disk full"))
        });
        assert!(failed.is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "old");
        write_file(&path, text("new")).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "new");
        assert_eq!(names(dir.path()), ["part.cadget"]);
    }

    #[test]
    fn a_write_protected_file_is_not_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("part.cadget");
        write_file(&path, text("old")).unwrap();
        let writable = fs::metadata(&path).unwrap().permissions();
        let mut protected = writable.clone();
        protected.set_readonly(true);
        fs::set_permissions(&path, protected).unwrap();
        // Root may write everything.
        if OpenOptions::new().write(true).open(&path).is_err() {
            assert!(write_file(&path, text("new")).is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), "old");
        }
        fs::set_permissions(&path, writable).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn links_and_permissions_survive() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = tempfile::tempdir().unwrap();
        let (path, link) = (dir.path().join("part.cadget"), dir.path().join("link"));
        write_file(&path, text("old")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
        symlink("part.cadget", &link).unwrap();
        write_file(&link, text("new")).unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(fs::read_to_string(&path).unwrap(), "new");
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o640
        );
    }
}
