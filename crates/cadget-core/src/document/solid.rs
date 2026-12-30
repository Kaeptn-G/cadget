//! Commands that shape Bodies: booleans, push/pull, scaling or rotating a Face, and delete.

use super::finite;
use super::transform::{RIGID, rotation, transform_entities, turn_axis};
use crate::boolean::{BooleanColors, BooleanOp};
use crate::color::Color;
use crate::command::{Boolean, CommandError, Delete, Outcome, PushPull, RotateFace, ScaleFace};
use crate::import::TriMesh;
use crate::mesh::FaceMesh;
use crate::scene::{Body, BodyKind, EntityId, Scene};
use crate::tolerance::is_negligible;
use glam::DVec3;
use std::collections::HashSet;
use std::sync::Arc;

pub(super) fn boolean(scene: &mut Scene, c: &Boolean) -> Result<Outcome, CommandError> {
    let mut outcome = Outcome {
        modified: vec![c.target],
        ..Default::default()
    };
    // The one color of all, taken before the first Body is gone.
    let of = |id| (scene.body(id).map(|b| b.color)).ok_or(CommandError::NotFound(id));
    let single = match c.colors {
        BooleanColors::Keep => None,
        BooleanColors::Target => Some(of(c.target)?),
        BooleanColors::Tool => Some(of(c.tool)?),
    };
    for &tool in std::iter::once(&c.tool).chain(&c.also) {
        apply_tool(scene, c, tool, single)?;
        if !c.keep_tool {
            outcome.removed.push(tool);
        }
    }
    Ok(outcome)
}

/// One step of a Boolean: `tool` applied to the target. With `single` both
/// are in that color, so flush Faces become one.
fn apply_tool(
    scene: &mut Scene,
    c: &Boolean,
    tool_id: EntityId,
    single: Option<Option<Color>>,
) -> Result<(), CommandError> {
    if c.target == tool_id {
        return Err(CommandError::Invalid(
            "target and tool must be different Bodies".into(),
        ));
    }
    let ti = scene
        .bodies
        .iter()
        .position(|b| b.id == c.target)
        .ok_or(CommandError::NotFound(c.target))?;
    let tool = scene.body(tool_id).ok_or(CommandError::NotFound(tool_id))?;
    let (mut target, mut tool) = (scene.bodies[ti].clone(), tool.clone());
    if let Some(color) = single {
        for b in [&mut target, &mut tool] {
            b.color = color;
            if b.mesh.has_face_colors() {
                Arc::make_mut(&mut b.mesh).set_face_colors(None);
            }
        }
    }
    match c.op {
        BooleanOp::Union => keep_colors(&mut target, &mut tool),
        // The new surface has the color of the target.
        BooleanOp::Subtract | BooleanOp::Intersect if tool.mesh.has_face_colors() => {
            Arc::make_mut(&mut tool.mesh).set_face_colors(None);
        }
        BooleanOp::Subtract | BooleanOp::Intersect => {}
    }
    scene.bodies[ti].color = target.color;
    let (a, b) = (target.mesh, tool.mesh);
    let mut mesh = crate::boolean::boolean(&a, &b, c.op, || scene.alloc_id())
        .map_err(CommandError::Invalid)?;
    if scene.bodies[ti].kind == BodyKind::Mesh {
        mesh = TriMesh::from_faces(&mesh).triangle_faces(|| scene.alloc_id());
    } else if c.keep_tool {
        // The tool keeps its Faces, so those the target got from it need new ids.
        let kept: HashSet<EntityId> = b.faces.iter().map(|f| f.id).collect();
        for f in mesh.faces.iter_mut().filter(|f| kept.contains(&f.id)) {
            f.id = scene.alloc_id();
        }
    }
    scene.bodies[ti].mesh = Arc::new(mesh);
    if !c.keep_tool {
        scene.bodies.retain(|b| b.id != tool_id);
    }
    Ok(())
}

/// Before both become one Body in the color of `target`: gives the Faces that
/// look different in it a color of their own.
fn keep_colors(target: &mut Body, tool: &mut Body) {
    let plain = |b: &Body| b.color.is_none() && b.cached().face_colors().contains(&None);
    if target.color.is_some() && plain(tool) {
        // A Face cannot have less color than its Body.
        for f in &mut Arc::make_mut(&mut target.mesh).faces {
            f.color = f.color.or(target.color);
        }
        target.color = None;
    }
    if tool.color == target.color && !tool.mesh.has_face_colors() {
        return;
    }
    for f in &mut Arc::make_mut(&mut tool.mesh).faces {
        f.color = f.color.or(tool.color).filter(|c| Some(*c) != target.color);
    }
}

pub(super) fn push_pull(scene: &mut Scene, c: &PushPull) -> Result<Outcome, CommandError> {
    finite(&[c.distance])?;
    if is_negligible(c.distance) {
        return Err(CommandError::Invalid("distance must not be zero".into()));
    }
    if let Some(i) = scene.sketch.iter().position(|s| s.id == c.face) {
        let sketch = scene.sketch.remove(i);
        let mesh = FaceMesh::prism_with_holes(
            &sketch.outline,
            &sketch.holes,
            sketch.normal,
            c.distance,
            || scene.alloc_id(),
        );
        let id = scene.alloc_id();
        let name = format!("Body {}", scene.bodies.len() + 1);
        scene.bodies.push(Body {
            id,
            name,
            kind: BodyKind::Editable,
            mesh: Arc::new(mesh),
            hidden: false,
            color: None,
        });
        return Ok(Outcome {
            created: vec![id],
            removed: vec![sketch.id],
            ..Default::default()
        });
    }
    let bi = scene
        .bodies
        .iter()
        .position(|b| b.mesh.face_index(c.face).is_some())
        .ok_or(CommandError::NotFound(c.face))?;
    editable(&scene.bodies[bi])?;
    let mut mesh = (*scene.bodies[bi].mesh).clone();
    let fi = mesh.face_index(c.face).expect("found above");
    mesh.push_pull(fi, c.distance, || scene.alloc_id())
        .map_err(CommandError::Invalid)?;
    scene.bodies[bi].mesh = Arc::new(mesh);
    Ok(Outcome {
        modified: vec![scene.bodies[bi].id],
        ..Default::default()
    })
}

