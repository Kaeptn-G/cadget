//! What a Body hides does not attract the cursor.

use cadget_core::boolean::BooleanOp;
use cadget_core::command::{
    AddGuide, Boolean, DrawCircle, DrawLine, DrawRectangle, Move, PushPull, SetVisible,
};
use cadget_core::inference::{
    Constraint, Inference, InferenceKind as K, Query, hovered_circle_centers, infer,
};
use cadget_core::section::{Section, SectionView};
use cadget_core::select::{edge_near, guide_near};
use cadget_core::sight::{Eye, Sight};
use cadget_core::{Command, DVec3, Document, EntityId, Ray, Scene};
use glam::DVec2;

fn v(x: f64, y: f64, z: f64) -> DVec3 {
    DVec3::new(x, y, z)
}

fn run(doc: &mut Document, c: Command) -> EntityId {
    doc.execute(&c).unwrap().created[0]
}

fn pull(doc: &mut Document, face: EntityId, distance: f64) -> EntityId {
    run(doc, Command::PushPull(PushPull { face, distance }))
}

fn add_box(doc: &mut Document, corner: DVec3, size: DVec3) -> EntityId {
    let face = run(
        doc,
        Command::DrawRectangle(DrawRectangle {
            corner: corner.to_array(),
            width: size.x,
            depth: size.y,
            ..Default::default()
        }),
    );
    pull(doc, face, size.z)
}

fn cylinder(doc: &mut Document, center: DVec3, radius: f64, height: f64) -> EntityId {
    let circle = DrawCircle {
        center: center.to_array(),
        radius,
        ..Default::default()
    };
    let face = run(doc, Command::DrawCircle(circle));
    pull(doc, face, height)
}

fn subtract(doc: &mut Document, target: EntityId, tool: EntityId) {
    let subtract = Boolean {
        op: BooleanOp::Subtract,
        target,
        tool,
        also: Vec::new(),
        keep_tool: false,
        colors: Default::default(),
    };
    doc.execute(&Command::Boolean(subtract)).unwrap();
}

fn line(doc: &mut Document, a: DVec3, b: DVec3) -> EntityId {
    let points = vec![a.to_array(), b.to_array()];
    run(doc, Command::DrawLine(DrawLine { points }))
}

fn guide(doc: &mut Document, point: DVec3, direction: Option<DVec3>) -> EntityId {
    let guide = AddGuide {
        point: point.to_array(),
        direction: direction.map(|d| d.to_array()),
    };
    run(doc, Command::AddGuide(guide))
}

/// A camera at 10 pixels per mm (in perspective: at the origin).
struct View {
    /// Unit direction to the viewer.
    back: DVec3,
    /// The eye's distance from the origin, in perspective.
    distance: Option<f64>,
}

impl View {
    fn new(back: DVec3, distance: Option<f64>) -> Self {
        let back = back.normalize();
        View { back, distance }
    }

    fn eye(&self) -> Eye {
        match self.distance {
            Some(d) => Eye::At(self.back * d),
            None => Eye::Towards(self.back),
        }
    }

    fn to_screen(&self, p: DVec3) -> Option<DVec2> {
        let right = match self.back.z.abs() > 0.999 {
            true => DVec3::X,
            false => DVec3::Z.cross(self.back).normalize(),
        };
        let up = self.back.cross(right);
        let scale = match self.distance {
            Some(d) => d / (d - p.dot(self.back)),
            None => 1.0,
        };
        (scale > 0.0).then(|| DVec2::new(p.dot(right), -p.dot(up)) * scale * 10.0)
    }

    /// The ray of the cursor over `p`.
    fn ray(&self, p: DVec3) -> Ray {
        let origin = match self.eye() {
            Eye::At(eye) => eye,
            Eye::Towards(back) => p + back * 1000.0,
        };
        let dir = (p - origin).normalize();
        Ray { origin, dir }
    }

    fn sees(&self, scene: &Scene, p: DVec3) -> bool {
        self.sees_with(scene, p, &[], None)
    }

    fn sees_with(
        &self,
        scene: &Scene,
        p: DVec3,
        exclude: &[EntityId],
        s: Option<&SectionView>,
    ) -> bool {
        let to_screen = |p| self.to_screen(p);
        Sight::new(scene, Some(self.eye()), &to_screen, exclude, s).sees(p)
    }

