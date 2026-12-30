//! Cutting Bodies along a plane, with pins to join the parts.

use super::{body_index, finite};
use crate::boolean::BooleanOp;
use crate::command::{CommandError, Cut, Outcome, Pins};
use crate::import::TriMesh;
use crate::mesh::FaceMesh;
use crate::pins::{CutMaterial, PinSize};
use crate::scene::{Body, BodyKind, EntityId, Scene};
use crate::section::Section;
use glam::{DVec2, DVec3};
use std::collections::HashMap;
use std::sync::Arc;

pub(super) fn cut(scene: &mut Scene, c: &Cut) -> Result<Outcome, CommandError> {
    let normal = DVec3::from_array(c.normal.unwrap_or([0.0, 0.0, 1.0]));
    let section = Section::new(DVec3::from_array(c.point), normal).ok_or_else(|| {
        CommandError::Invalid("point must be finite and normal finite and not zero".into())
    })?;
    if let Some(&id) = c.ids.iter().find(|&&id| !scene.contains(id)) {
        return Err(CommandError::NotFound(id));
    }
    let ids: Vec<EntityId> = if c.ids.is_empty() {
        scene.visible_bodies().map(|b| b.id).collect()
    } else {
        scene.bodies_in(&c.ids)
    };
    let mut holes = pin_holes(scene, &section, &ids, c.pins.as_ref())?;
    let mut outcome = Outcome::default();
    for id in ids {
        let bi = body_index(scene, id)?;
        let mut body = scene.bodies[bi].clone();
        if let Some(holes) = holes.remove(&id) {
            drill(scene, &mut body, &holes)?;
        }
        let parts = section
            .split(&body, || scene.alloc_id())
            .map_err(|e| CommandError::Invalid(format!("cannot cut '{}': {e}", body.name)))?;
        let Some([(kind, mesh), (other_kind, other_mesh)]) = parts else {
            continue;
        };
        let new = scene.alloc_id();
        scene.bodies[bi].kind = kind;
        scene.bodies[bi].mesh = Arc::new(mesh);
        let other = Body {
            id: new,
            name: format!("{} cut", body.name),
            kind: other_kind,
            mesh: Arc::new(other_mesh),
            hidden: body.hidden,
            color: body.color,
        };
        scene.bodies.insert(bi + 1, other);
        for g in &mut scene.groups {
            if let Some(i) = g.children.iter().position(|&x| x == id) {
                g.children.insert(i + 1, new);
            }
        }
        outcome.modified.push(id);
        outcome.created.push(new);
    }
    if outcome.modified.is_empty() {
        return Err(CommandError::Invalid(
            "the plane passes through no Body".into(),
        ));
    }
    if let Some(p) = &c.pins {
        outcome.created.extend(add_pins(scene, p));
    }
    Ok(outcome)
}

pub(super) fn pin_size(p: &Pins) -> PinSize {
    let d = PinSize::default();
    PinSize {
        diameter: p.diameter.unwrap_or(d.diameter),
        depth: p.depth.unwrap_or(d.depth),
        clearance: p.clearance.unwrap_or(d.clearance),
    }
}

/// The holes for `pins` by the Body among `ids` they go into.
pub(super) fn pin_holes(
    scene: &mut Scene,
    section: &Section,
    ids: &[EntityId],
    pins: Option<&Pins>,
) -> Result<HashMap<EntityId, Vec<FaceMesh>>, CommandError> {
    let mut holes: HashMap<EntityId, Vec<FaceMesh>> = HashMap::new();
    let Some(pins) = pins else {
        return Ok(holes);
    };
    let size = pin_size(pins);
    size.check().map_err(CommandError::Invalid)?;
    finite(pins.at.as_flattened())?;
    let at: Vec<DVec3> = pins.at.iter().map(|p| DVec3::from_array(*p)).collect();
    let material = CutMaterial::new(*section, ids.iter().filter_map(|id| scene.body(*id)));
    for (i, &p) in at.iter().enumerate() {
        let body = material
            .pin_body(scene, p, &size, &at[..i])
            .map_err(|e| CommandError::Invalid(format!("pin {}: {e}", i + 1)))?;
        let hole = size.hole(section, section.project(p), || scene.alloc_id());
        holes.entry(body).or_default().push(hole);
    }
    Ok(holes)
}

/// Takes `holes` out of `body`; they must lie entirely in its material.
pub(super) fn drill(
    scene: &mut Scene,
    body: &mut Body,
    holes: &[FaceMesh],
) -> Result<(), CommandError> {
    let fail = |e: String| CommandError::Invalid(format!("cannot drill '{}': {e}", body.name));
    let mut mesh = (*body.mesh).clone();
    for hole in holes {
        mesh = crate::boolean::boolean(&mesh, hole, BooleanOp::Subtract, || scene.alloc_id())
            .map_err(fail)?;
    }
    let drilled: f64 = holes.iter().map(FaceMesh::volume).sum();
    if (body.mesh.volume() - mesh.volume() - drilled).abs() > 1e-4 * drilled {
        return Err(fail("a pin would break through its surface".into()));
    }
    if body.kind == BodyKind::Mesh {
        mesh = TriMesh::from_faces(&mesh).triangle_faces(|| scene.alloc_id());
    }
    body.mesh = Arc::new(mesh);
    Ok(())
}

/// Lays the pins in a row on the ground, beside everything visible.
pub(super) fn add_pins(scene: &mut Scene, pins: &Pins) -> Vec<EntityId> {
    const GAP: f64 = 5.0;
    let size = pin_size(pins);
    let visible: Vec<EntityId> = scene.visible_bodies().map(|b| b.id).collect();
    let (lo, hi) = crate::measure::bounds(scene, &visible).unwrap_or_default();
    let first = scene
        .bodies
        .iter()
        .filter(|b| b.name.starts_with("Pin "))
        .count()
        + 1;
    (0..pins.at.len())
        .map(|i| {
            let y = lo.y + size.diameter / 2.0 + i as f64 * (size.diameter + GAP);
            let mesh = size.pin(DVec2::new(hi.x + GAP, y), || scene.alloc_id());
            let id = scene.alloc_id();
            scene.bodies.push(Body {
                id,
                name: format!("Pin {}", first + i),
                kind: BodyKind::Editable,
                mesh: Arc::new(mesh),
                hidden: false,
                color: None,
            });
            id
        })
        .collect()
}
