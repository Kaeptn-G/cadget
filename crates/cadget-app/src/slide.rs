//! Where a point is free to slide, and what that means for a move by mouse: it
//! goes in steps of at least [`STEP`] there, so that nothing ends up beside
//! something else by less than can be seen. What Inference has fixed, such as
//! the height of the Face something is put on, stays exact.

use cadget_core::DVec3;
use cadget_core::inference::{Constraint, Inference, InferenceKind};
use cadget_core::triangulate::plane_basis;

use crate::input::round_to_zoom;

/// The finest step of a move by mouse, in millimetres. Finer ones are typed.
const STEP: f64 = 0.1;

/// Directions closer to each other than this count as parallel.
const PARALLEL: f64 = 1e-6;

/// The directions a point could have slid in when it was picked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Slide {
    /// None: a corner, a middle.
    Fixed,
    /// Along an Edge or line with this unit direction.
    Along(DVec3),
    /// In the plane with this unit normal.
    Across(DVec3),
    Anywhere,
}

impl Slide {
    pub fn of(i: &Inference) -> Slide {
        let across = |n: Option<DVec3>| n.map_or(Slide::Anywhere, Slide::Across);
        match i.kind {
            InferenceKind::Origin
            | InferenceKind::Endpoint
            | InferenceKind::Midpoint
            | InferenceKind::Center
            | InferenceKind::GuidePoint
            | InferenceKind::Intersection => Slide::Fixed,
            InferenceKind::OnEdge
            | InferenceKind::OnGuide
            | InferenceKind::OnAxis { .. }
            | InferenceKind::OnLine => {
                (i.direction.and_then(DVec3::try_normalize)).map_or(Slide::Anywhere, Slide::Along)
            }
            InferenceKind::OnFace => across(i.face.and_then(|h| h.normal.try_normalize())),
            InferenceKind::Ground => Slide::Across(DVec3::Z),
            InferenceKind::OnPlane => across(i.normal.and_then(DVec3::try_normalize)),
        }
    }

    /// Where the way between two points is free: if either of them is.
    fn or(self, other: Slide) -> Slide {
        use Slide::*;
        match (self, other) {
            (Fixed, s) | (s, Fixed) => s,
            (Along(a), Along(b)) => match a.cross(b) {
                n if n.length() < PARALLEL => Along(a),
                n => Across(n.normalize()),
            },
            (Along(a), Across(n)) | (Across(n), Along(a)) if a.dot(n).abs() < PARALLEL => Across(n),
            (Across(n), Across(m)) if n.cross(m).length() < PARALLEL => Across(n),
            _ => Anywhere,
        }
    }

    /// Whether the way along `dir` is free.
    fn frees(self, dir: DVec3) -> bool {
        match self {
            Slide::Fixed => false,
            Slide::Along(a) => a.dot(dir).abs() > PARALLEL,
            Slide::Across(n) => n.cross(dir).length() > PARALLEL,
            Slide::Anywhere => true,
        }
    }

    /// Unit directions at right angles that span it, the world axes if possible.
    fn directions(self) -> Vec<DVec3> {
        match self {
            Slide::Fixed => Vec::new(),
            Slide::Along(a) => vec![a],
            Slide::Across(n) => {
                let axes: Vec<DVec3> = (DVec3::AXES.into_iter())
                    .filter(|a| a.dot(n).abs() < PARALLEL)
                    .collect();
                match axes[..] {
                    [_, _] => axes,
                    [a] => vec![a, n.cross(a)],
                    _ => <[DVec3; 2]>::from(plane_basis(n)).to_vec(),
                }
            }
            Slide::Anywhere => DVec3::AXES.to_vec(),
        }
    }
}

