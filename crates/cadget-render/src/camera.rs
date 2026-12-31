//! Z-up orbit camera with perspective and orthographic projection.

use cadget_core::sight::Eye;
use cadget_core::{DVec3, Ray};
use glam::{DMat4, DQuat, DVec2, DVec4};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StandardView {
    Front,
    Back,
    Left,
    Right,
    Top,
    Bottom,
    Iso,
}

#[derive(Clone, Debug)]
pub struct Camera {
    pub target: DVec3,
    pub distance: f64,
    /// Rotation around Z in radians; 0 looks from +X.
    pub yaw: f64,
    /// Elevation in radians, clamped just short of ±90°.
    pub pitch: f64,
    pub ortho: bool,
    pub fov_y: f64,
}

const PITCH_LIMIT: f64 = 89.999_f64.to_radians();

/// How much deeper than the target a zoom anchor may lie.
const MAX_ANCHOR_DEPTH: f64 = 4.0;

/// Radians the view turns for each pixel of a drag.
const ORBIT_SPEED: f64 = 0.008;

/// Closest the eye comes to the target, in mm.
const MIN_DISTANCE: f64 = 0.05;

impl Default for Camera {
    fn default() -> Self {
        let mut c = Camera {
            target: DVec3::new(0.0, 0.0, 0.0),
            distance: 150.0,
            yaw: 0.0,
            pitch: 0.0,
            ortho: false,
            fov_y: 35f64.to_radians(),
        };
        c.set_view(StandardView::Iso);
        c
    }
}

impl Camera {
    pub fn eye(&self) -> DVec3 {
        self.target + self.back() * self.distance
    }

    /// Where the lines of sight lead.
    pub fn viewer(&self) -> Eye {
        if self.ortho {
            Eye::Towards(self.back())
        } else {
            Eye::At(self.eye())
        }
    }

    /// Unit vector from the target to the eye.
    fn back(&self) -> DVec3 {
        DVec3::new(
            self.pitch.cos() * self.yaw.cos(),
            self.pitch.cos() * self.yaw.sin(),
            self.pitch.sin(),
        )
    }

    /// Moves the target along the line of sight to the depth of `p`, if `p` lies in front of
    /// the eye: the view stays the same, but orbit, pan and zoom then work at the scale of `p`.
    fn retarget(&mut self, p: DVec3) {
        let (eye, back) = (self.eye(), self.back());
        let depth = (eye - p).dot(back);
        if depth > MIN_DISTANCE {
            self.target = eye - back * depth;
            // In orthographic projection the distance is the scale, and depth shows nowhere.
            if !self.ortho {
                self.distance = depth;
            }
        }
    }

    pub fn set_view(&mut self, v: StandardView) {
        use std::f64::consts::FRAC_PI_2 as Q;
        let (yaw, pitch) = match v {
            StandardView::Front => (-Q, 0.0),
            StandardView::Back => (Q, 0.0),
            StandardView::Left => (2.0 * Q, 0.0),
            StandardView::Right => (0.0, 0.0),
            StandardView::Top => (-Q, PITCH_LIMIT),
            StandardView::Bottom => (-Q, -PITCH_LIMIT),
            StandardView::Iso => (-Q / 2.0, 35.264f64.to_radians()),
        };
        self.yaw = yaw;
        self.pitch = pitch;
    }

    pub fn orbit(&mut self, delta: DVec2) {
        self.yaw -= delta.x * ORBIT_SPEED;
        self.pitch = (self.pitch + delta.y * ORBIT_SPEED).clamp(-PITCH_LIMIT, PITCH_LIMIT);
    }

    /// Orbits like [`orbit`](Self::orbit), but about `pivot` (the point under the cursor):
    /// the pivot stays where it is on screen. A pivot far behind the target (the ground near
    /// the horizon) is ignored.
    pub fn orbit_about(&mut self, pivot: DVec3, delta: DVec2) {
        let depth = (self.eye() - pivot).dot(self.back());
        if !self.ortho && depth > MAX_ANCHOR_DEPTH * self.distance {
            self.orbit(delta);
            return;
        }
        self.retarget(pivot);
        let (yaw, pitch) = (self.yaw, self.pitch);
        self.orbit(delta);
        let right = DVec3::new(-yaw.sin(), yaw.cos(), 0.0);
        let turn = DQuat::from_rotation_z(self.yaw - yaw)
            * DQuat::from_axis_angle(right, pitch - self.pitch);
        self.target = pivot + turn * (self.target - pivot);
    }

