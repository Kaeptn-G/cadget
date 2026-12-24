//! Tests of what a user does with the tools: mouse, keys and typed values
//! on the whole app, without a window.

use super::testing::Harness;
use super::*;

fn v(x: f64, y: f64, z: f64) -> DVec3 {
    DVec3::new(x, y, z)
}

/// An app with `tool` and a 20 × 20 × 10 box at the origin.
fn with_box(tool: ToolKind) -> (Harness, EntityId) {
    let mut h = Harness::new();
    let id = h.boxed(DVec3::ZERO, v(20.0, 20.0, 10.0));
    h.app.set_tool(tool);
    (h, id)
}

fn undo_steps(h: &Harness) -> usize {
    let mut doc = h.app.session().doc.clone();
    std::iter::from_fn(|| doc.undo().then_some(())).count()
}

#[test]
fn rectangle_by_typed_values_and_by_a_second_click() {
    let mut h = Harness::new();
    h.key(Key::R);
    h.click(DVec3::ZERO);
    h.point(v(5.0, 5.0, 0.0));
    h.enter("12,35;5");
    let scene = h.scene();
    assert_eq!(scene.sketch.len(), 1);
    assert_eq!(scene.sketch[0].outline[2], v(12.35, 5.0, 0.0));
    assert!(h.app.status.ends_with('✔'));

    // One value makes a square; the second corner can be clicked, too.
    h.click(v(-20.0, -20.0, 0.0));
    h.enter("4");
    h.click(v(20.0, -20.0, 0.0));
    h.click(v(30.0, -10.0, 0.0));
    assert_eq!(h.scene().sketch.len(), 3);
    assert_eq!(undo_steps(&h), 3);
}

#[test]
fn wrong_typed_values_say_what_to_type_and_escape_gives_up() {
    let mut h = Harness::new();
    h.click(DVec3::ZERO);
    h.enter("1;2;3");
    assert!(h.app.status.starts_with("type 'width;depth'"));
    h.enter(";");
    assert!(h.app.status.starts_with("cannot read"));
    h.key(Key::Escape);
    h.point(v(5.0, 5.0, 0.0));
    assert!(h.scene().sketch.is_empty() && h.app.tools.measurement.is_empty());
}

#[test]
fn circle_and_sphere_by_radius() {
    let mut h = Harness::new();
    h.key(Key::C);
    h.click(DVec3::ZERO);
    h.enter("7,5");
    let id = h.scene().sketch[0].id;
    assert_eq!(h.bounds(id)[1][0], 7.5);
    h.key(Key::K);
    h.click(v(30.0, 0.0, 0.0));
    h.enter("1cm");
    assert_eq!(h.scene().bodies.len(), 1);
    let id = h.scene().bodies[0].id;
    let [lo, hi] = h.bounds(id);
    assert!((hi[2] - lo[2] - 20.0).abs() < 1e-6);
}

#[test]
fn push_pull_by_distance_and_by_mouse() {
    let (mut h, id) = with_box(ToolKind::PushPull);
    h.click(v(10.0, 10.0, 10.0));
    h.enter("2.5");
    assert_eq!(h.bounds(id)[1], [20.0, 20.0, 12.5]);
    h.click(v(10.0, 10.0, 12.5));
    h.point(v(10.0, 10.0, 20.0));
    assert!(matches!(h.app.tools.preview, Some(Command::PushPull(_))));
    h.click(v(10.0, 10.0, 20.0));
    assert!((h.bounds(id)[1][2] - 20.0).abs() < 0.5);
}

#[test]
fn lines_close_a_face_and_end_the_chain() {
    let mut h = Harness::new();
    h.key(Key::L);
    h.click(DVec3::ZERO);
    h.point(v(5.0, 0.0, 0.0));
    h.enter("10");
    h.enter("0;10;0");
    assert_eq!(h.scene().edges.len(), 2);
    h.click(DVec3::ZERO);
    assert_eq!(h.scene().sketch.len(), 1);
    assert!(h.app.status.starts_with("line ✔"));
    h.key(Key::O);
    h.enter("5");
    assert!(h.app.status.starts_with("move the mouse"));
}

#[test]
fn move_along_a_locked_axis_and_a_copy_by_coordinates() {
    let (mut h, id) = with_box(ToolKind::Move);
    h.click(v(10.0, 10.0, 10.0));
    h.key(Key::ArrowUp);
    h.enter("5");
    assert_eq!(h.bounds(id)[0], [0.0, 0.0, 5.0]);
    h.ctrl_tap();
    assert!(h.app.status.starts_with("copy"));
    h.click(v(10.0, 10.0, 15.0));
    h.enter("30;0;-5");
    assert_eq!(h.scene().bodies.len(), 2);
    let copy = h.scene().bodies[1].id;
    assert_eq!(h.app.selection, [copy]);
    assert_eq!(h.bounds(copy)[0], [30.0, 0.0, 0.0]);
    assert_eq!(h.bounds(id)[0], [0.0, 0.0, 5.0]);
}

