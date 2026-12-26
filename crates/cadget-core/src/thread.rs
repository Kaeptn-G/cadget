//! Screw threads: threaded rods, and what a threaded hole takes out of a Body.
//!
//! The profile is the ISO metric one (ISO 68-1): flanks at 60°, a crest of an
//! eighth of the pitch and a root of a quarter. The turns run right-handed,
//! and where the middle of the ridge lies only depends on the center and the
//! normal: a rod and a hole with the same ones fit into each other as they are.

use std::f64::consts::TAU;

use glam::DVec3;

use crate::boolean::{BooleanOp, boolean};
use crate::cache::Cached;
use crate::draw::default_circle_segments;
use crate::mesh::{Face, FaceMesh};
use crate::pick::Ray;
use crate::scene::EntityId;
use crate::tolerance::MERGE_TOLERANCE;

/// Height of the ridge over the pitch: 5/8 of the sharp triangle's height.
const HEIGHT: f64 = 0.541_265_877_365_274;
/// Half of what the ridge takes of the pitch at its foot, where the root ends.
const HALF_FOOT: f64 = 0.375;
/// Slope of the flanks: tan 30°.
const FLANK: f64 = 0.577_350_269_189_626;
/// Turns over which the ridge rises to its full height at each end.
const RUN_OUT: f64 = 0.5;
/// What a hole's thread reaches past an open end, in pitches, so that it has
/// its full height there and a rod can go through.
const BEYOND: f64 = 1.5;
/// The most steps along a helix, so that nobody waits for minutes.
const MAX_STEPS: f64 = 60_000.0;
/// How far from a surface it is felt for what lies on its other side.
const HAIR: f64 = 10.0 * MERGE_TOLERANCE;

/// Metric threads M3 to M20: diameter, coarse pitch and fine pitches in mm.
/// From M8 on they are those ISO 262 selects for screws and nuts; it has no fine
/// ones below, so these are from ISO 261.
pub const METRIC: [(f64, f64, &[f64]); 11] = [
    (3.0, 0.5, &[0.35]),
    (4.0, 0.7, &[0.5]),
    (5.0, 0.8, &[0.5]),
    (6.0, 1.0, &[0.75]),
    (8.0, 1.25, &[1.0]),
    (10.0, 1.5, &[1.25, 1.0]),
    (12.0, 1.75, &[1.5, 1.25]),
    (14.0, 2.0, &[1.5]),
    (16.0, 2.0, &[1.5]),
    (18.0, 2.5, &[2.0, 1.5]),
    (20.0, 2.5, &[2.0, 1.5]),
];

/// The coarse pitch of a metric thread of this diameter.
pub fn coarse_pitch(diameter: f64) -> Option<f64> {
    let size = METRIC.iter().find(|(d, ..)| *d == diameter);
    size.map(|(_, coarse, _)| *coarse)
}

/// The size of a thread, in mm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThreadSize {
    /// The outer diameter of the rod.
    pub diameter: f64,
    /// How far one turn goes.
    pub pitch: f64,
    /// How much wider a hole is than the rod, in diameter.
    pub clearance: f64,
}

impl Default for ThreadSize {
    fn default() -> Self {
        ThreadSize {
            diameter: 10.0,
            pitch: 1.5,
            clearance: 0.3,
        }
    }
}

impl ThreadSize {
    /// The largest pitch for `diameter`: it leaves a core half as thick.
    pub fn max_pitch(diameter: f64) -> f64 {
        diameter / (4.0 * HEIGHT)
    }

    /// The clearance with which a rod would slip through its hole.
    pub fn loose(pitch: f64) -> f64 {
        2.0 * HEIGHT * pitch
    }

    /// The shortest thread of this pitch: one turn between its ends.
    pub fn min_length(&self) -> f64 {
        2.0 * self.pitch
    }

