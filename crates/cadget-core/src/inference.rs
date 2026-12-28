//! Inference: the point the cursor snaps to while a Tool runs.
//!
//! [`infer`] turns a cursor ray into a point and the reason it was chosen
//! (origin, endpoint, midpoint, circle center, edge, axis, face, ground).
//! Capture happens in screen pixels, so the caller passes a projection to
//! the screen; this keeps the engine free of camera and UI code.

use glam::{DVec2, DVec3};

use crate::pick::{Hit, Ray};
use crate::pins::{CutBody, CutMaterial};
use crate::scene::{BodyKind, EntityId, Scene};
use crate::section::{Section, SectionView};
use crate::sight::{Eye, Sight};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Axis {
    X,
    Y,
    Z,
}

impl Axis {
    pub const ALL: [Axis; 3] = [Axis::X, Axis::Y, Axis::Z];

    pub fn dir(self) -> DVec3 {
        match self {
            Axis::X => DVec3::X,
            Axis::Y => DVec3::Y,
            Axis::Z => DVec3::Z,
        }
    }

    /// The axis `dir` runs along, if any.
    pub fn of(dir: DVec3) -> Option<Axis> {
        let d = dir.try_normalize()?;
        Axis::ALL
            .into_iter()
            .find(|a| d.dot(a.dir()).abs() > 1.0 - 1e-12)
    }
}

/// At most so many points of a circle are tested for being visible.
const CIRCLE_SAMPLES: usize = 32;

/// Why the inferred point was chosen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InferenceKind {
    Origin,
    Endpoint,
    Midpoint,
    /// Center of a circular loop.
    Center,
    OnEdge,
    /// A guide point.
    GuidePoint,
    /// Where a guide line crosses an Edge or another guide line.
    Intersection,
    /// On a guide line.
    OnGuide,
    /// On an axis line through the origin, or through the operation's start point.
    OnAxis {
        axis: Axis,
        from_start: bool,
    },
    /// On a locked line that is not parallel to an axis.
    OnLine,
    OnFace,
    /// On the constraint plane or on cut material, away from other inferences.
    OnPlane,
    /// On the ground plane z = 0, away from other inferences.
    Ground,
}

impl InferenceKind {
    /// Tooltip text; `None` for plain plane or ground points.
    pub fn label(self) -> Option<&'static str> {
        Some(match self {
            Self::Origin => "Origin",
            Self::Endpoint => "Endpoint",
            Self::Midpoint => "Midpoint",
            Self::Center => "Center",
            Self::OnEdge => "On Edge",
            Self::GuidePoint => "Guide Point",
            Self::Intersection => "Intersection",
            Self::OnGuide => "On Guide",
            Self::OnAxis { axis: Axis::X, .. } => "On red axis",
            Self::OnAxis { axis: Axis::Y, .. } => "On green axis",
            Self::OnAxis { axis: Axis::Z, .. } => "On blue axis",
            Self::OnLine => "On line",
            Self::OnFace => "On Face",
            Self::OnPlane | Self::Ground => return None,
        })
    }

    /// True if the point comes from geometry and must not be rounded to the grid.
    pub fn is_exact(self) -> bool {
        matches!(
            self,
            Self::Origin
                | Self::Endpoint
                | Self::Midpoint
                | Self::Center
                | Self::OnEdge
                | Self::GuidePoint
                | Self::Intersection
                | Self::OnGuide
        )
    }
}

/// Where the result has to lie.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Constraint {
    None,
    /// The plane through `point` with `normal` (e.g. a rectangle's drawing plane).
    Plane {
        point: DVec3,
        normal: DVec3,
    },
    /// The line through `point` along `dir` (axis lock, push/pull).
    Line {
        point: DVec3,
        dir: DVec3,
    },
}

