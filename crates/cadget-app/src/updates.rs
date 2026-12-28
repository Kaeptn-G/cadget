//! New versions of Cadget: asking GitHub for the latest release, downloading
//! its package and handing it to the installer of the system. Nothing in here
//! runs by itself; `app/updates.rs` decides when, and shows it.
//!
//! What touches the network or the system is behind [`World`], so the tests
//! need neither.

use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, SystemTime};

use chrono::{DateTime, TimeZone};
use semver::Version;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::lang::{message, tr};

const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");
const LATEST: &str = "https://api.github.com/repos/Kaeptn-G/cadget/releases/latest";

/// The answer of GitHub has about 30 kB, a package 10 MB.
const MAX_ANSWER: u64 = 2 << 20;
const MAX_PACKAGE: u64 = 300 << 20;
/// The names of the folders downloads go to begin with this.
const FOLDER: &str = "cadget-update-";

/// The running version.
pub fn current() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).expect("Cargo checks the version")
}

/// Seconds since 1970.
pub fn now() -> u64 {
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    since.map_or(0, |d| d.as_secs())
}

/// How this Cadget came onto the computer, which decides how to replace it.
#[derive(Clone, Debug, PartialEq)]
pub enum Installation {
    /// By the MSI, into this folder.
    #[cfg_attr(not(windows), allow(dead_code))]
    Msi(PathBuf, Scope),
    /// By the Debian package for this architecture.
    Deb(&'static str),
    /// By hand or by a script: Cadget only tells where the new version is.
    Other,
}

/// Whom the MSI has installed Cadget for. An update must be of the same kind:
/// Windows would otherwise put it beside the one that is there.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum Scope {
    /// Only for this user, which needs no administrator.
    User,
    /// For all users of the computer; before 0.1.8 always.
    Machine,
}

impl Installation {
    /// The file of a release that replaces it.
    fn package_name(&self) -> Option<String> {
        match self {
            Installation::Msi(..) => Some("cadget-app-x86_64-pc-windows-msvc.msi".into()),
            Installation::Deb(arch) => Some(format!("cadget-{arch}.deb")),
            Installation::Other => None,
        }
    }
}

/// The network and the system.
pub trait World: Send + Sync {
    /// What GitHub says about the latest release, as JSON.
    fn latest(&self) -> Result<Vec<u8>, String>;
    fn download(&self, url: &str) -> Result<Box<dyn Read>, String>;
    fn installation(&self) -> Installation;
    /// Where the folder for the download goes.
    fn downloads(&self, installation: &Installation) -> PathBuf;
    /// Opens the installer `file` to replace `installation`.
    fn open_installer(&self, file: &Path, installation: &Installation) -> Result<(), String>;
}

/// What went wrong. The texts in it come from the system or a library.
#[derive(Clone, Debug, PartialEq)]
pub enum Problem {
    Look(String),
    /// GitHub said something else than expected.
    Answer,
    /// The release has no package for this installation.
    NoPackage,
    /// Nothing to check the package against.
    NoChecksum,
    Download(String),
    /// The file is not what the release lists.
    Damaged,
    Open(String),
    Cancelled,
}

impl Problem {
    pub fn text(&self) -> String {
        match self {
            Problem::Look(e) => tr!("Cadget could not look for a new version: {error}", error = message(e)),
            Problem::Answer => tr!("Cadget does not understand the answer from GitHub.").into(),
            Problem::NoPackage => {
                tr!("It has no installer for this computer. See its page for other files.").into()
            }
            Problem::NoChecksum => tr!(
                "GitHub lists no valid checksum for the installer, so Cadget does not download it. See its page."
            )
            .into(),
            Problem::Download(e) => tr!("The download failed: {error}", error = message(e)),
            Problem::Damaged => tr!(
                "The downloaded file is incomplete or not the one GitHub lists. It was deleted and not opened."
            )
            .into(),
            Problem::Open(e) => tr!("The installer did not open: {error}", error = message(e)),
            Problem::Cancelled => tr!("The download was cancelled.").into(),
        }
    }
}

/// A file to download and what it has to be.
#[derive(Clone, Debug, PartialEq)]
pub struct Package {
    pub name: String,
    url: String,
    pub size: u64,
    sha256: [u8; 32],
}

/// A version newer than this one.
#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: Version,
    /// Its page on GitHub.
    pub page: String,
    pub installation: Installation,
    /// What to install; `None` if all Cadget can do is show the page.
    pub package: Option<Result<Package, Problem>>,
}

/// Asks for the latest release; `None` if it is not newer than `current`.
pub fn look(world: &dyn World, current: &Version) -> Result<Option<Release>, Problem> {
    let answer = world.latest().map_err(Problem::Look)?;
    // Only then: finding out how Cadget was installed starts a program.
    match newer(&answer, current)? {
        Some((version, answer)) => {
            let installation = world.installation();
            Ok(Some(release(version, &answer, installation)?))
        }
        None => Ok(None),
    }
}

fn newer(answer: &[u8], current: &Version) -> Result<Option<(Version, Value)>, Problem> {
    let answer: Value = serde_json::from_slice(answer).map_err(|_| Problem::Answer)?;
    let version = parse_tag(tag(&answer)?).ok_or(Problem::Answer)?;
    let unfinished = answer["draft"] == true || answer["prerelease"] == true;
    let newer = version.cmp_precedence(current).is_gt();
    Ok((newer && !unfinished && version.pre.is_empty()).then_some((version, answer)))
}

