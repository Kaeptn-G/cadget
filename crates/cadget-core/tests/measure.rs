//! Bounding boxes and scale factors for a target size.

use cadget_core::command::{DrawRectangle, PushPull};
use cadget_core::inference::Axis;
use cadget_core::measure::{Along, ScaleValue, SizeError, bounds, scale_factors};
use cadget_core::{Command, DVec3, Document, EntityId, Scene};

use ScaleValue::{Factor, Size};

/// Box 10..20 × 10..20 × 0..5 and a flat square −25..−15 × −5..5.
fn scene() -> (Scene, EntityId, EntityId) {
    let mut doc = Document::new();
    let s = doc
        .execute(&Command::DrawRectangle(DrawRectangle {
            corner: [10.0, 10.0, 0.0],
            width: 10.0,
            depth: 10.0,
            ..Default::default()
        }))
        .unwrap()
        .created[0];
    let body = doc
        .execute(&Command::PushPull(PushPull {
            face: s,
            distance: 5.0,
        }))
        .unwrap()
        .created[0];
    let square = doc
        .execute(&Command::DrawRectangle(DrawRectangle {
            corner: [-25.0, -5.0, 0.0],
            width: 10.0,
            depth: 10.0,
            ..Default::default()
        }))
        .unwrap()
        .created[0];
    (doc.scene().clone(), body, square)
}

fn close(a: DVec3, b: DVec3) -> bool {
    a.abs_diff_eq(b, 1e-9)
}

#[test]
fn bounds_cover_bodies_and_sketch_faces() {
    let (s, body, square) = scene();
    let (min, max) = bounds(&s, &[body]).unwrap();
    assert!(close(min, DVec3::new(10.0, 10.0, 0.0)));
    assert!(close(max, DVec3::new(20.0, 20.0, 5.0)));
    let (min, max) = bounds(&s, &[body, square]).unwrap();
    assert!(close(min, DVec3::new(-25.0, -5.0, 0.0)));
    assert!(close(max, DVec3::new(20.0, 20.0, 5.0)));
    assert_eq!(bounds(&s, &[]), None);
    assert_eq!(bounds(&s, &[EntityId(999)]), None);
}

/// Targets, typed values, how one value scales, and the expected factors.
type Case<'a> = (
    &'a [EntityId],
    Vec<ScaleValue>,
    Along,
    Result<DVec3, SizeError>,
);

#[test]
fn factors_table() {
    let (s, body, square) = scene();
    let (b, c, both) = ([body], [square], [body, square]);
    let cases: Vec<Case> = vec![
        // One plain number is a factor.
        (
            &b,
            vec![Factor(2.0)],
            Along::Uniform(None),
            Ok(DVec3::splat(2.0)),
        ),
        (
            &b,
            vec![Factor(3.0)],
            Along::Axis(Axis::X),
            Ok(DVec3::new(3.0, 1.0, 1.0)),
        ),
        // One length sets the size along the measuring axis.
        (
            &b,
            vec![Size(25.0)],
            Along::Uniform(Some(Axis::X)),
            Ok(DVec3::splat(2.5)),
        ),
        (
            &b,
            vec![Size(10.0)],
            Along::Axis(Axis::Z),
            Ok(DVec3::new(1.0, 1.0, 2.0)),
        ),
        (
            &b,
            vec![Size(-10.0)],
            Along::Axis(Axis::X),
            Ok(DVec3::new(-1.0, 1.0, 1.0)),
        ),
        (
            &b,
            vec![Size(25.0)],
            Along::Uniform(None),
            Err(SizeError::NoDirection),
        ),
        // Three values work per world axis, numbers and lengths mixed.
        (
            &b,
            vec![Size(20.0), Factor(1.0), Size(10.0)],
            Along::Uniform(None),
            Ok(DVec3::new(2.0, 1.0, 2.0)),
        ),
        (
            &c,
            vec![Size(20.0), Size(5.0), Factor(1.0)],
            Along::Uniform(None),
            Ok(DVec3::new(2.0, 0.5, 1.0)),
        ),
        // A flat entity has no size to scale along its normal.
        (
            &c,
            vec![Size(5.0)],
            Along::Axis(Axis::Z),
            Err(SizeError::Flat(Axis::Z)),
        ),
        (
            &c,
            vec![Factor(1.0), Factor(1.0), Size(3.0)],
            Along::Uniform(None),
            Err(SizeError::Flat(Axis::Z)),
        ),
        // Both together: the size of the whole selection counts.
        (
            &both,
            vec![Size(90.0)],
            Along::Axis(Axis::X),
            Ok(DVec3::new(2.0, 1.0, 1.0)),
        ),
        (
            &b,
            vec![Size(0.0)],
            Along::Axis(Axis::X),
            Err(SizeError::Zero),
        ),
        (
            &b,
            vec![Factor(1.0), Factor(2.0)],
            Along::Uniform(None),
            Err(SizeError::Count(2)),
        ),
        (
            &[],
            vec![Size(5.0)],
            Along::Axis(Axis::X),
            Err(SizeError::Empty),
        ),
    ];
    for (ids, values, along, want) in cases {
        let got = scale_factors(&s, ids, &values, along);
        match (&got, &want) {
            (Ok(g), Ok(w)) => assert!(close(*g, *w), "{values:?} {along:?}: {g} != {w}"),
            _ => assert_eq!(got, want, "{values:?} {along:?}"),
        }
    }
}

#[test]
fn errors_read_well() {
    assert_eq!(
        SizeError::Flat(Axis::Z).to_string(),
        "the selection has no size along Z"
    );
}

#[test]
fn tape_measures_point_to_point_or_square_off_an_edge() {
    use cadget_core::measure::tape_segment;
    let (s, e) = (DVec3::new(1.0, 1.0, 0.0), DVec3::new(4.0, 5.0, 2.0));
    assert_eq!(tape_segment(s, None, e), (s, e));
    // Started on an Edge along X: only the offset across it counts.
    let (from, to) = tape_segment(s, Some(DVec3::X), e);
    assert_eq!(from, s);
    assert_eq!(to, DVec3::new(1.0, 5.0, 2.0));
}