pub(super) fn delete(scene: &mut Scene, c: &Delete) -> Result<Outcome, CommandError> {
    if !scene.contains(c.id) {
        return Err(CommandError::NotFound(c.id));
    }
    scene.sketch.retain(|s| s.id != c.id);
    scene.edges.retain(|e| e.id != c.id);
    scene.bodies.retain(|b| b.id != c.id);
    scene.guides.retain(|g| g.id != c.id);
    let mut removed = vec![c.id];
    if scene.group(c.id).is_some() {
        let inside: Vec<EntityId> = scene
            .groups
            .iter()
            .map(|g| g.id)
            .chain(scene.bodies.iter().map(|b| b.id))
            .filter(|&x| scene.is_inside(x, c.id))
            .collect();
        scene.bodies.retain(|b| !inside.contains(&b.id));
        scene
            .groups
            .retain(|g| g.id != c.id && !inside.contains(&g.id));
        removed.extend(inside);
    }
    Ok(Outcome {
        removed,
        ..Default::default()
    })
}

/// Refuses a Mesh Body, whose Faces cannot be worked on.
pub(super) fn editable(body: &Body) -> Result<(), CommandError> {
    match body.kind {
        BodyKind::Editable => Ok(()),
        BodyKind::Mesh => Err(CommandError::Invalid(format!(
            "'{}' is a Mesh Body; convert_body it to editable first",
            body.name
        ))),
    }
}

pub(super) fn scale_face(scene: &mut Scene, c: &ScaleFace) -> Result<Outcome, CommandError> {
    finite(&[c.factor])?;
    finite(&c.center.unwrap_or_default())?;
    if c.factor < 0.0 {
        return Err(CommandError::Invalid(
            "the factor must not be negative".into(),
        ));
    }
    if c.factor == 1.0 {
        return Err(CommandError::Invalid("factor 1 changes nothing".into()));
    }
    let center = match c.center {
        Some(p) => DVec3::from_array(p),
        None => {
            crate::measure::face_middle(scene, c.face)
                .ok_or(CommandError::NotFound(c.face))?
                .0
        }
    };
    if let Some(sketch) = scene.sketch.iter().find(|s| s.id == c.face) {
        if c.factor == 0.0 {
            return Err(CommandError::Invalid(
                "only a face of a body can shrink to a tip".into(),
            ));
        }
        let off = sketch.normal * sketch.normal.dot(center - sketch.outline[0]);
        let center = center - off;
        return transform_entities(
            scene,
            &[c.face],
            false,
            RIGID,
            |p| center + (p - center) * c.factor,
            |n| n,
        );
    }
    let bi = scene
        .bodies
        .iter()
        .position(|b| b.mesh.face_index(c.face).is_some())
        .ok_or(CommandError::NotFound(c.face))?;
    editable(&scene.bodies[bi])?;
    let mut mesh = (*scene.bodies[bi].mesh).clone();
    let fi = mesh.face_index(c.face).expect("found above");
    mesh.scale_face(fi, center, c.factor)
        .map_err(CommandError::Invalid)?;
    scene.bodies[bi].mesh = Arc::new(mesh);
    Ok(Outcome {
        modified: vec![scene.bodies[bi].id],
        ..Default::default()
    })
}

pub(super) fn rotate_face(scene: &mut Scene, c: &RotateFace) -> Result<Outcome, CommandError> {
    let axis = turn_axis(c.center, c.axis, c.angle, false)?;
    if scene.sketch.iter().any(|s| s.id == c.face) {
        return Err(CommandError::Invalid(
            "only a face of a body can be rotated on its own".into(),
        ));
    }
    let bi = scene
        .bodies
        .iter()
        .position(|b| b.mesh.face_index(c.face).is_some())
        .ok_or(CommandError::NotFound(c.face))?;
    editable(&scene.bodies[bi])?;
    let crossed = scene.bodies[bi].cached().report().crossings;
    let mut mesh = (*scene.bodies[bi].mesh).clone();
    let fi = mesh.face_index(c.face).expect("found above");
    let turn = rotation(axis, c.angle);
    mesh.rotate_face(fi, DVec3::from_array(c.center), turn, || scene.alloc_id())
        .map_err(CommandError::Invalid)?;
    let body = Body {
        mesh: Arc::new(mesh),
        ..scene.bodies[bi].clone()
    };
    // Also where Faces with a common corner pass through each other.
    if body.cached().report().crossings > crossed {
        return Err(CommandError::Invalid(
            "the body would run into itself".into(),
        ));
    }
    scene.bodies[bi] = body;
    Ok(Outcome {
        modified: vec![scene.bodies[bi].id],
        ..Default::default()
    })
}
