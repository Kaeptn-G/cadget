//! What a section cuts through, and loose pins that join the parts of a Cut:
//! holes in both parts, and the pins as Bodies of their own.

use glam::{DVec2, DVec3};

use crate::draw::{default_circle_segments, drawing_axes};
use crate::mesh::{Face, FaceMesh};
use crate::pick::Ray;
use crate::scene::{Body, BodyKind, EntityId, Scene};
use crate::section::{Section, SectionFace};
use crate::tolerance::MERGE_TOLERANCE;
use crate::triangulate::{plane_basis, point_in_polygon, point_segment_distance};

/// Least material left around a pin's hole, in mm: about one printed line.
pub const MIN_WALL: f64 = 0.4;

/// Sizes of the pins of a Cut, in mm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PinSize {
    pub diameter: f64,
    /// How deep a pin reaches into each part.
    pub depth: f64,
    /// How much wider, and at each end deeper, the holes are than the pin.
    pub clearance: f64,
}

impl Default for PinSize {
    fn default() -> Self {
        PinSize {
            diameter: 5.0,
            depth: 8.0,
            clearance: 0.2,
        }
    }
}

impl PinSize {
    pub fn hole_radius(&self) -> f64 {
        (self.diameter + self.clearance) / 2.0
    }

    pub fn hole_depth(&self) -> f64 {
        self.depth + self.clearance
    }

    pub fn check(&self) -> Result<(), String> {
        let ok = |v: f64, least: f64| v.is_finite() && (least..=1000.0).contains(&v);
        if !ok(self.diameter, 0.5) || !ok(self.depth, 0.5) {
            return Err("pin diameter and depth must be at least 0.5 mm".into());
        }
        if !ok(self.clearance, 0.0) {
            return Err("pin clearance must not be negative".into());
        }
        Ok(())
    }

    /// The hole through both parts for a pin at `at` on `section`.
    pub(crate) fn hole(
        &self,
        section: &Section,
        at: DVec3,
        next_id: impl FnMut() -> EntityId,
    ) -> FaceMesh {
        let r = self.hole_radius();
        let (u, v) = drawing_axes(section.normal, None).expect("the normal has unit length");
        let n = default_circle_segments(r).max(24);
        let base = at - section.normal * self.hole_depth();
        let ring: Vec<DVec3> = angles(n)
            .map(|a| base + (u * a.cos() + v * a.sin()) * r)
            .collect();
        FaceMesh::prism(&ring, section.normal, 2.0 * self.hole_depth(), next_id)
    }

    /// The pin itself with chamfered ends, lying along x on the ground, with
    /// its lowest corner in x at `at` and its axis above `at.y`.
    pub(crate) fn pin(&self, at: DVec2, mut next_id: impl FnMut() -> EntityId) -> FaceMesh {
        let r = self.diameter / 2.0;
        let length = 2.0 * self.depth;
        let chamfer = (self.diameter / 8.0).min(self.depth / 4.0).min(0.5);
        let n = default_circle_segments(r).max(24);
        // It lies on a facet, not on an Edge.
        let half = std::f64::consts::PI / n as f64;
        let height = r * half.cos();
        let mut vertices = Vec::new();
        for (x, r) in [
            (0.0, r - chamfer),
            (chamfer, r),
            (length - chamfer, r),
            (length, r - chamfer),
        ] {
            vertices.extend(angles(n).map(|a| {
                let a = a + half - std::f64::consts::FRAC_PI_2;
                DVec3::new(at.x + x, at.y + r * a.cos(), height + r * a.sin())
            }));
        }
        let mut faces = vec![
            Face::new(next_id(), (0..n).rev().collect::<Vec<u32>>()),
            Face::new(next_id(), (3 * n..4 * n).collect::<Vec<u32>>()),
        ];
        for ring in 0..3 {
            for i in 0..n {
                let (a, b) = (ring * n + i, ring * n + (i + 1) % n);
                faces.push(Face::new(next_id(), vec![a, b, b + n, a + n]));
            }
        }
        FaceMesh { vertices, faces }
    }
}

fn angles(n: u32) -> impl Iterator<Item = f64> {
    (0..n).map(move |i| i as f64 / n as f64 * std::f64::consts::TAU)
}

/// Where a section passes through one Body's material.
#[derive(Clone, Debug)]
pub struct CutBody {
    pub id: EntityId,
    pub kind: BodyKind,
    /// Without points in the middle of straight runs.
    pub faces: Vec<SectionFace>,
}