fn tag(answer: &Value) -> Result<&str, Problem> {
    answer["tag_name"].as_str().ok_or(Problem::Answer)
}

/// `v1.2.3` or `1.2.3`.
fn parse_tag(tag: &str) -> Option<Version> {
    Version::parse(tag.strip_prefix('v').unwrap_or(tag)).ok()
}

fn release(
    version: Version,
    answer: &Value,
    installation: Installation,
) -> Result<Release, Problem> {
    let tag = tag(answer)?;
    let package = installation
        .package_name()
        .map(|name| package(answer, tag, name));
    Ok(Release {
        version,
        page: format!("{REPOSITORY}/releases/tag/{tag}"),
        installation,
        package,
    })
}

fn package(answer: &Value, tag: &str, name: String) -> Result<Package, Problem> {
    let assets = answer["assets"].as_array().ok_or(Problem::Answer)?;
    let asset = assets
        .iter()
        .find(|a| a["name"] == *name)
        .ok_or(Problem::NoPackage)?;
    let url = format!("{REPOSITORY}/releases/download/{tag}/{name}");
    let size = asset["size"].as_u64().unwrap_or(0);
    if asset["browser_download_url"] != *url || size == 0 || size > MAX_PACKAGE {
        return Err(Problem::Answer);
    }
    let sha256 = asset["digest"].as_str().and_then(parse_digest);
    Ok(Package {
        name,
        url,
        size,
        sha256: sha256.ok_or(Problem::NoChecksum)?,
    })
}

/// `sha256:` and 64 hexadecimal digits.
fn parse_digest(digest: &str) -> Option<[u8; 32]> {
    let hex = digest.strip_prefix("sha256:")?;
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

/// A new folder that only the user can look into; dropping it deletes it.
pub fn new_folder(parent: &Path) -> std::io::Result<tempfile::TempDir> {
    let mut builder = tempfile::Builder::new();
    builder.prefix(FOLDER);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o700));
    }
    builder.tempdir_in(parent)
}

/// How far a download is, and whether to give it up.
#[derive(Default)]
pub struct Progress {
    pub bytes: AtomicU64,
    pub cancel: AtomicBool,
}

/// Downloads `package` into `folder` and checks it. Whatever goes wrong, no
/// file is left there.
pub fn download(
    world: &dyn World,
    package: &Package,
    folder: &Path,
    progress: &Progress,
) -> Result<PathBuf, Problem> {
    let path = folder.join(&package.name);
    let result = fetch(world, package, &path, progress).and_then(|()| verify(&path, package));
    if let Err(problem) = result {
        let _ = std::fs::remove_file(&path);
        return Err(problem);
    }
    Ok(path)
}

fn fetch(
    world: &dyn World,
    package: &Package,
    path: &Path,
    progress: &Progress,
) -> Result<(), Problem> {
    let failed = |e: std::io::Error| Problem::Download(e.to_string());
    let mut source = world.download(&package.url).map_err(Problem::Download)?;
    let mut file = std::fs::File::create_new(path).map_err(failed)?;
    let mut buffer = vec![0; 64 << 10];
    let mut bytes = 0;
    loop {
        if progress.cancel.load(Relaxed) {
            return Err(Problem::Cancelled);
        }
        let n = match source.read(&mut buffer) {
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            n => n.map_err(failed)?,
        };
        if n == 0 {
            break;
        }
        bytes += n as u64;
        if bytes > package.size {
            return Err(Problem::Damaged);
        }
        file.write_all(&buffer[..n]).map_err(failed)?;
        progress.bytes.store(bytes, Relaxed);
    }
    file.sync_all().map_err(failed)
}

/// Whether the file on disk is the one the release lists.
pub fn verify(path: &Path, package: &Package) -> Result<(), Problem> {
    let hash = || -> std::io::Result<(u64, [u8; 32])> {
        let mut file = std::fs::File::open(path)?;
        let mut hash = Sha256::new();
        let mut buffer = vec![0; 64 << 10];
        let mut bytes = 0;
        loop {
            match file.read(&mut buffer)? {
                0 => return Ok((bytes, hash.finalize().into())),
                n => {
                    bytes += n as u64;
                    hash.update(&buffer[..n]);
                }
            }
        }
    };
    match hash() {
        Ok(found) if found == (package.size, package.sha256) => Ok(()),
        _ => Err(Problem::Damaged),
    }
}

/// Checks the downloaded `file` again, as it may have waited for long, and
/// opens the installer. A file that fails the check is deleted.
pub fn install(
    world: &dyn World,
    file: &Path,
    package: &Package,
    installation: &Installation,
) -> Result<(), Problem> {
    if let Err(problem) = verify(file, package) {
        let _ = std::fs::remove_file(file);
        return Err(problem);
    }
    world
        .open_installer(file, installation)
        .map_err(Problem::Open)
}

/// `updates.json` in the config directory: the user's answer, the last look
/// and the last installer. Not in the settings, which every open window
/// writes as it knows them. This file is read afresh and locked for each
/// change, so several windows agree on one look a day.
#[derive(Clone)]
pub struct Store {
    path: PathBuf,
}

