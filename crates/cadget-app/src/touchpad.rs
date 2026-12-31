//! Two fingers on a touchpad that pull apart or turn around each other.
//! winit 0.30 reports that only on macOS, so Cadget asks the system itself:
//! Wayland tells how far they came, Windows only where each finger is.
//! Two fingers that move side by side arrive as a wheel, everywhere.

// The fingers themselves are only seen on Windows; elsewhere the tests use them.
#[cfg_attr(not(windows), cfg(test))]
mod fingers;
#[cfg(target_os = "linux")]
mod wayland;
#[cfg(windows)]
mod windows;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use eframe::egui;

/// A step of a gesture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gesture {
    /// The fingers are this many times as far apart as before.
    Zoom(f64),
    /// They turned by this angle in radians, clockwise.
    Turn(f64),
}

/// The gestures of the window's touchpad, while it is switched on.
#[derive(Default)]
pub struct Touchpad {
    shared: Arc<Shared>,
    #[cfg(target_os = "linux")]
    _listener: Option<crate::wayland::Listener>,
}

#[derive(Default)]
struct Shared {
    on: AtomicBool,
    gestures: Mutex<Vec<Gesture>>,
    /// Set once there is a window.
    ctx: OnceLock<egui::Context>,
    #[cfg(windows)]
    reader: Mutex<windows::Reader>,
}

impl Shared {
    fn on(&self) -> bool {
        self.on.load(Ordering::Relaxed)
    }

    // Other systems have nothing that calls it.
    #[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
    fn push(&self, gesture: Gesture) {
        if !self.on() {
            return;
        }
        self.gestures.lock().unwrap().push(gesture);
        if let Some(ctx) = self.ctx.get() {
            ctx.request_repaint();
        }
    }
}

impl Touchpad {
    /// Before the window: what has to be told to the event loop.
    pub fn prepare(&self, _options: &mut eframe::NativeOptions) {
        #[cfg(windows)]
        windows::prepare(&self.shared, _options);
    }

    /// Starts to listen, once there is a window.
    pub fn listen(&mut self, cc: &eframe::CreationContext<'_>) {
        let _ = self.shared.ctx.set(cc.egui_ctx.clone());
        #[cfg(target_os = "linux")]
        {
            self._listener = wayland::listen(cc, self.shared.clone());
        }
        #[cfg(windows)]
        windows::listen(cc);
    }

    /// Takes the gestures since the last call; keeps none while not `on`.
    pub fn take(&self, on: bool) -> Vec<Gesture> {
        self.shared.on.store(on, Ordering::Relaxed);
        let gestures = std::mem::take(&mut *self.shared.gestures.lock().unwrap());
        if on { gestures } else { Vec::new() }
    }

    /// Whether the wheel only repeats a gesture: Windows also makes steps of
    /// the wheel with Ctrl out of fingers that pull apart.
    pub fn repeats_as_wheel(&self) -> bool {
        #[cfg(windows)]
        return self.shared.reader.lock().unwrap().busy();
        #[cfg(not(windows))]
        false
    }

    #[cfg(test)]
    pub fn pretend(&self, gesture: Gesture) {
        self.shared.push(gesture);
    }
}

/// Tells pulling apart from turning. Fingers always do a little of both, so
/// what they do more at first is what the gesture does until they lift.
#[derive(Default)]
struct Twist {
    /// Whether it turns, once that is clear.
    turns: Option<bool>,
    /// How far the gesture had come: logarithm of the distance, and angle.
    last: [f64; 2],
}

impl Twist {
    /// Below this no gesture is clear: 4 % farther apart, or 2.3°.
    const CLEAR: f64 = 0.04;

    /// The next step of fingers that are now `ratio` times as far apart as at
    /// the start and have turned by `angle`.
    fn step(&mut self, ratio: f64, angle: f64) -> Option<Gesture> {
        let now = [ratio.max(1e-3).ln(), angle];
        let last = std::mem::replace(&mut self.last, now);
        match self.turns {
            // The way until here is not made up for: that would be a jump.
            None => {
                if now[0].abs().max(now[1].abs()) >= Self::CLEAR {
                    self.turns = Some(now[1].abs() > now[0].abs());
                }
                None
            }
            Some(true) => Some(Gesture::Turn(now[1] - last[1])),
            Some(false) => Some(Gesture::Zoom((now[0] - last[0]).exp())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// All steps together: how often farther apart, and the angle in degrees.
    fn sum(updates: &[(f64, f64)]) -> (f64, f64) {
        let (mut twist, mut angle) = (Twist::default(), 0.0);
        let mut sum = (1.0, 0.0);
        for (ratio, degrees) in updates {
            angle += degrees.to_radians();
            match twist.step(*ratio, angle) {
                Some(Gesture::Zoom(z)) => sum.0 *= z,
                Some(Gesture::Turn(t)) => sum.1 += t.to_degrees(),
                None => {}
            }
        }
        sum
    }

    /// Starts of gestures as Hyprland reported them.
    #[test]
    fn pulling_apart_and_turning_are_told_apart() {
        let apart = sum(&[(1.12, -1.1), (1.19, -0.5), (1.25, 0.0), (1.31, 0.0)]);
        assert!((apart.0 - 1.31 / 1.12).abs() < 1e-9 && apart.1 == 0.0);
        let together = sum(&[(0.95, 0.0), (0.92, 0.5), (0.9, 0.1), (0.87, 0.3)]);
        assert!((together.0 - 0.87 / 0.95).abs() < 1e-9 && together.1 == 0.0);
        let turned = sum(&[(0.98, -1.8), (0.97, -1.8), (0.96, -2.2), (0.96, -1.9)]);
        assert!(turned.0 == 1.0 && turned.1 < -3.0, "{turned:?}");
    }

    #[test]
    fn nothing_is_kept_while_it_is_off() {
        let touchpad = Touchpad::default();
        touchpad.pretend(Gesture::Turn(1.0));
        assert_eq!(touchpad.take(true), []);
        touchpad.pretend(Gesture::Turn(1.0));
        assert_eq!(touchpad.take(true), [Gesture::Turn(1.0)]);
        assert_eq!(touchpad.take(true), []);
    }
}
