//! Files dragged into the window on Wayland, which winit 0.30 does not
//! report (it does on X11, Windows and macOS). A thread listens to the
//! window's connection, see `wayland.rs`.

use std::collections::HashMap;
use std::ffi::OsString;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use eframe::egui;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::pipe::{PipeFlags, pipe_with};
use wayland_client::backend::ObjectId;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_data_device::{self, WlDataDevice};
use wayland_client::protocol::wl_data_device_manager::{DndAction, WlDataDeviceManager};
use wayland_client::protocol::wl_data_offer::{self, WlDataOffer};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::{self, WlSeat};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, delegate_noop, event_created_child,
};

use crate::wayland::{self, Error};

const FILES: &str = "text/uri-list";
/// How long the program the files come from may take to name them.
const PATIENCE: Duration = Duration::from_secs(3);

pub struct WaylandDrop {
    dropped: Receiver<Vec<PathBuf>>,
    hovering: Arc<AtomicBool>,
    _listener: wayland::Listener,
}

impl WaylandDrop {
    /// `None` if the window is not on Wayland.
    pub fn new(cc: &eframe::CreationContext<'_>) -> Option<Self> {
        let (tx, dropped) = channel();
        let hovering = Arc::new(AtomicBool::new(false));
        let mut listener = Listener {
            ctx: cc.egui_ctx.clone(),
            offers: HashMap::new(),
            drag: None,
            hovering: hovering.clone(),
            dropped: tx,
        };
        let listener = wayland::Listener::new(
            cc,
            "cadget file drop",
            "files cannot be dropped into the window",
            move |conn, stopped| listener.run(conn, stopped),
        )?;
        Some(WaylandDrop {
            dropped,
            hovering,
            _listener: listener,
        })
    }

    /// Whether files are held over the window.
    pub fn hovering(&self) -> bool {
        self.hovering.load(Ordering::Relaxed)
    }

    /// The files dropped since the last call.
    pub fn take(&mut self) -> Vec<PathBuf> {
        self.dropped.try_iter().flatten().collect()
    }
}

struct Listener {
    ctx: egui::Context,
    /// Offers the compositor announced, and whether they are files.
    offers: HashMap<ObjectId, bool>,
    /// The files held over the window.
    drag: Option<WlDataOffer>,
    hovering: Arc<AtomicBool>,
    dropped: Sender<Vec<PathBuf>>,
}

impl Listener {
    fn run(&mut self, conn: &Connection, stopped: &OwnedFd) -> Result<(), Error> {
        let (globals, mut queue) = registry_queue_init::<Self>(conn)?;
        let handle = queue.handle();
        // Version 3 is the first that knows of actions such as copying.
        let manager: WlDataDeviceManager = globals.bind(&handle, 3..=3, ())?;
        let seat: WlSeat = globals.bind(&handle, 1..=1, ())?;
        let device = manager.get_data_device(&seat, &handle, ());
        let result = wayland::dispatch(&mut queue, self, stopped);
        self.set_drag(None);
        device.release();
        let _ = conn.flush();
        result
    }

    fn set_drag(&mut self, offer: Option<WlDataOffer>) {
        self.hovering.store(offer.is_some(), Ordering::Relaxed);
        if let Some(old) = std::mem::replace(&mut self.drag, offer) {
            old.destroy();
        }
        self.ctx.request_repaint();
    }

    fn forget(&mut self, offer: WlDataOffer) {
        self.offers.remove(&offer.id());
        offer.destroy();
    }

    /// The files of `offer`, asked from the program they are dragged from.
    fn receive(&self, offer: &WlDataOffer, conn: &Connection) -> Result<Vec<PathBuf>, Error> {
        let (from, to) = pipe_with(PipeFlags::CLOEXEC)?;
        offer.receive(FILES.into(), to.as_fd());
        conn.flush()?;
        drop(to);
        let mut list = Vec::new();
        let mut part = [0; 4096];
        loop {
            let patience = Timespec::try_from(PATIENCE)?;
            if poll(&mut [PollFd::new(&from, PollFlags::IN)], Some(&patience))? == 0 {
                return Err("the files were not named in time".into());
            }
            match rustix::io::read(&from, &mut part)? {
                0 => return Ok(paths(&list)),
                n => list.extend_from_slice(&part[..n]),
            }
        }
    }
}

/// The local files in a `text/uri-list`.
fn paths(list: &[u8]) -> Vec<PathBuf> {
    list.split(|b| matches!(b, b'\r' | b'\n' | 0))
        .filter_map(|line| {
            let rest = line.strip_prefix(b"file://")?;
            // A host name may come before the path.
            let path = &rest[rest.iter().position(|b| *b == b'/')?..];
            let path: Vec<u8> = percent_encoding::percent_decode(path).collect();
            Some(PathBuf::from(OsString::from_vec(path)))
        })
        .collect()
}

impl Dispatch<WlDataDevice, ()> for Listener {
    fn event(
        state: &mut Self,
        _: &WlDataDevice,
        event: wl_data_device::Event,
        _: &(),
        conn: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_device::Event::DataOffer { id } => {
                state.offers.insert(id.id(), false);
            }
            wl_data_device::Event::Enter {
                serial,
                id: Some(offer),
                ..
            } => {
                if state.offers.remove(&offer.id()) == Some(true) {
                    offer.accept(serial, Some(FILES.into()));
                    offer.set_actions(DndAction::Copy, DndAction::Copy);
                    state.set_drag(Some(offer));
                } else {
                    offer.accept(serial, None);
                    offer.destroy();
                }
            }
            wl_data_device::Event::Leave => state.set_drag(None),
            wl_data_device::Event::Drop => {
                if let Some(offer) = &state.drag {
                    match state.receive(offer, conn) {
                        Ok(files) => {
                            offer.finish();
                            let _ = state.dropped.send(files);
                        }
                        Err(e) => eprintln!("dropped files: {e}"),
                    }
                }
                state.set_drag(None);
            }
            // The clipboard is not our business.
            wl_data_device::Event::Selection { id: Some(offer) } => state.forget(offer),
            _ => {}
        }
    }

    event_created_child!(Listener, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, ()),
    ]);
}

impl Dispatch<WlDataOffer, ()> for Listener {
    fn event(
        state: &mut Self,
        offer: &WlDataOffer,
        event: wl_data_offer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_data_offer::Event::Offer { mime_type } = event
            && mime_type == FILES
        {
            state.offers.insert(offer.id(), true);
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Listener {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlSeat, ()> for Listener {
    fn event(
        _: &mut Self,
        _: &WlSeat,
        _: wl_seat::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(Listener: WlDataDeviceManager);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_come_from_a_list_of_uris() {
        let list = b"# comment\r\nfile:///home/me/a%20b.stl\r\nfile://host/t/%C3%BC.stl\r\nhttps://x/y.stl\r\n";
        assert_eq!(
            paths(list),
            [PathBuf::from("/home/me/a b.stl"), "/t/ü.stl".into()]
        );
    }
}
