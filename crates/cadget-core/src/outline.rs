//! The flat outlines that come with Cadget as templates: shapes for screws,
//! nuts, cases and shafts, each from a few sizes.

use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI, SQRT_2, TAU};

use glam::DVec2;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::draw::default_circle_segments;
use crate::tolerance::{DISPLAY_PRECISION, MERGE_TOLERANCE};

/// A flat outline and its sizes in mm. Widths run along the outline's x axis, lengths
/// along its y axis; arcs are polygons within the 0.01 mm chord tolerance.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "shape", rename_all = "snake_case")]
pub enum Outline {
    /// For nuts and screw heads. Two of its sides lie across the y axis.
    Hexagon {
        /// Width across flats, as for a wrench: 10 for an M6 nut.
        across_flats: f64,
    },
    /// A slot with round ends, for screws that can be shifted.
    Slot {
        width: f64,
        /// From end to end, along y; at least the width.
        length: f64,
    },
    /// For cases and lids.
    RoundedRectangle {
        width: f64,
        length: f64,
        /// Radius of the corners, at most half of the shorter side; 0 leaves them sharp.
        radius: f64,
    },
    /// A circle with a tip at 45° towards +y, for horizontal holes that print without
    /// supports when the tip points up. Its middle is that of the circle.
    Teardrop {
        /// Of the circle.
        diameter: f64,
    },
    /// Hangs a part on a screw: the head goes through a circle, the shaft up a slot towards
    /// +y. Its middle is that of the circle.
    Keyhole {
        /// Diameter of the circle for the screw's head.
        head: f64,
        /// Width of the slot for its shaft, less than `head`.
        slot: f64,
        /// How far the screw slides: from the middle of the circle to where its middle ends up.
        length: f64,
    },
    /// A circle with a flat side towards +y, for motor shafts and knobs. Its middle is that
    /// of the circle.
    DShape {
        diameter: f64,
        /// From the flat side to the round one opposite, less than `diameter`.
        flat: f64,
    },
}