    /// Turns the scene about the vertical through `pivot` by `angle` in radians, clockwise as
    /// seen on screen.
    pub fn turn_about(&mut self, pivot: Option<DVec3>, angle: f64) {
        // Seen from below, the other way round is clockwise.
        let angle = if self.pitch < 0.0 { angle } else { -angle };
        let delta = DVec2::new(angle / ORBIT_SPEED, 0.0);
        match pivot {
            Some(pivot) => self.orbit_about(pivot, delta),
            None => self.orbit(delta),
        }
    }

    /// Moves the target so that the scene follows the mouse by `delta_px`.
    pub fn pan(&mut self, delta_px: DVec2, viewport_height_px: f64) {
        let view = self.view();
        let right = DVec3::new(view.x_axis.x, view.y_axis.x, view.z_axis.x);
        let up = DVec3::new(view.x_axis.y, view.y_axis.y, view.z_axis.y);
        let mm_per_px = 2.0 * self.distance * (self.fov_y / 2.0).tan() / viewport_height_px;
        self.target += (-right * delta_px.x + up * delta_px.y) * mm_per_px;
    }

    /// Zooms by `factor` (<1 closer) keeping `anchor` (a world point) under the cursor.
    pub fn zoom_to(&mut self, factor: f64, anchor: Option<DVec3>) {
        // A point far behind the target (the ground near the horizon) would turn the step into
        // a leap; the point the cursor shows at the target's depth zooms the same way on screen.
        let anchor = anchor.map(|a| {
            let (eye, back) = (self.eye(), self.back());
            let depth = (eye - a).dot(back);
            if !self.ortho && depth > MAX_ANCHOR_DEPTH * self.distance {
                eye + (a - eye) * (self.distance / depth)
            } else {
                a
            }
        });
        if let Some(a) = anchor {
            self.retarget(a);
        }
        let new_distance = (self.distance * factor).clamp(MIN_DISTANCE, 1e6);
        if let Some(a) = anchor {
            let k = new_distance / self.distance;
            self.target = a + (self.target - a) * k;
        }
        self.distance = new_distance;
    }

    /// Frames the axis-aligned box [lo, hi].
    pub fn frame(&mut self, lo: DVec3, hi: DVec3) {
        self.target = (lo + hi) / 2.0;
        let radius = ((hi - lo).length() / 2.0).max(1.0);
        self.distance = radius / (self.fov_y / 2.0).sin() * 1.1;
    }

    pub fn view(&self) -> DMat4 {
        glam::dcamera::rh::view::look_at_mat4(self.eye(), self.target, DVec3::Z)
    }

    pub fn projection(&self, aspect: f64) -> DMat4 {
        let near = self.distance * 1e-3;
        let far = self.distance * 1e3;
        if self.ortho {
            let h = self.distance * (self.fov_y / 2.0).tan();
            let w = h * aspect;
            glam::dcamera::rh::proj::directx::orthographic(-w, w, -h, h, -far, far)
        } else {
            glam::dcamera::rh::proj::directx::perspective(self.fov_y, aspect, near, far)
        }
    }

    pub fn view_proj(&self, aspect: f64) -> DMat4 {
        self.projection(aspect) * self.view()
    }

    /// Ray through `ndc` (x, y in -1..1, y up).
    pub fn ray(&self, ndc: DVec2, aspect: f64) -> Ray {
        let inv = self.view_proj(aspect).inverse();
        let unproject = |z: f64| {
            let p = inv * DVec4::new(ndc.x, ndc.y, z, 1.0);
            p.truncate() / p.w
        };
        let (a, b) = (unproject(0.0), unproject(1.0));
        Ray {
            origin: a,
            dir: (b - a).normalize(),
        }
    }

