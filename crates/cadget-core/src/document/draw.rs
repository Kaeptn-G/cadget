//! Commands that draw: Sketch Faces, spheres, lines and guides.

use super::{finite, plane};
use crate::command::{
    AddGuide, CommandError, DrawCircle, DrawLine, DrawOutline, DrawRectangle, DrawSphere, Outcome,
};
use crate::draw::{default_circle_segments, place_outline};
use crate::mesh::FaceMesh;
use crate::scene::{Body, BodyKind, Guide, Scene};
use crate::tolerance::is_negligible;
use glam::DVec3;
use std::sync::Arc;

pub(super) fn draw_rectangle(
    scene: &mut Scene,
    c: &DrawRectangle,
) -> Result<Outcome, CommandError> {
    finite(&[c.corner[0], c.corner[1], c.corner[2], c.width, c.depth])?;
    if is_negligible(c.width) || is_negligible(c.depth) {
        return Err(CommandError::Invalid(
            "width and depth must not be zero".into(),
        ));
    }
    let (u, v, n) = plane(c.normal, c.x_axis)?;
    let o = DVec3::from_array(c.corner);
    let (x0, x1) = (c.width.min(0.0), c.width.max(0.0));
    let (y0, y1) = (c.depth.min(0.0), c.depth.max(0.0));
    let outline = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
        .map(|(x, y)| o + u * x + v * y)
        .to_vec();
    Ok(place_outline(scene, outline, n))
}

pub(super) fn draw_circle(scene: &mut Scene, c: &DrawCircle) -> Result<Outcome, CommandError> {
    finite(&[c.center[0], c.center[1], c.center[2], c.radius])?;
    if c.radius <= crate::tolerance::MERGE_TOLERANCE {
        return Err(CommandError::Invalid("radius must be positive".into()));
    }
    let segments = c
        .segments
        .unwrap_or_else(|| default_circle_segments(c.radius));
    if !(3..=4096).contains(&segments) {
        return Err(CommandError::Invalid(
            "segments must be between 3 and 4096".into(),
        ));
    }
    let (u, v, n) = plane(c.normal, None)?;
    let o = DVec3::from_array(c.center);
    let outline = (0..segments)
        .map(|i| {
            let a = std::f64::consts::TAU * i as f64 / segments as f64;
            o + (u * a.cos() + v * a.sin()) * c.radius
        })
        .collect();
    Ok(place_outline(scene, outline, n))
}

pub(super) fn draw_outline(scene: &mut Scene, c: &DrawOutline) -> Result<Outcome, CommandError> {
    finite(&c.center)?;
    let (u, v, n) = plane(c.normal, c.x_axis)?;
    let o = DVec3::from_array(c.center);
    let points = (c.outline.points()).map_err(|e| CommandError::Invalid(e.to_string()))?;
    let outline = points.iter().map(|p| o + u * p.x + v * p.y).collect();
    Ok(place_outline(scene, outline, n))
}

/// Most segments a sphere gets by default; more only when asked for.
pub(super) const MAX_DEFAULT_SPHERE_SEGMENTS: u32 = 128;

pub(super) fn draw_sphere(scene: &mut Scene, c: &DrawSphere) -> Result<Outcome, CommandError> {
    finite(&[c.center[0], c.center[1], c.center[2], c.radius])?;
    if c.radius <= crate::tolerance::MERGE_TOLERANCE {
        return Err(CommandError::Invalid("radius must be positive".into()));
    }
    let segments = match c.segments {
        Some(n) if (4..=512).contains(&n) => n,
        Some(_) => {
            return Err(CommandError::Invalid(
                "segments must be between 4 and 512".into(),
            ));
        }
        // Even, so the bands meet the equator.
        None => default_circle_segments(c.radius)
            .min(MAX_DEFAULT_SPHERE_SEGMENTS)
            .next_multiple_of(2),
    };
    let bands = segments.div_ceil(2);
    let mesh = FaceMesh::sphere(
        DVec3::from_array(c.center),
        c.radius,
        segments,
        bands,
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
    Ok(Outcome {
        created: vec![id],
        ..Default::default()
    })
}

pub(super) fn draw_line(scene: &mut Scene, c: &DrawLine) -> Result<Outcome, CommandError> {
    if c.points.len() < 2 {
        return Err(CommandError::Invalid(
            "a line needs at least two points".into(),
        ));
    }
    for p in &c.points {
        finite(p)?;
    }
    let points: Vec<DVec3> = c.points.iter().map(|p| DVec3::from_array(*p)).collect();
    if points
        .windows(2)
        .any(|w| w[0].distance(w[1]) < crate::tolerance::MERGE_TOLERANCE)
    {
        return Err(CommandError::Invalid(
            "consecutive points must differ by more than the merge tolerance".into(),
        ));
    }
    let before = scene.clone();
    crate::sketch::draw_line(scene, &points);
    Ok(crate::sketch::changes(&before, scene))
}

pub(super) fn add_guide(scene: &mut Scene, c: &AddGuide) -> Result<Outcome, CommandError> {
    finite(&c.point)?;
    let direction = match c.direction {
        Some(d) => {
            finite(&d)?;
            Some(
                DVec3::from_array(d)
                    .try_normalize()
                    .ok_or_else(|| CommandError::Invalid("direction must not be zero".into()))?,
            )
        }
        None => None,
    };
    let id = scene.alloc_id();
    scene.guides.push(Guide {
        id,
        point: DVec3::from_array(c.point),
        direction,
    });
    Ok(Outcome {
        created: vec![id],
        ..Default::default()
    })
}