    /// Runs `f` with the query of a cursor over `p`.
    fn with<T>(&self, p: DVec3, transparent: bool, f: impl FnOnce(Query) -> T) -> T {
        let to_screen = |p| self.to_screen(p);
        f(Query {
            ray: self.ray(p),
            cursor: self.to_screen(p).unwrap(),
            to_screen: &to_screen,
            radius_px: 8.0,
            start: None,
            constraint: Constraint::None,
            snap: true,
            exclude: &[],
            section: None,
            cut: None,
            eye: (!transparent).then(|| self.eye()),
        })
    }

    fn infer(&self, scene: &Scene, p: DVec3, transparent: bool) -> Inference {
        self.with(p, transparent, |q| infer(scene, &q).unwrap())
    }
}

const ISO: DVec3 = DVec3::new(1.0, -1.2, 0.9);

/// From above, in perspective, the bottom circle of a cylinder shows inside the top one.
#[test]
fn a_radius_on_top_of_a_cylinder_does_not_stick_to_its_bottom() {
    let mut doc = Document::new();
    cylinder(&mut doc, DVec3::ZERO, 10.0, 20.0);
    let scene = doc.scene();
    let center = v(0.0, 0.0, 20.0);
    let top = View::new(DVec3::Z, Some(100.0));
    let radius = |r: f64, transparent| {
        let cursor = center + v(0.6, 0.8, 0.0) * r;
        top.with(cursor, transparent, |q| {
            let q = Query {
                start: Some(center),
                constraint: Constraint::Plane {
                    point: center,
                    normal: DVec3::Z,
                },
                ..q
            };
            infer(scene, &q).unwrap()
        })
    };
    // The bottom circle appears at a radius of 8 on the plane of the top.
    let free = radius(8.0, false);
    assert_eq!(free.kind, K::OnPlane);
    assert!((free.point.distance(center) - 8.0).abs() < 1e-6);
    assert!(radius(8.0, true).kind.is_exact(), "seen through the body");
    // The circle in sight still attracts.
    let own = radius(9.9, false);
    assert!(own.kind.is_exact());
    assert!((own.point.distance(center) - 10.0).abs() < 0.02);
}

#[test]
fn corners_of_a_box_are_seen_from_the_side_they_face() {
    let mut doc = Document::new();
    let b = add_box(&mut doc, v(-5.0, -5.0, -5.0), DVec3::splat(10.0));
    for distance in [None, Some(60.0)] {
        for back in [ISO, v(-1.0, 0.3, 0.2), v(0.4, 0.5, -1.0)] {
            let view = View::new(back, distance);
            for k in 0..8 {
                let sign = |bit: i32| if k & bit != 0 { 1.0 } else { -1.0 };
                let p = v(sign(1), sign(2), sign(4)) * 5.0;
                // A Face looks to the viewer if the eye is in front of its plane.
                let to_eye = match view.eye() {
                    Eye::At(e) => e - p,
                    Eye::Towards(d) => d,
                };
                let seen = (0..3).any(|a| to_eye[a] * p[a] > 0.0);
                assert_eq!(view.sees(doc.scene(), p), seen, "{p} from {back}");
                assert!(view.sees_with(doc.scene(), p, &[b], None), "left out");
            }
        }
    }
    let hide = SetVisible {
        ids: vec![b],
        visible: false,
    };
    doc.execute(&Command::SetVisible(hide)).unwrap();
    assert!(View::new(DVec3::Z, None).sees(doc.scene(), v(1.0, 1.0, -5.0)));
}

/// Along the Faces the last digit decides whether a line of sight runs in or beside a Body.
#[test]
fn what_touches_a_face_seen_edge_on_is_seen() {
    let mut doc = Document::new();
    add_box(&mut doc, v(-50.0, -50.0, 0.0), v(100.0, 100.0, 5.0));
    // Made elsewhere, so that it stays a Body of its own.
    let block = add_box(&mut doc, v(-10.0, 7.3, 100.0), v(20.0, 20.0, 30.0));
    let down = Move {
        ids: vec![block],
        offset: [0.0, 0.0, -95.0],
        copy: false,
    };
    doc.execute(&Command::Move(down)).unwrap();
    let scene = doc.scene();
    let tiny = 89.999f64.to_radians();
    for distance in [None, Some(300.0)] {
        // The block's foot stands on the top of the plate, seen from the front.
        for z in [0.0, 1e-17, -1e-17, 1e-12, -1e-12] {
            let front = View::new(v(6e-17, -1.0, z), distance);
            if distance.is_none() {
                assert!(front.sees(scene, v(-10.0, 7.3, 5.0)), "{z}");
            }
            assert!(front.sees(scene, v(-10.0, 7.3, 35.0)));
            assert!(!front.sees(scene, v(3.0, 45.0, 10.0)));
        }
    }
    // The top view of the app is a hair off the vertical: a point at
    // the foot of the back of the block is seen.
    let top = View::new(v(0.0, -tiny.cos(), tiny.sin()), None);
    assert!(top.sees(scene, v(3.1, 27.3, 5.0)));
    assert!(!top.sees(scene, v(3.1, 20.0, 5.0)));
}