impl CutBody {
    pub fn loops(&self) -> impl Iterator<Item = &Vec<DVec3>> {
        self.faces
            .iter()
            .flat_map(|f| std::iter::once(&f.outline).chain(&f.holes))
    }
}

/// The material a section passes through, for snapping to its outlines and
/// placing pins on it.
#[derive(Clone, Debug)]
pub struct CutMaterial {
    pub section: Section,
    /// Those with the least volume first: where Bodies overlap, the inner one counts.
    pub bodies: Vec<CutBody>,
}

impl CutMaterial {
    pub fn new<'a>(section: Section, bodies: impl IntoIterator<Item = &'a Body>) -> Self {
        let mut bodies: Vec<&Body> = bodies.into_iter().collect();
        bodies.sort_by(|a, b| a.cached().volume().total_cmp(&b.cached().volume()));
        let bodies = bodies
            .into_iter()
            .map(|b| CutBody {
                id: b.id,
                kind: b.kind,
                faces: section
                    .faces(b)
                    .into_iter()
                    .map(|f| SectionFace {
                        outline: straightened(&f.outline),
                        holes: f.holes.iter().map(|h| straightened(h)).collect(),
                    })
                    .collect(),
            })
            .filter(|b| !b.faces.is_empty())
            .collect();
        CutMaterial { section, bodies }
    }

    /// The Body a pin at `at` (moved onto the plane) goes into, or why it
    /// does not fit: it needs [`MIN_WALL`] around its hole and must keep
    /// clear of the pins at `others`.
    pub fn pin_body(
        &self,
        scene: &Scene,
        at: DVec3,
        size: &PinSize,
        others: &[DVec3],
    ) -> Result<EntityId, String> {
        size.check()?;
        let normal = self.section.normal;
        let at = self.section.project(at);
        let (u, v) = plane_basis(normal);
        let flat = |p: DVec3| DVec2::new(p.dot(u), p.dot(v));
        let p = flat(at);
        let inside = |ring: &[DVec3]| {
            let ring: Vec<DVec2> = ring.iter().map(|q| flat(*q)).collect();
            point_in_polygon(p, &ring)
        };
        let (body, face) = self
            .bodies
            .iter()
            .find_map(|b| {
                let f = b
                    .faces
                    .iter()
                    .find(|f| inside(&f.outline) && !f.holes.iter().any(|h| inside(h)))?;
                Some((b.id, f))
            })
            .ok_or("a pin must lie on cut material")?;
        let around = size.hole_radius() + MIN_WALL;
        let edge = std::iter::once(&face.outline)
            .chain(&face.holes)
            .flat_map(|l| (0..l.len()).map(move |i| (l[i], l[(i + 1) % l.len()])))
            .map(|(a, b)| point_segment_distance(p, flat(a), flat(b)))
            .fold(f64::INFINITY, f64::min);
        if edge < around - MERGE_TOLERANCE {
            return Err(format!(
                "too close to the edge: {edge:.2} mm, the pin needs {around:.2} mm"
            ));
        }
        let apart = size.hole_radius() * 2.0 + MIN_WALL;
        if others
            .iter()
            .any(|o| self.section.project(*o).distance(at) < apart - MERGE_TOLERANCE)
        {
            return Err(format!(
                "too close to another pin: they need {apart:.2} mm between centers"
            ));
        }
        // Feel for the far side of the material along the hole's wall.
        let cached = scene.body(body).ok_or("the Body is gone")?.cached();
        let needed = size.hole_depth() + MIN_WALL;
        let r = around - 10.0 * MERGE_TOLERANCE;
        let mut room = f64::INFINITY;
        for start in
            std::iter::once(at).chain(angles(16).map(|a| at + (u * a.cos() + v * a.sin()) * r))
        {
            for dir in [normal, -normal] {
                let ray = Ray { origin: start, dir };
                room = room.min(cached.pick(&ray).map_or(0.0, |(t, _)| t));
            }
        }
        if room < needed - MERGE_TOLERANCE {
            return Err(format!(
                "not enough material: {room:.2} mm deep, the pin needs {needed:.2} mm"
            ));
        }
        Ok(body)
    }
}

/// `ring` without the points in the middle of straight runs.
fn straightened(ring: &[DVec3]) -> Vec<DVec3> {
    let n = ring.len();
    (0..n)
        .filter(|&i| {
            let (a, p, b) = (ring[(i + n - 1) % n], ring[i], ring[(i + 1) % n]);
            let along = (b - a).normalize_or_zero();
            (p - a).cross(along).length() > MERGE_TOLERANCE || (p - a).dot(b - p) <= 0.0
        })
        .map(|i| ring[i])
        .collect()
}
