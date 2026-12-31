//! Tests of what a user does with the tools: mouse, keys and typed values
//! on the whole app, without a window.

use super::testing::Harness;
use super::*;
use cadget_core::command::AddGuide;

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
    h.alt_tap();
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
fn rotate_a_face_about_the_point_clicked() {
    let (mut h, id) = with_box(ToolKind::Rotate);
    h.key(Key::Q);
    assert!(h.app.tools.rotate_faces);
    // About its left edge, which the mouse snaps to; the green axis is locked.
    h.key(Key::ArrowLeft);
    h.click(v(0.1, 10.0, 10.0));
    let Some(Pending::Rotate { face, axis, .. }) = h.app.tools.pending else {
        panic!("{:?}", h.app.tools.pending);
    };
    assert!(face.is_some() && axis == DVec3::Y, "{axis}");
    h.enter("5mm");
    assert!(h.app.status.starts_with("type the angle"));
    h.key(Key::Escape);
    h.key(Key::ArrowLeft);
    h.click(v(0.1, 10.0, 10.0));
    h.enter("-30");
    let [lo, hi] = h.bounds(id);
    assert!(lo == [0.0; 3] && (hi[2] - 20.0).abs() < 1e-9, "{hi:?}");
    assert_eq!(h.scene().bodies.len(), 1);
    h.key(Key::Q);
    assert!(!h.app.tools.rotate_faces);
}

