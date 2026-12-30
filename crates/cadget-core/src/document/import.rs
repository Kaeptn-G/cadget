//! Commands that bring in, convert, repair and take apart meshes.

use super::groups::{attach, bodies_or_groups, detach, name_arg};
use super::{body_index, finite};
use crate::command::{
    CommandError, ConvertBody, ImportKind, ImportMesh, Outcome, Repair, Separate,
};
use crate::edges::TriEdges;
use crate::import::{TriMesh, snap};
use crate::mesh::FaceMesh;
use crate::scene::{Body, BodyKind, EntityId, Group, Scene};
use crate::shells::Parts;
use glam::DVec3;
use std::collections::HashMap;
use std::sync::Arc;

/// What separate fails with if every Body is one part.
const NOT_SEVERAL: &str = "no Body here holds several closed parts (repair parts with holes first)";

/// The welded, cleaned and oriented mesh, with its Edges.
pub(crate) fn cleaned(c: &ImportMesh) -> Result<(TriMesh, TriEdges), CommandError> {
    let (vertices, triangles) = (&c.vertices, &c.triangles);
    if triangles.is_empty() {
        return Err(CommandError::Invalid("the mesh has no triangles".into()));
    }
    if !c.colors.is_empty() && c.colors.len() != triangles.len() {
        return Err(CommandError::Invalid(
            "colors must have one entry for each triangle, or none at all".into(),
        ));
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
        colors: c.colors.clone(),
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
    let (mut mesh, edges) = cleaned(c)?;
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
    if c.separate {
        let parts = mesh.clone().parts();
        if parts.parts.len() > 1 {
            let mut bodies = part_bodies(scene, &parts, &name, c.kind)?;
            bodies.iter_mut().for_each(|b| b.color = c.color);
            return Ok(Outcome {
                created: add_parts(scene, bodies, name, None),
                ..Default::default()
            });
        }
    }
    let (kind, faces) = imported_faces(scene, &mesh, &edges, c.kind)?;
    let id = scene.alloc_id();
    scene.bodies.push(Body {
        id,
        name,
        kind,
        mesh: Arc::new(faces),
        hidden: false,
        color: c.color,
    });
    Ok(Outcome {
        created: vec![id],
        ..Default::default()
    })
}

/// The Faces of a clean `mesh`, and which kind of Body they make.
fn imported_faces(
    scene: &mut Scene,
    mesh: &TriMesh,
    edges: &TriEdges,
    kind: ImportKind,
) -> Result<(BodyKind, FaceMesh), CommandError> {
    let to = match kind {
        ImportKind::Mesh => BodyKind::Mesh,
        ImportKind::Editable => BodyKind::Editable,
        ImportKind::Auto if mesh.is_closed_with(edges) && mesh.looks_angular_with(edges) => {
            BodyKind::Editable
        }
        ImportKind::Auto => BodyKind::Mesh,
    };
    match body_mesh(scene, mesh, to) {
        Ok(f) => Ok((to, f)),
        // Auto falls back to a Mesh Body if the Faces cannot be rebuilt.
        Err(_) if kind == ImportKind::Auto => {
            Ok((BodyKind::Mesh, body_mesh(scene, mesh, BodyKind::Mesh)?))
        }
        Err(e) => Err(e),
    }
}

/// A Body for each of `parts`, called `name` with a number.
fn part_bodies(
    scene: &mut Scene,
    parts: &Parts,
    name: &str,
    kind: ImportKind,
) -> Result<Vec<Body>, CommandError> {
    let mut out = Vec::with_capacity(parts.parts.len());
    for (i, mesh) in parts.meshes().enumerate() {
        let (kind, faces) = imported_faces(scene, &mesh, &mesh.edge_uses(), kind)?;
        out.push(part_body(scene, name, i, kind, faces));
    }
    Ok(out)
}

/// The Body of part `i`, without a color.
fn part_body(scene: &mut Scene, name: &str, i: usize, kind: BodyKind, mesh: FaceMesh) -> Body {
    Body {
        id: scene.alloc_id(),
        name: format!("{name} {}", i + 1),
        kind,
        mesh: Arc::new(mesh),
        hidden: false,
        color: None,
    }
}

/// Adds `bodies` in a new Group called `name`, in place of the Body `instead`
/// if given. Returns the ids of the Group and the Bodies.
fn add_parts(
    scene: &mut Scene,
    bodies: Vec<Body>,
    name: String,
    instead: Option<EntityId>,
) -> Vec<EntityId> {
    let id = scene.alloc_id();
    let children: Vec<EntityId> = bodies.iter().map(|b| b.id).collect();
    let old = instead.and_then(|x| scene.bodies.iter().position(|b| b.id == x));
    let at = old.unwrap_or(scene.bodies.len());
    let hidden = old.is_some_and(|i| scene.bodies.remove(i).hidden);
    scene.bodies.splice(at..at, bodies);
    let created = std::iter::once(id)
        .chain(children.iter().copied())
        .collect();
    scene.groups.push(Group {
        id,
        name,
        children,
        hidden,
    });
    if let Some(x) = instead {
        let parent = scene.parent(x);
        attach(scene, id, parent, Some(x));
        detach(scene, x);
    }
    created
}

pub(super) fn separate(scene: &mut Scene, c: &Separate) -> Result<Outcome, CommandError> {
    bodies_or_groups(scene, &c.ids)?;
    let mut outcome = Outcome::default();
    for id in scene.bodies_in(&c.ids) {
        let body = scene.bodies[body_index(scene, id)?].clone();
        let whole = body.cached().is_closed();
        let mesh = TriMesh::from_faces(&body.mesh);
        let mut bodies: Vec<Body> = if whole {
            // Its vertices tell already which parts only touch.
            let parts = mesh.parts();
            if parts.parts.len() < 2 {
                continue;
            }
            match body.kind {
                BodyKind::Editable => face_parts(&body.mesh, &parts)
                    .into_iter()
                    .enumerate()
                    .map(|(i, m)| part_body(scene, &body.name, i, body.kind, m))
                    .collect(),
                BodyKind::Mesh => part_bodies(scene, &parts, &body.name, ImportKind::Auto)?,
            }
        } else {
            let mut mesh = mesh.weld();
            mesh.drop_bad_triangles();
            if mesh.triangles.is_empty() {
                continue;
            }
            mesh.orient();
            let parts = mesh.parts();
            if parts.parts.len() < 2 {
                continue;
            }
            part_bodies(scene, &parts, &body.name, ImportKind::Auto)?
        };
        for b in &mut bodies {
            b.color = body.color;
        }
        let created = add_parts(scene, bodies, body.name, Some(id));
        outcome.created.extend(created);
        outcome.removed.push(id);
    }
    if outcome.created.is_empty() {
        return Err(CommandError::Invalid(NOT_SEVERAL.into()));
    }
    Ok(outcome)
}

/// The Faces of a Manifold Body for each of its `parts`, ids and all.
fn face_parts(mesh: &FaceMesh, parts: &Parts) -> Vec<FaceMesh> {
    let faces: Vec<EntityId> = mesh.triangles().iter().map(|t| t.face).collect();
    let mut part_of: HashMap<EntityId, usize> = HashMap::new();
    for (i, tris) in parts.parts.iter().enumerate() {
        part_of.extend(tris.iter().map(|&t| (faces[t], i)));
    }
    let mut out = vec![FaceMesh::default(); parts.parts.len()];
    for f in &mesh.faces {
        out[part_of[&f.id]].faces.push(f.clone());
    }
    for m in &mut out {
        m.vertices.clone_from(&mesh.vertices);
        m.compact();
    }
    out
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
    let outcome = Outcome {
        modified: vec![c.id],
        ..Default::default()
    };
    let mut mesh = TriMesh::from_faces(&scene.bodies[bi].mesh);
    let cached = scene.bodies[bi].cached();
    let mut changed = true;
    // Whether it is known that nothing passes through anything.
    let clear;
    if cached.is_closed() {
        // Nothing to mend, but it may be inside out.
        changed = mesh.orient() > 0;
        clear = cached.report().crossings == 0;
    } else {
        (mesh, clear) = mesh.mended();
        if mesh.triangles.is_empty() {
            return Err(CommandError::Invalid("nothing is left to repair".into()));
        }
    }
    if !clear {
        changed |= mesh.unite_crossing_parts();
    }
    if !changed {
        return Ok(outcome);
    }
    let kind = scene.bodies[bi].kind;
    let (kind, faces) = match body_mesh(scene, &mesh, kind) {
        Ok(f) => (kind, f),
        Err(_) => (BodyKind::Mesh, body_mesh(scene, &mesh, BodyKind::Mesh)?),
    };
    let body = &mut scene.bodies[bi];
    body.mesh = Arc::new(faces);
    if clear {
        crate::cache::without_crossings(&body.mesh);
    }
    body.kind = kind;
    Ok(outcome)
}
