//! Reads a gesture from where the fingers are.

use std::collections::BTreeMap;

use super::{Gesture, Twist};

/// How far the fingers move, in mm, until it is clear that they pull apart or
/// turn, and that they do not.
const TWISTS: f64 = 2.0;
const SCROLLS: f64 = 3.0;

/// The fingers on the touchpad by number, x to the right and y down, in mm.
pub type Points = BTreeMap<u32, [f64; 2]>;

#[derive(Default)]
pub struct Fingers {
    pair: Option<Pair>,
}

struct Pair {
    ids: [u32; 2],
    /// At the start: distance, direction and middle.
    distance: f64,
    middle: [f64; 2],
    /// The direction now, and the angle turned since the start.
    direction: f64,
    angle: f64,
    kind: Kind,
}

enum Kind {
    Unclear,
    /// The system makes a wheel of it.
    Scrolls,
    Twists(Twist),
}

impl Fingers {
    /// Whether the fingers pull apart or turn.
    pub fn twisting(&self) -> bool {
        matches!(&self.pair, Some(p) if matches!(p.kind, Kind::Twists(_)))
    }

    /// Takes where all fingers are now.
    pub fn moved(&mut self, points: &Points) -> Option<Gesture> {
        let mut fingers = points.iter();
        let (Some((&i, a)), Some((&j, b)), None) = (fingers.next(), fingers.next(), fingers.next())
        else {
            self.pair = None;
            return None;
        };
        let across = [b[0] - a[0], b[1] - a[1]];
        let distance = across[0].hypot(across[1]).max(1.0);
        let direction = across[1].atan2(across[0]);
        let middle = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
        let pair = match &mut self.pair {
            Some(pair) if pair.ids == [i, j] => pair,
            other => {
                *other = Some(Pair {
                    ids: [i, j],
                    distance,
                    middle,
                    direction,
                    angle: 0.0,
                    kind: Kind::Unclear,
                });
                return None;
            }
        };
        let turned = direction - std::mem::replace(&mut pair.direction, direction);
        pair.angle += (turned + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU)
            - std::f64::consts::PI;
        if matches!(pair.kind, Kind::Unclear) {
            let twisted = (distance - pair.distance)
                .abs()
                .max(pair.angle.abs() * pair.distance);
            let moved = (middle[0] - pair.middle[0]).hypot(middle[1] - pair.middle[1]);
            if twisted >= TWISTS && twisted > moved {
                pair.kind = Kind::Twists(Twist::default());
            } else if moved >= SCROLLS && moved > twisted {
                pair.kind = Kind::Scrolls;
            }
        }
        match &mut pair.kind {
            Kind::Twists(twist) => twist.step(distance / pair.distance, pair.angle),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Gestures recorded from a precision touchpad on Windows: what was done,
    /// then x and y of both fingers in 0.1 mm, frame by frame.
    const RECORDED: &str = include_str!("recorded.txt");

    #[test]
    fn recorded_gestures_are_recognized() {
        let mut fingers = Fingers::default();
        let (mut name, mut zoom, mut turn, mut count) = ("", 1.0, 0.0_f64, 0);
        let check = |name: &str, zoom: f64, turn: f64, twisting: bool, n: usize| {
            let far = !(0.7..1.5).contains(&zoom);
            let (zooms, turns) = match name {
                "zoom" => (true, false),
                "turn" => (false, true),
                _ => (false, false),
            };
            assert_eq!(
                (far, turn.abs() > 0.35, twisting),
                (zooms, turns, zooms || turns),
                "{name} {n}: {zoom} {turn}"
            );
            assert!(zooms || zoom == 1.0, "{name} {n}: {zoom}");
            assert!(turns || turn == 0.0, "{name} {n}: {turn}");
        };
        for line in RECORDED.lines() {
            if line.starts_with(char::is_alphabetic) {
                if count > 0 {
                    check(name, zoom, turn, fingers.twisting(), count);
                }
                fingers.moved(&Points::new());
                assert!(!fingers.twisting());
                (name, zoom, turn, count) = (line, 1.0, 0.0, count + 1);
                continue;
            }
            let v: Vec<f64> = (line.split(' '))
                .map(|n| n.parse::<f64>().unwrap() / 10.0)
                .collect();
            let points = Points::from([(0, [v[0], v[1]]), (1, [v[2], v[3]])]);
            match fingers.moved(&points) {
                Some(Gesture::Zoom(z)) => zoom *= z,
                Some(Gesture::Turn(t)) => turn += t,
                None => {}
            }
        }
        check(name, zoom, turn, fingers.twisting(), count);
        assert!(count > 15);
    }

    #[test]
    fn turning_goes_clockwise_and_past_half_a_turn() {
        let mut fingers = Fingers::default();
        let mut turn = 0.0;
        for i in 0..=100 {
            let a = f64::from(i) * 0.05;
            let at = |s: f64| [50.0 + s * 15.0 * a.cos(), 40.0 + s * 15.0 * a.sin()];
            let points = Points::from([(3, at(1.0)), (4, at(-1.0))]);
            if let Some(Gesture::Turn(t)) = fingers.moved(&points) {
                turn += t;
            }
        }
        assert!((4.7..5.0).contains(&turn), "{turn}");
    }

    #[test]
    fn a_third_finger_ends_it() {
        let mut fingers = Fingers::default();
        let mut points = Points::from([(0, [10.0, 10.0]), (1, [30.0, 10.0])]);
        fingers.moved(&points);
        points.insert(1, [40.0, 10.0]);
        fingers.moved(&points);
        assert!(fingers.twisting());
        points.insert(2, [50.0, 10.0]);
        assert_eq!(fingers.moved(&points), None);
        assert!(!fingers.twisting());
    }
}
