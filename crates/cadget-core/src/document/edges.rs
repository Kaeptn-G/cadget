//! Chamfers and roundings.

use super::solid::editable;
use super::{body_index, finite};
use crate::command::{ChamferEdges, Command, CommandError, Outcome, RoundEdges};
use crate::rounding::{EdgeShape, Refusal, SharpEdges};
use crate::scene::{Body, EntityId, Scene};
use glam::DVec3;
use std::collections::BTreeSet;
use std::sync::Arc;

/// How far a point may be from the Edge it names, in mm. The middle of a true
/// arc lies a little beside the Edges that stand for it.
const NEAR: f64 = 0.1;

pub(super) fn chamfer_edges(scene: &mut Scene, c: &ChamferEdges) -> Result<Outcome, CommandError> {
    let shape = EdgeShape::Chamfer;
    shape_edges(scene, shape, c.body, c.size, &c.points, &c.faces).map_err(Failure::error)
}

pub(super) fn round_edges(scene: &mut Scene, c: &RoundEdges) -> Result<Outcome, CommandError> {
    let shape = EdgeShape::Rounding;
    shape_edges(scene, shape, c.body, c.size, &c.points, &c.faces).map_err(Failure::error)
}

/// Runs `cmd`, chamfer_edges or round_edges, on `scene` to show what is
/// coming; if that does not work it says why and at which Edges. `None` for
/// any other Command.
pub fn preview(scene: &mut Scene, cmd: &Command) -> Option<Result<(), Refusal>> {
    let done = match cmd {
        Command::ChamferEdges(c) => shape_edges(
            scene,
            EdgeShape::Chamfer,
            c.body,
            c.size,
            &c.points,
            &c.faces,
        ),
        Command::RoundEdges(c) => shape_edges(
            scene,
            EdgeShape::Rounding,
            c.body,
            c.size,
            &c.points,
            &c.faces,
        ),
        _ => return None,
    };
    Some(done.map(|_| ()).map_err(|f| match f {
        Failure::Refused(r) => r,
        Failure::Command(e) => Refusal {
            reason: e.to_string(),
            at: Vec::new(),
        },
    }))
}

enum Failure {
    /// What was asked for makes no sense.
    Command(CommandError),
    /// It does, but the shape of the Body does not allow it.
    Refused(Refusal),
}

impl Failure {
    fn error(self) -> CommandError {
        match self {
            Failure::Command(e) => e,
            Failure::Refused(r) => CommandError::Invalid(describe(&r)),
        }
    }
}

impl From<CommandError> for Failure {
    fn from(e: CommandError) -> Self {
        Failure::Command(e)
    }
}

fn shape_edges(
    scene: &mut Scene,
    shape: EdgeShape,
    body: EntityId,
    size: f64,
    points: &[[f64; 3]],
    faces: &[EntityId],
) -> Result<Outcome, Failure> {
    finite(&[size])?;
    finite(points.as_flattened())?;
    let bi = body_index(scene, body)?;
    editable(&scene.bodies[bi])?;
    let edges = named_edges(&scene.bodies[bi], points, faces)?;
    let mesh = scene.bodies[bi].mesh.clone();
    let mesh = mesh
        .shape_edges(&edges, shape, size, || scene.alloc_id())
        .map_err(Failure::Refused)?;
    scene.bodies[bi].mesh = Arc::new(mesh);
    Ok(Outcome {
        modified: vec![body],
        ..Default::default()
    })
}

/// The reason, and where if that is a few places only.
fn describe(r: &Refusal) -> String {
    let [a, b] = match r.at[..] {
        [edge] => edge,
        _ => return r.reason.clone(),
    };
    let m = (a + b) / 2.0;
    format!("{} (near {:.2}, {:.2}, {:.2})", r.reason, m.x, m.y, m.z)
}

fn named_edges(
    body: &Body,
    points: &[[f64; 3]],
    faces: &[EntityId],
) -> Result<Vec<[u32; 2]>, CommandError> {
    let cached = body.cached();
    let (sharp, _) = cached.feature_edges();
    if points.is_empty() && faces.is_empty() {
        return Ok(sharp.to_vec());
    }
    let edges = SharpEdges::new(&body.mesh, sharp);
    let mut picked = BTreeSet::new();
    for p in points {
        let (edge, off) = edges
            .nearest(DVec3::from_array(*p))
            .ok_or_else(|| CommandError::Invalid("the body has no sharp edge".into()))?;
        if off > NEAR {
            let [x, y, z] = p;
            return Err(CommandError::Invalid(format!(
                "no sharp edge at {x}, {y}, {z}: the nearest is {off:.2} mm away"
            )));
        }
        picked.extend(edges.run(edge));
    }
    for &id in faces {
        let fi = body.mesh.face_index(id).ok_or(CommandError::NotFound(id))?;
        let found = edges.runs_of_face(&body.mesh.faces[fi]);
        if found.is_empty() {
            return Err(CommandError::Invalid(format!(
                "face {} has no sharp edge",
                id.0
            )));
        }
        picked.extend(found.into_iter().flatten());
    }
    Ok(picked.into_iter().map(|i| sharp[i]).collect())
}