    pub fn check(&self) -> Result<(), String> {
        let within = |v: f64, lo: f64, hi: f64| v.is_finite() && (lo..=hi).contains(&v);
        if !within(self.diameter, 1.0, 1000.0) {
            return Err("the diameter of a thread must be 1 to 1000 mm".into());
        }
        let max = Self::max_pitch(self.diameter);
        if !within(self.pitch, 0.2, max) {
            return Err(format!(
                "a thread of {} mm diameter needs a pitch of 0.2 to {:.2} mm, not {}",
                self.diameter,
                (max * 100.0).floor() / 100.0,
                self.pitch
            ));
        }
        let most = Self::loose(self.pitch);
        if !(self.clearance >= 0.0 && self.clearance < most) {
            return Err(format!(
                "the clearance must be at least 0 and less than {most:.2} mm for a pitch of {} mm",
                self.pitch
            ));
        }
        Ok(())
    }

    /// [`Self::check`], also for how long the thread is to be.
    pub fn check_length(&self, length: f64) -> Result<(), String> {
        self.check()?;
        let min = self.min_length();
        if !length.is_finite() || length.abs() < min * (1.0 - 1e-9) {
            return Err(format!(
                "a thread with a pitch of {} mm must be at least {min:.2} mm long",
                self.pitch
            ));
        }
        let steps = length.abs() / self.pitch * segments(self.diameter / 2.0) as f64;
        if steps > MAX_STEPS {
            return Err(
                "this thread has too many turns: make it shorter or its pitch larger".into(),
            );
        }
        Ok(())
    }

    /// `M10x1.5` for a metric size, `50x3` for another.
    pub fn name(&self) -> String {
        let metric = METRIC.iter().any(|(d, coarse, fine)| {
            *d == self.diameter && (*coarse == self.pitch || fine.contains(&self.pitch))
        });
        let m = if metric { "M" } else { "" };
        format!("{m}{}x{}", self.diameter, self.pitch)
    }

    fn hole_radius(&self) -> f64 {
        (self.diameter + self.clearance) / 2.0
    }
}

/// Steps of one turn: even, so that half a pitch is a whole number of them.
fn segments(radius: f64) -> usize {
    default_circle_segments(radius).max(24).next_multiple_of(2) as usize
}

/// Where a thread stands: its middle on the Face it starts from, and axes
/// with `u` × `v` = `normal`.
#[derive(Clone, Copy, Debug)]
pub struct Seat {
    pub center: DVec3,
    pub u: DVec3,
    pub v: DVec3,
    pub normal: DVec3,
}

impl Seat {
    /// The point at `angle`, `r` off the axis and `z` along it.
    fn at(&self, angle: f64, r: f64, z: f64) -> DVec3 {
        let (s, c) = angle.sin_cos();
        self.center + (self.u * c + self.v * s) * r + self.normal * z
    }

    /// `n` points around the axis, the first turned by `turn` steps.
    fn ring(&self, n: usize, turn: f64, r: f64, z: f64) -> Vec<DVec3> {
        (0..n)
            .map(|k| self.at((k as f64 + turn) / n as f64 * TAU, r, z))
            .collect()
    }

    /// A plain cylinder from `z0` to `z1`.
    fn cylinder(&self, r: f64, [z0, z1]: [f64; 2], next_id: impl FnMut() -> EntityId) -> FaceMesh {
        FaceMesh::prism(
            &self.ring(segments(r), 0.0, r, z0),
            self.normal,
            z1 - z0,
            next_id,
        )
    }

    /// What the material of `body` looks like around the axis at `z`, seen
    /// along the axis in the direction `sign`.
    fn feel(&self, body: &Cached, r: f64, z: f64, sign: f64) -> Around {
        let dir = self.normal * sign;
        let mut around = Around {
            inside: 0,
            outside: 0,
            gap: f64::INFINITY,
        };
        // Off the axis, where Edges like to meet.
        let mut points = self.ring(8, 0.37, r, z + sign * HAIR);
        points.push(self.at(1.0, r * 0.01, z + sign * HAIR));
        let vertices = body.vertices();
        for origin in points {
            let hit = body.pick(&Ray { origin, dir });
            let leaves = hit.is_some_and(|(_, t)| {
                let [a, b, c] = t.v.map(|i| vertices[i as usize]);
                (b - a).cross(c - a).dot(dir) > 0.0
            });
            if leaves {
                around.inside += 1;
            } else {
                around.outside += 1;
                around.gap = around.gap.min(hit.map_or(f64::INFINITY, |(t, _)| t));
            }
        }
        around
    }
}

