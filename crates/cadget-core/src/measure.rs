//! Sizes and distances: bounding boxes, what the tape measure measures, and
//! the scale factors that give a target size (`25mm` typed into Scale).

use glam::DVec3;

use crate::inference::Axis;
use crate::scene::{EntityId, Scene};
use crate::tolerance::MERGE_TOLERANCE;

/// One typed value for Scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScaleValue {
    /// A plain number: the factor itself.
    Factor(f64),
    /// A length with a unit, in mm: the size the result should have.
    Size(f64),
}

/// How a single typed value scales.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Along {
    /// The same factor on every axis; a size is measured along the axis, if given.
    Uniform(Option<Axis>),
    /// Only along this axis.
    Axis(Axis),
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum SizeError {
    #[error("nothing to measure")]
    Empty,
    #[error("the selection has no size along {0:?}")]
    Flat(Axis),
    #[error("a size needs a direction: drag a point or lock an axis first")]
    NoDirection,
    #[error("a size must not be zero")]
    Zero,
    #[error("type one value or three (x;y;z), not {0}")]
    Count(usize),
}

/// The points of the Bodies (also in Groups), Sketch Faces and Edges in
/// `ids` that span them: Body vertices, Sketch Face outlines, Edge ends.
pub fn bounds_points<'a>(
    scene: &'a Scene,
    ids: &'a [EntityId],
) -> impl Iterator<Item = DVec3> + 'a {
    let in_groups = scene.bodies_in(ids);
    let bodies = scene
        .bodies
        .iter()
        .filter(move |b| in_groups.contains(&b.id))
        .flat_map(|b| b.mesh.vertices.iter());
    let sketches = scene
        .sketch
        .iter()
        .filter(|s| ids.contains(&s.id))
        .flat_map(|s| s.outline.iter());
    let edges = scene
        .edges
        .iter()
        .filter(|e| ids.contains(&e.id))
        .flat_map(|e| [&e.a, &e.b]);
    bodies.chain(sketches).chain(edges).copied()
}

/// The axis-aligned bounding box of the Bodies, Groups, Sketch Faces and Edges
/// in `ids`; `None` when none of them exists.
pub fn bounds(scene: &Scene, ids: &[EntityId]) -> Option<(DVec3, DVec3)> {
    bounds_points(scene, ids).fold(None, |acc, p| match acc {
        None => Some((p, p)),
        Some((min, max)) => Some((min.min(p), max.max(p))),
    })
}

/// The middle of a Face of a Body or a Sketch Face, and its size: the longest
/// side of its bounding box, so the diameter of a circle.
pub fn face_middle(scene: &Scene, face: EntityId) -> Option<(DVec3, f64)> {
    let outline = match scene.sketch.iter().find(|s| s.id == face) {
        Some(s) => s.outline.clone(),
        None => {
            let mesh = &scene.body_of_face(face)?.mesh;
            mesh.face_points(&mesh.faces[mesh.face_index(face)?])
        }
    };
    let min = outline.iter().fold(DVec3::INFINITY, |m, p| m.min(*p));
    let max = outline.iter().fold(DVec3::NEG_INFINITY, |m, p| m.max(*p));
    Some((crate::taper::centroid(&outline), (max - min).max_element()))
}

/// Per-axis factors for Scale. One value scales as `along` says; three
/// scale x, y and z. A [`ScaleValue::Size`] becomes the size of the
/// bounding box of `ids` along its axis (negative sizes mirror).
pub fn scale_factors(
    scene: &Scene,
    ids: &[EntityId],
    values: &[ScaleValue],
    along: Along,
) -> Result<DVec3, SizeError> {
    let size = || {
        bounds(scene, ids)
            .map(|(min, max)| max - min)
            .ok_or(SizeError::Empty)
    };
    let factor = |value: ScaleValue, axis: Option<Axis>| match value {
        ScaleValue::Factor(f) => Ok(f),
        ScaleValue::Size(_) if axis.is_none() => Err(SizeError::NoDirection),
        ScaleValue::Size(s) if s.abs() < MERGE_TOLERANCE => Err(SizeError::Zero),
        ScaleValue::Size(s) => {
            let axis = axis.expect("checked above");
            let current = size()?.dot(axis.dir());
            if current < MERGE_TOLERANCE {
                return Err(SizeError::Flat(axis));
            }
            Ok(s / current)
        }
    };
    match (values, along) {
        ([v], Along::Uniform(axis)) => Ok(DVec3::splat(factor(*v, axis)?)),
        ([v], Along::Axis(axis)) => Ok(DVec3::ONE + axis.dir() * (factor(*v, Some(axis))? - 1.0)),
        ([x, y, z], _) => Ok(DVec3::new(
            factor(*x, Some(Axis::X))?,
            factor(*y, Some(Axis::Y))?,
            factor(*z, Some(Axis::Z))?,
        )),
        (v, _) => Err(SizeError::Count(v.len())),
    }
}

/// What the tape measures from `start` towards `end`: from the start to the
/// end, or, when it started on an Edge or guide along `along`, the
/// perpendicular offset to the parallel line through `end`.
pub fn tape_segment(start: DVec3, along: Option<DVec3>, end: DVec3) -> (DVec3, DVec3) {
    match along {
        Some(d) => {
            let v = end - start;
            (start, start + v - d * d.dot(v))
        }
        None => (start, end),
    }
}
