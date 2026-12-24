//! File dialogs that leave the window alive. The dialog runs beside the
//! event loop, so the desktop never takes the app for frozen while the user
//! looks for a folder.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use cadget_io::TriangleMesh;
use eframe::egui;

/// What goes on once unsaved changes are saved or given up.
#[derive(Clone, Debug, PartialEq)]
pub enum Next {
    /// Open this project.
    Open(PathBuf),
    /// Close the window.
    Quit,
}

/// What the file is for.
pub enum Purpose {
    Open,
    /// Saves the project, then goes on with what waited for that.
    Save(Option<Next>),
    Import,
    /// Exports the model as it was when the user asked for it.
    Export(TriangleMesh),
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
        let project = |d: rfd::AsyncFileDialog| d.add_filter("Cadget project", &["cadget"]);
        let stl = |d: rfd::AsyncFileDialog| d.add_filter("STL", &["stl"]);
        // macOS wants the dialog made here; waiting for it can happen anywhere.
        match &purpose {
            Purpose::Open => Self::wait(purpose, one(project(dialog).pick_file())),
            Purpose::Import => Self::wait(purpose, many(stl(dialog).pick_files())),
            Purpose::Save(_) => Self::wait(
                purpose,
                one(project(dialog).set_file_name("part.cadget").save_file()),
            ),
            Purpose::Export(_) => {
                let choice = stl(dialog).set_file_name("part.stl").save_file();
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