/// See [`Seat::feel`].
struct Around {
    /// How many of the points lie in material, and how many do not.
    inside: usize,
    outside: usize,
    /// From those that do not: how far it is to the next material.
    gap: f64,
}

impl Around {
    /// How far a hole may reach on where it is open, `wanted` at best: not
    /// into what lies behind the gap.
    fn room(&self, wanted: f64) -> f64 {
        wanted.min(self.gap / 2.0)
    }
}

/// A threaded rod along the normal, against it for a negative `length`.
pub fn rod(
    seat: &Seat,
    size: &ThreadSize,
    length: f64,
    next_id: impl FnMut() -> EntityId,
) -> Result<FaceMesh, String> {
    size.check_length(length)?;
    let ends = [length.min(0.0), length.max(0.0)];
    Ok(threaded(
        seat,
        size.diameter / 2.0,
        size.pitch,
        ends,
        next_id,
    ))
}

/// `body` with a threaded hole, `depth` deep from the seat against its normal.
/// Where that is through the Body, the thread is open at the far side too.
pub fn drill(
    body: &Cached,
    mesh: &FaceMesh,
    seat: &Seat,
    size: &ThreadSize,
    depth: f64,
    mut next_id: impl FnMut() -> EntityId,
) -> Result<FaceMesh, String> {
    size.check_length(depth)?;
    let r = size.hole_radius();
    let ends = hole_ends(body, seat, size, depth)?;
    let thread = threaded(seat, r, size.pitch, ends, &mut next_id);
    let sink = countersink(seat, r, size.pitch, ends[1], &mut next_id);
    let tool = boolean(&thread, &sink, BooleanOp::Union, &mut next_id)?;
    cut(mesh, &tool, next_id)
}

/// The rod or hole as a plain cylinder: quick to make while the length is
/// being dragged. `hole` is the Body to cut.
pub(crate) fn plain(
    hole: Option<(&Cached, &FaceMesh)>,
    seat: &Seat,
    size: &ThreadSize,
    length: f64,
    mut next_id: impl FnMut() -> EntityId,
) -> Result<FaceMesh, String> {
    size.check()?;
    if !length.is_finite() || length.abs() < MERGE_TOLERANCE {
        return Err("the length must not be zero".into());
    }
    match hole {
        None => {
            let ends = [length.min(0.0), length.max(0.0)];
            Ok(seat.cylinder(size.diameter / 2.0, ends, next_id))
        }
        Some((body, mesh)) => {
            let ends = hole_ends(body, seat, size, length)?;
            let tool = seat.cylinder(size.hole_radius(), ends, &mut next_id);
            cut(mesh, &tool, next_id)
        }
    }
}

fn cut(
    mesh: &FaceMesh,
    tool: &FaceMesh,
    next_id: impl FnMut() -> EntityId,
) -> Result<FaceMesh, String> {
    boolean(mesh, tool, BooleanOp::Subtract, next_id)
}

/// From where to where along the normal a hole's thread is cut.
fn hole_ends(
    body: &Cached,
    seat: &Seat,
    size: &ThreadSize,
    depth: f64,
) -> Result<[f64; 2], String> {
    let (r, depth) = (size.hole_radius(), depth.abs());
    // The point in the middle must be open above and have material below.
    let middle = |z: f64, sign: f64| seat.feel(body, r * 0.01, z, sign);
    if middle(0.0, 1.0).outside == 0 || middle(0.0, -1.0).inside == 0 {
        return Err("a threaded hole must start on a face of the body".into());
    }
    let wanted = BEYOND * size.pitch;
    let above = seat.feel(body, r, 0.0, 1.0).room(wanted);
    let end = seat.feel(body, r, -depth, -1.0);
    let below = match end.inside {
        0 => end.room(wanted),
        _ => 0.0,
    };
    Ok([-depth - below, above])
}