/// A line of sight through the border between two triangles, or two Bodies, is blocked too.
#[test]
fn nothing_shows_between_triangles_or_bodies_that_touch() {
    let mut doc = Document::new();
    add_box(&mut doc, v(-10.0, -10.0, 0.0), v(10.0, 20.0, 5.0));
    add_box(&mut doc, v(0.0, -10.0, 0.0), v(10.0, 20.0, 5.0));
    let up = View::new(DVec3::Z, None);
    for i in 0..=38 {
        let t = i as f64 * 0.5 - 9.5;
        // Along the seam and along the diagonals of the Faces.
        for p in [
            v(0.0, t, 0.0),
            v(5.0 + t / 2.0, t, 0.0),
            v(5.0 - t / 2.0, t, 0.0),
        ] {
            assert!(!up.sees(doc.scene(), p), "{p}");
        }
    }
}

#[test]
fn guides_and_loose_edges_behind_a_body_neither_attract_nor_are_picked() {
    let mut doc = Document::new();
    add_box(&mut doc, v(20.0, 20.0, 5.0), v(20.0, 20.0, 5.0));
    line(&mut doc, v(10.0, 31.0, 0.0), v(50.0, 31.0, 0.0));
    guide(&mut doc, v(0.0, 25.0, 0.0), Some(DVec3::X));
    guide(&mut doc, v(33.0, 36.0, 0.0), None);
    let scene = doc.scene();
    let top = View::new(DVec3::Z, None);
    let picked = |p: DVec3, transparent: bool| {
        let to_screen = |p| top.to_screen(p);
        let eye = (!transparent).then(|| top.eye());
        let sight = Sight::new(scene, eye, &to_screen, &[], None);
        let (ray, cursor) = (top.ray(p), to_screen(p).unwrap());
        let sees = |p| sight.sees(p);
        edge_near(scene, &ray, &to_screen, cursor, 5.0, None, &sees)
            .or_else(|| guide_near(scene, &ray, &to_screen, cursor, 5.0, &sees))
            .is_some()
    };
    for (p, kind) in [
        (v(33.7, 31.1, 0.0), K::OnEdge),
        (v(33.7, 25.1, 0.0), K::OnGuide),
        (v(33.1, 36.1, 0.0), K::GuidePoint),
    ] {
        assert_eq!(top.infer(scene, p, false).kind, K::OnFace, "{kind:?}");
        assert_eq!(top.infer(scene, p, true).kind, kind);
        assert!(!picked(p, false) && picked(p, true), "{kind:?}");
    }
    // Beside the Body they are there.
    for (p, kind) in [
        (v(12.7, 31.1, 0.0), K::OnEdge),
        (v(45.0, 25.1, 0.0), K::OnGuide),
    ] {
        assert_eq!(top.infer(scene, p, false).kind, kind);
        assert!(picked(p, false));
    }
}

#[test]
fn origin_and_axes_attract_through_a_body() {
    let mut doc = Document::new();
    add_box(&mut doc, v(-20.3, -20.7, 3.0), v(50.0, 50.0, 5.0));
    let top = View::new(DVec3::Z, None);
    let at = |p| top.infer(doc.scene(), p, false);
    assert_eq!(at(v(0.2, 0.1, 0.0)).kind, K::Origin);
    assert!(matches!(at(v(7.0, 0.1, 0.0)).kind, K::OnAxis { .. }));

    // A center in sight right in front of the origin wins over it.
    let mut doc = Document::new();
    cylinder(&mut doc, DVec3::ZERO, 10.0, 20.0);
    let i = top.infer(doc.scene(), DVec3::ZERO, false);
    assert_eq!((i.kind, i.point.z), (K::Center, 20.0));
}