/// How far something goes that was picked up at `base`, where it could slide
/// as `held` says, and that the mouse holds at `to`.
pub fn offset(
    base: DVec3,
    held: Slide,
    to: &Inference,
    constraint: Constraint,
    mm_per_px: f64,
) -> DVec3 {
    let round = |v: f64| round_to_zoom(v, mm_per_px.max(STEP / 4.0 * 1.01));
    let offset = to.point - base;
    let free = held.or(Slide::of(to));
    if let Constraint::Line { dir, .. } = constraint {
        // Along a locked line, round the distance so the point stays on it.
        let dir = dir.normalize();
        let way = offset.dot(dir);
        return dir * if free.frees(dir) { round(way) } else { way };
    }
    free.directions().into_iter().fold(offset, |o, dir| {
        let way = offset.dot(dir);
        o + dir * (round(way) - way)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f64, y: f64, z: f64) -> DVec3 {
        DVec3::new(x, y, z)
    }

    fn on(kind: InferenceKind, point: DVec3, direction: DVec3) -> Inference {
        Inference {
            direction: Some(direction),
            ..Inference::at(point, kind)
        }
    }

    fn moved(base: DVec3, held: Slide, to: &Inference) -> DVec3 {
        offset(base, held, to, Constraint::None, 0.001)
    }

    #[track_caller]
    fn close(a: DVec3, b: DVec3) {
        assert!(a.abs_diff_eq(b, 1e-9), "{a} is not {b}");
    }

    #[test]
    fn a_free_move_goes_in_steps() {
        let to = Inference::at(v(3.1234, 2.7345, 0.0), InferenceKind::Ground);
        // Picked up at a corner a hair above the ground: it lands on it.
        close(
            moved(v(0.0, 0.0, 0.0032), Slide::Fixed, &to),
            v(3.1, 2.7, -0.0032),
        );
        // Picked up somewhere on an upright Edge: the height was never meant.
        close(
            moved(v(0.0, 0.0, 0.0032), Slide::Along(DVec3::Z), &to),
            v(3.1, 2.7, 0.0),
        );
        // Zoomed out the steps are larger.
        let far = offset(DVec3::ZERO, Slide::Fixed, &to, Constraint::None, 0.3);
        close(far, v(3.0, 3.0, 0.0));
    }

    #[test]
    fn from_point_to_point_it_is_exact() {
        let to = Inference::at(v(1.2345, 0.0067, 8.9), InferenceKind::Endpoint);
        close(
            moved(v(1.0, 0.0, 0.0), Slide::Fixed, &to),
            v(0.2345, 0.0067, 8.9),
        );
        // But not if it was picked up just anywhere.
        close(
            moved(v(1.0, 0.0, 0.0), Slide::Anywhere, &to),
            v(0.2, 0.0, 8.9),
        );
    }

    #[test]
    fn along_an_edge_only_that_way_goes_in_steps() {
        let to = on(InferenceKind::OnEdge, v(5.4321, 1.2345, 6.789), DVec3::X);
        close(moved(DVec3::ZERO, Slide::Fixed, &to), v(5.4, 1.2345, 6.789));
        let up = Slide::Along(DVec3::Z);
        close(moved(DVec3::ZERO, up, &to), v(5.4, 1.2345, 6.8));
        // A slanted one is not left.
        let dir = v(3.0, 4.0, 0.0) / 5.0;
        let to = on(InferenceKind::OnEdge, dir * 7.3456, dir);
        close(moved(DVec3::ZERO, Slide::Fixed, &to), dir * 7.3);
    }

    #[test]
    fn on_cut_material_it_stays_in_the_plane_of_the_section() {
        let to = Inference {
            normal: Some(DVec3::Z),
            ..Inference::at(v(3.1234, 2.7345, 5.03), InferenceKind::OnPlane)
        };
        close(moved(DVec3::ZERO, Slide::Fixed, &to), v(3.1, 2.7, 5.03));
        // Picked up there, too.
        let corner = Inference::at(v(1.2345, 0.0, 0.0), InferenceKind::Endpoint);
        close(
            moved(to.point, Slide::of(&to), &corner),
            v(-1.9, -2.7, -5.03),
        );
    }

    #[test]
    fn along_a_locked_axis_it_stops_only_at_what_crosses_it() {
        let line = Constraint::Line {
            point: DVec3::ZERO,
            dir: DVec3::X,
        };
        let go = |held, to: &Inference| offset(DVec3::ZERO, held, to, line, 0.001);
        let corner = Inference::at(v(4.5678, 0.0, 0.0), InferenceKind::Endpoint);
        close(go(Slide::Fixed, &corner), v(4.5678, 0.0, 0.0));
        close(go(Slide::Along(DVec3::Y), &corner), v(4.5678, 0.0, 0.0));
        close(go(Slide::Along(DVec3::X), &corner), v(4.6, 0.0, 0.0));
        let kind = InferenceKind::OnAxis {
            axis: cadget_core::inference::Axis::X,
            from_start: true,
        };
        let free = on(kind, v(4.5678, 0.0, 0.0), DVec3::X);
        close(go(Slide::Fixed, &free), v(4.6, 0.0, 0.0));
    }
}
