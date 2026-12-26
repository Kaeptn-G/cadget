//! Templates the user saved: taking a part of a scene out, and putting it
//! into another one.

use std::sync::Arc;

use glam::DVec3;

use super::transform::{RIGID, carry, transformed_body};
use super::{finite, plane};
use crate::command::{CommandError, Outcome, PlaceTemplate};
use crate::draw::{drawing_axes, place_outline};
use crate::measure::bounds;
use crate::scene::{EntityId, Group, Scene, SketchFace};
use crate::tolerance::MERGE_TOLERANCE;

/// The entities `ids` of `scene` (Groups with all that is in them) as a scene of their own that
/// [`PlaceTemplate`] takes: the middle of the underside lies at the origin. A flat drawing, however it
/// was turned, lies on the ground with the front of its Faces up. `None` if nothing in `ids` has a size.
pub fn template_of(scene: &Scene, ids: &[EntityId]) -> Option<Scene> {
    let mut t = scene.clone();
    let bodies = scene.bodies_in(ids);
    t.bodies.retain(|b| bodies.contains(&b.id));
    t.sketch.retain(|s| ids.contains(&s.id));
    t.edges.retain(|e| ids.contains(&e.id));
    t.guides.retain(|g| ids.contains(&g.id));
    t.groups
        .retain(|g| ids.contains(&g.id) || ids.iter().any(|id| scene.is_inside(g.id, *id)));
    t.prune_groups();
    // Hidden, it would be placed without being seen.
    for id in top_level(&t) {
        (t.bodies.iter_mut().filter(|b| b.id == id)).for_each(|b| b.hidden = false);
        (t.groups.iter_mut().filter(|g| g.id == id)).for_each(|g| g.hidden = false);
    }
    if let Some((u, v, n)) = flat(&t).filter(|(.., n)| *n != DVec3::Z) {
        map(&mut t, |p| DVec3::new(p.dot(u), p.dot(v), p.dot(n)));
    }
    for s in t.sketch.iter_mut().filter(|s| s.normal.z < -1.0 + 1e-9) {
        s.outline.reverse();
        s.holes.iter_mut().for_each(|h| h.reverse());
        s.normal = DVec3::Z;
    }
    let all: Vec<EntityId> = (t.bodies.iter().map(|b| b.id))
        .chain(t.sketch.iter().map(|s| s.id))
        .chain(t.edges.iter().map(|e| e.id))
        .collect();
    let (lo, hi) = bounds(&t, &all)?;
    let anchor = ((lo + hi) / 2.0).with_z(lo.z);
    if anchor.length() > 1e-9 {
        map(&mut t, |p| p - anchor);
    }
    Some(t)
}

/// The Bodies and Groups of `scene` that are in no Group.
fn top_level(scene: &Scene) -> Vec<EntityId> {
    let ids = (scene.groups.iter().map(|g| g.id)).chain(scene.bodies.iter().map(|b| b.id));
    ids.filter(|id| scene.parent(*id).is_none()).collect()
}

/// The axes of the plane that holds all of `scene`, if it is a flat drawing.
fn flat(scene: &Scene) -> Option<(DVec3, DVec3, DVec3)> {
    let first = scene.sketch.first().filter(|_| scene.bodies.is_empty())?;
    let n = first.normal.try_normalize()?;
    let mut points = (scene
        .sketch
        .iter()
        .flat_map(|s| s.loops().flatten().copied()))
    .chain(scene.edges.iter().flat_map(|e| [e.a, e.b]));
    let flat = points.all(|p| (p - first.outline[0]).dot(n).abs() < MERGE_TOLERANCE);
    let (u, v) = drawing_axes(n, None).filter(|_| flat)?;
    Some((u, v, n))
}