    /// World point to NDC (x, y in -1..1).
    pub fn project(&self, p: DVec3, aspect: f64) -> DVec2 {
        let c = self.view_proj(aspect) * p.extend(1.0);
        DVec2::new(c.x / c.w, c.y / c.w)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn center_ray_hits_target_in_both_projections() {
        for ortho in [false, true] {
            let cam = Camera {
                ortho,
                ..Camera::default()
            };
            let r = cam.ray(DVec2::ZERO, 1.5);
            let closest = r.origin + r.dir * (cam.target - r.origin).dot(r.dir);
            assert!((closest - cam.target).length() < 1e-6, "ortho={ortho}");
        }
    }

    #[test]
    fn project_and_ray_agree() {
        let cam = Camera::default();
        let p = DVec3::new(12.0, -3.0, 4.0);
        let ndc = cam.project(p, 1.3);
        let r = cam.ray(ndc, 1.3);
        let closest = r.origin + r.dir * (p - r.origin).dot(r.dir);
        assert!((closest - p).length() < 1e-6);
    }

    /// Close to a part with the cursor over the far ground, a zoom step must stay a step:
    /// neither fly off towards the horizon nor strand the target, the point the view orbits
    /// about, far away from what is on screen.
    #[test]
    fn zooming_at_a_far_point_moves_by_a_step() {
        let mut cam = Camera::default();
        let a = DVec3::new(10.0, 0.0, 10.0);
        for _ in 0..20 {
            cam.zoom_to(0.8, Some(a));
        }
        let near = cam.distance;
        let far = cam.ray(DVec2::new(0.5, 0.3), 1.5);
        let far = far.origin + far.dir * 1e4;
        for (factor, expected) in [(1.25, near * 1.25), (0.8, near)] {
            cam.zoom_to(factor, Some(far));
            assert!(
                (cam.distance / expected - 1.0).abs() < 1e-6,
                "distance {}",
                cam.distance
            );
            let ndc = cam.project(cam.target, 1.5);
            assert!(ndc.abs().max_element() < 1.0, "target off screen at {ndc}");
        }
    }

    #[test]
    fn orthographic_zoom_and_orbit_keep_the_point_under_the_cursor() {
        let mut cam = Camera {
            ortho: true,
            ..Camera::default()
        };
        let p = DVec3::new(20.0, -5.0, 8.0);
        let before = cam.project(p, 1.5);
        cam.orbit_about(p, DVec2::new(40.0, -25.0));
        assert!((cam.project(p, 1.5) - before).length() < 1e-9);
        assert!(
            (cam.distance - 150.0).abs() < 1e-9,
            "orbit changed the scale"
        );
        let far = p - (cam.eye() - cam.target).normalize() * 1e4;
        cam.zoom_to(0.8, Some(far));
        assert!((cam.project(far, 1.5) - before).length() < 1e-9);
        assert!((cam.distance - 120.0).abs() < 1e-9);
    }

    /// Orbiting about a point keeps that point where it is on screen and at its distance.
    #[test]
    fn orbiting_about_a_point_keeps_it_in_place() {
        let mut cam = Camera::default();
        let pivot = DVec3::new(20.0, -5.0, 8.0);
        let (before, dist) = (cam.project(pivot, 1.5), cam.eye().distance(pivot));
        cam.orbit_about(pivot, DVec2::new(40.0, -25.0));
        assert!((cam.project(pivot, 1.5) - before).length() < 1e-9);
        assert!((cam.eye().distance(pivot) - dist).abs() < 1e-9);
        // The target now lies as deep as the pivot, so pan and zoom work at its scale.
        let depth = (cam.eye() - pivot).dot((cam.eye() - cam.target).normalize());
        assert!((cam.distance - depth).abs() < 1e-9);
    }

    /// Turning clockwise takes what is above the pivot on screen to its right, from above and
    /// from below, by the angle asked for.
    #[test]
    fn turning_is_clockwise_on_screen() {
        for view in [StandardView::Top, StandardView::Bottom] {
            let mut cam = Camera::default();
            cam.set_view(view);
            let pivot = DVec3::new(20.0, -5.0, 0.0);
            let up = cam.view().inverse().transform_vector3(DVec3::Y);
            let p = pivot + up * 10.0;
            let middle = cam.project(pivot, 1.0);
            let before = cam.project(p, 1.0) - middle;
            cam.turn_about(Some(pivot), std::f64::consts::FRAC_PI_2);
            assert!((cam.project(pivot, 1.0) - middle).length() < 1e-9);
            let after = cam.project(p, 1.0) - middle;
            assert!(
                before.x.abs() < 1e-3 && after.x.abs() > 0.05,
                "{before} {after}"
            );
            assert!(after.x > 0.0 && after.y.abs() < 1e-3, "{before} {after}");
        }
    }

    #[test]
    fn top_view_looks_down() {
        let mut cam = Camera::default();
        cam.set_view(StandardView::Top);
        assert!(cam.ray(DVec2::ZERO, 1.0).dir.z < -0.999);
    }
}