impl Store {
    pub fn new(path: PathBuf) -> Self {
        Store { path }
    }

    /// Whether Cadget may look for new versions by itself; `None` if the user
    /// has not said.
    pub fn allowed(&self) -> Option<bool> {
        let mut file = std::fs::File::open(&self.path).ok()?;
        // Windows lets nobody read while another window writes.
        file.lock_shared().ok()?;
        let mut text = String::new();
        file.read_to_string(&mut text).ok()?;
        let kept: Value = serde_json::from_str(&text).ok()?;
        kept.get("look")?.as_bool()
    }

    pub fn allow(&self, yes: bool) -> std::io::Result<()> {
        self.change(|kept| kept["look"] = yes.into())
    }

    /// Whether to look now without being asked. If so, no window does again
    /// on this date, whatever comes of it. Not 24 hours: who worked late
    /// would hear of a new version only the next evening.
    pub fn claim<Z: TimeZone>(&self, now: DateTime<Z>) -> bool {
        if self.allowed() != Some(true) {
            return false;
        }
        let claimed = self.change(|kept| {
            let last = kept["looked"].as_i64();
            let last = last.and_then(|t| now.timezone().timestamp_opt(t, 0).single());
            // Also a date to come: it is from a clock that was wrong.
            let due = last.is_none_or(|t| t.date_naive() != now.date_naive());
            // Turned off in another window meanwhile?
            let due = due && kept["look"] == true;
            if due {
                kept["looked"] = now.timestamp().into();
            }
            due
        });
        claimed.unwrap_or(false)
    }

    /// The user asked for a look, so the next one by itself can wait.
    pub fn looked(&self, now: u64) -> std::io::Result<()> {
        self.change(|kept| kept["looked"] = now.into())
    }

    /// Remembers the opened installer, to delete it once it has done its work.
    pub fn opened(&self, file: &Path, version: &Version) -> std::io::Result<()> {
        self.change(|kept| {
            delete_installer(kept);
            kept["installer"] = serde_json::json!({
                "file": file.to_string_lossy(),
                "version": version.to_string(),
            });
        })
    }

    /// Deletes the installer of this or an older version.
    pub fn clean_up(&self, current: &Version) {
        let kept = std::fs::read_to_string(&self.path).unwrap_or_default();
        if !kept.contains("\"installer\"") {
            return;
        }
        let _ = self.change(|kept| {
            let version = kept["installer"]["version"].as_str();
            let version = version.and_then(|v| Version::parse(v).ok());
            if version.is_none_or(|v| v.cmp_precedence(current).is_le()) {
                delete_installer(kept);
            }
        });
    }

    fn change<T>(&self, change: impl FnOnce(&mut Value) -> T) -> std::io::Result<T> {
        if let Some(folder) = self.path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let mut options = std::fs::OpenOptions::new();
        let mut file = options
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&self.path)?;
        file.lock()?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        let mut kept = serde_json::from_slice(&bytes)
            .ok()
            .filter(Value::is_object)
            .unwrap_or_else(|| serde_json::json!({}));
        let before = kept.clone();
        let result = change(&mut kept);
        if kept != before {
            let text = serde_json::to_string_pretty(&kept)? + "\n";
            file.rewind()?;
            file.set_len(0)?;
            file.write_all(text.as_bytes())?;
        }
        Ok(result)
    }
}

/// Deletes the installer noted in `kept` and its folder, and the note if they
/// are gone.
fn delete_installer(kept: &mut Value) {
    if let Some(file) = kept["installer"]["file"].as_str().map(Path::new)
        && let Some(folder) = file.parent()
        && let Some(name) = folder.file_name()
        && name.to_string_lossy().starts_with(FOLDER)
        && folder.exists()
    {
        let _ = std::fs::remove_file(file);
        // Only goes if nothing else is in it.
        if std::fs::remove_dir(folder).is_err() && file.exists() {
            return;
        }
    }
    if let Some(kept) = kept.as_object_mut() {
        kept.remove("installer");
    }
}

/// The real network and system.
pub struct System;

impl System {
    fn get(url: &str, time: Duration, limit: u64) -> Result<impl Read + use<>, String> {
        use ureq::tls::{RootCerts, TlsConfig};
        // Deprecated for its key exchange, which cannot keep a secret from the quantum computers
        // of later. There is none here, all of it is public, and the other library needs far
        // more to build.
        #[allow(deprecated)]
        let crypto = rustls::crypto::ring::default_provider();
        let tls = TlsConfig::builder()
            .root_certs(RootCerts::PlatformVerifier)
            .unversioned_rustls_crypto_provider(crypto.into())
            .build();
        let agent = ureq::Agent::config_builder()
            .https_only(true) // redirects too
            .max_redirects(5)
            .user_agent("cadget")
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_per_read(Some(Duration::from_secs(30)))
            .timeout_global(Some(time))
            .tls_config(tls)
            .build()
            .new_agent();
        let answer = agent.get(url).call().map_err(|e| e.to_string())?;
        let body = answer.into_body().into_with_config();
        Ok(body.limit(limit).reader())
    }
}

