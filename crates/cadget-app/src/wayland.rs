//! Listening to the window's Wayland connection beside winit, for what winit
//! 0.30 does not report. Each listener is a thread with an event queue of its
//! own.

use std::os::fd::OwnedFd;
use std::thread::JoinHandle;

use eframe::wgpu::rwh::{HasDisplayHandle, RawDisplayHandle};
use rustix::event::{PollFd, PollFlags, poll};
use rustix::pipe::{PipeFlags, pipe_with};
use wayland_client::backend::{Backend, WaylandError};
use wayland_client::{Connection, EventQueue};

pub type Error = Box<dyn std::error::Error + Send + Sync>;

/// Runs until it is dropped, which must happen before the window's
/// connection closes.
pub struct Listener {
    /// Closing it ends the thread.
    stop: Option<OwnedFd>,
    thread: Option<JoinHandle<()>>,
}

impl Listener {
    /// Runs `run` in a thread called `name`; if it fails, the terminal says
    /// `trouble`. `None` if the window is not on Wayland.
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        name: &str,
        trouble: &'static str,
        run: impl FnOnce(&Connection, &OwnedFd) -> Result<(), Error> + Send + 'static,
    ) -> Option<Self> {
        let RawDisplayHandle::Wayland(handle) = cc.display_handle().ok()?.as_raw() else {
            return None;
        };
        // SAFETY: the display is the window's, which outlives the app and so
        // the thread: dropping `self` waits for it.
        let backend = unsafe { Backend::from_foreign_display(handle.display.as_ptr().cast()) };
        let conn = Connection::from_backend(backend);
        let (stopped, stop) = pipe_with(PipeFlags::CLOEXEC).ok()?;
        let thread = std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                if let Err(e) = run(&conn, &stopped) {
                    eprintln!("{trouble}: {e}");
                }
            })
            .ok()?;
        Some(Listener {
            stop: Some(stop),
            thread: Some(thread),
        })
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Passes the events of `queue` to `state` until `stopped` closes.
pub fn dispatch<S>(
    queue: &mut EventQueue<S>,
    state: &mut S,
    stopped: &OwnedFd,
) -> Result<(), Error> {
    loop {
        queue.dispatch_pending(state)?;
        queue.flush()?;
        let Some(events) = queue.prepare_read() else {
            continue;
        };
        let fd = events.connection_fd();
        let mut fds = [
            PollFd::new(&fd, PollFlags::IN),
            PollFd::new(stopped, PollFlags::IN),
        ];
        match poll(&mut fds, None) {
            Err(rustix::io::Errno::INTR) => continue,
            r => r?,
        };
        let [on_display, on_stop] = [fds[0].revents(), fds[1].revents()];
        if !on_stop.is_empty() {
            return Ok(());
        }
        if !on_display.is_empty() {
            // Another thread may have been faster: then there is nothing left to read.
            match events.read() {
                Err(WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                r => {
                    r?;
                }
            }
        }
    }
}
