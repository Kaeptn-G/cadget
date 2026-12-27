//! Rectangle selection in screen space.
//!
//! Like Inference, this works in screen pixels through a projection passed
//! in by the caller, so it needs no camera.

use glam::{DVec2, DVec3};

use crate::pick::Ray;
use crate::scene::{BodyKind, EntityId, Scene};
use crate::section::{Section, SectionView};
use crate::triangulate::point_in_polygon;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RectMode {
    /// Entirely inside the rectangle (dragged left to right).
    Window,
    /// Touched by the rectangle at all (dragged right to left).
    Crossing,
}

/// The Sketch Faces, loose Edges, guide points and Bodies selected by the
/// screen rectangle `min`–`max`. Guide lines are infinite and never selected so.
/// `to_screen` maps a world point to pixels, `None` if it is behind the
/// camera; such points never count as inside. With a `section` only the parts
/// it shows count.
pub fn select_in_rect(
    scene: &Scene,
    to_screen: &dyn Fn(DVec3) -> Option<DVec2>,
    min: DVec2,
    max: DVec2,
    mode: RectMode,
    section: Option<&SectionView>,
) -> Vec<EntityId> {
    let mut out = Vec::new();
    let sketch = section.and_then(SectionView::of_sketch);
    let hit = |mut loops: Vec<Vec<DVec3>>, cut: Option<&Section>| {
        if let Some(s) = cut {
            for l in &mut loops {
                *l = s.clip_ring(l);
            }
            loops.retain(|l| !l.is_empty());
        }
        !loops.is_empty() && hit(&loops, to_screen, min, max, mode)
    };
    for s in &scene.sketch {
        if hit(s.loops().cloned().collect(), sketch) {
            out.push(s.id);
        }
    }
    // An Edge is a two-point loop: its closing segment is the Edge itself.
    for e in &scene.edges {
        if hit(vec![vec![e.a, e.b]], sketch) {
            out.push(e.id);
        }
    }
    for g in scene.guides.iter().filter(|g| g.direction.is_none()) {
        if to_screen(g.point).is_some_and(|p| p.cmpge(min).all() && p.cmple(max).all()) {
            out.push(g.id);
        }
    }
    for b in scene.visible_bodies() {
        let loops: Vec<Vec<DVec3>> = b
            .mesh
            .faces
            .iter()
            .flat_map(|f| f.loops())
            .map(|l| b.mesh.loop_points(l))
            .collect();
        if hit(loops, section.and_then(|s| s.of_body(b.id))) {
            out.push(b.id);
        }
    }
    out
}

fn hit(
    loops: &[Vec<DVec3>],
    to_screen: &dyn Fn(DVec3) -> Option<DVec2>,
    min: DVec2,
    max: DVec2,
    mode: RectMode,
) -> bool {
    let inside = |p: DVec2| p.cmpge(min).all() && p.cmple(max).all();
    let screen: Vec<Vec<Option<DVec2>>> = loops
        .iter()
        .map(|l| l.iter().map(|p| to_screen(*p)).collect())
        .collect();
    match mode {
        RectMode::Window => screen.iter().flatten().all(|p| p.is_some_and(inside)),
        RectMode::Crossing => screen.iter().any(|ring| {
            let n = ring.len();
            let touches_edge = (0..n).any(|i| match (ring[i], ring[(i + 1) % n]) {
                (Some(a), Some(b)) => inside(a) || segment_meets_rect(a, b, min, max),
                (Some(a), None) | (None, Some(a)) => inside(a),
                (None, None) => false,
            });
            // The rectangle may also lie within a Face without touching its Edges.
            let encloses = || {
                let poly: Option<Vec<DVec2>> = ring.iter().copied().collect();
                poly.is_some_and(|p| point_in_polygon((min + max) / 2.0, &p))
            };
            touches_edge || encloses()
        }),
    }
}

/// True if the segment `a`–`b` crosses one of the rectangle's sides.
fn segment_meets_rect(a: DVec2, b: DVec2, min: DVec2, max: DVec2) -> bool {
    let corners = [min, DVec2::new(max.x, min.y), max, DVec2::new(min.x, max.y)];
    (0..4).any(|i| segments_cross(a, b, corners[i], corners[(i + 1) % 4]))
}

fn segments_cross(a: DVec2, b: DVec2, c: DVec2, d: DVec2) -> bool {
    let side = |p: DVec2, q: DVec2, r: DVec2| (q - p).perp_dot(r - p);
    let (d1, d2) = (side(c, d, a), side(c, d, b));
    let (d3, d4) = (side(a, b, c), side(a, b, d));
    d1 * d2 <= 0.0 && d3 * d4 <= 0.0 && (d1 != d2 || d3 != d4)
}

