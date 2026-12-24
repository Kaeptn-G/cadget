//! Commands that bring in, convert and repair meshes.

use super::groups::name_arg;
use super::{body_index, finite};
use crate::command::{CommandError, ConvertBody, ImportKind, ImportMesh, Outcome, Repair};
use crate::edges::TriEdges;
use crate::import::{MAX_HOLE_EDGES, TriMesh, snap};
use crate::mesh::FaceMesh;
use crate::scene::{Body, BodyKind, Scene};
use glam::DVec3;
use std::sync::Arc;

/// The welded, cleaned and oriented mesh, with its Edges.
pub(super) fn cleaned(
    vertices: &[[f64; 3]],
    triangles: &[[u32; 3]],
) -> Result<(TriMesh, TriEdges), CommandError> {
    if triangles.is_empty() {
        return Err(CommandError::Invalid("the mesh has no triangles".into()));
    }
    for v in vertices {
        finite(v)?;
    }
    if let Some(t) = triangles
        .iter()
        .find(|t| t.iter().any(|&i| i as usize >= vertices.len()))
    {
        return Err(CommandError::Invalid(format!(
            "triangle {t:?} refers to a missing vertex"
        )));
    }
    let mut mesh = TriMesh {
        vertices: vertices.iter().map(|v| DVec3::from_array(*v)).collect(),
        triangles: triangles.to_vec(),
    }
    .weld();
    mesh.drop_bad_triangles();
    if mesh.triangles.is_empty() {
        return Err(CommandError::Invalid("every triangle is degenerate".into()));
    }
    let edges = mesh.edge_uses();
    mesh.orient_with(&edges);
    Ok((mesh, edges))
}

/// The Faces of a Body of `kind` made from `mesh`.
pub(super) fn body_mesh(
    scene: &mut Scene,
    mesh: &TriMesh,
    kind: BodyKind,
) -> Result<FaceMesh, CommandError> {
    match kind {
        BodyKind::Mesh => Ok(mesh.triangle_faces(|| scene.alloc_id())),
        BodyKind::Editable => mesh
            .polygon_faces(|| scene.alloc_id())
            .map_err(|e| CommandError::Invalid(format!("cannot make an Editable Body: {e}"))),
    }
}

pub(super) fn import_mesh(scene: &mut Scene, c: &ImportMesh) -> Result<Outcome, CommandError> {
    let name = match &c.name {
        Some(n) => name_arg(n)?,
        None => "Imported body".into(),
    };
    let (mut mesh, edges) = cleaned(&c.vertices, &c.triangles)?;
    if !c.keep_position {
        let (mut lo, mut hi) = (DVec3::INFINITY, DVec3::NEG_INFINITY);
        for v in &mesh.vertices {
            lo = lo.min(*v);
            hi = hi.max(*v);
        }
        let shift = DVec3::new(snap((lo.x + hi.x) / 2.0), snap((lo.y + hi.y) / 2.0), lo.z);
        mesh.vertices
            .iter_mut()
            .for_each(|v| *v = (*v - shift).map(snap));
    }
    let kind = match c.kind {
        ImportKind::Mesh => BodyKind::Mesh,
        ImportKind::Editable => BodyKind::Editable,
        ImportKind::Auto if mesh.is_closed_with(&edges) && mesh.looks_angular_with(&edges) => {
            BodyKind::Editable
        }
        ImportKind::Auto => BodyKind::Mesh,
    };
    let (kind, faces) = match body_mesh(scene, &mesh, kind) {
        Ok(f) => (kind, f),
        // Auto falls back to a Mesh Body if the Faces cannot be rebuilt.
        Err(_) if c.kind == ImportKind::Auto => {
            (BodyKind::Mesh, body_mesh(scene, &mesh, BodyKind::Mesh)?)
        }
        Err(e) => return Err(e),
    };
    let id = scene.alloc_id();
    scene.bodies.push(Body {
        id,
        name,
        kind,
        mesh: Arc::new(faces),
        hidden: false,
    });
    Ok(Outcome {
        created: vec![id],
        ..Default::default()
    })
}

pub(super) fn convert_body(scene: &mut Scene, c: &ConvertBody) -> Result<Outcome, CommandError> {
    let bi = body_index(scene, c.id)?;
    let mesh = TriMesh::from_faces(&scene.bodies[bi].mesh);
    let faces = body_mesh(scene, &mesh, c.to)?;
    let body = &mut scene.bodies[bi];
    body.mesh = Arc::new(faces);
    body.kind = c.to;
    Ok(Outcome {
        modified: vec![c.id],
        ..Default::default()
    })
}

pub(super) fn repair(scene: &mut Scene, c: &Repair) -> Result<Outcome, CommandError> {
    let bi = body_index(scene, c.id)?;
    let mut mesh = TriMesh::from_faces(&scene.bodies[bi].mesh).weld();
    mesh.drop_bad_triangles();
    if mesh.triangles.is_empty() {
        return Err(CommandError::Invalid("nothing is left to repair".into()));
    }
    mesh.orient();
    if mesh.fill_holes(MAX_HOLE_EDGES) > 0 {
        mesh.orient();
    }
    let kind = scene.bodies[bi].kind;
    let (kind, faces) = match body_mesh(scene, &mesh, kind) {
        Ok(f) => (kind, f),
        Err(_) => (BodyKind::Mesh, body_mesh(scene, &mesh, BodyKind::Mesh)?),
    };
    let body = &mut scene.bodies[bi];
    body.mesh = Arc::new(faces);
    body.kind = kind;
    Ok(Outcome {
        modified: vec![c.id],
        ..Default::default()
    })
}
