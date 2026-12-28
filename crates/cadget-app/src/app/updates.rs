//! New versions in the window: the question on the first start, the look for
//! a new version, and the way from there to the installer. The network and
//! the disk work on other threads ([`crate::updates`]).

use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use super::*;
use crate::updates::{self, Installation, Package, Problem, Progress, Release, Store, World};

/// How often an open window sees whether a new day has begun.
const TICK: Duration = Duration::from_secs(60 * 60);

pub(super) struct Updates {
    /// `None` in tests and while taking screenshots: nothing goes online.
    world: Option<Arc<dyn World>>,
    store: Option<Store>,
    /// Whether to look by itself, as far as this window knows.
    allowed: Option<bool>,
    /// The question whether to look is on screen.
    asking: bool,
    /// The window about a new version is open.
    shown: bool,
    state: State,
    /// A look nobody asked for; only what it finds is told.
    quiet: Option<Receiver<Option<Release>>>,
    last_tick: Option<Instant>,
}

#[derive(Default)]
enum State {
    #[default]
    Idle,
    Looking(Receiver<Result<Option<Release>, Problem>>),
    /// There is nothing newer.
    Newest,
    Found(Release),
    Loading(Loading),
    /// Downloaded and checked.
    Ready(Download),
    /// The installer is being opened.
    Opening(Download, Receiver<Result<(), Problem>>),
    /// With the page of the version, if one was found.
    Failed(Problem, Option<String>),
}

struct Loading {
    release: Release,
    package: Package,
    /// Deletes itself, unless the installer needs it.
    folder: tempfile::TempDir,
    progress: Arc<Progress>,
    done: Receiver<Result<PathBuf, Problem>>,
}

struct Download {
    release: Release,
    package: Package,
    folder: tempfile::TempDir,
    file: PathBuf,
}

/// What the user clicked.
enum Did {
    Download,
    Cancel,
    Install,
    Close,
}

/// Runs `work` on another thread and wakes the window for its result.
fn elsewhere<T: Send + 'static>(
    ctx: &egui::Context,
    work: impl FnOnce() -> T + Send + 'static,
) -> Receiver<T> {
    let (tx, rx) = channel();
    let ctx = ctx.clone();
    std::thread::Builder::new()
        .name("cadget updates".into())
        .spawn(move || {
            let _ = tx.send(work());
            ctx.request_repaint();
        })
        .expect("spawn a thread");
    rx
}

impl Updates {
    pub fn new(world: Option<Arc<dyn World>>, store: Option<Store>) -> Self {
        let allowed = store.as_ref().and_then(Store::allowed);
        Updates {
            // Without a place for the answer there is no use in asking.
            asking: world.is_some() && store.is_some() && allowed.is_none(),
            world,
            store,
            allowed,
            shown: false,
            state: State::Idle,
            quiet: None,
            last_tick: None,
        }
    }

    /// For the app as users start it.
    pub fn start(screenshot: bool) -> Self {
        if cfg!(test) || screenshot {
            return Self::new(None, None);
        }
        let store = config_dir().map(|d| Store::new(d.join("updates.json")));
        Self::new(Some(Arc::new(updates::System)), store)
    }

    /// Whether Cadget looks for new versions by itself.
    pub fn automatic(&self) -> bool {
        self.allowed == Some(true)
    }

    /// Stops a download and deletes what there is of it.
    pub fn stop(&mut self) {
        if let State::Loading(loading) = &self.state {
            loading.progress.cancel.store(true, Relaxed);
        }
        self.state = State::Idle;
    }

    /// Once an hour: cleans up, and looks for a new version if none did today.
    fn tick(&mut self, ctx: &egui::Context) {
        let (Some(world), Some(store)) = (&self.world, &self.store) else {
            return;
        };
        if self.last_tick.is_some_and(|t| t.elapsed() < TICK) {
            return;
        }
        self.last_tick = Some(Instant::now());
        let (world, store) = (world.clone(), store.clone());
        self.quiet = Some(elsewhere(ctx, move || {
            let current = updates::current();
            store.clean_up(&current);
            // Being offline is no news.
            (store.claim(chrono::Local::now()))
                .then(|| updates::look(&*world, &current).ok().flatten())
                .flatten()
        }));
    }