/// Moves and turns all of `scene` by the rigid motion `point`.
fn map(scene: &mut Scene, point: impl Fn(DVec3) -> DVec3) {
    let origin = point(DVec3::ZERO);
    let turn = |d: DVec3| (point(d) - origin).normalize();
    for b in &mut scene.bodies {
        let mesh = Arc::make_mut(&mut b.mesh);
        mesh.vertices.iter_mut().for_each(|p| *p = point(*p));
    }
    for s in &mut scene.sketch {
        let points = s.outline.iter_mut().chain(s.holes.iter_mut().flatten());
        points.for_each(|p| *p = point(*p));
        s.normal = turn(s.normal);
    }
    for e in &mut scene.edges {
        (e.a, e.b) = (point(e.a), point(e.b));
    }
    for g in &mut scene.guides {
        g.point = point(g.point);
        g.direction = g.direction.map(turn);
    }
}

pub(super) fn place_template(
    scene: &mut Scene,
    c: &PlaceTemplate,
) -> Result<Outcome, CommandError> {
    finite(&c.point)?;
    let (u, v, n) = plane(c.normal, c.x_axis)?;
    let invalid = |why: String| CommandError::Invalid(format!("template '{}' {why}", c.name));
    let content = (c.content.as_deref()).ok_or_else(|| invalid("is not there".into()))?;
    content
        .validate()
        .map_err(|e| invalid(format!("is broken: {e}")))?;
    let origin = DVec3::from_array(c.point);
    let point = |p: DVec3| origin + u * p.x + v * p.y + n * p.z;
    let turn = |d: DVec3| u * d.x + v * d.y + n * d.z;

    let mut new_ids = std::collections::HashMap::new();
    for b in &content.bodies {
        let mut body = transformed_body(b, false, &point)?;
        for f in &mut Arc::make_mut(&mut body.mesh).faces {
            f.id = scene.alloc_id();
        }
        body.id = scene.alloc_id();
        carry(RIGID, &b.mesh, &body.mesh);
        new_ids.insert(b.id, body.id);
        scene.bodies.push(body);
    }
    for g in &content.groups {
        new_ids.insert(g.id, scene.alloc_id());
    }
    for g in &content.groups {
        scene.groups.push(Group {
            id: new_ids[&g.id],
            children: g.children.iter().map(|c| new_ids[c]).collect(),
            ..g.clone()
        });
    }
    let top = top_level(content);
    let before = scene.clone();
    for g in &content.guides {
        let mut g = g.clone();
        g.id = scene.alloc_id();
        g.point = point(g.point);
        g.direction = g.direction.map(|d| turn(d).normalize());
        scene.guides.push(g);
    }
    for e in &content.edges {
        let mut e = e.clone();
        e.id = scene.alloc_id();
        (e.a, e.b) = (point(e.a), point(e.b));
        scene.edges.push(e);
    }
    for s in &content.sketch {
        let ring = |r: &Vec<DVec3>| r.iter().map(|p| point(*p)).collect::<Vec<_>>();
        place_face(
            scene,
            SketchFace {
                id: s.id,
                outline: ring(&s.outline),
                holes: s.holes.iter().map(ring).collect(),
                normal: turn(s.normal).normalize(),
            },
        );
    }
    let mut out = crate::sketch::changes(&before, scene);
    out.created
        .splice(0..0, top.iter().map(|id| new_ids[id]))
        .for_each(drop);
    let guides = scene.guides[before.guides.len()..].iter();
    out.created.extend(guides.map(|g| g.id));
    match out.created.is_empty() && out.modified.is_empty() {
        true => Err(invalid("is empty".into())),
        false => Ok(out),
    }
}

/// Divides the Body Faces that `face` lies on along its outline and holes;
/// if there are none, it becomes a Sketch Face with a new id.
fn place_face(scene: &mut Scene, mut face: SketchFace) {
    let on_body =
        (face.loops()).any(|ring| crate::sketch::crosses_body_face(scene, ring, face.normal));
    if on_body {
        let normal = face.normal;
        place_outline(scene, face.outline, normal);
        for mut hole in face.holes {
            hole.reverse(); // clockwise until now
            place_outline(scene, hole, normal);
        }
    } else {
        face.id = scene.alloc_id();
        scene.sketch.push(face);
    }
}
