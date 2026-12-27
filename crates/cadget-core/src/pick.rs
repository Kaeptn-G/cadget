//! Ray picking against Sketch Faces and Body Faces.

use glam::DVec3;

use crate::mesh::Triangle;
use crate::scene::{Body, EntityId, Scene};
use crate::section::{HAIR, Section, SectionView};
use crate::triangulate::triangulate_with_holes;

#[derive(Clone, Copy, Debug)]
pub struct Ray {
    pub origin: DVec3,
    pub dir: DVec3,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// The picked Sketch Face or Body Face.
    pub face: EntityId,
    /// The owning Body, if the Face belongs to one.
    pub body: Option<EntityId>,
    pub point: DVec3,
    pub normal: DVec3,
    pub distance: f64,
}

impl Ray {
    /// Point where the ray crosses the horizontal plane z = `z`, if in front.
    pub fn hit_z_plane(&self, z: f64) -> Option<DVec3> {
        if self.dir.z.abs() < 1e-12 {
            return None;
        }
        let t = (z - self.origin.z) / self.dir.z;
        (t > 0.0).then(|| self.origin + self.dir * t)
    }

    /// Point where the ray crosses the plane through `point` with `normal`, if in front.
    pub fn hit_plane(&self, point: DVec3, normal: DVec3) -> Option<DVec3> {
        let denom = self.dir.dot(normal);
        if denom.abs() < 1e-12 {
            return None;
        }
        let t = (point - self.origin).dot(normal) / denom;
        (t > 0.0).then(|| self.origin + self.dir * t)
    }

    /// Möller–Trumbore; returns the ray parameter.
    pub(crate) fn hit_triangle(&self, a: DVec3, b: DVec3, c: DVec3) -> Option<f64> {
        self.hit_triangle_within(a, b, c, 0.0)
    }

    /// Like [`Self::hit_triangle`], for a triangle larger by `slack` times
    /// its size: with a little of it no ray slips through between two.
    pub(crate) fn hit_triangle_within(
        &self,
        a: DVec3,
        b: DVec3,
        c: DVec3,
        slack: f64,
    ) -> Option<f64> {
        let (e1, e2) = (b - a, c - a);
        let p = self.dir.cross(e2);
        let det = e1.dot(p);
        if det.abs() < 1e-14 {
            return None;
        }
        let inv = 1.0 / det;
        let s = self.origin - a;
        let u = s.dot(p) * inv;
        if !(-slack..=1.0 + slack).contains(&u) {
            return None;
        }
        let q = s.cross(e1);
        let v = self.dir.dot(q) * inv;
        if v < -slack || u + v > 1.0 + slack {
            return None;
        }
        let t = e2.dot(q) * inv;
        (t > 0.0).then_some(t)
    }
}

/// The outward normal of one of `b`'s triangles, of any length.
pub(crate) fn normal(b: &Body, tri: &Triangle) -> DVec3 {
    let [p, q, r] = tri.v.map(|i| b.mesh.vertices[i as usize]);
    (q - p).cross(r - p)
}

/// The first triangle of `b` hit by a ray that starts [`HAIR`] before a
/// section plane. A Face on the plane seen from behind belongs to material
/// on the hidden side and is passed over.
fn pick_from_plane(b: &Body, ray: &Ray) -> Option<(f64, Triangle)> {
    let first = b.cached().pick(ray)?;
    if first.0 > 2.0 * HAIR || normal(b, &first.1).dot(ray.dir) <= 0.0 {
        return Some(first);
    }
    let beyond = Ray {
        origin: ray.origin + ray.dir * (2.0 * HAIR),
        dir: ray.dir,
    };
    b.cached()
        .pick(&beyond)
        .map(|(t, tri)| (t + 2.0 * HAIR, tri))
}

/// What a ray meets first in a section view.
enum First {
    Face(Hit),
    /// Cut material of this Body.
    Cut(EntityId),
}

impl Scene {
    /// Nearest Face hit by `ray`.
    pub fn pick(&self, ray: &Ray) -> Option<Hit> {
        self.pick_except(ray, &[])
    }

