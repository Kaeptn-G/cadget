//! Moving, rotating and scaling, also of copies.

use super::finite;
use super::groups::{attach, no_nested};
use crate::command::{Command, CommandError, Move, Outcome, Rotate, Scale};
use crate::mesh::FaceMesh;
use crate::scene::{Body, EntityId, Group, Scene};
use glam::DVec3;
use std::sync::Arc;

pub(super) fn move_entities(scene: &mut Scene, c: &Move) -> Result<Outcome, CommandError> {
    finite(&c.offset)?;
    let offset = DVec3::from_array(c.offset);
    if !c.copy && offset.length() < crate::tolerance::MERGE_TOLERANCE {
        return Err(CommandError::Invalid("offset must not be zero".into()));
    }
    transform_entities(scene, &c.ids, c.copy, RIGID, |p| p + offset, |d| d)
}

pub(super) fn rotate_entities(scene: &mut Scene, c: &Rotate) -> Result<Outcome, CommandError> {
    let axis = turn_axis(c.center, c.axis, c.angle, c.copy)?;
    let r = rotation(axis, c.angle);
    let center = DVec3::from_array(c.center);
    transform_entities(
        scene,
        &c.ids,
        c.copy,
        RIGID,
        |p| center + r * (p - center),
        |d| r * d,
    )
}

/// The unit vector along `axis`, if a rotation about it makes sense: by no
/// `angle` only for a `copy`.
pub(super) fn turn_axis(
    center: [f64; 3],
    axis: [f64; 3],
    angle: f64,
    copy: bool,
) -> Result<DVec3, CommandError> {
    finite(&center)?;
    finite(&axis)?;
    finite(&[angle])?;
    let turns = angle / 360.0;
    if !copy && (turns - turns.round()).abs() < 1e-12 {
        return Err(CommandError::Invalid(
            "angle must not be zero or a full turn".into(),
        ));
    }
    DVec3::from_array(axis)
        .try_normalize()
        .ok_or_else(|| CommandError::Invalid("axis must not be zero".into()))
}

pub(super) fn scale_entities(scene: &mut Scene, c: &Scale) -> Result<Outcome, CommandError> {
    finite(&c.center)?;
    finite(&c.factors)?;
    let f = DVec3::from_array(c.factors);
    if f.abs().min_element() < 1e-9 {
        return Err(CommandError::Invalid("factors must not be zero".into()));
    }
    if !c.copy && f == DVec3::ONE {
        return Err(CommandError::Invalid(
            "factors [1, 1, 1] change nothing".into(),
        ));
    }
    let center = DVec3::from_array(c.center);
    let shape = Shape {
        mirrored: f.x * f.y * f.z < 0.0,
        keeps_angles: f.x.abs() == f.y.abs() && f.y.abs() == f.z.abs(),
    };
    // Normals transform with the inverse transpose, i.e. divide by the factors.
    transform_entities(
        scene,
        &c.ids,
        c.copy,
        shape,
        |p| center + (p - center) * f,
        |n| (n / f).normalize(),
    )
}

/// A Move, Rotate or Scale as one affine matrix.
#[derive(Clone, Debug, PartialEq)]
pub struct Transform {
    /// The ids the Command names.
    pub ids: Vec<EntityId>,
    /// Maps a point where it is to where the Command puts it.
    pub matrix: glam::DMat4,
    /// Whether the Command transforms copies and keeps the originals.
    pub copy: bool,
}

impl Command {
    /// The matrix a Move, Rotate or Scale applies; `None` for every other
    /// Command and for a Rotate about a zero axis. Lets a preview place
    /// unchanged meshes instead of transforming them.
    pub fn transform(&self) -> Option<Transform> {
        let (ids, matrix, copy) = match self {
            Command::Move(c) => (
                &c.ids,
                glam::DMat4::from_translation(DVec3::from_array(c.offset)),
                c.copy,
            ),
            Command::Rotate(c) => {
                let axis = DVec3::from_array(c.axis).try_normalize()?;
                let center = DVec3::from_array(c.center);
                let r = glam::DMat4::from_mat3(rotation(axis, c.angle));
                let m = glam::DMat4::from_translation(center)
                    * r
                    * glam::DMat4::from_translation(-center);
                (&c.ids, m, c.copy)
            }
            Command::Scale(c) => {
                let center = DVec3::from_array(c.center);
                let m = glam::DMat4::from_translation(center)
                    * glam::DMat4::from_scale(DVec3::from_array(c.factors))
                    * glam::DMat4::from_translation(-center);
                (&c.ids, m, c.copy)
            }
            _ => return None,
        };
        Some(Transform {
            ids: ids.clone(),
            matrix,
            copy,
        })
    }