#[test]
fn rotate_a_face_by_mouse_and_another_axis() {
    let (mut h, id) = with_box(ToolKind::Rotate);
    h.key(Key::Q);
    let steps = undo_steps(&h);
    h.click(v(10.0, 10.0, 10.0));
    // Without a lock about red, for a level Face.
    h.point(v(10.0, 30.0, 10.0));
    assert!(h.app.tools.preview.is_none(), "this is 0°");
    h.point(v(10.0, 30.0, 14.0));
    let Some(Command::RotateFace(r)) = &h.app.tools.preview else {
        panic!("{:?}", h.app.tools.preview);
    };
    assert!(
        r.axis == [1.0, 0.0, 0.0] && r.angle > 5.0 && r.angle < 20.0,
        "{r:?}"
    );
    // The arrow picks another one; 0° is where the mouse is then.
    h.key(Key::ArrowLeft);
    let mut angles = Vec::new();
    for z in [10.0, 14.0] {
        h.point(v(30.0, 10.0, z));
        let Some(Command::RotateFace(r)) = &h.app.tools.preview else {
            panic!("{:?}", h.app.tools.preview);
        };
        assert_eq!(r.axis, [0.0, 1.0, 0.0]);
        angles.push(r.angle);
    }
    let turned = angles[1] - angles[0];
    assert!((turned + 11.3).abs() < 1.0, "{angles:?}");
    h.enter("-10");
    assert_eq!(undo_steps(&h), steps + 1, "{}", h.app.status);
    assert!(h.bounds(id)[1][2] > 11.0);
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
    h.alt_tap();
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
    h.alt_tap();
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
    h.click(v(10.0, 10.0, 10.0));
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

#[test]
fn paste_by_coordinates_then_again_by_click() {
    let (mut h, id) = with_box(ToolKind::Select);
    h.select(&[v(10.0, 10.0, 10.0)]);
    h.copy();
    let before = undo_steps(&h);
    h.paste();
    assert_eq!(h.app.tools.tool, ToolKind::Move);
    h.enter("30;0;0");
    assert_eq!(h.scene().bodies.len(), 2);
    let copy = h.scene().bodies[1].id;
    assert_eq!(h.app.selection, [copy]);
    assert_eq!(h.bounds(copy)[0], [30.0, 0.0, 0.0]);
    assert!(!h.app.tools.copy, "what is moved next is the copy itself");
    assert_eq!(undo_steps(&h), before + 1);

    // The middle of the underside goes where the click is.
    h.paste();
    h.click(v(-30.0, -30.0, 0.0));
    assert_eq!(h.scene().bodies.len(), 3);
    let second = h.scene().bodies[2].id;
    assert_eq!(h.app.selection, [second]);
    let [lo, hi] = h.bounds(second);
    assert!(lo[2].abs() < 1e-6 && ((lo[0] + hi[0]) / 2.0 + 30.0).abs() < 1.0);
    assert_eq!(h.bounds(id)[0], [0.0; 3]);
    assert_eq!(undo_steps(&h), before + 2);
}

#[test]
fn a_paste_can_be_given_up_and_needs_something_copied() {
    let (mut h, id) = with_box(ToolKind::Select);
    h.copy();
    assert!(h.app.status.starts_with("select something"));
    h.paste();
    assert!(h.app.status.starts_with("nothing to paste"));
    h.select(&[v(10.0, 10.0, 10.0)]);
    h.copy();
    h.paste();
    h.alt_tap();
    assert!(h.app.tools.copy, "a paste never moves the original");
    h.key(Key::Escape);
    assert!(!h.app.tools.copy && h.app.tools.pending.is_none());
    h.app
        .session()
        .doc
        .execute(&Command::Delete(Delete { id }))
        .unwrap();
    h.paste();
    assert!(h.app.status.starts_with("nothing to paste"));
}

#[test]
fn copying_with_the_keyboard_is_no_tap() {
    let (mut h, _) = with_box(ToolKind::Select);
    h.select(&[v(10.0, 10.0, 10.0)]);
    h.key(Key::M);
    h.copy();
    assert!(!h.app.tools.copy);
}

#[test]
fn move_starts_on_the_selection_and_the_key_ends_it() {
    let (mut h, id) = with_box(ToolKind::Select);
    h.select(&[v(10.0, 10.0, 10.0)]);
    h.point(v(-30.0, -30.0, 0.0));
    let before = undo_steps(&h);
    h.key(Key::M);
    // Its middle is at the cursor at once, without a click.
    assert!(matches!(h.app.tools.preview, Some(Command::Move(_))));
    h.point(v(-40.0, -30.0, 0.0));
    h.key(Key::M);
    let [lo, _] = h.bounds(id);
    assert!((lo[0] + 50.0).abs() < 1.0 && (lo[1] + 40.0).abs() < 1.0 && lo[2].abs() < 1e-6);
    assert!(h.app.tools.pending.is_none());
    assert_eq!(undo_steps(&h), before + 1);

    // Once more, with a typed value and a click, wherever the mouse is.
    h.key(Key::M);
    h.key(Key::ArrowRight);
    h.point(v(30.0, 0.0, 0.0));
    h.run(vec![egui::Event::Text("-5".into())]);
    h.run(Vec::new());
    let Some(Command::Move(m)) = &h.app.tools.preview else {
        panic!("{:?}", h.app.tools.preview);
    };
    assert_eq!(m.offset, [-5.0, 0.0, 0.0], "the typed value shows at once");
    h.click(v(0.0, 40.0, 0.0));
    assert!((h.bounds(id)[0][0] - (lo[0] - 5.0)).abs() < 1e-6);
}

#[test]
fn a_negative_distance_goes_against_the_mouse_after_its_preview() {
    let (mut h, id) = with_box(ToolKind::Select);
    h.select(&[v(10.0, 10.0, 10.0)]);
    h.key(Key::M);
    h.point(v(40.0, 10.0, 0.0));
    let dir = h.app.tools.preview.clone();
    let Some(Command::Move(m)) = dir else {
        panic!("{dir:?}");
    };
    assert!(m.offset[0] > 0.0);
    h.enter("-5");
    assert!(h.bounds(id)[0][0] < 0.0);
}

#[test]
fn scale_starts_on_the_selection_with_the_mouse_as_factor() {
    let (mut h, id) = with_box(ToolKind::Select);
    h.select(&[v(10.0, 10.0, 10.0)]);
    h.point(v(40.0, 10.0, 5.0));
    h.key(Key::S);
    let factor = |h: &Harness| match &h.app.tools.preview {
        Some(Command::Scale(s)) => s.factors[0],
        p => panic!("{p:?}"),
    };
    assert_eq!(factor(&h), 1.0);
    h.point(v(25.0, 10.0, 5.0));
    assert!((factor(&h) - 0.5).abs() < 0.1, "{}", factor(&h));
    h.point(v(70.0, 10.0, 5.0));
    let f = factor(&h);
    // A little more than 2: nearer to the viewer it is further on screen.
    assert!(f > 1.9 && f < 2.4, "{f}");
    h.key(Key::S);
    let [lo, hi] = h.bounds(id);
    assert!((hi[0] - lo[0] - 20.0 * f).abs() < 1e-6);
    assert!((hi[0] + lo[0] - 20.0).abs() < 1e-6, "about the middle");

    // S starts again, not Scale on a Face; S after a number takes it.
    h.key(Key::S);
    assert!(!h.app.tools.scale_faces);
    h.run(vec![egui::Event::Text("0.5".into())]);
    h.key(Key::S);
    let [lo, hi] = h.bounds(id);
    assert!((hi[0] - lo[0] - 10.0 * f).abs() < 1e-6);
}

#[test]
fn rotate_starts_on_the_selection_and_arrows_pick_the_axis() {
    let (mut h, id) = with_box(ToolKind::Select);
    h.app
        .session()
        .doc
        .execute(&Command::Scale(cadget_core::command::Scale {
            ids: vec![id],
            center: [0.0; 3],
            factors: [2.0, 1.0, 1.0],
            copy: false,
        }))
        .unwrap();
    h.select(&[v(20.0, 10.0, 10.0)]);
    h.point(v(60.0, 10.0, 5.0));
    h.key(Key::Q);
    h.point(v(20.0, 50.0, 5.0));
    let Some(Command::Rotate(r)) = &h.app.tools.preview else {
        panic!("{:?}", h.app.tools.preview);
    };
    assert!((r.angle - 90.0).abs() < 5.0, "{}", r.angle);
    h.enter("90");
    assert_eq!(h.bounds(id), [[10.0, -10.0, 0.0], [30.0, 30.0, 10.0]]);
    h.key(Key::Q);
    h.key(Key::ArrowRight);
    h.enter("90");
    assert_eq!(h.bounds(id), [[10.0, 5.0, -15.0], [30.0, 15.0, 25.0]]);
}

#[test]
fn push_pull_starts_on_a_selected_face_or_the_face_under_the_cursor() {
    let mut h = Harness::new();
    h.draw(0.0);
    h.select(&[v(5.0, 5.0, 0.0)]);
    h.key(Key::P);
    h.point(v(5.0, 5.0, 12.0));
    h.key(Key::P);
    let id = h.scene().bodies[0].id;
    let top = h.bounds(id)[1][2];
    assert!((top - 12.0).abs() < 1.0, "{top}");
    h.select(&[v(5.0, 5.0, h.bounds(id)[1][2])]);
    assert_eq!(h.app.selection, [id]);
    let height = h.bounds(id)[1][2];
    h.key(Key::P);
    h.enter("3");
    assert!((h.bounds(id)[1][2] - height - 3.0).abs() < 1e-6);
}

#[test]
fn escape_stops_and_a_click_then_picks_another_point() {
    let (mut h, id) = with_box(ToolKind::Select);
    h.select(&[v(10.0, 10.0, 10.0)]);
    h.key(Key::S);
    h.key(Key::Escape);
    assert_eq!(h.app.selection, [id]);
    h.click(DVec3::ZERO);
    h.enter("2");
    assert_eq!(h.bounds(id), [[0.0; 3], [40.0, 40.0, 20.0]]);
}

#[test]
fn a_key_held_down_starts_only_once() {
    let (mut h, id) = with_box(ToolKind::Select);
    h.select(&[v(10.0, 10.0, 10.0)]);
    let press = |repeat| egui::Event::Key {
        key: Key::M,
        physical_key: None,
        pressed: true,
        repeat,
        modifiers: Modifiers::NONE,
    };
    h.run(vec![press(false)]);
    for _ in 0..3 {
        h.run(vec![press(true)]);
    }
    assert!(h.app.tools.pending.is_some());
    assert_eq!(h.bounds(id)[0], [0.0; 3]);
}

#[test]
fn boolean_on_selected_bodies_asks_for_the_base() {
    let (mut h, base) = with_box(ToolKind::Select);
    let a = h.boxed(v(15.0, 15.0, 5.0), v(20.0, 20.0, 10.0));
    let b = h.boxed(v(-15.0, -15.0, 5.0), v(20.0, 20.0, 10.0));
    h.select(&[
        v(30.0, 30.0, 15.0),
        v(-10.0, -10.0, 15.0),
        v(10.0, 10.0, 10.0),
    ]);
    assert_eq!(h.app.selection, [a, b, base]);
    let before = undo_steps(&h);
    h.key(Key::B);
    assert!(h.app.status.contains("click the base"));
    h.click(v(45.0, 0.0, 0.0));
    assert!(
        h.app.status.starts_with("click one of the selected"),
        "{}",
        h.app.status
    );
    h.point(v(10.0, 10.0, 10.0));
    let Some(Command::Boolean(c)) = &h.app.tools.preview else {
        panic!("{:?}", h.app.tools.preview);
    };
    assert_eq!((c.target, c.tool, c.also.as_slice()), (base, a, &[b][..]));
    h.click(v(10.0, 10.0, 10.0));
    let scene = h.scene();
    assert_eq!(scene.bodies.len(), 1);
    assert_eq!(scene.bodies[0].id, base);
    let volume = scene.bodies[0].mesh.volume();
    assert!((volume - (4000.0 - 2.0 * 125.0)).abs() < 1e-6, "{volume}");
    assert_eq!(undo_steps(&h), before + 1);
}

#[test]
fn drop_a_clicked_selection_and_forget_the_other_side() {
    let mut h = Harness::new();
    let id = h.boxed(v(0.0, 0.0, 3.0), v(8.0, 8.0, 8.0));
    h.select(&[v(4.0, 4.0, 11.0)]);
    h.key(Key::G);
    assert_eq!(h.bounds(id)[0][2], 0.0);
    h.alt_tap();
    assert_eq!(h.bounds(id)[1][2], 0.0);
    h.key(Key::Space);
    h.key(Key::G);
    assert_eq!(h.bounds(id)[0][2], 0.0, "on the ground, not below it");
}

#[test]
fn only_a_short_alt_alone_is_a_tap() {
    let (mut h, _) = with_box(ToolKind::Move);
    let hold = |h: &mut Harness, modifiers, during: &dyn Fn(&mut Harness)| {
        h.modifiers = modifiers;
        h.run(Vec::new());
        during(h);
        h.modifiers = Modifiers::NONE;
        h.run(Vec::new());
        std::mem::take(&mut h.app.tools.copy)
    };
    assert!(hold(&mut h, Modifiers::ALT, &|_| ()));
    // The mouse may move meanwhile.
    assert!(hold(&mut h, Modifiers::ALT, &|h| h.point(v(5.0, 5.0, 10.0))));
    assert!(!hold(&mut h, Modifiers::COMMAND, &|_| ()));
    assert!(!hold(&mut h, Modifiers::ALT | Modifiers::COMMAND, &|_| ()));
    assert!(!hold(&mut h, Modifiers::ALT, &|h| h.key(Key::F9)));
    // Held to suspend snapping.
    assert!(!hold(&mut h, Modifiers::ALT, &|h| h.time += 0.5));
    assert!(!hold(&mut h, Modifiers::ALT, &|h| h.click(v(10.0, 10.0, 10.0))));
}

#[test]
fn the_section_starts_through_the_selection() {
    let (mut h, id) = with_box(ToolKind::Select);
    let other = h.boxed(v(40.0, 0.0, 0.0), v(10.0, 10.0, 60.0));
    h.select(&[v(10.0, 10.0, 10.0)]);
    h.key(Key::X);
    assert_eq!(h.app.tools.section.unwrap().point.z, 5.0);
    h.app.cut_at_section();
    assert_eq!(h.scene().bodies.len(), 3);
    assert_eq!(h.bounds(id)[1][2], 5.0);
    assert_eq!(h.bounds(other)[1][2], 60.0);
}

#[test]
fn another_tool_ends_the_section_view_without_a_cut() {
    let (mut h, id) = with_box(ToolKind::Select);
    let before = undo_steps(&h);
    for tool in [Key::M, Key::B, Key::Space] {
        h.select(&[v(10.0, 10.0, 10.0)]);
        h.key(Key::X);
        h.key(Key::ArrowRight);
        assert!(h.app.tools.section.is_some());
        h.key(tool);
        assert!(h.app.tools.section.is_none(), "{tool:?}");
    }
    // Also while the plane follows the mouse.
    h.app.selection = vec![id];
    h.key(Key::X);
    h.click(v(10.0, 10.0, 5.0));
    assert!(h.app.tools.pending.is_some());
    h.app.set_tool(ToolKind::Line);
    assert!(h.app.tools.section.is_none() && h.app.tools.pending.is_none());
    assert_eq!((h.scene().bodies.len(), undo_steps(&h)), (1, before));
    // Unless it is to stay: then it keeps its Bodies, whatever is selected.
    h.key(Key::X);
    h.run(Vec::new());
    h.press("Keep open");
    h.key(Key::T);
    h.app.selection.clear();
    h.run(Vec::new());
    assert!(h.app.tools.section.is_some());
    h.key(Key::X);
    assert_eq!(h.app.selection, [id]);
    h.key(Key::X);
    assert!(h.app.tools.section.is_none() && !h.app.tools.section_kept);
    // A view that was kept ends with its Body.
    h.app.selection = vec![id];
    h.key(Key::X);
    h.run(Vec::new());
    h.press("Keep open");
    h.app.set_tool(ToolKind::Tape);
    h.app.delete_selected();
    h.run(Vec::new());
    assert!(h.app.tools.section.is_none());
}

#[test]
fn the_section_tool_asks_for_a_body_and_opens_only_that() {
    let (mut h, id) = with_box(ToolKind::Select);
    let other = h.boxed(v(40.0, 0.0, 0.0), v(10.0, 10.0, 40.0));
    let opened = |h: &Harness| h.app.tools.section_view(&h.scene()).and_then(|s| s.bodies);
    h.key(Key::X);
    h.run(Vec::new());
    assert!(opened(&h).is_none() && !h.shows("Lock"));
    assert!(h.app.status.contains("click the body"), "{}", h.app.status);
    // Beside everything nothing happens.
    h.click(v(-30.0, 10.0, 0.0));
    assert!(opened(&h).is_none() && h.app.tools.tool == ToolKind::Section);
    h.click(v(10.0, 10.0, 10.0));
    assert_eq!(opened(&h), Some(vec![id]));
    assert_eq!(h.app.tools.section.unwrap().point.z, 5.0);
    assert!(h.app.tools.pending.is_none(), "the plane stays");
    // The other one is whole; Ctrl adds it and leaves the plane where it is.
    h.modifiers = Modifiers::COMMAND;
    h.click(v(45.0, 5.0, 40.0));
    h.modifiers = Modifiers::NONE;
    h.run(Vec::new());
    assert_eq!(opened(&h), Some(vec![id, other]));
    assert_eq!(h.app.tools.section.unwrap().point.z, 5.0);
    // Shift takes one away, by its cut material too.
    h.modifiers = Modifiers::SHIFT;
    h.click(v(45.0, 5.0, 5.0));
    h.modifiers = Modifiers::NONE;
    h.run(Vec::new());
    assert_eq!(opened(&h), Some(vec![id]));
    // Esc lets go of it, and the tool asks again.
    h.key(Key::Escape);
    h.run(Vec::new());
    assert!(opened(&h).is_none() && h.app.tools.tool == ToolKind::Section);
    // The plane goes through the middle of the next one.
    h.click(v(45.0, 5.0, 40.0));
    assert_eq!(h.app.tools.section.unwrap().point.z, 20.0);
    h.app.selection = vec![id];
    h.run(Vec::new());
    assert_eq!(h.app.tools.section.unwrap().point.z, 5.0);
    h.press("Cut");
    assert_eq!(h.scene().bodies.len(), 3, "{}", h.app.status);
    assert_eq!(h.bounds(id)[1][2], 5.0);
    assert_eq!(h.bounds(other)[1][2], 40.0);
}

#[test]
fn the_axis_of_the_section_shows_and_can_be_clicked() {
    let (mut h, _) = with_box(ToolKind::Select);
    let axis = |h: &Harness| h.app.tools.section_axis();
    h.key(Key::X);
    h.click(v(10.0, 10.0, 10.0));
    h.run(Vec::new());
    assert!(h.shows("Lock"));
    assert_eq!(axis(&h), Some(Axis::Z));
    h.press("X");
    assert_eq!(axis(&h), Some(Axis::X));
    assert!(h.app.tools.pending.is_none());
    // The plane across X cannot tilt about X.
    h.alt_tap();
    assert_eq!(axis(&h), Some(Axis::Y));
    h.press("Z");
    assert_eq!(axis(&h), Some(Axis::Z));
    h.click(v(10.0, 10.0, 5.0));
    h.enter("30");
    // Slanted, it lies across no axis.
    h.alt_tap();
    assert_eq!(axis(&h), None);
    h.key(Key::Space);
    h.run(Vec::new());
    assert!(!h.shows("Lock"));
}

/// The cylinder's bottom circle, on screen inside the top one, is behind the Body.
#[test]
fn a_circle_on_a_cylinder_does_not_stick_to_the_circle_below() {
    let mut h = Harness::new();
    h.key(Key::C);
    h.click(DVec3::ZERO);
    h.enter("10");
    h.key(Key::P);
    h.click(v(3.0, 2.0, 0.0));
    h.enter("20");
    h.app.camera.set_view(StandardView::Top);
    h.key(Key::C);
    let center = v(0.0, 0.0, 20.0);
    h.click(center);
    // Where the bottom circle appears on the top Face.
    let eye = h.app.camera.eye();
    let below = v(6.0, 8.0, 0.0);
    let over = eye + (below - eye) * ((20.0 - eye.z) / -eye.z);
    let radius = over.distance(center);
    assert!(radius < 9.0, "{radius}");
    h.point(over);
    let snapped = |h: &Harness| h.app.inference.unwrap().kind.is_exact();
    assert!(!snapped(&h));
    h.key(Key::V);
    h.point(over);
    assert!(snapped(&h), "transparent bodies hide nothing");
    h.key(Key::V);
    h.click(over);
    let scene = h.scene();
    // The circle divides the top Face: its Edges are where the cursor was.
    let drawn = scene.bodies[0].mesh.vertices.iter().any(|p| {
        let r = p.distance(center);
        r > 1.0 && (r - radius).abs() < 0.05
    });
    assert!(drawn, "{}", h.app.status);
}

#[test]
fn move_snaps_to_visible_corners_and_past_what_is_moved() {
    let mut h = Harness::new();
    let a = h.boxed(v(0.0, 5.0, 0.0), DVec3::splat(10.0));
    h.boxed(v(30.0, 5.0, 0.0), DVec3::splat(10.0));
    h.key(Key::M);
    // From the front top corner to the same one of the other box.
    h.click(v(10.0, 5.0, 10.0));
    h.click(v(40.0, 5.0, 10.0));
    assert_eq!(h.bounds(a)[0], [30.0, 5.0, 0.0]);
    h.app.session().doc.undo();
    // The foot of the box at its back does not attract the cursor ...
    h.app.camera.orbit(DVec2::new(40.0, 0.0));
    let hidden = v(2.0, 15.0, 0.0);
    h.app.set_tool(ToolKind::Tape);
    h.point(hidden);
    assert_eq!(h.app.inference.unwrap().kind, InferenceKind::OnFace);
    // ... but the box being moved is not in the way.
    let mark = AddGuide {
        point: hidden.to_array(),
        direction: None,
    };
    h.app
        .session()
        .doc
        .execute(&Command::AddGuide(mark))
        .unwrap();
    h.app.set_tool(ToolKind::Move);
    h.click(v(10.0, 5.0, 10.0));
    h.point(hidden);
    assert_eq!(h.app.inference.unwrap().kind, InferenceKind::GuidePoint);
}

#[test]
fn a_guide_behind_a_box_is_not_clicked() {
    let (mut h, id) = with_box(ToolKind::Select);
    let line = AddGuide {
        point: [0.0, 25.0, 0.0],
        direction: Some([1.0, 0.0, 0.0]),
    };
    let line = Command::AddGuide(line);
    let guide = h.app.session().doc.execute(&line).unwrap().created[0];
    h.app.camera.set_view(StandardView::Front);
    h.app.camera.pitch = 0.2;
    let behind = v(7.0, 25.0, 0.0);
    h.click(behind);
    assert_eq!(h.app.selection, [id]);
    h.key(Key::V);
    h.click(behind);
    assert_eq!(h.app.selection, [guide]);
}

/// How the tour puts the lid on the box.
#[test]
fn a_held_move_on_a_locked_axis_goes_to_a_snapped_point() {
    let (mut h, id) = with_box(ToolKind::Select);
    let post = h.boxed(v(60.0, 0.0, 0.0), v(5.0, 5.0, 10.0));
    h.select(&[v(10.0, 10.0, 10.0)]);
    h.key(Key::M);
    h.key(Key::ArrowRight);
    h.click(v(60.0, 0.0, 10.0));
    // The middle was at x = 10, the corner is at 60.
    assert_eq!(h.bounds(id)[0], [50.0, 0.0, 0.0]);
    assert_eq!(h.bounds(post)[0][0], 60.0);
}

#[test]
fn a_threaded_rod_by_typed_length_and_by_mouse() {
    let mut h = Harness::new();
    h.key(Key::H);
    h.run(Vec::new());
    assert!(h.shows("Pitch") && !h.shows("Clearance") && !h.shows("heat-set"));
    h.click(DVec3::ZERO);
    h.point(v(0.0, 0.0, 12.0));
    // While it is dragged a plain cylinder stands for it.
    let shown = |h: &Harness| h.app.preview_cache.as_ref().unwrap().scene.clone();
    assert!(shown(&h).bodies[0].mesh.faces.len() < 100);
    h.enter("20");
    let scene = h.scene();
    assert_eq!(scene.bodies[0].name, "Thread M10x1.5");
    assert!(scene.bodies[0].mesh.faces.len() > 1000);
    assert_eq!(h.bounds(scene.bodies[0].id)[1][2], 20.0);
    assert_eq!(undo_steps(&h), 1);

    // By mouse; the key of the tool takes the length, too.
    h.click(v(40.0, 0.0, 0.0));
    h.point(v(40.0, 0.0, 15.0));
    h.key(Key::H);
    assert_eq!(h.scene().bodies.len(), 2);
    // Too short: nothing is made, and it says why.
    h.click(v(-40.0, 0.0, 0.0));
    h.enter("1");
    assert!(h.app.status.contains("at least 3.00 mm"));
    assert_eq!(undo_steps(&h), 2);
}

#[test]
fn a_threaded_hole_cuts_the_clicked_body_in_one_step() {
    let (mut h, id) = with_box(ToolKind::Thread);
    let faces = h.scene().bodies[0].mesh.faces.len();
    let steps = undo_steps(&h);
    h.alt_tap();
    assert!(h.app.tools.thread_hole && h.shows("Clearance"));
    h.click(v(60.0, 0.0, 0.0));
    assert!(h.app.status.contains("click one") && h.app.tools.pending.is_none());
    h.click(v(14.0, 8.0, 10.0));
    h.point(v(14.0, 8.0, 7.0));
    assert!(matches!(&h.app.tools.preview, Some(Command::Thread(t)) if t.length > 0.0));
    h.enter("10");
    let scene = h.scene();
    assert_eq!((scene.bodies.len(), undo_steps(&h)), (1, steps + 1));
    let body = scene.body(id).unwrap();
    assert!(body.mesh.faces.len() > faces + 100 && body.cached().report().is_manifold());
    // The button switches as well, also while the length is open.
    h.click(v(60.0, 0.0, 0.0));
    h.run(Vec::new());
    h.press("Rod");
    assert!(!h.app.tools.thread_hole);
    h.click(v(60.0, 0.0, 0.0));
    h.press("Hole");
    assert!(h.app.status.contains("Esc"));
    h.alt_tap();
    h.enter("12");
    assert_eq!(h.scene().bodies.len(), 2);
}

#[test]
fn the_thread_card_offers_sizes_and_warns_of_small_ones() {
    let mut h = Harness::new();
    h.key(Key::H);
    h.run(Vec::new());
    h.press("M10");
    assert!(h.shows("M8 × 1 fine") && h.shows("M12"));
    h.press("M5");
    h.run(Vec::new());
    assert_eq!(
        (h.app.tools.thread.diameter, h.app.tools.thread.pitch),
        (5.0, 0.8)
    );
    assert_eq!(h.app.settings.thread, h.app.tools.thread);
    assert!(h.shows("heat-set insert"));
    h.app.tools.thread.diameter = 50.0;
    h.run(Vec::new());
    h.run(Vec::new());
    assert!(h.shows("Own size") && !h.shows("heat-set"));
}

/// Whether something answers at `addr`; waits for `want` if it changes a little later.
fn answers(addr: std::net::SocketAddr, want: bool) -> bool {
    for _ in 0..100 {
        if std::net::TcpStream::connect(addr).is_ok() == want {
            return want;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    !want
}

#[test]
fn the_agent_menu_stops_and_starts_the_server() {
    use std::io::Read;
    let mut h = Harness::with(McpOptions {
        enabled: true,
        port: 0, // any that is free
    });
    let addr = |h: &Harness| match &h.app.mcp.server {
        Some(Ok(server)) => server.addr(),
        _ => panic!("the server runs"),
    };
    let first = addr(&h);
    assert!(answers(first, true));
    h.run(Vec::new());
    let mut agent = std::net::TcpStream::connect(first).unwrap();
    h.press("Connect an agent");
    h.run(Vec::new());
    assert!(h.shows("MCP server: http://127.0.0.1:"));
    // All entries begin at the same place.
    let left = |h: &Harness, text: &str| {
        let found = h.texts.iter().find(|(t, _)| t.starts_with(text));
        found.unwrap_or_else(|| panic!("no '{text}'")).1.left()
    };
    assert_eq!(left(&h, "MCP server: "), left(&h, "Copy token"));

    h.press("Let agents connect");
    assert!(!h.app.settings.mcp && h.app.mcp.server.is_none());
    assert!(!answers(first, false), "the port is free again");
    let wait = std::time::Duration::from_secs(5);
    agent.set_read_timeout(Some(wait)).unwrap();
    let cut_off = match agent.read(&mut [0; 1]) {
        Ok(n) => n == 0,
        Err(e) => e.kind() == std::io::ErrorKind::ConnectionReset,
    };
    assert!(cut_off, "a connected agent is cut off");
    h.run(Vec::new());
    assert!(h.shows("Agent off") && !h.shows("Copy token"));

    if !h.shows("Let agents connect") {
        h.press("     Agent off");
        h.run(Vec::new());
    }
    h.press("Let agents connect");
    assert!(h.app.settings.mcp && answers(addr(&h), true));
}

#[test]
fn the_server_stays_off_if_the_settings_or_the_command_line_say_so() {
    let session = Arc::new(Mutex::new(Session::default()));
    let options = |enabled| McpOptions { enabled, port: 0 };
    assert!(
        McpState::new(options(true), false, &session)
            .server
            .is_none()
    );
    assert!(
        McpState::new(options(false), true, &session)
            .server
            .is_none()
    );
    // Off for this run only: nothing to switch, and the setting stays.
    let mut h = Harness::with(options(false));
    h.run(Vec::new());
    h.press("     Agent off");
    h.run(Vec::new());
    assert!(h.shows("--no-mcp") && !h.shows("Let agents connect"));
    assert!(h.app.settings.mcp);
}

/// The Edges of the box in front and on the left, at the top.
const FRONT: DVec3 = DVec3::new(10.0, 0.0, 10.0);
const LEFT: DVec3 = DVec3::new(0.0, 10.0, 10.0);

/// With the camera where it shows both.
fn with_box_for_edges() -> (Harness, EntityId) {
    let (mut h, id) = with_box(ToolKind::Select);
    h.app.camera.yaw = (-120f64).to_radians();
    h.app.camera.pitch = 0.6;
    h.key(Key::U);
    h.run(Vec::new());
    (h, id)
}

fn volume(h: &Harness, id: EntityId) -> f64 {
    let scene = h.scene();
    let body = scene.body(id).unwrap();
    assert!(body.cached().report().is_manifold());
    body.mesh.volume()
}

fn runs(h: &Harness) -> usize {
    h.app.tools.picked.as_ref().map_or(0, |p| p.runs.len())
}

#[test]
fn edges_are_picked_shown_and_chamfered_by_a_typed_size() {
    let (mut h, id) = with_box_for_edges();
    assert!(h.shows("Chamfer") && h.shows("Rounding") && h.shows("Apply"));
    let steps = undo_steps(&h);
    h.click(FRONT);
    h.run(Vec::new());
    assert_eq!((runs(&h), undo_steps(&h)), (1, steps));
    // The preview is there at once, with 1 mm.
    let shown = |h: &Harness| {
        let cache = h.app.preview_cache.as_ref().unwrap();
        cache.scene.body(id).unwrap().mesh.volume()
    };
    assert!((shown(&h) - (4000.0 - 0.5 * 20.0)).abs() < 1e-9);
    // Again leaves it out; then two.
    h.click(FRONT);
    assert!(runs(&h) == 0 && h.app.tools.pending.is_none());
    h.click(FRONT);
    h.click(LEFT);
    assert_eq!(runs(&h), 2);
    h.run(vec![egui::Event::Text("2".into())]);
    h.run(Vec::new());
    let two = 4000.0 - 2.0 * 40.0 + 8.0 / 3.0;
    assert!((shown(&h) - two).abs() < 1e-9);
    h.key(Key::Enter);
    assert!((volume(&h, id) - two).abs() < 1e-9);
    assert_eq!((runs(&h), undo_steps(&h)), (0, steps + 1));
    // The tool stays, and so does the size.
    assert_eq!(h.app.tools.tool, ToolKind::Edges);
    assert_eq!(
        (h.app.tools.edge_size, h.app.settings.edge_size),
        (2.0, 2.0)
    );
}

#[test]
fn a_face_or_ctrl_a_takes_many_edges_and_alt_rounds_them() {
    let (mut h, id) = with_box_for_edges();
    h.click(v(10.0, 10.0, 10.0));
    assert_eq!(runs(&h), 4);
    h.alt_tap();
    h.run(Vec::new());
    assert!(matches!(h.app.tools.preview, Some(Command::RoundEdges(_))));
    assert!(h.shows("Radius"));
    // Ctrl+A goes on with the same Body.
    h.modifiers = Modifiers::COMMAND;
    h.key(Key::A);
    h.modifiers = Modifiers::NONE;
    h.run(Vec::new());
    assert_eq!(runs(&h), 12);
    assert!(matches!(h.app.tools.preview, Some(Command::RoundEdges(_))));
    h.run(Vec::new());
    h.press("Apply");
    let rounded = volume(&h, id);
    assert!(rounded < 4000.0 && rounded > 3900.0, "{rounded}");
    // Now the Face has no sharp Edge left.
    h.click(v(10.0, 10.0, 10.0));
    assert!(h.app.status.contains("no sharp edge") && runs(&h) == 0);
    // Esc drops what is picked and changes nothing.
    assert!(h.app.session().doc.undo());
    let steps = undo_steps(&h);
    h.click(v(10.0, 10.0, 10.0));
    h.key(Key::Escape);
    assert!(h.app.tools.picked.is_none() && h.app.tools.tool == ToolKind::Edges);
    assert_eq!(undo_steps(&h), steps);
}

#[test]
fn ctrl_click_or_the_button_take_the_whole_body() {
    let (mut h, id) = with_box_for_edges();
    let top = v(10.0, 10.0, 10.0);
    let shape = h.app.tools.edge_shape;
    // One Edge first; Ctrl then lights up the Body and a click takes the rest.
    h.click(FRONT);
    h.modifiers = Modifiers::COMMAND;
    h.point(top);
    h.run(Vec::new());
    assert_eq!(h.app.whole_body_to_pick(), Some(id));
    h.click(top);
    h.run(Vec::new());
    assert_eq!((runs(&h), h.app.whole_body_to_pick()), (12, None));
    // Also with an Edge under the cursor, which now leaves all out.
    h.click(FRONT);
    assert_eq!(runs(&h), 0);
    // Letting go is no tap: still the same shape.
    h.modifiers = Modifiers::NONE;
    h.run(Vec::new());
    assert_eq!(h.app.tools.edge_shape, shape);
    assert_eq!(h.app.whole_body_to_pick(), None);
    // The button does the same without Ctrl, and nothing happens before Enter.
    let steps = undo_steps(&h);
    h.press("Whole body");
    assert!(h.app.status.contains("all its edges"), "{}", h.app.status);
    h.click(top);
    assert_eq!((runs(&h), undo_steps(&h)), (12, steps));
    h.key(Key::Enter);
    assert!(volume(&h, id) < 4000.0);
    assert_eq!(undo_steps(&h), steps + 1);
    // Off again with another tool.
    assert!(h.app.tools.edge_whole);
    h.key(Key::L);
    h.key(Key::U);
    assert!(!h.app.tools.edge_whole);
}

#[test]
fn a_size_that_does_not_fit_says_so_and_keeps_the_edges() {
    let (mut h, id) = with_box_for_edges();
    h.click(FRONT);
    for c in ["3", "0"] {
        h.run(vec![egui::Event::Text(c.into())]);
    }
    h.run(Vec::new());
    assert!(h.app.status.contains("too large"), "{}", h.app.status);
    h.key(Key::Enter);
    assert!(h.app.status.contains("too large"), "{}", h.app.status);
    assert_eq!((runs(&h), h.bounds(id)[1]), (1, [20.0, 20.0, 10.0]));
    assert_eq!(h.scene().body(id).unwrap().mesh.faces.len(), 6);
    // One digit less fits.
    h.key(Key::Backspace);
    h.run(Vec::new());
    assert!(h.app.status.starts_with("1 edge"), "{}", h.app.status);
    // U takes it, as in the other tools.
    h.key(Key::U);
    assert!((volume(&h, id) - (4000.0 - 4.5 * 20.0)).abs() < 1e-9);
}

#[test]
fn edges_of_one_body_only_and_none_that_have_changed() {
    let (mut h, id) = with_box_for_edges();
    let other = h.boxed(v(-30.0, 0.0, 0.0), v(20.0, 20.0, 10.0));
    h.click(FRONT);
    h.click(v(-20.0, 10.0, 10.0));
    assert!(h.app.status.contains("another body") && runs(&h) == 1);
    // An agent changes the body meanwhile.
    let hollow = Command::Move(cadget_core::command::Move {
        ids: vec![id],
        offset: [0.0, 0.0, 5.0],
        copy: false,
    });
    h.app.session().doc.execute(&hollow).unwrap();
    h.run(Vec::new());
    assert!(h.app.tools.picked.is_none() && h.app.tools.preview.is_none());
    // A Mesh Body has none to pick.
    h.app.execute(Command::ConvertBody(ConvertBody {
        id: other,
        to: BodyKind::Mesh,
    }));
    h.click(v(-20.0, 10.0, 10.0));
    assert!(h.app.status.contains("mesh body") && runs(&h) == 0);
}

#[test]
fn a_box_moved_by_mouse_stays_in_line_or_is_visibly_off() {
    let (mut h, id) = with_box(ToolKind::Move);
    h.boxed(v(40.0, 0.0, 0.0), v(20.0, 20.0, 10.0));
    // From somewhere on an edge to somewhere on that of the other box.
    h.click(v(6.0321, 0.0, 10.0));
    h.click(v(46.4567, 0.0, 10.0));
    let [x, y, z] = h.bounds(id)[0];
    assert!((x * 10.0 - (x * 10.0).round()).abs() < 1e-6, "{x}");
    assert!((x - 40.4).abs() < 1.0, "{x}");
    assert_eq!([y, z], [0.0, 0.0]);
    // What is typed is exact.
    h.click(v(x + 10.0, 10.0, 10.0));
    h.enter("0;0;0.0032");
    assert_eq!(h.bounds(id)[0][2], 0.0032);
}

#[test]
fn a_short_way_of_the_mouse_is_enough_to_type_a_distance() {
    let (mut h, id) = with_box(ToolKind::Move);
    // So near that 0.04 mm, less than half a step, are many pixels.
    h.app.camera.target = v(10.0, 0.0, 10.0);
    h.app.camera.distance = 2.0;
    h.click(v(10.0, 0.0, 10.0));
    h.point(v(10.04, 0.0, 10.0));
    h.enter("0.03");
    assert_eq!(h.bounds(id)[0], [0.03, 0.0, 0.0], "{}", h.app.status);
    // Without any way there is no direction.
    h.click(v(10.03, 0.0, 10.0));
    h.enter("0.03");
    assert!(h.app.status.starts_with("move the mouse"));
}

#[test]
fn a_box_put_onto_cut_material_lies_in_the_section_plane() {
    let (mut h, id) = with_box(ToolKind::Select);
    let other = h.boxed(v(40.0, 0.0, 0.0), v(20.0, 20.0, 10.0));
    h.app.selection = vec![other];
    h.key(Key::X);
    h.run(Vec::new());
    h.press("Keep open");
    h.app.tools.section.as_mut().unwrap().point.z = 5.03;
    // Held at the middle of its underside.
    h.app.selection = vec![id];
    h.key(Key::M);
    h.click(v(47.1234, 7.4567, 5.03));
    let [x, y, z] = h.bounds(id)[0];
    assert!((z - 5.03).abs() < 1e-9, "{z}");
    for c in [x, y] {
        assert!((c * 10.0 - (c * 10.0).round()).abs() < 1e-6, "{c}");
    }
    assert!((x - 37.1).abs() < 1.0 && (y + 2.5).abs() < 1.0, "{x} {y}");
}

/// Clicks the color of the entry `name` in the outliner.
fn open_colors(h: &mut Harness, name: &str) {
    // The card takes a few frames to settle where it stands.
    for _ in 0..3 {
        h.run(Vec::new());
    }
    let row = h.texts.iter().find(|(t, _)| t == name).unwrap().1;
    // Right of the name is the dot, then the eye at the end of the card.
    h.click_at(Pos2::new(
        16.0 + 256.0 - 8.0 - 22.0 - 8.0 - 11.0,
        row.center().y,
    ));
}

/// Takes the color that is offered under "Other color" at first.
fn pick_other(h: &mut Harness) {
    h.press("Other color");
    // It unfolds.
    for _ in 0..10 {
        h.run(Vec::new());
    }
    h.press("Use this color");
}

#[test]
fn a_color_picked_in_the_outliner_is_one_undo_step() {
    let (mut h, a) = with_box(ToolKind::Select);
    let b = h.boxed(v(40.0, 0.0, 0.0), v(20.0, 20.0, 10.0));
    let colors = |h: &Harness| [a, b].map(|id| h.scene().body(id).unwrap().color);
    let red = Some(cadget_core::Color([0xD9, 0x2B, 0x2B]));
    open_colors(&mut h, "Body 1");
    pick_other(&mut h);
    assert_eq!(colors(&h), [red, None]);
    assert!(!h.shows("No color"), "it closes");
    // One of several selected entries stands for all of them.
    h.app.selection = vec![a, b];
    open_colors(&mut h, "Body 2");
    pick_other(&mut h);
    assert_eq!(colors(&h), [red, red]);
    open_colors(&mut h, "Body 1");
    h.press("No color");
    assert_eq!(colors(&h), [None, None]);
    h.app.session().doc.undo();
    assert_eq!(colors(&h), [red, red]);
}

#[test]
fn an_stl_file_says_that_it_has_no_colors() {
    let (mut h, id) = with_box(ToolKind::Select);
    let dir = tempfile::tempdir().unwrap();
    let export = |h: &mut Harness, name: &str| {
        let format = crate::dialog::ExportFormat::Stl;
        let scene = h.scene();
        h.app.write_export(&scene, format, dir.path().join(name));
        h.app.status.contains("STL has no colors")
    };
    assert!(!export(&mut h, "plain.stl"));
    let color = Some(cadget_core::Color([0, 0, 0]));
    let set = SetColor {
        ids: vec![id],
        color,
    };
    h.app.execute(Command::SetColor(set));
    assert!(export(&mut h, "part.stl"));
    assert!(!export(&mut h, "part.3mf"));
}

const RED: Option<cadget_core::Color> = Some(cadget_core::Color([0xD9, 0x2B, 0x2B]));
const BLUE: Option<cadget_core::Color> = Some(cadget_core::Color([0x2B, 0x6F, 0xD9]));

fn paint(h: &mut Harness, id: EntityId, color: Option<cadget_core::Color>) {
    let ids = vec![id];
    h.app.execute(Command::SetColor(SetColor { ids, color }));
}

/// The color of a Body and those its Faces have of their own.
fn colors_of(h: &Harness, id: EntityId) -> (Option<cadget_core::Color>, Vec<cadget_core::Color>) {
    let scene = h.scene();
    let body = scene.body(id).unwrap();
    let own = body.mesh.faces.iter().filter_map(|f| f.color).collect();
    (body.color, own)
}

#[test]
fn the_color_tool_colors_a_face_a_body_and_takes_up_a_color() {
    let (mut h, id) = with_box(ToolKind::Select);
    let other = h.boxed(v(40.0, 0.0, 0.0), v(20.0, 20.0, 10.0));
    paint(&mut h, other, BLUE);
    let (top, other_top) = (v(10.0, 10.0, 10.0), v(50.0, 10.0, 10.0));
    let red = RED.unwrap();
    h.key(Key::I);
    assert_eq!(h.app.tools.tool, ToolKind::Color);
    let before = undo_steps(&h);
    h.click(top);
    assert_eq!(colors_of(&h, id), (None, vec![red]));
    // The same once more changes nothing.
    h.click(top);
    assert_eq!(undo_steps(&h), before + 1);
    h.modifiers = Modifiers::SHIFT;
    h.click(top);
    assert_eq!(colors_of(&h, id), (RED, Vec::new()));
    h.modifiers = Modifiers::ALT;
    h.click(other_top);
    assert_eq!(undo_steps(&h), before + 2, "nothing colored");
    assert_eq!(h.app.tools.color, BLUE);
    h.modifiers = Modifiers::NONE;
    h.run(Vec::new());
    h.click(top);
    assert_eq!(colors_of(&h, id), (RED, vec![BLUE.unwrap()]));
    // Without a color of its own a face has that of its body.
    h.press("No color");
    h.click(top);
    assert_eq!(colors_of(&h, id), (RED, Vec::new()));
    h.click(top);
    assert!(
        h.app
            .status
            .starts_with("this face has the color of its body")
    );
}

#[test]
fn choosing_a_color_colors_the_selection_at_once() {
    let (mut h, id) = with_box(ToolKind::Select);
    paint(&mut h, id, BLUE);
    h.draw(40.0);
    let sketch = h.scene().sketch[0].id;
    h.app.selection = vec![id, sketch];
    h.app.set_tool(ToolKind::Color);
    (0..3).for_each(|_| h.run(Vec::new()));
    h.press("No color");
    assert_eq!(colors_of(&h, id).0, None);
    // Once more it changes nothing, so what was undone can still come back.
    let before = undo_steps(&h);
    h.press("No color");
    assert_eq!(undo_steps(&h), before);
    h.app.selection = vec![sketch];
    pick_other(&mut h);
    assert_eq!((h.app.tools.color, undo_steps(&h)), (RED, before));
    h.click(v(45.0, 5.0, 0.0));
    assert!(h.app.status.starts_with("only bodies have colors"));
}

#[test]
fn a_click_colors_all_of_a_mesh_body() {
    let (mut h, id) = with_box(ToolKind::Color);
    let to = BodyKind::Mesh;
    h.app.execute(Command::ConvertBody(ConvertBody { id, to }));
    h.click(v(10.0, 10.0, 10.0));
    assert_eq!(colors_of(&h, id), (RED, Vec::new()));
}

#[test]
fn boolean_offers_one_color_only_if_they_differ() {
    let (mut h, target) = with_box(ToolKind::Select);
    let tool = h.boxed(v(10.0, 10.0, 5.0), v(20.0, 20.0, 10.0));
    h.app.tools.boolean_op = BooleanOp::Union;
    h.app.set_tool(ToolKind::Boolean);
    let settle = |h: &mut Harness| (0..3).for_each(|_| h.run(Vec::new()));
    h.click(v(3.0, 3.0, 10.0));
    settle(&mut h);
    assert!(!h.shows("Keep colors"));
    paint(&mut h, tool, BLUE);
    settle(&mut h);
    h.press("All like the other");
    h.click(v(25.0, 25.0, 15.0));
    assert_eq!(colors_of(&h, target), (BLUE, Vec::new()));
    settle(&mut h);
    assert!(!h.shows("Keep colors"));
    // The next time they are kept again.
    h.app.set_tool(ToolKind::Boolean);
    assert!(h.app.tools.boolean_colors == cadget_core::boolean::BooleanColors::Keep);
}

/// Two fingers side by side, by `d` on screen, as a system reports them.
fn slide(h: &mut Harness, d: Vec2) {
    h.run(vec![egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: d,
        source: egui::MouseWheelSource::Unknown,
        phase: egui::TouchPhase::Move,
        modifiers: h.modifiers,
    }]);
}

#[test]
fn two_fingers_on_a_touchpad_move_the_view() {
    let (mut h, _) = with_box(ToolKind::Select);
    let steps = undo_steps(&h);
    h.app.act(Action::Touchpad, &h.ctx.clone());
    assert!(h.app.settings.touchpad);
    let corner = v(20.0, 0.0, 10.0);
    h.point(corner);
    let start = h.at(corner);
    let near = |a: Pos2, b: Pos2| (a - b).length() < 0.5;

    // Side by side: what is under the cursor goes along, without turning or zooming.
    let before = h.app.camera.clone();
    slide(&mut h, Vec2::new(30.0, -12.0));
    let c = h.app.camera.clone();
    assert_eq!((c.yaw, c.pitch), (before.yaw, before.pitch));
    assert!((c.distance - before.distance).abs() < 1e-9);
    assert!((h.at(corner) - start).x > 20.0 && (h.at(corner) - start).y < -8.0);
    h.app.camera = before.clone();

    // With Shift it turns and tilts about the point under the cursor.
    h.run(Vec::new());
    h.modifiers = Modifiers::SHIFT;
    for _ in 0..4 {
        slide(&mut h, Vec2::new(10.0, 5.0));
    }
    h.modifiers = Modifiers::NONE;
    let c = h.app.camera.clone();
    assert!(
        (before.yaw - c.yaw - 0.32).abs() < 1e-9 && (c.pitch - before.pitch - 0.16).abs() < 1e-9
    );
    assert!(near(h.at(corner), start), "{:?} {start:?}", h.at(corner));

    // Around each other: it turns by the same angle, and does not tilt.
    h.app.camera = before.clone();
    h.app.touchpad.pretend(Gesture::Turn(0.2));
    h.app.touchpad.pretend(Gesture::Turn(0.3));
    h.run(Vec::new());
    let c = h.app.camera.clone();
    assert!((c.yaw - before.yaw - 0.5).abs() < 1e-9 && c.pitch == before.pitch);
    assert!(near(h.at(corner), start));

    // Apart, or with Ctrl: closer.
    h.app.camera = before.clone();
    h.app.touchpad.pretend(Gesture::Zoom(2.0));
    h.run(Vec::new());
    let eye = |c: &Camera| c.eye().distance(corner);
    assert!((eye(&h.app.camera) * 2.0 - eye(&before)).abs() < 0.1);
    assert!(near(h.at(corner), start));
    h.app.camera = before.clone();
    h.modifiers = Modifiers::CTRL;
    slide(&mut h, Vec2::new(0.0, 50.0));
    h.modifiers = Modifiers::NONE;
    assert!(eye(&h.app.camera) < eye(&before) * 0.9);
    assert!(near(h.at(corner), start));
    assert_eq!(undo_steps(&h), steps);
}

#[test]
fn a_touchpad_gesture_leaves_the_running_tool_alone() {
    let mut h = Harness::new();
    h.app.settings.touchpad = true;
    h.key(Key::L);
    h.click(DVec3::ZERO);
    h.point(v(10.0, 0.0, 0.0));
    slide(&mut h, Vec2::new(25.0, 10.0));
    h.app.touchpad.pretend(Gesture::Zoom(1.2));
    h.run(Vec::new());
    assert!(h.app.tools.pending.is_some() && h.app.selection.is_empty());
    h.click(v(10.0, 0.0, 0.0));
    let scene = h.scene();
    assert_eq!(scene.edges.len(), 1);
}

#[test]
fn with_a_mouse_the_wheel_zooms_and_gestures_do_nothing() {
    let (mut h, _) = with_box(ToolKind::Select);
    h.point(v(20.0, 0.0, 10.0));
    let before = h.app.camera.clone();
    h.app.touchpad.pretend(Gesture::Turn(1.0));
    h.run(Vec::new());
    assert_eq!(h.app.camera.yaw, before.yaw);
    slide(&mut h, Vec2::new(0.0, 50.0));
    assert!(h.app.camera.distance < before.distance);
    assert_eq!(h.app.camera.yaw, before.yaw);
}