impl World for System {
    fn latest(&self) -> Result<Vec<u8>, String> {
        let mut answer = Vec::new();
        Self::get(LATEST, Duration::from_secs(30), MAX_ANSWER)?
            .read_to_end(&mut answer)
            .map_err(|e| e.to_string())?;
        Ok(answer)
    }

    fn download(&self, url: &str) -> Result<Box<dyn Read>, String> {
        let reader = Self::get(url, Duration::from_secs(60 * 60), MAX_PACKAGE)?;
        Ok(Box::new(reader))
    }

    fn installation(&self) -> Installation {
        std::env::current_exe().map_or(Installation::Other, |exe| installation_of(&exe))
    }

    fn downloads(&self, installation: &Installation) -> PathBuf {
        let folder = match installation {
            // Software centers in a sandbox see neither /tmp nor hidden folders.
            Installation::Deb(_) => dirs::download_dir().filter(|d| d.is_dir()),
            _ => None,
        };
        folder.unwrap_or_else(std::env::temp_dir)
    }

    fn open_installer(&self, file: &Path, installation: &Installation) -> Result<(), String> {
        match installation {
            Installation::Msi(folder, scope) => open_msi(file, folder, *scope),
            Installation::Deb(_) => start(std::process::Command::new("xdg-open").arg(file)),
            Installation::Other => Err("not installed by an installer".into()),
        }
    }
}

