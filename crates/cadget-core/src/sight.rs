//! What the viewer sees: whether a Body, or the material a section cuts,
//! lies between a point and the eye.

use std::cell::Cell;

use glam::{DVec2, DVec3};

use crate::pick::{Ray, normal};
use crate::scene::{Body, EntityId, Scene};
use crate::section::{HAIR, Section, SectionView};
use crate::tolerance::MERGE_TOLERANCE;

/// So many lines of sight are followed at most, some milliseconds' worth:
/// a model far away can have any number of hidden points within a few pixels.
const MAX_LINES: usize = 3000;

/// Where the viewer looks from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Eye {
    /// Perspective: the lines of sight meet in this point.
    At(DVec3),
    /// Orthographic: the unit direction from the scene to the viewer.
    Towards(DVec3),
}

impl Eye {
    /// The ray from `p` to the viewer and how far away that is.
    fn from(self, p: DVec3) -> Option<(Ray, f64)> {
        let (dir, distance) = match self {
            Eye::At(eye) => ((eye - p).try_normalize()?, eye.distance(p)),
            Eye::Towards(dir) => (dir, f64::INFINITY),
        };
        Some((Ray { origin: p, dir }, distance))
    }
}

/// Tells which points the viewer sees.
pub struct Sight<'a> {
    /// `None` sees through everything.
    eye: Option<Eye>,
    to_screen: &'a dyn Fn(DVec3) -> Option<DVec2>,
    /// The Bodies that can hide something.
    bodies: Vec<&'a Body>,
    section: Option<&'a SectionView>,
    /// How many more lines of sight are followed.
    left: Cell<usize>,
}

impl<'a> Sight<'a> {
    /// What `eye` sees of `scene`; without one (transparent Bodies) all of
    /// it. Hidden Bodies, those in `exclude` and what `section` hides are
    /// not in the way.
    pub fn new(
        scene: &'a Scene,
        eye: Option<Eye>,
        to_screen: &'a dyn Fn(DVec3) -> Option<DVec2>,
        exclude: &[EntityId],
        section: Option<&'a SectionView>,
    ) -> Self {
        let bodies = match eye {
            Some(_) => scene
                .visible_bodies()
                .filter(|b| !exclude.contains(&b.id))
                .collect(),
            None => Vec::new(),
        };
        Sight {
            eye,
            to_screen,
            bodies,
            section,
            left: Cell::new(MAX_LINES),
        }
    }

    /// Whether nothing hides `p`. A pixel beside what hides it is enough:
    /// an Edge at the outline of a Body, or at the foot of a wall seen
    /// edge-on, is seen, whichever way the last digit falls. After too many
    /// questions the answer is no: ask first about what matters most.
    pub fn sees(&self, p: DVec3) -> bool {
        let Some(eye) = self.eye.filter(|_| !self.bodies.is_empty()) else {
            return true;
        };
        let Some((ray, distance)) = eye.from(p) else {
            return true;
        };
        if !self.blocked(&ray, distance) {
            return true;
        }
        let Some(pixel) = self.pixel(&ray, distance) else {
            return false;
        };
        let (u, v) = ray.dir.any_orthonormal_pair();
        [u, -u, v, -v].into_iter().any(|side| {
            eye.from(p + side * pixel)
                .is_some_and(|(ray, distance)| !self.blocked(&ray, distance))
        })
    }

    /// The size of a pixel at the start of `ray`, which leads to the viewer.
    fn pixel(&self, ray: &Ray, distance: f64) -> Option<f64> {
        let step = if distance.is_finite() {
            distance * 1e-4
        } else {
            1.0
        };
        let side = ray.dir.any_orthonormal_vector() * step;
        let (a, b) = (
            (self.to_screen)(ray.origin)?,
            (self.to_screen)(ray.origin + side)?,
        );
        let size = step / a.distance(b);
        size.is_finite().then_some(size)
    }

    /// Whether something lies on `ray` before `distance`. Faces that its
    /// start lies on do not count.
    fn blocked(&self, ray: &Ray, distance: f64) -> bool {
        let Some(left) = self.left.get().checked_sub(1) else {
            return true;
        };
        self.left.set(left);
        self.bodies.iter().any(|b| {
            let plane = self.section.and_then(|s| s.of_body(b.id));
            hides(b, plane, ray, distance)
        })
    }
}

/// Whether `b`, cut open at `plane`, lies on `ray` before `distance`.
fn hides(b: &Body, plane: Option<&Section>, ray: &Ray, distance: f64) -> bool {
    let Some(s) = plane else {
        return b.cached().blocks(ray, [0.0, distance], |_, _| true);
    };
    let Some((start, mut end)) = s.shown_along(ray) else {
        return false;
    };
    // Where the ray leaves the shown side below the surface of the cut.
    let mut cut = None;
    if end < distance {
        cut = (s.height(ray.origin) < -MERGE_TOLERANCE).then_some(end - 2.0 * HAIR);
    } else {
        end = distance;
    }
    // Of the Faces on the plane only those with their material on the shown side are there.
    let shown = |t: f64, normal: DVec3| {
        let height = s.height(ray.origin + ray.dir * t);
        height < -MERGE_TOLERANCE || height <= MERGE_TOLERANCE && normal.dot(s.normal) > 0.0
    };
    b.cached().blocks(ray, [start, end], shown) || cut.is_some_and(|t| inside(b, ray, t.max(0.0)))
}

/// Whether `ray` is in the material of `b` at `t`: the next Face there is
/// seen from behind. An open Body has no inside.
fn inside(b: &Body, ray: &Ray, t: f64) -> bool {
    let from = Ray {
        origin: ray.origin + ray.dir * t,
        dir: ray.dir,
    };
    b.cached()
        .pick(&from)
        .is_some_and(|(_, tri)| normal(b, &tri).dot(ray.dir) > 0.0)
        && b.cached().is_closed()
}