    /// This Move, Rotate or Scale applied to `ids` instead; `None` for
    /// every other Command.
    pub fn with_ids(&self, ids: Vec<EntityId>) -> Option<Command> {
        let mut c = self.clone();
        match &mut c {
            Command::Move(m) => m.ids = ids,
            Command::Rotate(r) => r.ids = ids,
            Command::Scale(s) => s.ids = ids,
            _ => return None,
        }
        Some(c)
    }
}

/// Rotation matrix about the unit vector `axis` by `degrees` (Rodrigues).
/// Sine and cosine of multiples of 90° are exact, so quarter turns of
/// coordinates on the grid stay on it.
pub(super) fn rotation(axis: DVec3, degrees: f64) -> glam::DMat3 {
    let quarter = degrees / 90.0;
    let (s, c) = if quarter == quarter.round() {
        match (quarter as i64).rem_euclid(4) {
            0 => (0.0, 1.0),
            1 => (1.0, 0.0),
            2 => (0.0, -1.0),
            _ => (-1.0, 0.0),
        }
    } else {
        degrees.to_radians().sin_cos()
    };
    let k = axis;
    let cross = glam::DMat3::from_cols(
        DVec3::new(0.0, k.z, -k.y),
        DVec3::new(-k.z, 0.0, k.x),
        DVec3::new(k.y, -k.x, 0.0),
    );
    let outer = glam::DMat3::from_cols(k * k.x, k * k.y, k * k.z);
    glam::DMat3::IDENTITY * c + cross * s + outer * (1.0 - c)
}

/// What an affine transform does to shapes besides placing them.
#[derive(Clone, Copy)]
pub(super) struct Shape {
    /// A negative determinant: loops must be reversed.
    pub(super) mirrored: bool,
    /// A similarity (rigid, possibly mirrored, uniformly scaled): angles
    /// between Faces stay, so a mesh's edge analysis carries over.
    pub(super) keeps_angles: bool,
}

pub(super) const RIGID: Shape = Shape {
    mirrored: false,
    keeps_angles: true,
};

/// Gives `to`, a transform of `from` by `shape`, the edge analysis of `from`
/// if that keeps it.
pub(super) fn carry(shape: Shape, from: &Arc<FaceMesh>, to: &Arc<FaceMesh>) {
    if shape.keeps_angles {
        crate::cache::carry_edges(from, to);
    }
}

/// Applies an affine transform to Bodies, Sketch Faces, loose Edges and
/// Guides: `point` maps positions, `normal` maps Sketch Face normals, and a
/// mirroring `shape` reverses every loop so Faces keep their orientation.
/// With `copy` the transformed copies get new ids and the originals stay.
/// Fails if an Edge would become shorter than the merge tolerance.
pub(super) fn transform_entities(
    scene: &mut Scene,
    ids: &[EntityId],
    copy: bool,
    shape: Shape,
    point: impl Fn(DVec3) -> DVec3,
    normal: impl Fn(DVec3) -> DVec3,
) -> Result<Outcome, CommandError> {
    if ids.is_empty() {
        return Err(CommandError::Invalid("ids must not be empty".into()));
    }
    no_nested(scene, ids)?;
    for (i, id) in ids.iter().enumerate() {
        if ids[..i].contains(id) {
            return Err(CommandError::Invalid(format!(
                "id {} is listed twice",
                id.0
            )));
        }
        if !scene.contains(*id) {
            return Err(CommandError::NotFound(*id));
        }
    }
    let mut outcome = Outcome::default();
    for &id in ids {
        if scene.group(id).is_some() {
            if copy {
                let parent = scene.parent(id);
                let new = copy_group(scene, id, shape, &point)?;
                attach(scene, new, parent, Some(id));
                outcome.created.push(new);
            } else {
                for b in scene.bodies_in(&[id]) {
                    let bi = scene.bodies.iter().position(|x| x.id == b).expect("body");
                    let old = scene.bodies[bi].mesh.clone();
                    scene.bodies[bi] = transformed_body(&scene.bodies[bi], shape.mirrored, &point)?;
                    carry(shape, &old, &scene.bodies[bi].mesh);
                }
                outcome.modified.push(id);
            }
        } else if let Some(bi) = scene.bodies.iter().position(|b| b.id == id) {
            let old = scene.bodies[bi].mesh.clone();
            let body = transformed_body(&scene.bodies[bi], shape.mirrored, &point)?;
            if copy {
                let parent = scene.parent(id);
                let new = push_body_copy(scene, body, true);
                carry(shape, &old, &scene.body(new).expect("pushed").mesh);
                attach(scene, new, parent, Some(id));
                outcome.created.push(new);
            } else {
                scene.bodies[bi] = body;
                carry(shape, &old, &scene.bodies[bi].mesh);
                outcome.modified.push(id);
            }
        } else if let Some(gi) = scene.guides.iter().position(|g| g.id == id) {
            let mut guide = scene.guides[gi].clone();
            let from = guide.point;
            guide.point = point(from);
            // Directions map like the difference of two points.
            guide.direction = guide
                .direction
                .map(|d| (point(from + d) - guide.point).normalize());
            if copy {
                guide.id = scene.alloc_id();
                outcome.created.push(guide.id);
                scene.guides.push(guide);
            } else {
                scene.guides[gi] = guide;
                outcome.modified.push(id);
            }
        } else if let Some(ei) = scene.edges.iter().position(|e| e.id == id) {
            let mut edge = scene.edges[ei].clone();
            (edge.a, edge.b) = (point(edge.a), point(edge.b));
            if has_short_edge(&[edge.a, edge.b]) {
                return Err(collapsed());
            }
            if copy {
                edge.id = scene.alloc_id();
                outcome.created.push(edge.id);
                scene.edges.push(edge);
            } else {
                scene.edges[ei] = edge;
                outcome.modified.push(id);
            }
        } else {
            let si = scene
                .sketch
                .iter()
                .position(|s| s.id == id)
                .expect("checked above");
            let mut face = scene.sketch[si].clone();
            face.outline.iter_mut().for_each(|p| *p = point(*p));
            face.holes.iter_mut().flatten().for_each(|p| *p = point(*p));
            face.normal = normal(face.normal);
            if shape.mirrored {
                face.outline.reverse();
                face.holes.iter_mut().for_each(|h| h.reverse());
            }
            if face.loops().any(|l| has_short_edge(l)) {
                return Err(collapsed());
            }
            if copy {
                face.id = scene.alloc_id();
                outcome.created.push(face.id);
                scene.sketch.push(face);
            } else {
                scene.sketch[si] = face;
                outcome.modified.push(id);
            }
        }
    }
    Ok(outcome)
}

