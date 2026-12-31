//! Gestures the compositor recognizes (`zwp_pointer_gestures_v1`).

use std::os::fd::OwnedFd;
use std::sync::Arc;

use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_pointer::WlPointer;
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::{self, WlSeat};
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::wp::pointer_gestures::zv1::client::zwp_pointer_gesture_pinch_v1::{
    Event, ZwpPointerGesturePinchV1,
};
use wayland_protocols::wp::pointer_gestures::zv1::client::zwp_pointer_gestures_v1::ZwpPointerGesturesV1;

use super::{Shared, Twist};
use crate::wayland::{self, Error};

/// `None` if the window is not on Wayland.
pub fn listen(cc: &eframe::CreationContext<'_>, shared: Arc<Shared>) -> Option<wayland::Listener> {
    wayland::Listener::new(
        cc,
        "cadget touchpad",
        "pinching on a touchpad does nothing",
        move |conn, stopped| run(conn, stopped, shared),
    )
}

fn run(conn: &Connection, stopped: &OwnedFd, shared: Arc<Shared>) -> Result<(), Error> {
    let (globals, mut queue) = registry_queue_init::<Pinches>(conn)?;
    let handle = queue.handle();
    let mut pinches = Pinches {
        gestures: globals.bind(&handle, 1..=1, ())?,
        pointer: None,
        shared,
        twist: None,
        angle: 0.0,
    };
    let _seat: WlSeat = globals.bind(&handle, 1..=5, ())?;
    let result = wayland::dispatch(&mut queue, &mut pinches, stopped);
    pinches.set_pointer(None);
    let _ = conn.flush();
    result
}

struct Pinches {
    gestures: ZwpPointerGesturesV1,
    /// While the seat has a pointer; a touchpad can be plugged in later.
    pointer: Option<(WlPointer, ZwpPointerGesturePinchV1)>,
    shared: Arc<Shared>,
    /// While two fingers are at it, and the angle in degrees since they began.
    twist: Option<Twist>,
    angle: f64,
}

impl Pinches {
    fn set_pointer(&mut self, new: Option<(WlPointer, ZwpPointerGesturePinchV1)>) {
        self.twist = None;
        if let Some((pointer, pinch)) = std::mem::replace(&mut self.pointer, new) {
            pinch.destroy();
            if wayland_client::Proxy::version(&pointer) >= 3 {
                pointer.release();
            }
        }
    }
}

impl Dispatch<WlSeat, ()> for Pinches {
    fn event(
        state: &mut Self,
        seat: &WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        handle: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(has),
        } = event
        {
            let has = has.contains(wl_seat::Capability::Pointer);
            if has && state.pointer.is_none() {
                let pointer = seat.get_pointer(handle, ());
                let pinch = state.gestures.get_pinch_gesture(&pointer, handle, ());
                state.set_pointer(Some((pointer, pinch)));
            } else if !has {
                state.set_pointer(None);
            }
        }
    }
}

impl Dispatch<ZwpPointerGesturePinchV1, ()> for Pinches {
    fn event(
        state: &mut Self,
        _: &ZwpPointerGesturePinchV1,
        event: Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            Event::Begin { fingers, .. } => {
                state.twist = (fingers == 2).then(Twist::default);
                state.angle = 0.0;
            }
            // The scale counts from the start, the angle from the last update.
            Event::Update {
                scale, rotation, ..
            } => {
                state.angle += rotation;
                let step = (state.twist.as_mut())
                    .and_then(|twist| twist.step(scale, state.angle.to_radians()));
                if let Some(gesture) = step {
                    state.shared.push(gesture);
                }
            }
            Event::End { .. } => state.twist = None,
            _ => {}
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Pinches {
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

delegate_noop!(Pinches: ZwpPointerGesturesV1);
delegate_noop!(Pinches: ignore WlPointer);