/// Why there is no outline with some sizes.
#[derive(Clone, Copy, Debug, PartialEq, thiserror::Error)]
pub enum OutlineError {
    #[error("{0} must be at least {DISPLAY_PRECISION} mm")]
    TooSmall(&'static str),
    #[error("{0} is too large")]
    TooLarge(&'static str),
    #[error("length must be at least the width, {width} mm")]
    ShorterThanWide { width: f64 },
    #[error("radius must be between 0 and half of the shorter side, {most} mm")]
    Radius { most: f64 },
    #[error("slot must be narrower than the head, {head} mm")]
    SlotTooWide { head: f64 },
    #[error("length must be at least {least:.2} mm, so that the slot leaves the circle")]
    SlotTooShort { least: f64 },
    #[error("flat must be less than the diameter, {diameter} mm")]
    FlatTooLarge { diameter: f64 },
}

/// No size may be larger, so that no coordinate overflows: a kilometre.
const LARGEST: f64 = 1e6;

impl Outline {
    /// All outlines, in common sizes.
    pub const ALL: [Outline; 6] = [
        Outline::Hexagon { across_flats: 10.0 },
        Outline::Slot {
            width: 4.5,
            length: 15.0,
        },
        Outline::RoundedRectangle {
            width: 40.0,
            length: 30.0,
            radius: 3.0,
        },
        Outline::Teardrop { diameter: 5.0 },
        Outline::Keyhole {
            head: 9.0,
            slot: 4.5,
            length: 10.0,
        },
        Outline::DShape {
            diameter: 5.0,
            flat: 4.5,
        },
    ];

    /// The sizes by name, in the order they are typed.
    pub fn sizes(&self) -> Vec<(&'static str, f64)> {
        match *self {
            Outline::Hexagon { across_flats } => vec![("across_flats", across_flats)],
            Outline::Slot { width, length } => vec![("width", width), ("length", length)],
            Outline::RoundedRectangle {
                width,
                length,
                radius,
            } => vec![("width", width), ("length", length), ("radius", radius)],
            Outline::Teardrop { diameter } => vec![("diameter", diameter)],
            Outline::Keyhole { head, slot, length } => {
                vec![("head", head), ("slot", slot), ("length", length)]
            }
            Outline::DShape { diameter, flat } => vec![("diameter", diameter), ("flat", flat)],
        }
    }

    /// The same shape with other sizes, in the order of [`Self::sizes`];
    /// `None` if there are more or fewer of them.
    pub fn with_sizes(&self, sizes: &[f64]) -> Option<Outline> {
        Some(match (self, sizes) {
            (Outline::Hexagon { .. }, &[across_flats]) => Outline::Hexagon { across_flats },
            (Outline::Slot { .. }, &[width, length]) => Outline::Slot { width, length },
            (Outline::RoundedRectangle { .. }, &[width, length, radius]) => {
                Outline::RoundedRectangle {
                    width,
                    length,
                    radius,
                }
            }
            (Outline::Teardrop { .. }, &[diameter]) => Outline::Teardrop { diameter },
            (Outline::Keyhole { .. }, &[head, slot, length]) => {
                Outline::Keyhole { head, slot, length }
            }
            (Outline::DShape { .. }, &[diameter, flat]) => Outline::DShape { diameter, flat },
            _ => return None,
        })
    }

    /// How far it reaches from its middle along y; there the mouse pulls it.
    pub fn reach(&self) -> f64 {
        match *self {
            Outline::Hexagon { across_flats } => across_flats / 2.0,
            Outline::Slot { length, .. } | Outline::RoundedRectangle { length, .. } => length / 2.0,
            Outline::Teardrop { diameter } => diameter / 2.0 * SQRT_2,
            Outline::Keyhole { slot, length, .. } => length + slot / 2.0,
            Outline::DShape { diameter, flat } => flat - diameter / 2.0,
        }
    }

    /// Its corners, counter-clockwise around its middle at the origin.
    pub fn points(&self) -> Result<Vec<DVec2>, OutlineError> {
        self.check()?;
        let mut out = Vec::new();
        match *self {
            Outline::Hexagon { across_flats } => {
                let r = across_flats / 3f64.sqrt();
                out.extend((0..6).map(|i| DVec2::from_angle(TAU * i as f64 / 6.0) * r));
            }
            Outline::Slot { width, length } => {
                rounded_rectangle(&mut out, width, length, width / 2.0)
            }
            Outline::RoundedRectangle {
                width,
                length,
                radius,
            } => rounded_rectangle(&mut out, width, length, radius),
            Outline::Teardrop { diameter } => {
                let r = diameter / 2.0;
                arc(&mut out, DVec2::ZERO, r, 3.0 * FRAC_PI_4, TAU + FRAC_PI_4);
                out.push(DVec2::new(0.0, r * SQRT_2));
            }
            Outline::Keyhole { head, slot, length } => {
                let (r, w) = (head / 2.0, slot / 2.0);
                let half = (w / r).asin();
                arc(&mut out, DVec2::new(0.0, length), w, 0.0, PI);
                arc(
                    &mut out,
                    DVec2::ZERO,
                    r,
                    FRAC_PI_2 + half,
                    TAU + FRAC_PI_2 - half,
                );
            }
            Outline::DShape { diameter, flat } => {
                let r = diameter / 2.0;
                let half = ((flat - r) / r).clamp(-1.0, 1.0).acos();
                arc(
                    &mut out,
                    DVec2::ZERO,
                    r,
                    FRAC_PI_2 + half,
                    TAU + FRAC_PI_2 - half,
                );
            }
        }
        // Where arcs meet without a side between them.
        out.dedup_by(|a, b| a.distance(*b) < MERGE_TOLERANCE);
        while out.len() > 1 && out[0].distance(out[out.len() - 1]) < MERGE_TOLERANCE {
            out.pop();
        }
        Ok(out)
    }

    fn check(&self) -> Result<(), OutlineError> {
        for (name, size) in self.sizes() {
            // Written so that NaN fails.
            if !(size >= DISPLAY_PRECISION || name == "radius" && size >= 0.0) {
                return Err(match name {
                    "radius" => OutlineError::Radius {
                        most: self.largest_radius(),
                    },
                    _ => OutlineError::TooSmall(name),
                });
            }
            if size > LARGEST {
                return Err(OutlineError::TooLarge(name));
            }
        }
        match *self {
            Outline::Slot { width, length } if length < width => {
                Err(OutlineError::ShorterThanWide { width })
            }
            Outline::RoundedRectangle { radius, .. } if radius > self.largest_radius() => {
                Err(OutlineError::Radius {
                    most: self.largest_radius(),
                })
            }
            Outline::Keyhole { head, slot, .. } if slot >= head => {
                Err(OutlineError::SlotTooWide { head })
            }
            Outline::Keyhole { head, slot, length } => {
                // Where the sides of the slot meet the circle.
                let least = ((head * head - slot * slot) / 4.0).sqrt();
                match length < least {
                    true => Err(OutlineError::SlotTooShort { least }),
                    false => Ok(()),
                }
            }
            Outline::DShape { diameter, flat } if flat >= diameter => {
                Err(OutlineError::FlatTooLarge { diameter })
            }
            _ => Ok(()),
        }
    }

    fn largest_radius(&self) -> f64 {
        match *self {
            Outline::RoundedRectangle { width, length, .. } => width.min(length) / 2.0,
            _ => 0.0,
        }
    }
}

/// Adds the arc from `start` to `end` (radians), both ends included, in
/// steps no wider than those of a whole circle.
fn arc(out: &mut Vec<DVec2>, center: DVec2, radius: f64, start: f64, end: f64) {
    let step = TAU / f64::from(default_circle_segments(radius));
    let steps = ((end - start) / step - 1e-9).ceil().max(1.0) as u32;
    out.extend((0..=steps).map(|i| {
        let angle = start + (end - start) * f64::from(i) / f64::from(steps);
        center + DVec2::from_angle(angle) * radius
    }));
}

fn rounded_rectangle(out: &mut Vec<DVec2>, width: f64, length: f64, radius: f64) {
    let corner = DVec2::new(width / 2.0, length / 2.0);
    for (i, side) in [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)]
        .into_iter()
        .enumerate()
    {
        let side = DVec2::from(side);
        if radius < MERGE_TOLERANCE {
            out.push(corner * side);
        } else {
            let start = FRAC_PI_2 * i as f64;
            let center = (corner - DVec2::splat(radius)) * side;
            arc(out, center, radius, start, start + FRAC_PI_2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tolerance::CHORD_TOLERANCE;
    use crate::triangulate::{point_segment_distance, signed_area2};

    fn bounds(o: Outline) -> (DVec2, DVec2) {
        let points = o.points().unwrap();
        let fold = |f: fn(DVec2, DVec2) -> DVec2| points.iter().copied().reduce(f).unwrap();
        (fold(DVec2::min), fold(DVec2::max))
    }

    fn near(a: DVec2, b: DVec2) -> bool {
        a.abs_diff_eq(b, 2.0 * CHORD_TOLERANCE) // at both ends
    }

    #[test]
    fn sizes_are_what_a_caliper_measures() {
        let size = |o: Outline| {
            let (lo, hi) = bounds(o);
            hi - lo
        };
        let [hexagon, slot, rectangle, teardrop, keyhole, d] = Outline::ALL;
        assert!((size(hexagon).y - 10.0).abs() < 1e-9);
        assert!(near(size(slot), DVec2::new(4.5, 15.0)));
        assert!(near(size(rectangle), DVec2::new(40.0, 30.0)));
        assert!(near(bounds(teardrop).1, DVec2::new(2.5, 2.5 * SQRT_2)));
        assert!(near(bounds(keyhole).0, DVec2::splat(-4.5)));
        assert!(near(bounds(keyhole).1, DVec2::new(4.5, 12.25)));
        assert!(near(size(d), DVec2::new(5.0, 4.5)));
        for o in Outline::ALL {
            assert!((bounds(o).1.y - o.reach()).abs() < CHORD_TOLERANCE, "{o:?}");
        }
    }

    #[test]
    fn arcs_keep_to_the_chord_tolerance() {
        let slot = Outline::Slot {
            width: 60.0,
            length: 90.0,
        };
        let points = slot.points().unwrap();
        for a in 0..1000 {
            let on_end = DVec2::new(0.0, 15.0) + DVec2::from_angle(PI * a as f64 / 1000.0) * 30.0;
            let off = (0..points.len())
                .map(|i| point_segment_distance(on_end, points[i], points[(i + 1) % points.len()]))
                .fold(f64::INFINITY, f64::min);
            assert!(off <= CHORD_TOLERANCE + 1e-9, "{off}");
        }
    }

    /// Sizes at and near the limits: no sides without length, never inside out.
    #[test]
    fn outlines_at_the_limits_are_sound() {
        let rectangle = |width, length, radius| Outline::RoundedRectangle {
            width,
            length,
            radius,
        };
        let mut all = Outline::ALL.to_vec();
        all.extend([
            Outline::Hexagon { across_flats: 0.01 },
            Outline::Slot {
                width: 5.0,
                length: 5.0,
            },
            rectangle(10.0, 20.0, 0.0),
            rectangle(10.0, 20.0, 5.0),
            rectangle(10.0, 10.0, 5.0),
            rectangle(10.0, 20.0, 1e-6),
            Outline::Teardrop { diameter: 0.01 },
            Outline::Teardrop { diameter: LARGEST },
            Outline::Keyhole {
                head: 5.0,
                slot: 3.0,
                length: 2.0,
            },
            Outline::Keyhole {
                head: 5.0,
                slot: 4.999,
                length: 9.0,
            },
            Outline::DShape {
                diameter: 5.0,
                flat: 0.01,
            },
            Outline::DShape {
                diameter: 5.0,
                flat: 4.99999999,
            },
        ]);
        for o in all {
            let points = o.points().unwrap_or_else(|e| panic!("{o:?}: {e}"));
            assert!(points.len() >= 3 && signed_area2(&points) > 0.0, "{o:?}");
            for i in 0..points.len() {
                let (a, b) = (points[i], points[(i + 1) % points.len()]);
                assert!(a.distance(b) >= MERGE_TOLERANCE, "{o:?}: {a} {b}");
            }
        }
    }

    #[test]
    fn impossible_sizes_are_refused_with_a_reason() {
        let [hexagon, slot, rectangle, teardrop, keyhole, d] = Outline::ALL;
        for (o, sizes, reason) in [
            (hexagon, vec![0.0], "across_flats must be at least"),
            (hexagon, vec![f64::NAN], "across_flats must be at least"),
            (teardrop, vec![-5.0], "diameter must be at least"),
            (teardrop, vec![f64::INFINITY], "diameter is too large"),
            (slot, vec![5.0, 4.0], "length must be at least the width"),
            (rectangle, vec![10.0, 20.0, 5.1], "shorter side, 5 mm"),
            (rectangle, vec![10.0, 20.0, -1.0], "between 0 and"),
            (keyhole, vec![4.0, 4.0, 10.0], "narrower than the head"),
            (keyhole, vec![9.0, 4.5, 3.0], "at least 3.90 mm"),
            (d, vec![5.0, 5.0], "less than the diameter"),
        ] {
            let e = o.with_sizes(&sizes).unwrap().points().unwrap_err();
            assert!(e.to_string().contains(reason), "{e}");
        }
        assert_eq!(slot.with_sizes(&[5.0]), None);
    }
}