#[test]
fn a_center_attracts_as_long_as_its_circle_is_seen() {
    let mut doc = Document::new();
    let plate = add_box(&mut doc, v(-20.0, -20.0, 0.0), v(40.0, 40.0, 10.0));
    let drill = cylinder(&mut doc, v(5.0, 5.0, 0.0), 4.0, 10.0);
    subtract(&mut doc, plate, drill);
    let (upper, lower) = (v(5.0, 5.0, 10.0), v(5.0, 5.0, 0.0));
    // The center of the hole lies in the air; from the side its lower end is behind the front
    // of the plate, and nothing of the circle around it shows.
    let side = View::new(v(0.0, -1.0, 0.8), None);
    let centers =
        |p, transparent| side.with(p, transparent, |q| hovered_circle_centers(doc.scene(), &q));
    let i = side.infer(doc.scene(), upper, false);
    assert_eq!(i.kind, K::Center);
    assert!(i.point.abs_diff_eq(upper, 1e-9));
    assert_ne!(side.infer(doc.scene(), lower, false).kind, K::Center);
    assert_eq!(side.infer(doc.scene(), lower, true).kind, K::Center);
    let rim = lower + v(4.0, 0.0, 0.0);
    assert!(!centers(rim, false).iter().any(|c| c.z < 5.0));
    assert!(centers(rim, true).iter().any(|c| c.z < 5.0));

    // The center itself behind a small box, its circle around it in sight.
    add_box(&mut doc, v(4.0, 4.0, 20.0), v(2.0, 2.0, 2.0));
    let top = View::new(DVec3::Z, Some(200.0));
    assert!(!top.sees(doc.scene(), upper));
    let i = top.infer(doc.scene(), upper, false);
    assert_eq!(i.kind, K::Center);
    // All of the circle behind a large one.
    add_box(&mut doc, v(-9.0, -9.0, 30.0), v(23.0, 21.0, 2.0));
    let i = top.infer(doc.scene(), upper, false);
    assert_ne!(i.kind, K::Center);
}

#[test]
fn a_section_opens_the_view_and_its_cut_material_closes_it() {
    let mut doc = Document::new();
    // A pot: 40 wide, walls and floor of 5 mm, and a lid over it.
    let pot = add_box(&mut doc, v(0.0, 0.0, 0.0), v(40.0, 40.0, 30.0));
    let room = add_box(&mut doc, v(5.0, 5.0, 5.0), v(30.0, 30.0, 25.0));
    subtract(&mut doc, pot, room);
    let lid = add_box(&mut doc, v(0.0, 0.0, 30.0), v(40.0, 40.0, 5.0));
    let scene = doc.scene();
    let top = View::new(v(0.02, -0.03, 1.0), Some(200.0));
    let corner = v(35.0, 35.0, 5.0);
    let under_wall = v(38.0, 38.0, 0.0);
    let s = SectionView::from(Section::new(DVec3::Z * 20.0, DVec3::Z).unwrap());
    let sees = |p, exclude: &[_], s| top.sees_with(scene, p, exclude, s);
    assert!(!sees(corner, &[], None), "under the lid");
    assert!(sees(corner, &[lid], None));
    assert!(sees(corner, &[], Some(&s)), "the lid is cut away");
    // Under the wall no Face lies between it and the plane, only material.
    assert!(!sees(under_wall, &[], Some(&s)));
    assert!(sees(under_wall, &[pot], Some(&s)));
    // The outline of the cut itself is in sight.
    for p in [v(0.0, 0.0, 20.0), v(35.0, 5.0, 20.0), v(40.0, 20.0, 20.0)] {
        assert!(sees(p, &[], Some(&s)), "{p}");
    }
    // A plane along the top of the pot: its Face there hides what is below.
    let s = SectionView::from(Section::new(DVec3::Z * 30.0, DVec3::Z).unwrap());
    assert!(sees(corner, &[], Some(&s)) && !sees(under_wall, &[], Some(&s)));
    // The lid stands on this plane: its lower Face is not there from either side.
    assert!(sees(corner, &[pot], Some(&s)));
    // Seen from below the side towards the viewer is the one shown.
    let below = View::new(v(0.1, 0.1, -1.0), None);
    assert!(!below.sees_with(scene, corner, &[], Some(&s)));
    assert!(below.sees_with(scene, v(40.0, 0.0, 0.0), &[], Some(&s)));
}