    fn poll(&mut self, ctx: &egui::Context) {
        self.tick(ctx);
        if let Some(quiet) = &self.quiet {
            match quiet.try_recv() {
                Ok(found) => {
                    self.quiet = None;
                    let free = matches!(
                        self.state,
                        State::Idle | State::Newest | State::Found(_) | State::Failed(..)
                    );
                    if let Some(release) = found.filter(|_| free) {
                        self.state = State::Found(release);
                        self.shown = true;
                    }
                }
                Err(TryRecvError::Disconnected) => self.quiet = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        self.state = match std::mem::take(&mut self.state) {
            State::Looking(answer) => match answer.try_recv() {
                Ok(Ok(Some(release))) => State::Found(release),
                Ok(Ok(None)) => State::Newest,
                Ok(Err(problem)) => State::Failed(problem, None),
                Err(TryRecvError::Empty) => State::Looking(answer),
                Err(TryRecvError::Disconnected) => State::Idle,
            },
            State::Loading(loading) => match loading.done.try_recv() {
                Ok(Ok(file)) => {
                    self.shown = true;
                    State::Ready(Download {
                        release: loading.release,
                        package: loading.package,
                        folder: loading.folder,
                        file,
                    })
                }
                Ok(Err(problem)) => {
                    self.shown = true;
                    State::Failed(problem, Some(loading.release.page))
                }
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(100));
                    State::Loading(loading)
                }
                Err(TryRecvError::Disconnected) => State::Idle,
            },
            other => other,
        };
    }

    /// Looks for a new version because the user wants to know.
    fn look(&mut self, ctx: &egui::Context) {
        let Some(world) = self.world.clone() else {
            return;
        };
        self.shown = true;
        if matches!(
            self.state,
            State::Looking(_) | State::Loading(_) | State::Ready(_) | State::Opening(..)
        ) {
            return;
        }
        let store = self.store.clone();
        self.state = State::Looking(elsewhere(ctx, move || {
            // Not a new file for this alone.
            if let Some(store) = store.filter(|s| s.allowed().is_some()) {
                let _ = store.looked(updates::now());
            }
            updates::look(&*world, &updates::current())
        }));
    }

    fn download(&mut self, ctx: &egui::Context, release: Release, package: Package) {
        let Some(world) = self.world.clone() else {
            return;
        };
        let folder = match updates::new_folder(&world.downloads(&release.installation)) {
            Ok(folder) => folder,
            Err(e) => {
                let problem = Problem::Download(e.to_string());
                self.state = State::Failed(problem, Some(release.page));
                return;
            }
        };
        let progress = Arc::new(Progress::default());
        let done = {
            let (package, path) = (package.clone(), folder.path().to_path_buf());
            let progress = progress.clone();
            elsewhere(ctx, move || {
                updates::download(&*world, &package, &path, &progress)
            })
        };
        self.state = State::Loading(Loading {
            release,
            package,
            folder,
            progress,
            done,
        });
    }

    /// Opens the installer that waits.
    fn install(&mut self, ctx: &egui::Context) {
        let Some(world) = self.world.clone() else {
            return;
        };
        self.state = match std::mem::take(&mut self.state) {
            State::Ready(d) => {
                let (file, package) = (d.file.clone(), d.package.clone());
                let installation = d.release.installation.clone();
                let done = elsewhere(ctx, move || {
                    updates::install(&*world, &file, &package, &installation)
                });
                State::Opening(d, done)
            }
            other => other,
        };
    }

    /// Whether the installer has just opened, so that Cadget can close.
    fn installer_opened(&mut self) -> bool {
        let State::Opening(_, done) = &self.state else {
            return false;
        };
        let result = match done.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => Err(Problem::Open("-".into())),
        };
        let State::Opening(d, _) = std::mem::take(&mut self.state) else {
            return false;
        };
        if let Err(problem) = result {
            self.shown = true;
            self.state = State::Failed(problem, Some(d.release.page));
            return false;
        }
        self.shown = false;
        // The installer still needs the file; a later start deletes it.
        let _ = d.folder.keep();
        if let Some(store) = &self.store {
            let _ = store.opened(&d.file, &d.release.version);
        }
        true
    }
}

impl CadgetApp {
    /// Once per frame, before anything is drawn.
    pub(super) fn poll_updates(&mut self, ctx: &egui::Context) {
        self.updates.poll(ctx);
        if self.updates.installer_opened() {
            // Asks again if an agent has changed something meanwhile.
            self.unless_unsaved(ctx, Next::Quit);
        }
    }

    /// Help → Check for updates.
    pub(super) fn check_for_updates(&mut self, ctx: &egui::Context) {
        self.updates.look(ctx);
    }