pub struct Query<'a> {
    pub ray: Ray,
    /// Cursor position in screen pixels.
    pub cursor: DVec2,
    /// World point to screen pixels; `None` if it is behind the camera.
    pub to_screen: &'a dyn Fn(DVec3) -> Option<DVec2>,
    /// Capture radius in pixels.
    pub radius_px: f64,
    /// Start point of the operation: axis inferences also run through it.
    pub start: Option<DVec3>,
    pub constraint: Constraint,
    /// Auto-snap: when false only the constraint, faces and the ground count.
    pub snap: bool,
    /// Bodies and Sketch Faces to ignore, e.g. the ones being moved.
    pub exclude: &'a [EntityId],
    /// The section view: what it hides is not there to snap to.
    pub section: Option<&'a SectionView>,
    /// The material the section cuts: its outlines can be snapped to.
    pub cut: Option<&'a CutMaterial>,
    /// The viewer: what a Body hides from there does not attract the cursor.
    /// `None` if Bodies are transparent and hide nothing.
    pub eye: Option<Eye>,
}

impl Query<'_> {
    /// The cut material of Bodies of `kind`.
    fn cut_bodies(&self, kind: BodyKind) -> impl Iterator<Item = &CutBody> {
        self.cut
            .into_iter()
            .flat_map(|c| &c.bodies)
            .filter(move |b| b.kind == kind && !self.exclude.contains(&b.id))
    }

    /// The plane that cuts Sketch Faces and loose Edges, if one does.
    fn sketch_cut(&self) -> Option<&Section> {
        self.section.and_then(SectionView::of_sketch)
    }

    fn sight<'a>(&'a self, scene: &'a Scene) -> Sight<'a> {
        Sight::new(scene, self.eye, self.to_screen, self.exclude, self.section)
    }

    /// The Face under the cursor.
    fn pick(&self, scene: &Scene) -> Option<Hit> {
        scene.pick_visible(&self.ray, self.exclude, self.section)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Inference {
    pub point: DVec3,
    pub kind: InferenceKind,
    /// The geometry the inference came from, when it was projected onto the
    /// constraint (drawn as a dashed guide to `point`).
    pub from: Option<DVec3>,
    /// Direction of the edge, axis or line the point lies on.
    pub direction: Option<DVec3>,
    /// The Face under the cursor, for [`InferenceKind::OnFace`].
    pub face: Option<Hit>,
    /// Normal of the plane the point lies on, for [`InferenceKind::OnPlane`].
    pub normal: Option<DVec3>,
}

impl Inference {
    /// An inference of `kind` at `point`, with nothing else known.
    pub fn at(point: DVec3, kind: InferenceKind) -> Self {
        Inference {
            point,
            kind,
            from: None,
            direction: None,
            face: None,
            normal: None,
        }
    }

    fn on_plane(point: DVec3, normal: DVec3) -> Self {
        Inference {
            normal: Some(normal),
            ..Inference::at(point, InferenceKind::OnPlane)
        }
    }
}

/// The point the cursor snaps to, or `None` if the ray meets nothing usable
/// (e.g. it points above the horizon with no constraint).
pub fn infer(scene: &Scene, q: &Query) -> Option<Inference> {
    if q.snap {
        let candidates = Candidates::collect(scene, q);
        let sight = q.sight(scene);
        if let Some(i) = snap_points(&candidates, q, &sight) {
            return Some(i);
        }
        if !matches!(q.constraint, Constraint::Line { .. }) {
            if let Some(i) = snap_edges(&candidates, q, &sight) {
                return Some(i);
            }
            if let Some(i) = snap_axes(q) {
                return Some(i);
            }
        }
    }
    base(scene, q)
}

/// Snap targets gathered from the scene.
struct Candidates {
    points: Vec<(DVec3, InferenceKind)>,
    /// The circles the [`InferenceKind::Center`] points within the capture
    /// radius belong to, by that point.
    circles: Vec<(DVec3, Vec<DVec3>, Option<Section>)>,
    /// Each with the plane that cuts it, if one does.
    edges: Vec<(DVec3, DVec3, Option<Section>)>,
    /// Guide lines: a point and a unit direction.
    guides: Vec<(DVec3, DVec3)>,
}

/// Calls `f` with every loop (outline or hole) of every Face, the Face's
/// id and the plane that cuts it, if one does, leaving out the Bodies and Sketch Faces in `q.exclude` and hidden
/// Bodies, and the outlines of cut material with the Body's id. A Mesh Body offers only the triangle under the cursor: its
/// thousands of triangles would be noise (and slow) to snap to.
fn for_each_loop(
    scene: &Scene,
    q: &Query,
    mut f: impl FnMut(EntityId, &[DVec3], Option<&Section>),
) {
    for s in scene.sketch.iter().filter(|s| !q.exclude.contains(&s.id)) {
        for l in s.loops() {
            f(s.id, l, q.sketch_cut());
        }
    }
    for b in q.cut_bodies(BodyKind::Editable) {
        for l in b.loops() {
            f(b.id, l, None);
        }
    }
    let mut hit = None;
    for b in scene
        .visible_bodies()
        .filter(|b| !q.exclude.contains(&b.id))
    {
        let cut = q.section.and_then(|s| s.of_body(b.id));
        match b.kind {
            BodyKind::Editable => {
                for (id, l) in b.cached().loops() {
                    f(*id, l, cut);
                }
            }
            BodyKind::Mesh => {
                let h = *hit.get_or_insert_with(|| q.pick(scene));
                if let Some(h) = h.filter(|h| h.body == Some(b.id))
                    && let Some(fi) = b.mesh.face_index(h.face)
                {
                    f(h.face, &b.mesh.face_points(&b.mesh.faces[fi]), cut);
                }
            }
        }
    }
}

/// Centers of the circles the cursor is over, for display: circular loops
/// (outlines and holes) of the Face under the cursor, and circular loops
/// whose Edge nearest to the cursor is visible and within the capture
/// radius. Empty when auto-snap is off.
pub fn hovered_circle_centers(scene: &Scene, q: &Query) -> Vec<DVec3> {
    if !q.snap {
        return Vec::new();
    }
    let hit = q.pick(scene).map(|h| h.face);
    let sight = q.sight(scene);
    let mut centers: Vec<DVec3> = Vec::new();
    for_each_loop(scene, q, |face, ring, cut| {
        let Some(c) = circle_center(ring) else {
            return;
        };
        if centers.iter().any(|x| x.abs_diff_eq(c, 1e-6)) {
            return;
        }
        let near = (0..ring.len())
            .filter_map(|i| edge_capture(q, ring[i], ring[(i + 1) % ring.len()], cut))
            .min_by(|(_, a), (_, b)| a.total_cmp(b))
            .is_some_and(|(p, _)| sight.sees(p));
        if near || Some(face) == hit && sees_circle(cut, &sight, ring) {
            centers.push(c);
        }
    });
    centers
}

impl Candidates {
    fn collect(scene: &Scene, q: &Query) -> Self {
        let mut points = vec![(DVec3::ZERO, InferenceKind::Origin)];
        let mut circles = Vec::new();
        let mut edges = Vec::new();
        let hides = |cut: Option<&Section>, p: DVec3| cut.is_some_and(|s| s.hides(p));
        for_each_loop(scene, q, |_, l, cut| {
            let mut point = |p, kind| {
                if !hides(cut, p) {
                    points.push((p, kind));
                }
            };
            for (i, &a) in l.iter().enumerate() {
                let b = l[(i + 1) % l.len()];
                point(a, InferenceKind::Endpoint);
                point((a + b) / 2.0, InferenceKind::Midpoint);
                edges.push((a, b, cut.copied()));
            }
            if let Some(c) = circle_center(l) {
                point(c, InferenceKind::Center);
                if captured(q, c).is_some() {
                    circles.push((c, l.to_vec(), cut.copied()));
                }
            }
        });
        // The outline of a cut Mesh Body has a point per triangle: only its Edges.
        for l in q.cut_bodies(BodyKind::Mesh).flat_map(|b| b.loops()) {
            edges.extend((0..l.len()).map(|i| (l[i], l[(i + 1) % l.len()], None)));
        }
        for e in scene.edges.iter().filter(|e| !q.exclude.contains(&e.id)) {
            let cut = q.sketch_cut();
            let ends = [e.a, e.b].map(|p| (p, InferenceKind::Endpoint));
            let middle = ((e.a + e.b) / 2.0, InferenceKind::Midpoint);
            let shown = ends.into_iter().chain([middle]);
            points.extend(shown.filter(|(p, _)| !hides(cut, *p)));
            edges.push((e.a, e.b, cut.copied()));
        }
        let mut guides = Vec::new();
        for g in scene.guides.iter().filter(|g| !q.exclude.contains(&g.id)) {
            match g.direction {
                Some(d) => guides.push((g.point, d)),
                None => points.push((g.point, InferenceKind::GuidePoint)),
            }
        }
        for (i, &(p, d)) in guides.iter().enumerate() {
            let crossings = edges
                .iter()
                .filter_map(|(a, b, cut)| {
                    line_crossing(p, d, *a, *b - *a, true).filter(|x| !hides(cut.as_ref(), *x))
                })
                .chain(
                    guides[i + 1..]
                        .iter()
                        .filter_map(|&(p2, d2)| line_crossing(p, d, p2, d2, false)),
                );
            points.extend(crossings.map(|x| (x, InferenceKind::Intersection)));
        }
        Candidates {
            points,
            circles,
            edges,
            guides,
        }
    }
}

/// Where the line `p + t·d` meets the line `a + s·e` (within the merge
/// tolerance); with `segment`, only for `s` in 0..=1. `None` if they are
/// parallel or pass each other.
fn line_crossing(p: DVec3, d: DVec3, a: DVec3, e: DVec3, segment: bool) -> Option<DVec3> {
    let w = p - a;
    let (dd, de, ee) = (d.dot(d), d.dot(e), e.dot(e));
    let denom = dd * ee - de * de;
    if denom <= 1e-12 * dd * ee {
        return None;
    }
    let (dw, ew) = (d.dot(w), e.dot(w));
    let t = (de * ew - ee * dw) / denom;
    let s = (dd * ew - de * dw) / denom;
    let tol = crate::tolerance::MERGE_TOLERANCE;
    let reach = tol / ee.sqrt();
    if segment && !(-reach..=1.0 + reach).contains(&s) {
        return None;
    }
    let (x, y) = (p + d * t, a + e * s);
    (x.distance(y) <= tol).then_some(y)
}

/// Center of `ring` if it is a circle polygon: at least 8 vertices, all at
/// the same distance from their centroid.
fn circle_center(ring: &[DVec3]) -> Option<DVec3> {
    if ring.len() < 8 {
        return None;
    }
    let c = ring.iter().copied().sum::<DVec3>() / ring.len() as f64;
    let (lo, hi) = ring
        .iter()
        .map(|p| p.distance(c))
        .fold((f64::INFINITY, 0.0f64), |(lo, hi), r| {
            (lo.min(r), hi.max(r))
        });
    (hi > 0.0 && hi - lo <= 1e-6 * hi.max(1.0)).then_some(c)
}

/// Whether some of the circle polygon `ring` is seen.
fn sees_circle(cut: Option<&Section>, sight: &Sight, ring: &[DVec3]) -> bool {
    ring.iter()
        .step_by(ring.len().div_ceil(CIRCLE_SAMPLES))
        .any(|p| !cut.is_some_and(|s| s.hides(*p)) && sight.sees(*p))
}

fn priority(kind: InferenceKind) -> u8 {
    match kind {
        InferenceKind::Endpoint => 0,
        InferenceKind::Origin => 1,
        InferenceKind::Center | InferenceKind::GuidePoint => 2,
        _ => 3,
    }
}

/// Screen distance from the cursor if `p` is within the capture radius.
fn captured(q: &Query, p: DVec3) -> Option<f64> {
    let d = (q.to_screen)(p)?.distance(q.cursor);
    (d <= q.radius_px).then_some(d)
}

/// Distance along the ray, to prefer what is nearer to the eye.
fn depth(q: &Query, p: DVec3) -> f64 {
    (p - q.ray.origin).dot(q.ray.dir)
}

impl Constraint {
    /// Moves `p` onto the constraint (perpendicular projection).
    pub fn project(self, p: DVec3) -> DVec3 {
        match self {
            Constraint::None => p,
            Constraint::Plane { point, normal } => {
                let n = normal.normalize();
                p - n * n.dot(p - point)
            }
            Constraint::Line { point, dir } => {
                point + dir * dir.dot(p - point) / dir.length_squared()
            }
        }
    }
}

/// A snapped inference at geometry point `p`, moved onto the constraint.
fn snapped(q: &Query, p: DVec3, kind: InferenceKind) -> Inference {
    let point = q.constraint.project(p);
    Inference {
        from: (!point.abs_diff_eq(p, 1e-9)).then_some(p),
        ..Inference::at(point, kind)
    }
}

fn snap_points(c: &Candidates, q: &Query, sight: &Sight) -> Option<Inference> {
    // Behind a Body the origin still attracts, but not from what is in sight.
    let origin = match sight.sees(DVec3::ZERO) {
        true => priority(InferenceKind::Origin),
        false => u8::MAX,
    };
    // Ties within half a pixel go to the higher-priority kind, then the nearer point.
    let key = |&(p, k): &(DVec3, InferenceKind)| {
        let priority = match k {
            InferenceKind::Origin => origin,
            _ => priority(k),
        };
        captured(q, p).map(|d| ((d * 2.0).round() as i64, priority, depth(q, p)))
    };
    let sees = |&(_, (p, k)): &(_, (DVec3, InferenceKind))| match k {
        InferenceKind::Origin => true,
        InferenceKind::Center => c
            .circles
            .iter()
            .any(|(center, ring, cut)| *center == p && sees_circle(cut.as_ref(), sight, ring)),
        _ => sight.sees(p),
    };
    let mut near: Vec<_> = c
        .points
        .iter()
        .filter_map(|cand| key(cand).map(|k| (k, *cand)))
        .collect();
    near.sort_by(|(a, _), (b, _)| a.partial_cmp(b).expect("finite"));
    // Every Face at a corner offers it.
    near.dedup_by(|a, b| a.1 == b.1);
    near.into_iter()
        .find(sees)
        .map(|(_, (p, k))| snapped(q, p, k))
}

/// Ray parameter `t` and line parameter `s` of the closest approach between
/// the ray and the line `a + s·d`; `None` if they are (nearly) parallel.
pub(crate) fn ray_line(ray: &Ray, a: DVec3, d: DVec3) -> Option<(f64, f64)> {
    let w = ray.origin - a;
    let (rr, rd, dd) = (ray.dir.length_squared(), ray.dir.dot(d), d.length_squared());
    let (rw, dw) = (ray.dir.dot(w), d.dot(w));
    let denom = rr * dd - rd * rd;
    if denom <= 1e-9 * rr * dd {
        return None;
    }
    Some(((rd * dw - dd * rw) / denom, (rr * dw - rd * rw) / denom))
}

/// The point of the Edge `a`–`b` nearest the ray and its screen distance
/// from the cursor, if within the capture radius and not hidden by `cut`.
fn edge_capture(q: &Query, a: DVec3, b: DVec3, cut: Option<&Section>) -> Option<(DVec3, f64)> {
    let (_, s) = ray_line(&q.ray, a, b - a)?;
    let p = a + (b - a) * s.clamp(0.0, 1.0);
    if cut.is_some_and(|s| s.hides(p)) {
        return None;
    }
    captured(q, p).map(|d| (p, d))
}

/// The point of the guide line `a + s·d` nearest the ray and its screen
/// distance from the cursor, if within the capture radius.
fn guide_capture(q: &Query, a: DVec3, d: DVec3) -> Option<(DVec3, f64)> {
    let (t, s) = ray_line(&q.ray, a, d)?;
    if t < 0.0 {
        return None;
    }
    let p = a + d * s;
    captured(q, p).map(|dist| (p, dist))
}

/// Edges win over guide lines at the same distance.
fn snap_edges(c: &Candidates, q: &Query, sight: &Sight) -> Option<Inference> {
    let edges = c.edges.iter().filter_map(|&(a, b, ref cut)| {
        let (p, dist) = edge_capture(q, a, b, cut.as_ref())?;
        Some((
            (dist.round(), 0, depth(q, p)),
            p,
            b - a,
            InferenceKind::OnEdge,
        ))
    });
    let guides = c.guides.iter().filter_map(|&(a, d)| {
        let (p, dist) = guide_capture(q, a, d)?;
        Some(((dist.round(), 1, depth(q, p)), p, d, InferenceKind::OnGuide))
    });
    let mut near: Vec<_> = edges.chain(guides).collect();
    near.sort_by(|x, y| x.0.partial_cmp(&y.0).expect("finite"));
    // Both Faces at an Edge offer it.
    near.dedup_by(|a, b| a.3 == b.3 && a.1.abs_diff_eq(b.1, 1e-9));
    near.into_iter()
        .find(|(_, p, ..)| sight.sees(*p))
        .map(|(_, p, dir, kind)| Inference {
            direction: Some(dir.normalize()),
            ..snapped(q, p, kind)
        })
}

fn snap_axes(q: &Query) -> Option<Inference> {
    let origins = q
        .start
        .map(|s| (s, true))
        .into_iter()
        .chain([(DVec3::ZERO, false)]);
    let mut best: Option<(f64, Inference)> = None;
    for (origin, from_start) in origins {
        for axis in Axis::ALL {
            let d = axis.dir();
            if let Constraint::Plane { normal, .. } = q.constraint
                && normal.normalize().dot(d).abs() > 1e-9
            {
                continue;
            }
            let Some((_, s)) = ray_line(&q.ray, origin, d) else {
                continue;
            };
            let p = q.constraint.project(origin + d * s);
            if let Some(dist) = captured(q, p)
                && best.as_ref().is_none_or(|(b, _)| dist < *b)
            {
                let kind = InferenceKind::OnAxis { axis, from_start };
                let i = Inference {
                    direction: Some(d),
                    ..Inference::at(p, kind)
                };
                best = Some((dist, i));
            }
        }
    }
    best.map(|(_, i)| i)
}

/// The cursor point without snapping: on the constraint, a Face or the ground.
fn base(scene: &Scene, q: &Query) -> Option<Inference> {
    match q.constraint {
        Constraint::Line { point, dir } => {
            let s = ray_line(&q.ray, point, dir).map_or(0.0, |(_, s)| s);
            let kind = match Axis::of(dir) {
                Some(axis) => InferenceKind::OnAxis {
                    axis,
                    from_start: true,
                },
                None => InferenceKind::OnLine,
            };
            Some(Inference {
                direction: Some(dir.normalize()),
                ..Inference::at(point + dir * s, kind)
            })
        }
        Constraint::Plane { point, normal } => q
            .ray
            .hit_plane(point, normal)
            .map(|p| Inference::on_plane(p, normal)),
        Constraint::None => {
            if let Some(hit) = q.pick(scene) {
                return Some(Inference {
                    face: Some(hit),
                    ..Inference::at(hit.point, InferenceKind::OnFace)
                });
            }
            // On cut material, not on the ground behind it.
            if let Some(s) = q.section
                && let Some((_, p)) = scene.section_hit(&q.ray, q.exclude, s)
            {
                return Some(Inference::on_plane(p, s.plane.normal));
            }
            q.ray
                .hit_z_plane(0.0)
                .map(|p| Inference::at(p, InferenceKind::Ground))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn circle_polygons_have_a_center_and_rectangles_do_not() {
        let n = 32;
        let ring: Vec<DVec3> = (0..n)
            .map(|i| {
                let a = i as f64 / n as f64 * std::f64::consts::TAU;
                DVec3::new(3.0 + 2.0 * a.cos(), -1.0 + 2.0 * a.sin(), 4.0)
            })
            .collect();
        assert!(
            circle_center(&ring)
                .unwrap()
                .abs_diff_eq(DVec3::new(3.0, -1.0, 4.0), 1e-9)
        );
        let square = [DVec3::ZERO, DVec3::X, DVec3::new(1.0, 1.0, 0.0), DVec3::Y];
        assert_eq!(circle_center(&square), None);
    }

    #[test]
    fn ray_line_closest_approach() {
        let ray = Ray {
            origin: DVec3::new(5.0, 3.0, 10.0),
            dir: DVec3::NEG_Z,
        };
        let (t, s) = ray_line(&ray, DVec3::ZERO, DVec3::X * 2.0).unwrap();
        assert!((t - 10.0).abs() < 1e-12 && (s - 2.5).abs() < 1e-12);
        assert!(ray_line(&ray, DVec3::ZERO, DVec3::Z).is_none());
    }
}
