//! Placing Bodies on the ground or on the plane of a Face.

use super::finite;
use super::transform::{RIGID, rotation, transform_entities};
use crate::command::{CommandError, Outcome, PlaceOnPlane};
use crate::draw::drawing_axes;
use crate::scene::{Body, EntityId, Scene};
use glam::DVec3;

/// Where place_on_plane puts things: turn by `r` about `centre`, then move by `offset`.
pub(super) struct Placement {
    r: glam::DMat3,
    centre: DVec3,
    offset: DVec3,
}

impl Placement {
    fn point(&self, p: DVec3) -> DVec3 {
        self.centre + self.r * (p - self.centre) + self.offset
    }
}

pub(super) fn placement(scene: &Scene, c: &PlaceOnPlane) -> Result<Placement, CommandError> {
    if c.ids.is_empty() {
        return Err(CommandError::Invalid("ids must not be empty".into()));
    }
    for &id in &c.ids {
        if !scene.contains(id) {
            return Err(CommandError::NotFound(id));
        }
    }
    let bodies = scene.bodies_in(&c.ids);
    let face_of = |face: EntityId| -> Result<(&Body, DVec3, Vec<DVec3>), CommandError> {
        let body = scene
            .body_of_face(face)
            .ok_or(CommandError::NotFound(face))?;
        let f = &body.mesh.faces[body.mesh.face_index(face).expect("found")];
        let normal = body
            .mesh
            .face_normal(f)
            .try_normalize()
            .ok_or_else(|| CommandError::Invalid(format!("Face {} has no normal", face.0)))?;
        Ok((body, normal, body.mesh.face_points(f)))
    };
    // The plane: a point on it and its unit normal.
    let (origin, n) = match c.onto {
        Some(onto) => {
            if c.point.is_some() || c.normal.is_some() {
                return Err(CommandError::Invalid(
                    "give either onto or point and normal, not both".into(),
                ));
            }
            let (body, normal, points) = face_of(onto)?;
            if bodies.contains(&body.id) {
                return Err(CommandError::Invalid(
                    "onto must be a Face of a Body that is not being placed".into(),
                ));
            }
            (points[0], normal)
        }
        None => {
            let point = c.point.unwrap_or([0.0; 3]);
            let normal = c.normal.unwrap_or([0.0, 0.0, 1.0]);
            finite(&point)?;
            finite(&normal)?;
            let n = DVec3::from_array(normal)
                .try_normalize()
                .ok_or_else(|| CommandError::Invalid("normal must not be zero".into()))?;
            (DVec3::from_array(point), n)
        }
    };
    let n = if c.back { -n } else { n };
    // Turn the Face to lay down against the normal, about its centre.
    let (turn, rest) = match c.face {
        Some(face) => {
            let (body, normal, points) = face_of(face)?;
            if !bodies.contains(&body.id) {
                return Err(CommandError::Invalid(
                    "face must be a Face of a Body that is being placed".into(),
                ));
            }
            let centre = points.iter().sum::<DVec3>() / points.len() as f64;
            let r = turn_onto(normal, -n);
            (Some((r, centre)), Some(centre))
        }
        None => (None, None),
    };
    let turned = |p: DVec3| match turn {
        Some((r, centre)) => centre + r * (p - centre),
        None => p,
    };
    // How far above the plane the turned entities are.
    let height = match rest {
        Some(centre) => (centre - origin).dot(n),
        None => {
            let lowest = crate::measure::bounds_points(scene, &c.ids)
                .map(|p| (turned(p) - origin).dot(n))
                .fold(f64::INFINITY, f64::min);
            if lowest == f64::INFINITY {
                return Err(CommandError::Invalid(
                    "nothing to place: guides alone have no lowest point".into(),
                ));
            }
            lowest
        }
    };
    let offset = -n * height;
    let unturned = turn.is_none_or(|(r, _)| r == glam::DMat3::IDENTITY);
    if unturned && offset.length() < crate::tolerance::MERGE_TOLERANCE {
        return Err(CommandError::Invalid(crate::command::ALREADY_PLACED.into()));
    }
    let (r, centre) = turn.unwrap_or((glam::DMat3::IDENTITY, DVec3::ZERO));
    Ok(Placement { r, centre, offset })
}

pub(super) fn place_on_plane(scene: &mut Scene, c: &PlaceOnPlane) -> Result<Outcome, CommandError> {
    let placement = placement(scene, c)?;
    let r = placement.r;
    transform_entities(
        scene,
        &c.ids,
        false,
        RIGID,
        |p| placement.point(p),
        |d| r * d,
    )
}

/// The rotation that turns the unit vector `from` into the unit vector `to`
/// by the smallest angle; a half turn about an axis across `to` if they are
/// opposite. Angles within 1e-9° of a quarter turn are made exact.
pub(super) fn turn_onto(from: DVec3, to: DVec3) -> glam::DMat3 {
    let cos = from.dot(to).clamp(-1.0, 1.0);
    let axis = from.cross(to);
    let mut degrees = cos.acos().to_degrees();
    let quarters = (degrees / 90.0).round();
    if (degrees - quarters * 90.0).abs() < 1e-9 {
        degrees = quarters * 90.0;
    }
    if degrees == 0.0 {
        return glam::DMat3::IDENTITY;
    }
    let axis = match axis.try_normalize() {
        Some(a) if degrees < 180.0 => a,
        _ => drawing_axes(to, None).expect("unit vector").0,
    };
    rotation(axis, degrees)
}