/// Starts `command` and leaves it running, unless it fails right away.
#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
fn start(command: &mut std::process::Command) -> Result<(), String> {
    use std::process::Stdio;
    let command = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let name = command.get_program().to_string_lossy().into_owned();
    let mut child = command.spawn().map_err(|e| format!("{name}: {e}"))?;
    for _ in 0..30 {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(status) if status.success() => return Ok(()),
            Some(status) => return Err(format!("{name}: {status}")),
            None => std::thread::sleep(Duration::from_millis(100)),
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn installation_of(exe: &Path) -> Installation {
    if exe != Path::new("/usr/bin/cadget") {
        return Installation::Other;
    }
    let said = std::process::Command::new("dpkg-query")
        .args(["-W", "-f=${db:Status-Status} ${Architecture}", "cadget"])
        .output();
    match said {
        Ok(out) if out.status.success() => of_dpkg(&String::from_utf8_lossy(&out.stdout)),
        _ => Installation::Other,
    }
}

/// `installed amd64`, as dpkg says it.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn of_dpkg(said: &str) -> Installation {
    match said.trim() {
        "installed amd64" => Installation::Deb("amd64"),
        "installed arm64" => Installation::Deb("arm64"),
        _ => Installation::Other,
    }
}

#[cfg(windows)]
fn installation_of(exe: &Path) -> Installation {
    // The user's own note first: Windows may list what is only for the user as
    // if it were for all users.
    let mut folders = Vec::from_iter(user_folder());
    folders.extend(machine_folders().unwrap_or_default());
    msi_folder(exe, &folders).map_or(Installation::Other, |(folder, scope)| {
        Installation::Msi(folder, scope)
    })
}

/// Where the MSI has put Cadget for this user only, as it notes itself.
#[cfg(windows)]
fn user_folder() -> Option<(String, Scope)> {
    let key = windows_registry::CURRENT_USER
        .open(r"Software\Cadget")
        .ok()?;
    Some((key.get_string("Folder").ok()?, Scope::User))
}

/// Where the MSI has put Cadget for all users, as listed under the installed
/// programs. It notes the folder there too, but only since 0.1.8.
#[cfg(windows)]
fn machine_folders() -> windows_registry::Result<Vec<(String, Scope)>> {
    let list = windows_registry::LOCAL_MACHINE
        .open(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall")?;
    let folder = |id: String| {
        let program = list.open(id).ok()?;
        let ours = program.get_string("DisplayName").ok()? == "Cadget"
            && program.get_u32("WindowsInstaller").ok()? == 1;
        let folder = program.get_string("InstallLocation").ok()?;
        ours.then_some((folder, Scope::Machine))
    };
    Ok(list.keys()?.filter_map(folder).collect())
}

/// The one of `folders` that `exe` runs from; the MSI puts it into `bin`.
#[cfg_attr(not(windows), allow(dead_code))]
fn msi_folder(exe: &Path, folders: &[(String, Scope)]) -> Option<(PathBuf, Scope)> {
    let exe = exe.canonicalize().ok()?;
    let runs_from = |(folder, _): &&(String, Scope)| {
        let there = Path::new(folder).join("bin").join("cadget.exe");
        !folder.is_empty() && there.canonicalize().is_ok_and(|there| there == exe)
    };
    let (folder, scope) = folders.iter().find(runs_from)?;
    Some((PathBuf::from(folder), *scope))
}

#[cfg(windows)]
fn open_msi(file: &Path, folder: &Path, scope: Scope) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let arguments = msiexec_arguments(file, folder, scope).ok_or("a path has odd characters")?;
    let windows = std::env::var_os("SystemRoot").unwrap_or(r"C:\Windows".into());
    let msiexec = Path::new(&windows).join("System32").join("msiexec.exe");
    // msiexec has rules of its own for quotes, which `arg` does not know.
    start(std::process::Command::new(msiexec).raw_arg(arguments))
}

#[cfg(not(windows))]
fn open_msi(_: &Path, _: &Path, _: Scope) -> Result<(), String> {
    Err("only on Windows".into())
}

/// What msiexec is told, so that it replaces the installation in `folder`.
/// `wix/main.wxs` knows CADGETSCOPE; ALLUSERS is of Windows.
#[cfg_attr(not(windows), allow(dead_code))]
fn msiexec_arguments(file: &Path, folder: &Path, scope: Scope) -> Option<String> {
    let (file, folder) = (file.to_str()?, folder.to_str()?);
    if file.contains('"') || folder.contains('"') {
        return None;
    }
    // A backslash before the closing quote could take it for a character.
    let folder = match folder.trim_end_matches('\\') {
        // `D:` alone is not the top of the drive.
        drive if drive.ends_with(':') => format!("{drive}\\"),
        folder => format!("\"{folder}\""),
    };
    let scope = match scope {
        Scope::User => "CADGETSCOPE=user",
        Scope::Machine => "ALLUSERS=1",
    };
    Some(format!("/i \"{file}\" APPLICATIONFOLDER={folder} {scope}"))
}

#[cfg(not(any(windows, target_os = "linux")))]
fn installation_of(_: &Path) -> Installation {
    Installation::Other
}

/// A made-up network and system.
#[cfg(test)]
pub mod fake {
    use super::*;
    use std::sync::Mutex;

    /// The answer of GitHub for 0.1.6, without what is about people.
    pub const LATEST: &str = include_str!("updates/latest.json");

    pub struct Fake {
        pub answer: Mutex<Result<String, String>>,
        pub file: Mutex<Vec<u8>>,
        pub installation: Installation,
        /// The error of the installer, if it has one.
        pub refuses: Option<String>,
        /// Where downloads go.
        pub folder: tempfile::TempDir,
        /// What was asked of the network and the installer, in order.
        pub calls: Mutex<Vec<String>>,
    }

    impl Fake {
        /// Version 9.0.0 is out, and its Debian package holds `file`.
        pub fn new(file: &[u8]) -> Self {
            Fake {
                answer: Mutex::new(Ok(answer(file))),
                file: Mutex::new(file.to_vec()),
                installation: Installation::Deb("amd64"),
                refuses: None,
                folder: tempfile::tempdir().unwrap(),
                calls: Mutex::default(),
            }
        }

        fn call(&self, what: String) {
            self.calls.lock().unwrap().push(what);
        }
    }

    /// The real answer, made to be about 9.0.0 and `file`.
    pub fn answer(file: &[u8]) -> String {
        let text = LATEST.replace("v0.1.6", "v9.0.0");
        let mut answer: Value = serde_json::from_str(&text).unwrap();
        let hash: [u8; 32] = Sha256::digest(file).into();
        let hex: String = hash.iter().map(|b| format!("{b:02x}")).collect();
        for asset in answer["assets"].as_array_mut().unwrap() {
            asset["size"] = file.len().into();
            asset["digest"] = format!("sha256:{hex}").into();
        }
        answer.to_string()
    }

    impl World for Fake {
        fn latest(&self) -> Result<Vec<u8>, String> {
            self.call("latest".into());
            self.answer.lock().unwrap().clone().map(String::into_bytes)
        }

        fn download(&self, url: &str) -> Result<Box<dyn Read>, String> {
            self.call(url.into());
            Ok(Box::new(std::io::Cursor::new(
                self.file.lock().unwrap().clone(),
            )))
        }

        fn installation(&self) -> Installation {
            self.installation.clone()
        }

        fn downloads(&self, _: &Installation) -> PathBuf {
            self.folder.path().into()
        }

        fn open_installer(&self, file: &Path, _: &Installation) -> Result<(), String> {
            self.call(format!("open {}", file.display()));
            self.refuses.clone().map_or(Ok(()), Err)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::{Fake, LATEST as REAL, answer};
    use super::*;

    fn v(version: &str) -> Version {
        Version::parse(version).unwrap()
    }

    /// What `look` finds for the answer `text`.
    fn found(
        text: &str,
        current: &str,
        installation: Installation,
    ) -> Result<Option<Release>, Problem> {
        let mut world = Fake::new(b"");
        world.answer = Ok(text.to_string()).into();
        world.installation = installation;
        look(&world, &v(current))
    }

    #[test]
    fn a_real_answer_is_understood() {
        let release = found(REAL, "0.1.5", Installation::Deb("arm64"));
        let release = release.unwrap().unwrap();
        assert_eq!(release.version, v("0.1.6"));
        let page = "https://github.com/Kaeptn-G/cadget/releases/tag/v0.1.6";
        assert_eq!(release.page, page);
        let package = release.package.unwrap().unwrap();
        assert_eq!(package.name, "cadget-arm64.deb");
        assert_eq!(package.size, 8_471_420);
        assert_eq!(package.sha256[..3], [0x39, 0x42, 0xe1]);

        let msi = found(
            REAL,
            "0.1.5",
            Installation::Msi("C:\\Cadget".into(), Scope::User),
        );
        let msi = msi.unwrap().unwrap().package.unwrap().unwrap();
        assert!(
            msi.url
                .ends_with("/v0.1.6/cadget-app-x86_64-pc-windows-msvc.msi")
        );
        let other = found(REAL, "0.1.5", Installation::Other).unwrap().unwrap();
        assert_eq!(other.package, None);
    }

    #[test]
    fn only_a_newer_finished_version_counts() {
        let newer = |tag: &str, current: &str| {
            let text = REAL.replace("v0.1.6", tag);
            found(&text, current, Installation::Other).map(|r| r.is_some())
        };
        for (tag, current, expected) in [
            ("v0.1.6", "0.1.6", false),
            ("v0.1.6", "0.1.7", false),
            ("v0.1.10", "0.1.9", true),
            ("v0.1.9", "0.1.10", false),
            ("1.0.0", "0.9.9", true),
            ("v0.2.0", "0.2.0-rc.1", true),
            ("v0.2.0-rc.1", "0.1.6", false),
            ("v0.2.0+build5", "0.2.0", false),
        ] {
            assert_eq!(newer(tag, current), Ok(expected), "{tag} {current}");
        }
        for odd in [
            "",
            "v",
            "nightly",
            "v1",
            "v1.2",
            "v1.2.3.4",
            "vv1.2.3",
            "v01.2.3",
            "v-1.2.3",
            "v1.2.3/../x",
            "v99999999999999999999.0.0",
        ] {
            assert_eq!(newer(odd, "0.1.6"), Err(Problem::Answer), "{odd}");
        }
        for flag in ["draft", "prerelease"] {
            let text = REAL.replace(&format!("\"{flag}\": false"), &format!("\"{flag}\": true"));
            assert_ne!(text, REAL);
            assert_eq!(found(&text, "0.1.5", Installation::Other), Ok(None));
        }
        for broken in ["", "[]", "null", "<html>", "{\"message\": \"rate limit\"}"] {
            let result = found(broken, "0.1.6", Installation::Other);
            assert_eq!(result, Err(Problem::Answer), "{broken}");
        }
    }

    /// The Debian package in the real answer after `change` to its entry.
    fn changed(change: impl FnOnce(&mut Value)) -> Result<Package, Problem> {
        let mut answer: Value = serde_json::from_str(REAL).unwrap();
        let assets = answer["assets"].as_array_mut().unwrap();
        let deb = assets.iter_mut().find(|a| a["name"] == "cadget-amd64.deb");
        change(deb.unwrap());
        let found = found(&answer.to_string(), "0.1.5", Installation::Deb("amd64"));
        found.unwrap().unwrap().package.unwrap()
    }

    #[test]
    fn a_package_without_a_valid_checksum_is_refused() {
        assert!(changed(|_| ()).is_ok());
        let good = "0014e92fcd4aadc90483c81b382ebfe3591219ff5b9660163b7d68cc352b8de4";
        for digest in [
            Value::Null,
            "".into(),
            good.into(),
            format!("sha512:{good}").into(),
            format!("sha256:{}", &good[1..]).into(),
            format!("sha256:{good}00").into(),
            format!("sha256:+{}", &good[1..]).into(),
            format!("sha256:{}ä", &good[2..]).into(),
        ] {
            let result = changed(|a| a["digest"] = digest.clone());
            assert_eq!(result, Err(Problem::NoChecksum), "{digest}");
        }
        let gone = changed(|a| {
            a.as_object_mut().unwrap().remove("digest");
        });
        assert_eq!(gone, Err(Problem::NoChecksum));
        let missing = changed(|a| a["name"] = "other.deb".into());
        assert_eq!(missing, Err(Problem::NoPackage));
    }

    #[test]
    fn a_package_from_elsewhere_or_of_an_odd_size_is_refused() {
        let real = "https://github.com/Kaeptn-G/cadget/releases/download/v0.1.6/cadget-amd64.deb";
        assert_eq!(changed(|_| ()).unwrap().url, real);
        for url in [
            real.replace("https", "http"),
            real.replace("Kaeptn-G", "Someone"),
            real.replace("github.com", "github.com.example.org"),
            real.replace("v0.1.6", "v0.1.5"),
        ] {
            let result = changed(|a| a["browser_download_url"] = url.clone().into());
            assert_eq!(result, Err(Problem::Answer), "{url}");
        }
        for size in [Value::Null, 0.into(), (-1).into(), (MAX_PACKAGE + 1).into()] {
            assert_eq!(changed(|a| a["size"] = size), Err(Problem::Answer));
        }
    }

    /// A download where the network sends `sent` instead of `listed`.
    fn downloaded(listed: &[u8], sent: &[u8]) -> (Result<PathBuf, Problem>, tempfile::TempDir) {
        let world = Fake::new(listed);
        *world.file.lock().unwrap() = sent.to_vec();
        let release = look(&world, &v("0.1.6")).unwrap().unwrap();
        let folder = tempfile::tempdir().unwrap();
        let package = release.package.unwrap().unwrap();
        let result = download(&world, &package, folder.path(), &Progress::default());
        (result, folder)
    }

    #[test]
    fn only_the_listed_file_is_kept() {
        let listed = vec![7; 200_000];
        let (good, folder) = downloaded(&listed, &listed);
        let path = good.unwrap();
        assert_eq!(path, folder.path().join("cadget-amd64.deb"));
        assert_eq!(std::fs::read(path).unwrap(), listed);

        let mut wrong = listed.clone();
        wrong[100_000] = 8;
        let longer = vec![7; 200_001];
        for sent in [&wrong[..], &listed[..150_000], &[], &longer] {
            let (result, folder) = downloaded(&listed, sent);
            assert_eq!(result, Err(Problem::Damaged));
            assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
        }
    }

    #[test]
    fn a_cancelled_download_leaves_nothing() {
        let world = Fake::new(b"package");
        let release = look(&world, &v("0.1.6")).unwrap().unwrap();
        let folder = tempfile::tempdir().unwrap();
        let progress = Progress::default();
        progress.cancel.store(true, Relaxed);
        let package = release.package.unwrap().unwrap();
        let result = download(&world, &package, folder.path(), &progress);
        assert_eq!(result, Err(Problem::Cancelled));
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_file_changed_after_the_download_is_not_opened() {
        let world = Fake::new(b"package");
        let release = look(&world, &v("0.1.6")).unwrap().unwrap();
        let package = release.package.unwrap().unwrap();
        let folder = tempfile::tempdir().unwrap();
        let file = download(&world, &package, folder.path(), &Progress::default()).unwrap();
        let open = || install(&world, &file, &package, &release.installation);
        assert_eq!(open(), Ok(()));
        std::fs::write(&file, b"packagE").unwrap();
        assert_eq!(open(), Err(Problem::Damaged));
        assert!(!file.exists());
        let calls = world.calls.lock().unwrap();
        assert_eq!(calls.iter().filter(|c| c.starts_with("open")).count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn the_folder_of_a_download_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let folder = new_folder(dir.path()).unwrap();
        let mode = folder.path().metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
    }

    fn store() -> (Store, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        (Store::new(dir.path().join("cadget/updates.json")), dir)
    }

    fn at(time: &str) -> DateTime<chrono::FixedOffset> {
        DateTime::parse_from_rfc3339(time).unwrap()
    }

    #[test]
    fn cadget_looks_once_a_day_and_only_after_a_yes() {
        let (store, _dir) = store();
        // 22:00, two hours ahead of UTC.
        let start = at("2027-01-15T22:00:00+02:00");
        assert_eq!(store.allowed(), None);
        assert!(!store.claim(start));
        assert!(
            !store.path.exists(),
            "a question not answered leaves nothing"
        );
        store.allow(false).unwrap();
        assert_eq!(store.allowed(), Some(false));
        assert!(!store.claim(start));
        store.allow(true).unwrap();
        assert!(store.claim(start));
        // The same file, another window or a later start.
        let other = Store::new(store.path.clone());
        assert!(!other.claim(start) && !other.claim(at("2027-01-15T23:59:59+02:00")));
        // The next date where the user is, though not yet in UTC.
        assert!(other.claim(at("2027-01-16T00:00:00+02:00")));
        assert!(!store.claim(at("2027-01-16T23:00:00+02:00")));
        // The clock was a year ahead.
        let looked = |time| store.looked(at(time).timestamp() as u64).unwrap();
        looked("2028-01-17T08:00:00+02:00");
        assert!(store.claim(at("2027-01-17T08:00:00+02:00")));
        assert!(!store.claim(at("2027-01-17T08:00:00+02:00")));
        // Asked by hand.
        looked("2027-01-18T08:00:00+02:00");
        assert!(!store.claim(at("2027-01-18T20:00:00+02:00")));
        assert!(store.claim(at("2027-01-19T07:00:00+02:00")));
    }

    #[test]
    fn of_many_windows_one_looks() {
        let (store, _dir) = store();
        store.allow(true).unwrap();
        let looks: usize = std::thread::scope(|s| {
            let windows: Vec<_> = (0..8)
                .map(|_| s.spawn(|| usize::from(store.claim(at("2027-01-15T10:00:00+02:00")))))
                .collect();
            windows.into_iter().map(|w| w.join().unwrap()).sum()
        });
        assert_eq!(looks, 1);
    }

    #[test]
    fn a_broken_file_means_no_answer_and_unknown_keys_stay() {
        let (store, _dir) = store();
        store.allow(true).unwrap();
        std::fs::write(&store.path, "{\"look\": tr").unwrap();
        assert_eq!(store.allowed(), None);
        assert!(!store.claim(at("2027-01-15T10:00:00+02:00")));
        std::fs::write(&store.path, "{\"look\": true, \"later\": [1]}").unwrap();
        assert!(store.claim(at("2027-01-15T10:00:00+02:00")));
        let text = std::fs::read_to_string(&store.path).unwrap();
        assert!(text.contains("later") && text.contains("looked"), "{text}");
    }

    #[test]
    fn an_installer_goes_once_its_version_runs() {
        let (store, dir) = store();
        let folder = dir.path().join(format!("{FOLDER}x"));
        let file = folder.join("cadget-amd64.deb");
        let put = || {
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(&file, "deb").unwrap();
            store.opened(&file, &v("0.1.8")).unwrap();
        };
        put();
        store.clean_up(&v("0.1.7"));
        assert!(file.exists());
        store.clean_up(&v("0.1.8"));
        assert!(!folder.exists());
        // Something else in the folder stays, and so do other folders.
        put();
        std::fs::write(folder.join("mine"), "").unwrap();
        store.clean_up(&v("0.1.9"));
        assert!(!file.exists() && folder.join("mine").exists());
        let mine = dir.path().join("mine.deb");
        std::fs::write(&mine, "").unwrap();
        store.opened(&mine, &v("0.1.8")).unwrap();
        store.clean_up(&v("0.1.8"));
        assert!(mine.exists());
    }

    #[test]
    fn msiexec_is_told_the_folder_and_for_whom() {
        let arguments = |folder: &str, scope| {
            let file = Path::new(r"C:\Users\a b\Temp\cadget-update-x\cadget.msi");
            msiexec_arguments(file, Path::new(folder), scope)
        };
        let start = r#"/i "C:\Users\a b\Temp\cadget-update-x\cadget.msi" APPLICATIONFOLDER="#;
        for (folder, told) in [
            (r"C:\Program Files\Cadget\", r#""C:\Program Files\Cadget""#),
            (r"C:\Program Files\Cadget", r#""C:\Program Files\Cadget""#),
            (r"D:\Tools\", r#""D:\Tools""#),
            (r"D:\", r"D:\"),
            (r"D:\Größe & Maß\", r#""D:\Größe & Maß""#),
        ] {
            for (scope, says) in [
                (Scope::User, "CADGETSCOPE=user"),
                (Scope::Machine, "ALLUSERS=1"),
            ] {
                let expected = format!("{start}{told} {says}");
                assert_eq!(arguments(folder, scope), Some(expected));
            }
        }
        assert_eq!(arguments("D:\\a\" TRANSFORMS=\"x", Scope::User), None);
    }

    /// The app and the installer meet only in these names.
    #[test]
    fn the_installer_knows_what_the_app_relies_on() {
        let wxs = String::from_utf8_lossy(include_bytes!("../wix/main.wxs"));
        for part in [
            "UpgradeCode='C4CC7AD3-D7B6-429F-B6CE-5AFC189C187A'",
            "<Property Id='APPLICATIONFOLDER' Secure='yes'/>",
            "<Property Id='CADGETSCOPE' Secure='yes'/>",
            r"Root='HKMU' Key='Software\Cadget' Name='Folder'",
            // How it finds a Cadget older than 0.1.8.
            r"Root='HKLM' Key='Software\Classes\Cadget.Project'",
            "<ProgId Id='Cadget.Project'",
        ] {
            assert!(wxs.contains(part), "{part}");
        }
    }

    #[test]
    fn the_running_program_tells_the_installation() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("My Cadget");
        std::fs::create_dir_all(folder.join("bin")).unwrap();
        let exe = folder.join("bin").join("cadget.exe");
        std::fs::write(&exe, "").unwrap();
        let named = |p: &Path| p.to_str().unwrap().to_string();
        let folders = [
            (String::new(), Scope::Machine),
            ("/nowhere".into(), Scope::Machine),
            (named(&folder), Scope::User),
        ];
        assert_eq!(
            msi_folder(&exe, &folders),
            Some((folder.clone(), Scope::User))
        );
        // Listed for all users as well: the first counts.
        let both = [Scope::User, Scope::Machine].map(|scope| (named(&folder), scope));
        assert_eq!(msi_folder(&exe, &both), Some((folder.clone(), Scope::User)));
        assert_eq!(msi_folder(&exe, &folders[..2]), None);
        // A copy from the ZIP beside the installed one.
        let zip = dir.path().join("cadget.exe");
        std::fs::write(&zip, "").unwrap();
        assert_eq!(msi_folder(&zip, &folders), None);

        assert_eq!(of_dpkg("installed amd64"), Installation::Deb("amd64"));
        assert_eq!(of_dpkg("installed arm64\n"), Installation::Deb("arm64"));
        for other in ["config-files amd64", "installed riscv64", ""] {
            assert_eq!(of_dpkg(other), Installation::Other, "{other}");
        }
        // The tests run from the build folder.
        assert_eq!(System.installation(), Installation::Other);
    }

    #[test]
    fn a_program_that_fails_right_away_is_told() {
        let missing = start(&mut std::process::Command::new("cadget-no-such-program"));
        assert!(missing.unwrap_err().contains("cadget-no-such-program"));
        #[cfg(unix)]
        {
            assert_eq!(start(&mut std::process::Command::new("true")), Ok(()));
            assert!(start(&mut std::process::Command::new("false")).is_err());
        }
    }

    #[test]
    fn offline_is_told_as_such() {
        let world = Fake::new(b"");
        *world.answer.lock().unwrap() = Err("no route".into());
        let result = look(&world, &v("0.1.6"));
        assert_eq!(result, Err(Problem::Look("no route".into())));
        assert!(serde_json::from_str::<Value>(&answer(b"")).is_ok());
    }

    /// Asks the real GitHub: `cargo test -p cadget-app github -- --ignored`.
    #[test]
    #[ignore = "needs the network"]
    fn github_answers() {
        let release = look(&System, &v("0.0.1")).unwrap().unwrap();
        assert_eq!(release.package, None);
        let answer: Value = serde_json::from_slice(&System.latest().unwrap()).unwrap();
        let tag = tag(&answer).unwrap();
        let package = package(&answer, tag, "cadget-arm64.deb".into()).unwrap();
        let folder = tempfile::tempdir().unwrap();
        download(&System, &package, folder.path(), &Progress::default()).unwrap();
        // Never without TLS.
        assert!(
            System
                .download("http://github.com/Kaeptn-G/cadget")
                .is_err()
        );
    }
}