#[test]
fn rotate_by_degrees_but_not_by_a_length() {
    let (mut h, id) = with_box(ToolKind::Rotate);
    h.app.selection = vec![id];
    h.key(Key::ArrowUp);
    h.click(DVec3::ZERO);
    h.enter("90mm");
    assert!(h.app.status.starts_with("type the angle"));
    h.key(Key::Escape);
    h.key(Key::ArrowUp);
    h.click(DVec3::ZERO);
    h.enter("90");
    assert_eq!(h.bounds(id), [[-20.0, 0.0, 0.0], [0.0, 20.0, 10.0]]);

    // By mouse: the 0° direction, then the angle.
    h.key(Key::ArrowUp);
    h.click(DVec3::ZERO);
    h.click(v(20.0, 0.0, 0.0));
    h.point(v(0.0, -20.0, 0.0));
    let Some(Command::Rotate(r)) = &h.app.tools.preview else {
        panic!("{:?}", h.app.tools.preview);
    };
    assert_eq!(r.angle, -90.0);
}

#[test]
fn scale_by_factor_by_size_and_along_an_axis() {
    let (mut h, id) = with_box(ToolKind::Scale);
    h.app.selection = vec![id];
    h.click(DVec3::ZERO);
    h.enter("2");
    assert_eq!(h.bounds(id)[1], [40.0, 40.0, 20.0]);
    h.click(DVec3::ZERO);
    h.key(Key::ArrowUp);
    h.enter("5mm");
    assert_eq!(h.bounds(id)[1], [40.0, 40.0, 5.0]);
    h.click(DVec3::ZERO);
    h.enter("1;0.5;2");
    assert_eq!(h.bounds(id)[1], [40.0, 20.0, 10.0]);
}

#[test]
fn scale_a_face() {
    let (mut h, id) = with_box(ToolKind::Scale);
    h.key(Key::S);
    assert!(h.app.tools.scale_faces);
    h.click(v(16.0, 10.0, 10.0));
    h.enter("0.5");
    let mesh = h.scene().body(id).unwrap().mesh.clone();
    let top = mesh.vertices.iter().filter(|p| p.z == 10.0);
    assert!(top.clone().count() == 4 && top.clone().all(|p| p.x >= 5.0 && p.x <= 15.0));
}

#[test]
fn tape_makes_guides_or_only_measures() {
    let (mut h, _) = with_box(ToolKind::Tape);
    h.click(v(6.0, 0.0, 10.0));
    h.point(v(6.0, 6.0, 10.0));
    h.enter("4");
    let guides = h.scene().guides;
    assert_eq!(guides.len(), 1, "{}", h.app.status);
    assert_eq!(guides[0].direction.map(|d| d.x.abs()), Some(1.0));
    assert!((guides[0].point.y - 4.0).abs() < 1e-9);
    h.ctrl_tap();
    h.click(DVec3::ZERO);
    h.click(v(20.0, 0.0, 0.0));
    assert!(h.app.status.starts_with("distance 20.00 mm"));
    assert_eq!(h.scene().guides.len(), 1);
}

#[test]
fn boolean_with_two_clicks_and_another_operation() {
    let (mut h, target) = with_box(ToolKind::Boolean);
    let tool = h.boxed(v(10.0, 10.0, 5.0), v(20.0, 20.0, 10.0));
    h.key(Key::B);
    assert_eq!(h.app.tools.boolean_op, BooleanOp::Intersect);
    h.click(v(3.0, 3.0, 10.0));
    h.click(v(25.0, 25.0, 15.0));
    assert!(h.scene().body(tool).is_none());
    assert_eq!(h.bounds(target), [[10.0, 10.0, 5.0], [20.0, 20.0, 10.0]]);
}

#[test]
fn drop_onto_the_ground_then_onto_another_body_is_one_step() {
    let (mut h, floor) = with_box(ToolKind::Drop);
    let id = h.boxed(v(-20.0, -20.0, 3.0), v(8.0, 8.0, 8.0));
    let before = undo_steps(&h);
    h.click(v(-16.0, -16.0, 11.0));
    assert_eq!(h.bounds(id)[0][2], 0.0);
    h.click(v(10.0, 10.0, 10.0));
    assert_eq!(h.bounds(id)[0][2], 10.0);
    assert_eq!(undo_steps(&h), before + 1);
    assert_eq!(h.bounds(floor)[0][2], 0.0);
    h.ctrl_tap();
    assert_eq!(h.bounds(id)[1][2], 10.0, "the other side");
}

#[test]
fn lay_a_face_flat() {
    let (mut h, id) = with_box(ToolKind::LayFlat);
    h.click(v(20.0, 10.0, 5.0));
    h.click(v(10.0, 0.0, 5.0));
    let [lo, hi] = h.bounds(id);
    assert!(lo[2].abs() < 1e-6 && (hi[2] - 20.0).abs() < 1e-6);
}

#[test]
fn section_moves_by_distance_goes_back_on_escape_and_cuts() {
    let (mut h, _) = with_box(ToolKind::Select);
    h.key(Key::X);
    let height = |h: &Harness| h.app.tools.section.unwrap().point.z;
    let from = height(&h);
    h.click(v(10.0, 10.0, from));
    h.enter("2");
    assert!((height(&h) - from).abs() - 2.0 < 1e-9);
    let moved = height(&h);
    h.click(v(10.0, 10.0, moved));
    h.point(v(10.0, 10.0, moved + 20.0));
    assert_ne!(height(&h), moved);
    h.key(Key::Escape);
    assert_eq!(height(&h), moved);
    h.app.cut_at_section();
    assert_eq!(h.scene().bodies.len(), 2);
    assert_eq!(h.app.selection.len(), 2);
}