    /// Nearest Face hit by `ray`, ignoring hidden Bodies and the Bodies and
    /// Sketch Faces in `exclude`.
    pub fn pick_except(&self, ray: &Ray, exclude: &[EntityId]) -> Option<Hit> {
        self.pick_visible(ray, exclude, None)
    }

    /// Like [`Self::pick_except`], but with a `section` only what it shows
    /// can be hit. Cut material is no Face, but nothing behind it is hit.
    pub fn pick_visible(
        &self,
        ray: &Ray,
        exclude: &[EntityId],
        section: Option<&SectionView>,
    ) -> Option<Hit> {
        match self.first(ray, exclude, section)? {
            First::Face(hit) => Some(hit),
            First::Cut(_) => None,
        }
    }

    /// The Body whose material cut by `section` is what `ray` hits first, and
    /// where. Ignores what [`Self::pick_visible`] does.
    pub fn section_hit(
        &self,
        ray: &Ray,
        exclude: &[EntityId],
        section: &SectionView,
    ) -> Option<(EntityId, DVec3)> {
        match self.first(ray, exclude, Some(section))? {
            First::Face(_) => None,
            First::Cut(body) => {
                let s = &section.plane;
                Some((body, ray.hit_plane(s.point, s.normal)?))
            }
        }
    }

    /// What `ray` hits first of what `section` shows.
    fn first(
        &self,
        ray: &Ray,
        exclude: &[EntityId],
        section: Option<&SectionView>,
    ) -> Option<First> {
        // The stretch of the ray to look at, for what a plane cuts or not.
        let stretch = |cut: Option<&Section>| match cut {
            Some(s) => s.shown_along(ray),
            None => Some((0.0, f64::INFINITY)),
        };
        let after = |start: f64| Ray {
            origin: ray.origin + ray.dir * start,
            dir: ray.dir,
        };
        let mut best: Option<Hit> = None;
        let mut consider = |t: f64, face, body, normal| {
            if best.is_none_or(|b| t < b.distance) {
                best = Some(Hit {
                    face,
                    body,
                    point: ray.origin + ray.dir * t,
                    normal,
                    distance: t,
                });
            }
        };
        if let Some((start, end)) = stretch(section.and_then(SectionView::of_sketch)) {
            let from = after(start);
            for s in self.sketch.iter().filter(|s| !exclude.contains(&s.id)) {
                let all: Vec<DVec3> = s.loops().flatten().copied().collect();
                for [i, j, k] in triangulate_with_holes(&s.outline, &s.holes, s.normal) {
                    if let Some(t) = from.hit_triangle(all[i], all[j], all[k])
                        && t <= end - start
                    {
                        consider(t + start, s.id, None, s.normal);
                    }
                }
            }
        }
        // Where the ray enters material at the plane: the ray parameter just
        // before, the volume and the Body. Where Bodies overlap, the one with
        // the least volume counts, the inner one.
        let mut cut: Option<(f64, f64, EntityId)> = None;
        for b in self.visible_bodies().filter(|b| !exclude.contains(&b.id)) {
            let Some((start, end)) = stretch(section.and_then(|s| s.of_body(b.id))) else {
                continue;
            };
            let from = after(start);
            let hit = if start > 0.0 {
                pick_from_plane(b, &from)
            } else {
                b.cached().pick(&from)
            };
            let Some((t, tri)) = hit else {
                continue;
            };
            let normal = normal(b, &tri);
            // The next Face is seen from behind: the ray is inside.
            if start > 0.0 && normal.dot(ray.dir) > 0.0 && b.cached().is_closed() {
                let volume = b.cached().volume();
                if cut.is_none_or(|(_, v, _)| volume < v) {
                    cut = Some((start, volume, b.id));
                }
            } else if t <= end - start {
                consider(t + start, tri.face, Some(b.id), normal.normalize());
            }
        }
        match (best, cut) {
            // Only what the section leaves whole can lie before the plane.
            (Some(hit), Some((start, ..))) if hit.distance < start => Some(First::Face(hit)),
            (_, Some((.., body))) => Some(First::Cut(body)),
            (hit, None) => hit.map(First::Face),
        }
    }
}