    /// Lets Cadget look for new versions by itself, or not.
    pub(super) fn allow_updates(&mut self, yes: bool) {
        self.updates.asking = false;
        self.updates.allowed = Some(yes);
        self.updates.last_tick = None;
        let Some(store) = &self.updates.store else {
            return;
        };
        self.status = match store.allow(yes) {
            Ok(()) if yes => tr!("Cadget looks for new versions once a day").into(),
            Ok(()) => tr!("Cadget does not look for new versions by itself").into(),
            Err(e) => {
                self.updates.allowed = store.allowed();
                tr!(
                    "the setting was not saved: {error}",
                    error = lang::message(e)
                )
            }
        };
    }

    /// Opens the installer that waits; Cadget closes once it is there.
    pub(super) fn install_update(&mut self, ctx: &egui::Context) {
        self.updates.install(ctx);
    }

    /// Whether the question of the first start is on screen. It waits for
    /// others to be answered.
    pub(super) fn asks_about_updates(&self) -> bool {
        self.updates.asking
            && self.unsaved.is_none()
            && self.parts_question.is_none()
            && self.export_warning.is_none()
            && self.hotkeys_window.is_none()
            && self.palette.is_none()
    }

    pub(super) fn updates_ui(&mut self, ctx: &egui::Context) {
        if self.asks_about_updates() {
            self.updates_question(ctx);
        }
        if self.updates.shown {
            self.updates_window(ctx);
        }
    }

    /// Asks whether Cadget may go online for new versions. Escape and a click
    /// beside it leave that open until the next start.
    fn updates_question(&mut self, ctx: &egui::Context) {
        let mut answer = None;
        let modal = egui::Modal::new(egui::Id::unique("cadget look for updates")).show(ctx, |ui| {
            ui.set_max_width(400.0);
            ui.heading(tr!("Look for new versions?"));
            ui.add_space(4.0);
            ui.label(tr!(
                "May Cadget ask GitHub once a day whether there is a new version? It sends nothing about you or your models. As with every website, GitHub sees your internet address."
            ));
            ui.label(tr!("You can change this in the menu under Help."));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button(tr!("Yes, once a day")).clicked() {
                    answer = Some(true);
                }
                if ui.button(tr!("No")).clicked() {
                    answer = Some(false);
                }
            });
        });
        if let Some(yes) = answer {
            self.allow_updates(yes);
        } else if modal.should_close() {
            self.updates.asking = false;
        }
    }

    /// The window about a new version. It does not get in the way of the work.
    fn updates_window(&mut self, ctx: &egui::Context) {
        let mut did = None;
        egui::Window::new(tr!("Updates"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-16.0, 76.0))
            .show(ctx, |ui| {
                ui.set_max_width(320.0);
                did = updates_card(ui, &self.updates.state);
            });
        match did {
            Some(Did::Download) => {
                if let State::Found(release) = &self.updates.state
                    && let Some(Ok(package)) = &release.package
                {
                    let (release, package) = (release.clone(), package.clone());
                    self.updates.download(ctx, release, package);
                }
            }
            Some(Did::Cancel) => {
                self.updates.stop();
                self.updates.shown = false;
            }
            Some(Did::Install) => self.unless_unsaved(ctx, Next::Install),
            Some(Did::Close) => self.updates.shown = false,
            None => {}
        }
    }
}

/// What the window says in `state`, and its buttons.
fn updates_card(ui: &mut egui::Ui, state: &State) -> Option<Did> {
    let mut did = None;
    let mut button = |ui: &mut egui::Ui, text: &str, then: Did| {
        if ui.button(text).clicked() {
            did = Some(then);
        }
    };
    match state {
        State::Idle => button(ui, tr!("Close"), Did::Close),
        State::Looking(_) => {
            ui.label(tr!("Looking for a new version…"));
            button(ui, tr!("Close"), Did::Close);
        }
        State::Newest => {
            ui.label(tr!(
                "Cadget {version} is the newest version.",
                version = updates::current()
            ));
            button(ui, tr!("Close"), Did::Close);
        }
        State::Found(release) => {
            ui.label(tr!(
                "Cadget {version} is there. You have {current}.",
                version = release.version,
                current = updates::current()
            ));
            if let Some(Err(problem)) = &release.package {
                ui.label(problem.text());
            }
            page_link(ui, &release.page);
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if let Some(Ok(package)) = &release.package {
                    let text = tr!("Download ({size} MB)", size = megabytes(package.size));
                    button(ui, &text, Did::Download);
                }
                button(ui, tr!("Later"), Did::Close);
            });
        }
        State::Loading(loading) => {
            ui.label(tr!(
                "Downloading Cadget {version}…",
                version = loading.release.version
            ));
            let bytes = loading.progress.bytes.load(Relaxed);
            ui.add(egui::ProgressBar::new(
                bytes as f32 / loading.package.size as f32,
            ));
            ui.horizontal(|ui| {
                button(ui, tr!("Cancel"), Did::Cancel);
                button(ui, tr!("Hide"), Did::Close);
            });
        }
        State::Ready(d) => {
            ui.label(tr!(
                "Cadget {version} is downloaded and checked.",
                version = d.release.version
            ));
            ui.label(match d.release.installation {
                Installation::Deb(_) => tr!(
                    "Cadget closes and your software center opens. Choose to install or update there."
                ),
                _ => tr!("Cadget closes and the installer opens."),
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                button(ui, tr!("Close and install"), Did::Install);
                button(ui, tr!("Later"), Did::Close);
            });
        }
        State::Opening(..) => {
            ui.label(tr!("Opening the installer…"));
        }
        State::Failed(problem, page) => {
            ui.label(problem.text());
            if let Some(page) = page {
                page_link(ui, page);
            }
            ui.add_space(8.0);
            button(ui, tr!("Close"), Did::Close);
        }
    }
    did
}