pub(super) fn collapsed() -> CommandError {
    CommandError::Invalid(format!(
        "an Edge would be shorter than the merge tolerance ({} mm)",
        crate::tolerance::MERGE_TOLERANCE
    ))
}

/// `body` with every vertex mapped by `point`; loops reversed when `mirrored`.
pub(super) fn transformed_body(
    body: &Body,
    mirrored: bool,
    point: &dyn Fn(DVec3) -> DVec3,
) -> Result<Body, CommandError> {
    let mut body = body.clone();
    let mesh = Arc::make_mut(&mut body.mesh);
    mesh.vertices.iter_mut().for_each(|v| *v = point(*v));
    if mirrored {
        for f in &mut mesh.faces {
            f.outer.reverse();
            f.holes.iter_mut().for_each(|h| h.reverse());
        }
    }
    let mesh = &body.mesh;
    let p = |i: u32| mesh.vertices[i as usize];
    let short = mesh.faces.iter().flat_map(|f| f.loops()).any(|l| {
        (0..l.len())
            .any(|k| p(l[k]).distance(p(l[(k + 1) % l.len()])) < crate::tolerance::MERGE_TOLERANCE)
    });
    if short {
        return Err(collapsed());
    }
    Ok(body)
}

/// Adds `body` as a copy with new ids for it and its Faces; returns its id.
pub(super) fn push_body_copy(scene: &mut Scene, mut body: Body, rename: bool) -> EntityId {
    for f in &mut Arc::make_mut(&mut body.mesh).faces {
        f.id = scene.alloc_id();
    }
    body.id = scene.alloc_id();
    if rename {
        body.name = format!("{} copy", body.name);
    }
    let id = body.id;
    scene.bodies.push(body);
    id
}

/// Copies the Group `id` and everything inside it, transformed; the copy is
/// not attached to any Group yet. Returns the copy's id.
pub(super) fn copy_group(
    scene: &mut Scene,
    id: EntityId,
    shape: Shape,
    point: &dyn Fn(DVec3) -> DVec3,
) -> Result<EntityId, CommandError> {
    let group = scene.group(id).cloned().expect("a Group");
    let mut children = Vec::new();
    for c in group.children {
        if scene.group(c).is_some() {
            children.push(copy_group(scene, c, shape, point)?);
        } else if let Some(b) = scene.body(c) {
            let old = b.mesh.clone();
            let body = transformed_body(b, shape.mirrored, point)?;
            let new = push_body_copy(scene, body, false);
            carry(shape, &old, &scene.body(new).expect("pushed").mesh);
            children.push(new);
        }
    }
    let new = scene.alloc_id();
    scene.groups.push(Group {
        id: new,
        name: format!("{} copy", group.name),
        children,
        hidden: group.hidden,
    });
    Ok(new)
}

pub(super) fn has_short_edge(ring: &[DVec3]) -> bool {
    (0..ring.len())
        .any(|i| ring[i].distance(ring[(i + 1) % ring.len()]) < crate::tolerance::MERGE_TOLERANCE)
}
