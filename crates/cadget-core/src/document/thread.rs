//! Threaded rods and holes.

use super::{body_index, finite, plane};
use crate::command::{CommandError, Outcome, Thread};
use crate::import::TriMesh;
use crate::mesh::FaceMesh;
use crate::scene::{Body, BodyKind, Scene};
use crate::thread::{Seat, ThreadSize, coarse_pitch, drill, plain, rod};
use glam::DVec3;
use std::sync::Arc;

pub(super) fn thread(scene: &mut Scene, c: &Thread) -> Result<Outcome, CommandError> {
    make(scene, c, false)
}

/// Puts the rod or hole of `c` into `scene` as a plain cylinder, to show what is
/// coming while its length is being dragged.
pub fn preview(scene: &mut Scene, c: &Thread) -> Result<Outcome, CommandError> {
    make(scene, c, true)
}

fn make(scene: &mut Scene, c: &Thread, quick: bool) -> Result<Outcome, CommandError> {
    finite(&c.center)?;
    let size = size(c)?;
    let (u, v, normal) = plane(c.normal, None)?;
    let seat = Seat {
        center: DVec3::from_array(c.center),
        u,
        v,
        normal,
    };
    let Some(id) = c.hole_in else {
        let next_id = || scene.alloc_id();
        let mesh = match quick {
            true => plain(None, &seat, &size, c.length, next_id),
            false => rod(&seat, &size, c.length, next_id),
        };
        return Ok(add_rod(scene, &size, mesh.map_err(CommandError::Invalid)?));
    };
    let bi = body_index(scene, id)?;
    let body = scene.bodies[bi].clone();
    let (cached, next_id) = (body.cached(), || scene.alloc_id());
    let mesh = match quick {
        true => plain(Some((&cached, &body.mesh)), &seat, &size, c.length, next_id),
        false => drill(&cached, &body.mesh, &seat, &size, c.length, next_id),
    };
    let mut mesh = mesh.map_err(CommandError::Invalid)?;
    if body.kind == BodyKind::Mesh {
        mesh = TriMesh::from_faces(&mesh).triangle_faces(|| scene.alloc_id());
    }
    scene.bodies[bi].mesh = Arc::new(mesh);
    Ok(Outcome {
        modified: vec![id],
        ..Default::default()
    })
}

fn size(c: &Thread) -> Result<ThreadSize, CommandError> {
    let pitch = c.pitch.or_else(|| coarse_pitch(c.diameter));
    let clearance = match c.hole_in {
        Some(_) => c.clearance,
        // A rod keeps its size.
        None => Some(0.0),
    };
    Ok(ThreadSize {
        diameter: c.diameter,
        pitch: pitch.ok_or_else(|| {
            CommandError::Invalid(format!(
                "there is no metric thread of {} mm diameter here: give a pitch",
                c.diameter
            ))
        })?,
        clearance: clearance.unwrap_or(ThreadSize::default().clearance),
    })
}

fn add_rod(scene: &mut Scene, size: &ThreadSize, mesh: FaceMesh) -> Outcome {
    let id = scene.alloc_id();
    scene.bodies.push(Body {
        id,
        name: format!("Thread {}", size.name()),
        kind: BodyKind::Editable,
        mesh: Arc::new(mesh),
        hidden: false,
        color: None,
    });
    Outcome {
        created: vec![id],
        ..Default::default()
    }
}