fn page_link(ui: &mut egui::Ui, page: &str) {
    ui.hyperlink_to(tr!("What is new, and all files"), page);
}

fn megabytes(bytes: u64) -> String {
    format!("{:.0}", (bytes as f64 / 1e6).max(1.0))
}

#[cfg(test)]
mod tests {
    use super::super::testing::Harness;
    use super::*;
    use crate::updates::fake::Fake;
    use egui::ViewportCommand::Close;

    struct Case {
        h: Harness,
        world: Arc<Fake>,
        store: Store,
        _dir: tempfile::TempDir,
    }

    /// An app that has started in `world` with this `answer` from before.
    fn started(world: Fake, answer: Option<bool>) -> Case {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().join("updates.json"));
        if let Some(yes) = answer {
            store.allow(yes).unwrap();
        }
        let world = Arc::new(world);
        let mut h = Harness::new();
        h.app.updates = Updates::new(Some(world.clone()), Some(store.clone()));
        let mut case = Case {
            h,
            world,
            store,
            _dir: dir,
        };
        case.settle();
        case
    }

    impl Case {
        /// Runs frames until no other thread has anything to say.
        fn settle(&mut self) {
            for _ in 0..500 {
                self.h.run(Vec::new());
                let u = &self.h.app.updates;
                let waits = matches!(
                    u.state,
                    State::Looking(_) | State::Loading(_) | State::Opening(..)
                );
                if !waits && u.quiet.is_none() {
                    // Once more, to lay out what came of it.
                    self.h.run(Vec::new());
                    return self.h.run(Vec::new());
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            panic!("still waiting");
        }

        fn press(&mut self, text: &str) {
            self.h.press(text);
            self.settle();
        }

        fn calls(&self) -> Vec<String> {
            self.world.calls.lock().unwrap().clone()
        }
    }

    #[test]
    fn nothing_goes_online_before_the_answer() {
        let mut c = started(Fake::new(b"deb"), None);
        assert!(c.h.shows("Look for new versions?"));
        // No tool starts behind the question.
        c.h.app.set_tool(ToolKind::Select);
        c.h.type_key(Key::R, "r");
        assert_eq!(c.h.app.tools.tool, ToolKind::Select);
        c.h.key(Key::Escape);
        c.settle();
        assert!(!c.h.shows("Look for new versions?"));
        assert_eq!((c.calls().len(), c.store.allowed()), (0, None));
        // The next start asks again.
        let next = Updates::new(Some(c.world.clone()), Some(c.store.clone()));
        assert!(next.asking);
    }

    #[test]
    fn a_no_is_kept_and_checking_by_hand_still_works() {
        let mut c = started(Fake::new(b"deb"), None);
        c.press("No");
        assert_eq!((c.calls().len(), c.store.allowed()), (0, Some(false)));
        let next = Updates::new(Some(c.world.clone()), Some(c.store.clone()));
        assert!(!next.asking && !next.automatic());
        let ctx = c.h.ctx.clone();
        c.h.app.act(Action::CheckUpdates, &ctx);
        c.settle();
        assert_eq!(c.calls(), ["latest"]);
        assert!(c.h.shows("Cadget 9.0.0 is there"));
        assert_eq!(c.store.allowed(), Some(false));
    }

    #[test]
    fn a_yes_looks_at_once_and_then_not_for_a_day() {
        let mut c = started(Fake::new(b"deb"), None);
        c.press("Yes, once a day");
        assert_eq!(c.calls(), ["latest"]);
        assert!(c.h.shows("Cadget 9.0.0 is there"));
        c.press("Later");
        assert!(!c.h.shows("9.0.0"));
        // Another start on the same day.
        c.h.app.updates = Updates::new(Some(c.world.clone()), Some(c.store.clone()));
        c.settle();
        assert_eq!(c.calls(), ["latest"]);
    }

    #[test]
    fn being_offline_is_only_told_to_who_asks() {
        let world = Fake::new(b"deb");
        *world.answer.lock().unwrap() = Err("no route".into());
        let mut c = started(world, Some(true));
        assert_eq!(c.calls(), ["latest"]);
        assert!(!c.h.app.updates.shown && !c.h.app.status.contains("no route"));
        let ctx = c.h.ctx.clone();
        c.h.app.act(Action::CheckUpdates, &ctx);
        c.settle();
        assert!(c.h.shows("could not look for a new version: no route"));
    }

    #[test]
    fn the_menu_turns_it_off_and_on() {
        let mut c = started(Fake::new(b"deb"), Some(true));
        let ctx = c.h.ctx.clone();
        c.h.app.act(Action::LookForUpdates, &ctx);
        assert_eq!(c.store.allowed(), Some(false));
        assert!(!c.h.app.updates.automatic());
        c.h.app.act(Action::LookForUpdates, &ctx);
        c.settle();
        assert_eq!(c.store.allowed(), Some(true));
        assert_eq!(c.calls(), ["latest"], "not twice a day");
    }

    #[test]
    fn a_link_is_all_there_is_without_an_installer() {
        let mut world = Fake::new(b"deb");
        world.installation = Installation::Other;
        let c = started(world, Some(true));
        assert!(c.h.shows("What is new, and all files"));
        assert!(!c.h.shows("Download ("));
    }

    /// An app whose download is ready to install.
    fn ready(world: Fake) -> Case {
        let mut c = started(world, Some(true));
        c.press("Download (1 MB)");
        c
    }

    fn file(c: &Case) -> PathBuf {
        match &c.h.app.updates.state {
            State::Ready(d) => d.file.clone(),
            _ => panic!("not ready: {:?}", c.h.texts),
        }
    }

    #[test]
    fn a_download_is_opened_and_cadget_closes() {
        let mut c = ready(Fake::new(b"deb"));
        assert!(c.h.shows("downloaded and checked"));
        let file = file(&c);
        assert_eq!(std::fs::read(&file).unwrap(), b"deb");
        assert!(!c.h.sent.contains(&Close));
        c.press("Close and install");
        assert_eq!(c.calls().last(), Some(&format!("open {}", file.display())));
        assert!(c.h.sent.contains(&Close));
        // The installer needs it until the new version runs.
        c.store.clean_up(&updates::current());
        assert!(file.exists());
        c.store.clean_up(&semver::Version::new(9, 0, 0));
        assert!(!file.parent().unwrap().exists());
    }

    #[test]
    fn unsaved_changes_are_asked_about_before_the_installer_opens() {
        let mut c = ready(Fake::new(b"deb"));
        let opened = |c: &Case| c.calls().iter().any(|c| c.starts_with("open"));
        let path = c._dir.path().join("part.cadget");
        c.h.app.session().save(Some(path)).unwrap();
        c.h.draw(0.0);
        c.press("Close and install");
        assert_eq!(c.h.app.unsaved, Some(Next::Install));
        assert!(!opened(&c));
        // Cancelled, it is still ready.
        c.h.key(Key::Escape);
        assert!(!opened(&c) && !c.h.sent.contains(&Close));
        file(&c);
        c.press("Close and install");
        c.press("Save");
        assert!(opened(&c) && c.h.sent.contains(&Close));
        assert!(!c.h.app.session().is_dirty());
    }

    #[test]
    fn an_installer_that_does_not_open_keeps_cadget_open() {
        let mut world = Fake::new(b"deb");
        world.refuses = Some("no program for it".into());
        let mut c = ready(world);
        let file = file(&c);
        c.press("Close and install");
        assert!(!c.h.sent.contains(&Close) && !c.h.app.quit);
        assert!(c.h.shows("did not open: no program for it"));
        assert!(!file.exists());
    }

    #[test]
    fn a_wrong_file_is_never_opened() {
        let world = Fake::new(b"deb");
        *world.file.lock().unwrap() = b"bad".to_vec();
        let c = ready(world);
        assert!(c.h.shows("It was deleted and not opened"));
        assert!(!c.calls().iter().any(|c| c.starts_with("open")));
    }

    #[test]
    fn closing_cadget_deletes_a_download_not_installed() {
        let mut c = ready(Fake::new(b"deb"));
        let file = file(&c);
        eframe::App::on_exit(&mut c.h.app);
        assert!(!file.parent().unwrap().exists());
    }
}