/// A cone that opens a hole of radius `r` at the seat, a little wider than
/// the thread: a screw finds its way in, and the first layers do not fray.
fn countersink(
    seat: &Seat,
    r: f64,
    pitch: f64,
    above: f64,
    mut next_id: impl FnMut() -> EntityId,
) -> FaceMesh {
    let n = segments(r);
    let top = above.min(0.05 * pitch);
    let wide = r + 0.1 * pitch;
    // It ends inside the core of the thread.
    let narrow = (r - HEIGHT * pitch) * 0.9;
    // Half a step off the thread, so that no Edges run into each other.
    let mut vertices = seat.ring(n, 0.5, narrow, narrow - wide);
    vertices.extend(seat.ring(n, 0.5, wide + top, top));
    let n = n as u32;
    let mut faces = vec![
        Face::new(next_id(), (0..n).rev().collect::<Vec<u32>>()),
        Face::new(next_id(), (n..2 * n).collect::<Vec<u32>>()),
    ];
    for i in 0..n {
        let j = (i + 1) % n;
        faces.push(Face::new(next_id(), vec![i, j, j + n, i + n]));
    }
    FaceMesh { vertices, faces }
}

/// A core with a ridge wound around it, from `z0` to `z1` along the normal.
/// At both ends the ridge rises from nothing over [`RUN_OUT`] turns, always
/// inside the full thread, and the core ends in a flat Face.
///
/// All vertices lie on `n` lines along the core. The ridge runs over them step
/// by step, a turn being `n` steps; between two turns, and between the ridge
/// and the ends, lies the bare core.
fn threaded(
    seat: &Seat,
    radius: f64,
    pitch: f64,
    [z0, z1]: [f64; 2],
    mut next_id: impl FnMut() -> EntityId,
) -> FaceMesh {
    let n = segments(radius);
    let core = radius - HEIGHT * pitch;
    // The middle of the ridge is `pitch * j / n` high at step `j`. It stays half
    // a pitch away from the ends.
    let per_step = pitch / n as f64;
    let first = ((z0 + pitch / 2.0) / per_step - 1e-6).ceil() as i64;
    let last = ((z1 - pitch / 2.0) / per_step + 1e-6).floor() as i64;
    let steps = (last - first) as usize;
    debug_assert!(steps >= n, "at least one turn");
    let column = |i: usize| (first + i as i64).rem_euclid(n as i64) as usize;
    let angle = |i: usize| column(i) as f64 / n as f64 * TAU;

    let mut vertices = seat.ring(n, 0.0, core, z0);
    vertices.extend(seat.ring(n, 0.0, core, z1));
    let bottom = |i: usize| column(i) as u32;
    let top = |i: usize| (n + column(i)) as u32;
    // The ridge at each step: foot, crest, crest and foot, from below.
    let ridge: Vec<[u32; 4]> = (0..=steps)
        .map(|i| {
            let start = vertices.len() as u32;
            let z = (first + i as i64) as f64 * per_step;
            let from_end = i.min(steps - i) as f64 / (RUN_OUT * n as f64);
            if from_end == 0.0 {
                vertices.push(seat.at(angle(i), core, z));
                return [start; 4];
            }
            let height = HEIGHT * pitch * from_end.min(1.0);
            let foot = HALF_FOOT * pitch;
            let crest = foot - height * FLANK;
            for (r, dz) in [
                (core, -foot),
                (core + height, -crest),
                (core + height, crest),
                (core, foot),
            ] {
                vertices.push(seat.at(angle(i), r, z + dz));
            }
            [start, start + 1, start + 2, start + 3]
        })
        .collect();

    let mut faces = Vec::with_capacity(steps * 6 + 3 * n);
    let mut face = |mut ring: Vec<u32>| {
        ring.dedup();
        if ring.len() > 1 && ring.first() == ring.last() {
            ring.pop();
        }
        if ring.len() > 2 {
            faces.push(Face::new(next_id(), ring));
        }
    };
    face((0..n as u32).rev().collect());
    face((n as u32..2 * n as u32).collect());
    for pair in ridge.windows(2) {
        let ([a, b, c, d], [a1, b1, c1, d1]) = (pair[0], pair[1]);
        // The flanks are twisted, so they need triangles.
        face(vec![a, a1, b1]);
        face(vec![a, b1, b]);
        face(vec![b, b1, c1, c]);
        face(vec![c, c1, d1]);
        face(vec![c, d1, d]);
    }
    // The bare core below the ridge of each step, the last turn being the top.
    let (start, end) = (ridge[0][0], ridge[steps][0]);
    for i in 0..steps + n {
        let (low, low1) = match i.checked_sub(n) {
            Some(k) => (ridge[k][3], ridge[k + 1][3]),
            None => (bottom(i), bottom(i + 1)),
        };
        let (high, high1) = match i < steps {
            true => (ridge[i][0], ridge[i + 1][0]),
            false => (top(i), top(i + 1)),
        };
        // The ridge begins and ends in a point on one side of such a Face.
        let mut ring = vec![low, low1];
        ring.extend((i + 1 == n).then_some(start));
        ring.extend([high1, high]);
        ring.extend((i == steps).then_some(end));
        face(ring);
    }
    FaceMesh { vertices, faces }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::drawing_axes;

    fn seat(normal: DVec3) -> Seat {
        let normal = normal.normalize();
        let (u, v) = drawing_axes(normal, None).unwrap();
        Seat {
            center: DVec3::new(3.0, -2.0, 7.0),
            u,
            v,
            normal,
        }
    }

    fn ids() -> impl FnMut() -> EntityId {
        let mut n = 0;
        move || {
            n += 1;
            EntityId(n)
        }
    }

    /// The volume with a round core and ridge.
    fn exact_volume(size: &ThreadSize, length: f64) -> f64 {
        let (p, h) = (size.pitch, HEIGHT * size.pitch);
        let core = size.diameter / 2.0 - h;
        // What the ridge with height `a` holds per radian.
        let ridge = |a: f64| {
            let flank = 2.0 * FLANK * (core * a * a / 2.0 + a * a * a / 6.0);
            let crest = 2.0 * (HALF_FOOT * p - a * FLANK) * ((core + a).powi(2) - core * core);
            flank + crest / 2.0
        };
        let turns = length / p - 1.0;
        let rising = 1000;
        let ends: f64 = (0..rising)
            .map(|i| ridge(h * (i as f64 + 0.5) / rising as f64) / rising as f64)
            .sum();
        std::f64::consts::PI * core * core * length
            + TAU * ((turns - 2.0 * RUN_OUT) * ridge(h) + 2.0 * RUN_OUT * ends)
    }

    #[test]
    fn rods_of_all_sizes_are_closed_and_hold_what_they_should() {
        let mut sizes: Vec<(f64, f64)> = METRIC
            .iter()
            .flat_map(|(d, coarse, fine)| fine.iter().chain([coarse]).map(|p| (*d, *p)))
            .collect();
        sizes.extend([
            (60.0, 4.0),
            (10.0, ThreadSize::max_pitch(10.0)),
            (1.0, 0.25),
        ]);
        for (diameter, pitch) in sizes {
            let size = ThreadSize {
                diameter,
                pitch,
                clearance: 0.0,
            };
            for length in [2.0 * pitch, 2.3 * pitch, 10.0 * pitch, -7.77 * pitch] {
                let m = rod(&seat(DVec3::Z), &size, length, ids()).unwrap();
                m.check_manifold().unwrap();
                let exact = exact_volume(&size, length.abs());
                let off = m.volume() / exact - 1.0;
                // 24 flat sides, the fewest, lack 1.1% of a circle.
                assert!(off.abs() < 0.015, "{diameter}x{pitch}x{length}: {off}");
                let (lo, hi) = m.bounds();
                let ends = [length.min(0.0) + 7.0, length.max(0.0) + 7.0];
                assert!((lo.z - ends[0]).abs() < 1e-9 && (hi.z - ends[1]).abs() < 1e-9);
                let r = diameter / 2.0;
                assert!(
                    hi.x - 3.0 <= r + 1e-9 && (length.abs() < 3.0 * pitch || hi.x - 3.0 > r * 0.99)
                );
            }
        }
    }

    #[test]
    fn every_face_is_flat() {
        let m = rod(
            &seat(DVec3::new(1.0, 2.0, 3.0)),
            &ThreadSize::default(),
            20.0,
            ids(),
        )
        .unwrap();
        for f in &m.faces {
            let normal = m.face_normal(f);
            let points = m.face_points(f);
            for p in &points {
                assert!((*p - points[0]).dot(normal).abs() < 1e-9);
            }
        }
    }

    /// Seen from the side, the crest in front rises to the right.
    #[test]
    fn the_turns_are_right_handed_whichever_way_they_point() {
        for normal in [DVec3::Z, DVec3::NEG_Z, DVec3::X] {
            let s = seat(normal);
            let m = rod(&s, &ThreadSize::default(), 30.0, ids()).unwrap();
            // Crest corners about the middle, half a turn of them.
            let mut crest: Vec<(f64, f64)> = (m.vertices.iter())
                .map(|p| *p - s.center)
                .filter(|p| p.reject_from_normalized(s.normal).length() > 4.999)
                .map(|p| (p.dot(s.v).atan2(p.dot(s.u)), p.dot(s.normal)))
                .filter(|(a, z)| {
                    // One turn: the middle of the ridge is at a / TAU pitches.
                    (z - (10.0 + a / TAU) * 1.5).abs() < 0.2 && a.abs() < 3.0
                })
                .collect();
            crest.sort_by(|a, b| a.0.total_cmp(&b.0));
            assert!(crest.len() > 40, "{normal}: {}", crest.len());
            assert!(crest.last().unwrap().1 > crest[0].1 + 1.0);
        }
    }

    #[test]
    fn bad_sizes_say_what_is_wrong() {
        let size = |diameter, pitch, clearance| ThreadSize {
            diameter,
            pitch,
            clearance,
        };
        let why = |s: ThreadSize, l| rod(&seat(DVec3::Z), &s, l, ids()).unwrap_err();
        assert!(why(size(10.0, 6.0, 0.3), 30.0).contains("0.2 to 4.61 mm, not 6"));
        assert!(why(size(10.0, 0.0, 0.3), 30.0).contains("pitch"));
        assert!(why(size(f64::NAN, 1.0, 0.3), 30.0).contains("diameter"));
        assert!(why(size(10.0, 1.5, 2.0), 30.0).contains("clearance"));
        assert!(why(size(10.0, 1.5, -0.1), 30.0).contains("clearance"));
        assert!(why(size(10.0, 1.5, 0.3), 1.0).contains("at least 3.00 mm long"));
        assert!(why(size(10.0, 1.5, 0.3), 0.0).contains("at least"));
        assert!(why(size(300.0, 0.2, 0.1), 900.0).contains("too many turns"));
    }

    #[test]
    fn names_and_pitches() {
        assert_eq!(coarse_pitch(8.0), Some(1.25));
        assert_eq!(coarse_pitch(7.5), None);
        let size = |diameter, pitch| ThreadSize {
            diameter,
            pitch,
            ..Default::default()
        };
        assert_eq!(size(10.0, 1.25).name(), "M10x1.25");
        assert_eq!(size(10.0, 2.0).name(), "10x2");
    }
}
