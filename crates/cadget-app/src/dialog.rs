//! File dialogs that leave the window alive. The dialog runs beside the
//! event loop, so the desktop never takes the app for frozen while the user
//! looks for a folder.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use cadget_core::Scene;
use eframe::egui;

use crate::lang::tr;

/// What goes on once unsaved changes are saved or given up.
#[derive(Clone, Debug, PartialEq)]
pub enum Next {
    /// Open this project.
    Open(PathBuf),
    /// Start a new project.
    New,
    /// Close the window.
    Quit,
    /// Open the installer of a new version, then close the window.
    Install,
}

/// What the file is for.
pub enum Purpose {
    Open,
    /// Saves the project, then goes on with what waited for that.
    Save(Option<Next>),
    Import,
    /// Exports the model as it was when the user asked for it.
    /// `format` is the one offered first.
    Export {
        scene: Box<Scene>,
        format: ExportFormat,
    },
}

/// The file formats of an export.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum ExportFormat {
    #[default]
    ThreeMf,
    Stl,
}

impl ExportFormat {
    /// The extension of its files, also its name in the settings.
    pub fn extension(self) -> &'static str {
        match self {
            ExportFormat::ThreeMf => "3mf",
            ExportFormat::Stl => "stl",
        }
    }

    pub fn parse(extension: &str) -> Option<Self> {
        [ExportFormat::ThreeMf, ExportFormat::Stl]
            .into_iter()
            .find(|f| extension.eq_ignore_ascii_case(f.extension()))
    }

    fn other(self) -> Self {
        match self {
            ExportFormat::ThreeMf => ExportFormat::Stl,
            ExportFormat::Stl => ExportFormat::ThreeMf,
        }
    }

    /// The format the user means by `path`. The dialogs do not tell which
    /// filter was chosen, so the extension decides; `None` if it says nothing.
    pub fn of(path: &Path) -> Option<Self> {
        Self::parse(path.extension()?.to_str()?)
    }
}

/// A dialog on screen.
pub struct FileDialog {
    purpose: Purpose,
    /// The files chosen, none if the dialog was cancelled.
    answer: Receiver<Vec<PathBuf>>,
}

impl FileDialog {
    /// Opens the dialog on top of the window behind `frame`. Call on the main thread.
    pub fn show(purpose: Purpose, frame: &eframe::Frame) -> Self {
        let dialog = rfd::AsyncFileDialog::new().set_parent(frame);
        let project = |d: rfd::AsyncFileDialog| d.add_filter(tr!("Cadget project"), &["cadget"]);
        let models = |d: rfd::AsyncFileDialog| d.add_filter("3MF, STL", &["3mf", "stl"]);
        // macOS wants the dialog made here; waiting for it can happen anywhere.
        match &purpose {
            Purpose::Open => Self::wait(purpose, one(project(dialog).pick_file())),
            Purpose::Import => Self::wait(purpose, many(models(dialog).pick_files())),
            Purpose::Save(_) => Self::wait(
                purpose,
                one(project(dialog).set_file_name("part.cadget").save_file()),
            ),
            Purpose::Export { format, .. } => {
                let choice = [*format, format.other()]
                    .into_iter()
                    .fold(dialog, |d, f| {
                        let ext = f.extension();
                        d.add_filter(
                            tr!(
                                "{format} (name.{ext})",
                                format = ext.to_uppercase(),
                                ext = ext
                            ),
                            &[ext],
                        )
                    })
                    .set_file_name(format!("part.{}", format.extension()))
                    .save_file();
                Self::wait(purpose, one(choice))
            }
        }
    }

    fn wait(purpose: Purpose, choice: impl Future<Output = Vec<PathBuf>> + Send + 'static) -> Self {
        let (tx, answer) = channel();
        std::thread::Builder::new()
            .name("cadget file dialog".into())
            .spawn(move || {
                let _ = tx.send(pollster::block_on(choice));
            })
            .expect("spawn a thread");
        FileDialog { purpose, answer }
    }

    /// Once per frame: the dialog itself while it is open, else the files
    /// chosen, none if it was cancelled.
    pub fn poll(self, ctx: &egui::Context) -> Result<(Purpose, Vec<PathBuf>), Self> {
        match self.answer.try_recv() {
            Ok(paths) => Ok((self.purpose, paths)),
            Err(TryRecvError::Disconnected) => Ok((self.purpose, Vec::new())),
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(50));
                Err(self)
            }
        }
    }
}

async fn one(choice: impl Future<Output = Option<rfd::FileHandle>>) -> Vec<PathBuf> {
    many(async { choice.await.map(|f| vec![f]) }).await
}

async fn many(choice: impl Future<Output = Option<Vec<rfd::FileHandle>>>) -> Vec<PathBuf> {
    let files = choice.await.unwrap_or_default();
    files.iter().map(|f| f.path().to_path_buf()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_extension_tells_the_format() {
        let of = |p: &str| ExportFormat::of(Path::new(p));
        assert_eq!(of("/a.stl/part.3mf"), Some(ExportFormat::ThreeMf));
        assert_eq!(of("part.3MF"), Some(ExportFormat::ThreeMf));
        assert_eq!(of("part.3mf.Stl"), Some(ExportFormat::Stl));
        for other in ["part", "/a.stl/part", "part v1.2", ".stl", "part."] {
            assert_eq!(of(other), None, "{other}");
        }
    }

    #[test]
    fn a_dialog_is_waited_for_without_blocking() {
        let ctx = egui::Context::default();
        let (close, closed) = channel::<()>();
        let choice = async move {
            closed.recv().unwrap();
            Vec::new()
        };
        let open = FileDialog::wait(Purpose::Save(None), choice);
        let Err(mut open) = open.poll(&ctx) else {
            panic!("still open");
        };
        close.send(()).unwrap();
        loop {
            match open.poll(&ctx) {
                Ok((purpose, paths)) => {
                    assert!(matches!(purpose, Purpose::Save(None)) && paths.is_empty());
                    break;
                }
                Err(d) => open = d,
            }
            std::thread::yield_now();
        }
    }
}