/// The sharp Edge of a visible Body nearest to `cursor` on screen: the Body and
/// the number of the Edge among its
/// [`feature_edges`](crate::cache::Cached::feature_edges). Like [`edge_near`]
/// otherwise. Mesh Bodies, whose Edges cannot be worked on, are left out.
pub fn sharp_edge_near(
    scene: &Scene,
    ray: &Ray,
    to_screen: &dyn Fn(DVec3) -> Option<DVec2>,
    cursor: DVec2,
    radius_px: f64,
    section: Option<&SectionView>,
    sees: &dyn Fn(DVec3) -> bool,
) -> Option<(EntityId, usize)> {
    let mut near = Vec::new();
    for body in scene
        .visible_bodies()
        .filter(|b| b.kind == BodyKind::Editable)
    {
        let cached = body.cached();
        let cut = section.and_then(|s| s.of_body(body.id));
        for (i, e) in cached.feature_edges().0.iter().enumerate() {
            let ends = e.map(|v| body.mesh.vertices[v as usize]);
            if let Some((d, p)) = distance_on_screen(ends, ray, to_screen, cursor, cut)
                && d <= radius_px
            {
                near.push((d, p, (body.id, i)));
            }
        }
    }
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    near.iter().find(|n| sees(n.1)).map(|n| n.2)
}

/// How far `cursor` is on screen from the Edge between `ends`, and the point
/// of the Edge there; `None` where a `section` or the camera hides it.
fn distance_on_screen(
    ends: [DVec3; 2],
    ray: &Ray,
    to_screen: &dyn Fn(DVec3) -> Option<DVec2>,
    cursor: DVec2,
    section: Option<&Section>,
) -> Option<(f64, DVec3)> {
    let (a, b) = match section {
        Some(s) => {
            let shown = s.clip_ring(&ends);
            (*shown.first()?, *shown.get(1)?)
        }
        None => (ends[0], ends[1]),
    };
    let (sa, sb) = (to_screen(a)?, to_screen(b)?);
    let d = crate::triangulate::point_segment_distance(cursor, sa, sb);
    // Of an Edge seen end-on any point will do.
    let s = crate::inference::ray_line(ray, a, b - a).map_or(0.0, |(_, s)| s);
    Some((d, a + (b - a) * s.clamp(0.0, 1.0)))
}

/// The loose Edge nearest to `cursor` on screen, if one is within `radius_px`;
/// with a `section` only where that shows it. `sees` tells whether a point
/// is seen: where the Edge is not, it cannot be picked.
pub fn edge_near(
    scene: &Scene,
    ray: &Ray,
    to_screen: &dyn Fn(DVec3) -> Option<DVec2>,
    cursor: DVec2,
    radius_px: f64,
    section: Option<&SectionView>,
    sees: &dyn Fn(DVec3) -> bool,
) -> Option<EntityId> {
    let cut = section.and_then(SectionView::of_sketch);
    scene
        .edges
        .iter()
        .filter_map(|e| {
            let (d, p) = distance_on_screen([e.a, e.b], ray, to_screen, cursor, cut)?;
            (d <= radius_px && sees(p)).then_some((d, e.id))
        })
        .min_by(|x, y| x.0.total_cmp(&y.0))
        .map(|(_, id)| id)
}

/// The guide nearest to `cursor` on screen, if one is within `radius_px`:
/// a guide point, or the point of a guide line nearest the cursor `ray`;
/// only where `sees` tells that it is seen.
pub fn guide_near(
    scene: &Scene,
    ray: &Ray,
    to_screen: &dyn Fn(DVec3) -> Option<DVec2>,
    cursor: DVec2,
    radius_px: f64,
    sees: &dyn Fn(DVec3) -> bool,
) -> Option<EntityId> {
    scene
        .guides
        .iter()
        .filter_map(|g| {
            let p = match g.direction {
                None => g.point,
                Some(d) => {
                    let (t, s) = crate::inference::ray_line(ray, g.point, d)?;
                    if t < 0.0 {
                        return None;
                    }
                    g.point + d * s
                }
            };
            let dist = to_screen(p)?.distance(cursor);
            (dist <= radius_px && sees(p)).then_some((dist, g.id))
        })
        .min_by(|x, y| x.0.total_cmp(&y.0))
        .map(|(_, id)| id)
}
