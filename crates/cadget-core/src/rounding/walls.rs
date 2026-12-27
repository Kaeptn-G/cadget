//! Runs of picked Edges that end at a flat wall, such as the rim of a cylinder
//! partly sunk into a block.
//!
//! [`Corner::run_out`](super::Corner::run_out) lets the last strip run on into
//! the wall. That is not all if the last Edge is short: some lines of its
//! strips, or all of them, would only meet those of the Edge before behind the
//! wall. These lines end there, and those of the Edge before run on into the
//! wall in their place, or those of the one before that. Between two lines
//! that reach the wall on different Edges, the wall cuts through the seams of
//! the Edges between.
//!
//! A slanted wall can also show more of a round side below its rim than at
//! it. The rim then goes on behind the wall, and the strips along that part
//! come out of it further down: these Edges are hidden.

use std::collections::{HashMap, HashSet};

use glam::DVec3;

use super::{Bad, Built, SAME, Side, TOO_LARGE, Work, nearest};
use crate::cache::SHARP_DEGREES;
use crate::edges;

/// An Edge of the run, seen on the way to the wall.
struct Piece {
    /// Its strip, and whether the wall is towards its `v`; `None` if hidden.
    strip: Option<(usize, bool)>,
    /// A point on it.
    base: DVec3,
    /// Towards the wall.
    dir: DVec3,
    /// From the Face left of it to the one right of it.
    lines: Vec<DVec3>,
    faces: [usize; 2],
}

/// Where a piece meets the next one away from the wall.
struct Seam {
    /// The vertex between them, if they are not hidden.
    at: Option<u32>,
    /// Where they meet line by line.
    points: Vec<u32>,
    /// If their Faces differ on a side: where the Edge between these comes to
    /// the wall.
    foot: [Option<u32>; 2],
}

/// Where a line of a seam is.
#[derive(Clone, Copy, PartialEq)]
enum Place {
    Before,
    On,
    Behind,
}

/// How a run ends at its wall. Pieces and seams count from the wall on, the
/// hidden ones first; the seam `p` is between the pieces `p` and `p + 1`.
pub(super) struct Ending {
    /// The last vertex of the run.
    v: u32,
    wall: usize,
    /// Where the Edges between the wall and the Faces left and right go.
    beside: [u32; 2],
    pieces: Vec<Piece>,
    seams: Vec<Seam>,
    hidden: usize,
    /// Per line: the piece on which it reaches the wall, and where.
    owner: Vec<usize>,
    reach: Vec<u32>,
    /// What the last strip had before.
    was: Vec<u32>,
    /// Where the wall cuts seams: by seam and the line before.
    cuts: HashMap<(usize, usize), u32>,
}

/// The wall at the end of a run.
struct Wall {
    face: usize,
    at: DVec3,
    /// Into it.
    normal: DVec3,
}

impl Wall {
    /// How far `p` is before it.
    fn before(&self, p: DVec3) -> f64 {
        self.normal.dot(self.at - p)
    }

    /// Where the line from `p` along `dir` comes to it.
    fn meet(&self, p: DVec3, dir: DVec3) -> Option<DVec3> {
        let slope = self.normal.dot(dir);
        (slope > 1e-6).then(|| p + dir * (self.before(p) / slope))
    }

    /// Where `p` is, a point on lines along `dirs`.
    fn place(&self, p: DVec3, dirs: [DVec3; 2]) -> Place {
        let d = self.before(p);
        if dirs.iter().any(|e| d.abs() <= SAME * self.normal.dot(*e)) {
            Place::On
        } else if d > 0.0 {
            Place::Before
        } else {
            Place::Behind
        }
    }
}

/// The Faces around each vertex.
type Around = HashMap<u32, Vec<usize>>;

impl Work<'_> {
    /// Corrects the ends of runs at walls that came out behind a seam.
    pub(super) fn end_at_walls(&self, out: &mut Built) -> Result<(), (Bad, Vec<u64>)> {
        let mut around = None;
        let mut endings = Vec::new();
        let mut corners: Vec<u32> = self.fans.keys().copied().collect();
        corners.sort_unstable();
        for v in corners {
            let ending = self.ending(v, &mut around, out);
            endings.extend(ending.map_err(|e| (e, self.picked_at(v)))?);
        }
        for e in &mut endings {
            e.cut_seams(self, out);
            e.end_strips(out);
        }
        for e in &endings {
            let bad = |b: Bad| (b, self.picked_at(e.v));
            e.drop_lines(out).map_err(bad)?;
            e.end_faces(self, out).map_err(bad)?;
        }
        // A line that ended at one wall must not have been lost to another.
        for e in &endings {
            for (l, &p) in e.owner.iter().enumerate() {
                if e.line(p, l).is_some_and(|key| out.dead.contains(&key)) {
                    return Err((TOO_LARGE, self.picked_at(e.v)));
                }
            }
        }
        Ok(())
    }

    /// How the run that ends at `v` does so; `None` if it needs no change.
    fn ending(
        &self,
        v: u32,
        around: &mut Option<Around>,
        out: &mut Built,
    ) -> Result<Option<Ending>, Bad> {
        let fan = &self.fans[&v];
        let picked: Vec<usize> = (0..fan.out.len())
            .filter(|&k| self.strip_of.contains_key(&edges::key(v, fan.out[k])))
            .collect();
        let [s] = picked[..] else {
            return Ok(None);
        };
        if fan.out.len() != 3 {
            return Ok(None);
        }
        let last = self.piece(v, s);
        let Some(was) = self.line_ends(&last, true, out) else {
            return Ok(None);
        };
        let wall = self.wall(fan.face(s + 2), v, last.dir);
        let beside = [fan.out[(s + 1) % 3], fan.out[(s + 2) % 3]];
        let around = around.get_or_insert_with(|| self.faces_around());
        let (mut pieces, mut seams) = self.hidden(&last, v, beside, &wall, around, out);
        let hidden = pieces.len();
        pieces.push(last);

        let count = was.len();
        let mut owner = vec![usize::MAX; count];
        let mut reach = vec![0; count];
        let mut p = 0;
        while owner.contains(&usize::MAX) {
            if p == seams.len() {
                match self.seam(&pieces[p], wall.face, around, out) {
                    Ok(Some((seam, piece))) => {
                        seams.push(seam);
                        pieces.push(piece);
                    }
                    // The other end of the run: nothing more to run into.
                    Ok(None) => {}
                    Err(_) if p == hidden && hidden == 0 => return Ok(None),
                    Err(e) => return Err(e),
                }
            }
            for l in 0..count {
                if owner[l] != usize::MAX {
                    continue;
                }
                let place = seams.get(p).map_or(Place::Before, |seam| {
                    let at = out.vertices[seam.points[l] as usize];
                    wall.place(at, [pieces[p].dir, pieces[p + 1].dir])
                });
                match place {
                    Place::Before => {
                        owner[l] = p;
                        reach[l] = if p == hidden {
                            was[l]
                        } else {
                            let piece = &pieces[p];
                            let end = wall.meet(piece.base + piece.lines[l], piece.dir);
                            out.add(end.ok_or(TOO_LARGE)?)
                        };
                    }
                    Place::On => {
                        owner[l] = p + 1;
                        reach[l] = seams[p].points[l];
                    }
                    Place::Behind => {}
                }
            }
            p += 1;
        }
        if owner.iter().all(|&o| o == hidden) && reach == was {
            return Ok(None);
        }
        Ok(Some(Ending {
            v,
            wall: wall.face,
            beside,
            pieces,
            seams,
            hidden,
            owner,
            reach,
            was,
            cuts: HashMap::new(),
        }))
    }

    /// The Face `face` where the run that goes along `dir` ends at `v`.
    fn wall(&self, face: usize, v: u32, dir: DVec3) -> Wall {
        let normal = self.normals[face];
        Wall {
            face,
            at: self.at(v),
            normal: normal * normal.dot(dir).signum(),
        }
    }

    fn faces_around(&self) -> Around {
        let mut around = Around::new();
        for (fi, f) in self.mesh.faces.iter().enumerate() {
            for v in f.loops().flatten() {
                around.entry(*v).or_default().push(fi);
            }
        }
        around
    }

    /// The picked Edge in slot `s` at `v`, on the way to `v`.
    fn piece(&self, v: u32, s: usize) -> Piece {
        let fan = &self.fans[&v];
        let i = self.strip_of[&edges::key(v, fan.out[s])];
        let strip = &self.strips[i];
        let forward = strip.v == v;
        let mut lines = strip.lines.clone();
        if !forward {
            lines.reverse();
        }
        Piece {
            strip: Some((i, forward)),
            base: self.at(v),
            dir: if forward { strip.along } else { -strip.along },
            lines,
            faces: [fan.face(s + 1), fan.face(s)],
        }
    }

    /// Where the lines of `piece` end, towards the wall or away from it;
    /// `None` if there are more points than lines.
    fn line_ends(&self, piece: &Piece, to_wall: bool, out: &Built) -> Option<Vec<u32>> {
        let (i, forward) = piece.strip?;
        let runs = out.ends.get(&(i, forward == to_wall))?;
        if runs.iter().any(|r| r.len() != 2) {
            return None;
        }
        let mut ends: Vec<u32> = std::iter::once(runs[0][0])
            .chain(runs.iter().map(|r| r[1]))
            .collect();
        if !forward {
            ends.reverse();
        }
        Some(ends)
    }

    /// The seam at the far end of `piece` and the piece after it; `None` where
    /// the run ends.
    fn seam(
        &self,
        piece: &Piece,
        wall: usize,
        around: &Around,
        out: &Built,
    ) -> Result<Option<(Seam, Piece)>, Bad> {
        let (i, forward) = piece.strip.ok_or(TOO_LARGE)?;
        let strip = &self.strips[i];
        let (v, to) = match forward {
            true => (strip.u, strip.v),
            false => (strip.v, strip.u),
        };
        let fan = &self.fans[&v];
        let others: Vec<usize> = (0..fan.out.len())
            .filter(|&k| fan.out[k] != to)
            .filter(|&k| self.strip_of.contains_key(&edges::key(v, fan.out[k])))
            .collect();
        let s = match others[..] {
            [] => return Ok(None),
            [s] => s,
            _ => return Err(TOO_LARGE),
        };
        let next = self.piece(v, s);
        let points = self.line_ends(piece, false, out).ok_or(TOO_LARGE)?;
        if self.line_ends(&next, true, out).as_ref() != Some(&points) {
            return Err(TOO_LARGE);
        }
        let foot = [0, 1].map(|side| {
            let two = [piece.faces[side], next.faces[side]];
            let between = |k: &usize| {
                let here = [fan.face(*k), fan.face(k + 1)];
                two[0] != two[1] && (here == two || here == [two[1], two[0]])
            };
            let k = (0..fan.out.len()).find(between)?;
            around[&fan.out[k]].contains(&wall).then_some(fan.out[k])
        });
        let at = Some(v);
        Ok(Some((Seam { at, points, foot }, next)))
    }

    /// The hidden pieces behind `last` whose strips come out of the wall, and
    /// their seams. The outermost comes first.
    fn hidden(
        &self,
        last: &Piece,
        v: u32,
        beside: [u32; 2],
        wall: &Wall,
        around: &Around,
        out: &mut Built,
    ) -> (Vec<Piece>, Vec<Seam>) {
        let mut found: Vec<(Piece, Seam)> = Vec::new();
        let soft = |a: usize, b: usize| {
            let bend = self.normals[a].angle_between(self.normals[b]);
            bend > 1e-6 && bend <= SHARP_DEGREES.to_radians()
        };
        // The Face that goes on from `face` at `foot`, a corner at the wall.
        let after = |face: usize, foot: u32| {
            let here = &around[&foot];
            let next = (here.iter().copied()).find(|&f| f != face && f != wall.face)?;
            let busy = self.strips.iter().any(|s| s.u == foot || s.v == foot);
            (here.len() == 3 && !busy && soft(face, next)).then_some(next)
        };
        let side = match [0, 1].map(|i| after(last.faces[i], beside[i]).is_some()) {
            [true, false] => 0,
            [false, true] => 1,
            _ => return (Vec::new(), Vec::new()),
        };
        let mut foot = beside[side];
        while let Some((piece, seam, next)) = {
            let piece = found.last().map_or(last, |f| &f.0);
            after(piece.faces[side], foot)
                .and_then(|face| self.hide(piece, side, face, foot, wall, out))
                .and_then(|(p, s)| {
                    let next = self.along_wall(p.faces[side], wall.face, foot)?;
                    Some((p, s, next))
                })
        } {
            found.push((piece, seam));
            foot = next;
        }
        // The outermost must come to the wall. If it turns away from it, only
        // those stay whose Faces the strips cut, and the last goes straight on.
        // So it is where later Edges run around the end: the fewer pieces
        // there, the better.
        let turns_away =
            |f: &[(Piece, Seam)]| f.last().is_some_and(|f| wall.normal.dot(f.0.dir) <= 1e-6);
        if turns_away(&found) || self.odd.contains(&v) {
            let line = side * (last.lines.len() - 1);
            let is_cut = |(_, seam): &(Piece, Seam)| {
                wall.before(out.vertices[seam.points[line] as usize]) > SAME
            };
            let cut = found.iter().take_while(|f| is_cut(f)).count();
            found.truncate(cut);
            if turns_away(&found) {
                found.clear();
            }
        }
        found.into_iter().rev().unzip()
    }

    /// The hidden piece along `face`, which goes on from that of `piece` at
    /// `foot`; `None` if all of its strips stay behind the wall.
    fn hide(
        &self,
        piece: &Piece,
        side: usize,
        face: usize,
        foot: u32,
        wall: &Wall,
        out: &mut Built,
    ) -> Option<(Piece, Seam)> {
        let far = self.beyond([piece.faces[side], face], foot)?;
        let common = piece.faces[1 - side];
        let edge = (self.at(foot) - self.at(far)).try_normalize()?;
        let up = self.normals[common];
        let slope = up.dot(edge);
        if slope.abs() < 1e-6 {
            return None;
        }
        let way = up.dot(piece.base - self.at(foot)) / slope;
        let base = self.at(foot) + edge * way;
        if way <= 0.0 {
            return None;
        }
        let mut faces = piece.faces;
        faces[side] = face;
        let n = faces.map(|f| self.normals[f]);
        let along = n[0].cross(n[1]).try_normalize()?;
        let along = along * along.dot(piece.dir).signum();
        let like = Side::new(0, [0; 2], along, n);
        let outer = piece.strip.map(|(i, _)| self.strips[i].outer);
        if outer.is_some_and(|o| o != like.outer) {
            return None;
        }
        let strip = like.strip(self.shape, self.size, piece.lines.len() - 1);
        let points: Vec<DVec3> = (piece.lines.iter().zip(&strip.lines))
            .map(|(a, b)| {
                let [p, q] = nearest([*a, piece.dir], [*b, along])?;
                (p.distance(q) < SAME).then(|| base + (p + q) / 2.0)
            })
            .collect::<Option<_>>()?;
        let place = |p: &DVec3| wall.place(*p, [along, piece.dir]);
        if points.iter().all(|p| place(p) == Place::Behind) {
            return None;
        }
        let line = side * (points.len() - 1);
        let points = (points.iter().enumerate())
            .map(|(l, p)| match place(p) {
                Place::On if l == line => foot,
                _ => out.add(*p),
            })
            .collect();
        let mut feet = [None; 2];
        feet[side] = Some(foot);
        Some((
            Piece {
                strip: None,
                base,
                dir: along,
                lines: strip.lines,
                faces,
            },
            Seam {
                at: None,
                points,
                foot: feet,
            },
        ))
    }

    /// The other end of the Edge between two Faces that starts at `v`.
    fn beyond(&self, faces: [usize; 2], v: u32) -> Option<u32> {
        let [a, b] = faces.map(|f| self.neighbours(f, v));
        let (a, b) = (a?, b?);
        a.into_iter().find(|w| b.contains(w))
    }

    /// The corner after `foot` on the Edge between `face` and the wall.
    fn along_wall(&self, face: usize, wall: usize, foot: u32) -> Option<u32> {
        self.beyond([face, wall], foot)
    }

    /// The corners before and after `v` in a Face.
    fn neighbours(&self, face: usize, v: u32) -> Option<[u32; 2]> {
        self.mesh.faces[face].loops().find_map(|l| {
            let i = l.iter().position(|w| *w == v)?;
            Some([l[(i + l.len() - 1) % l.len()], l[(i + 1) % l.len()]])
        })
    }
}

impl Ending {
    /// The strip and its line for line `l` of piece `p`.
    fn line(&self, p: usize, l: usize) -> Option<(usize, usize)> {
        let (i, forward) = self.pieces[p].strip?;
        Some((i, if forward { l } else { self.owner.len() - 1 - l }))
    }

    /// Finds where the wall cuts through seams.
    fn cut_seams(&mut self, work: &Work, out: &mut Built) {
        let wall = work.wall(self.wall, self.v, self.pieces[self.hidden].dir);
        for l in 0..self.owner.len() - 1 {
            let (a, b) = (self.owner[l], self.owner[l + 1]);
            for p in a.min(b)..a.max(b) {
                // Before the wall, and behind it.
                let (near, far) = if a < b { (l, l + 1) } else { (l + 1, l) };
                let [m, n] = [near, far].map(|l| self.seams[p].points[l]);
                let end = self.reach[far];
                let [pm, pn, pe] = [m, n, end].map(|v| out.vertices[v as usize]);
                let (dm, dn) = (wall.before(pm), wall.before(pn));
                let q = pm + (pn - pm) * (dm / (dm - dn)).clamp(0.0, 1.0);
                let cut = if n == end || (self.owner[far] == p + 1 && q.distance(pe) < SAME) {
                    end
                } else if q.distance(pm) < SAME {
                    m
                } else {
                    out.add(q)
                };
                self.cuts.insert((p, l), cut);
            }
        }
    }

    /// Where the strip between the lines `l` and `l + 1` of piece `p` ends
    /// towards the wall.
    fn near(&self, p: usize, l: usize) -> Vec<u32> {
        let end = |l: usize| match self.owner[l] {
            o if o == p => Some(self.reach[l]),
            o if o < p => Some(self.seams[p - 1].points[l]),
            _ => None,
        };
        let (a, b) = (end(l), end(l + 1));
        let cut = |p: Option<usize>| p.and_then(|p| self.cuts.get(&(p, l)).copied());
        let (before, after) = (cut(p.checked_sub(1)), cut(Some(p)));
        let list = match (a, b) {
            (Some(_), None) => vec![a, before, after],
            (None, Some(_)) => vec![after, before, b],
            // The wall cuts both seams of it, or neither.
            (None, None) => vec![],
            _ => vec![a, before, b],
        };
        list.into_iter().flatten().collect()
    }

    fn end_strips(&self, out: &mut Built) {
        let flats = self.owner.len() - 1;
        let most = self.owner.iter().copied().fold(self.hidden, usize::max);
        for p in 0..=most {
            let mut runs: Vec<Vec<u32>> = (0..flats).map(|l| self.near(p, l)).collect();
            match self.pieces[p].strip {
                Some((i, forward)) => {
                    if !forward {
                        runs.reverse();
                        runs.iter_mut().for_each(|r| r.reverse());
                    }
                    out.ends.insert((i, forward), runs);
                }
                None => {
                    for (l, near) in runs.into_iter().enumerate() {
                        let far = [l, l + 1].into_iter().filter(|&l| self.owner[l] <= p);
                        let far = far.map(|l| self.seams[p].points[l]);
                        out.patches
                            .push(far.chain(near.into_iter().rev()).collect());
                    }
                }
            }
        }
    }

    /// Takes lines that do not come to the wall from the far ends of strips.
    fn drop_lines(&self, out: &mut Built) -> Result<(), Bad> {
        for (l, &owner) in self.owner.iter().enumerate() {
            for p in self.hidden..owner {
                let key = self.line(p, l).expect("not hidden");
                if !out.dead.insert(key) {
                    return Err(TOO_LARGE);
                }
                let (i, forward) = self.pieces[p].strip.expect("not hidden");
                let point = self.seams[p].points[l];
                let far = out.ends.get_mut(&(i, !forward)).expect("both ends");
                far.iter_mut().for_each(|r| r.retain(|v| *v != point));
            }
        }
        Ok(())
    }

    /// The wall from the Face left of the run to the one right of it.
    fn profile(&self) -> Vec<u32> {
        let mut list = vec![self.reach[0]];
        for l in 0..self.owner.len() - 1 {
            let (a, b) = (self.owner[l], self.owner[l + 1]);
            let cut = |p: usize| self.cuts[&(p, l)];
            if a < b {
                list.extend((a..b).map(cut));
            } else {
                list.extend((b..a).rev().map(cut));
            }
            list.push(self.reach[l + 1]);
        }
        list.dedup();
        list
    }

    fn end_faces(&self, work: &Work, out: &mut Built) -> Result<(), Bad> {
        let profile = self.profile();
        if work.odd.contains(&self.v) {
            let along = |list: &[u32]| -> Vec<u64> {
                list.windows(2).map(|w| edges::key(w[0], w[1])).collect()
            };
            let was = along(&self.was);
            out.around.retain(|k| !was.contains(k));
            out.around.extend(along(&profile));
        }
        out.corners.insert((self.wall, self.v), profile);
        for side in 0..2 {
            let line = side * (self.owner.len() - 1);
            if self.owner[line] < self.hidden {
                self.come_out(work, side, line, out);
            } else {
                self.step_back(work, side, line, out)?;
            }
        }
        Ok(())
    }

    /// The Faces on a side where hidden strips come out of the wall.
    fn come_out(&self, work: &Work, side: usize, line: usize, out: &mut Built) {
        let (owner, end) = (self.owner[line], self.reach[line]);
        let face = |p: usize| self.pieces[p].faces[side];
        let ordered = |mut list: Vec<u32>| {
            if side == 1 {
                list.reverse();
            }
            list
        };
        let seams = owner..self.hidden;
        if self.seams[owner].foot[side].is_none() {
            // All along one Face.
            let mut list: Vec<u32> = seams.rev().map(|p| self.seams[p].points[line]).collect();
            list.push(end);
            out.corners
                .insert((face(self.hidden), self.v), ordered(list));
            out.moved.insert((self.v, self.beside[side]), end);
            return;
        }
        out.corners.insert((face(self.hidden), self.v), Vec::new());
        out.moved.remove(&(self.v, self.beside[side]));
        let mut before = self.v;
        for p in seams.rev() {
            let foot = self.seams[p].foot[side].expect("on the same side");
            let point = self.seams[p].points[line];
            let list = match p == owner {
                true => ordered(vec![point, end]),
                false => vec![point],
            };
            out.corners.insert((face(p), foot), list);
            out.corners.insert((face(p + 1), foot), vec![point]);
            out.corners.insert((self.wall, foot), Vec::new());
            out.beside.insert(foot);
            out.gone.insert(edges::key(before, foot));
            if let Some(far) = work.beyond([face(p), face(p + 1)], foot) {
                out.moved.insert((foot, far), point);
            }
            before = foot;
        }
        if let Some(next) = work.along_wall(face(owner), self.wall, before) {
            out.moved.insert((before, next), end);
        }
    }

    /// The Faces on a side where the line of an Edge further from the wall
    /// comes to it. Pieces of a round side may vanish behind it.
    fn step_back(&self, work: &Work, side: usize, line: usize, out: &mut Built) -> Result<(), Bad> {
        let (owner, end) = (self.owner[line], self.reach[line]);
        let face = |p: usize| self.pieces[p].faces[side];
        let first = face(self.hidden);
        if owner == self.hidden {
            out.corners.insert((first, self.v), vec![end]);
            let next = self.beside[side];
            if end == next {
                out.moved.remove(&(self.v, next));
                out.gone.insert(edges::key(self.v, next));
            } else {
                out.moved.insert((self.v, next), end);
            }
            return Ok(());
        }
        out.corners.insert((first, self.v), Vec::new());
        let mut lost: HashSet<u32> = [self.v].into();
        let mut vanished = Vec::new();
        let mut before = self.v;
        for p in self.hidden..owner {
            let at = self.seams[p].at.expect("not hidden");
            lost.insert(at);
            out.corners.insert((face(p + 1), at), Vec::new());
            if face(p) == face(p + 1) {
                continue;
            }
            let foot = self.seams[p].foot[side].ok_or(TOO_LARGE)?;
            let bend = work.normals[face(p)].angle_between(work.normals[face(p + 1)]);
            let busy = work.strips.iter().any(|s| s.u == foot || s.v == foot);
            if bend > SHARP_DEGREES.to_radians() || busy {
                return Err(TOO_LARGE);
            }
            vanished.push(face(p));
            lost.insert(foot);
            out.corners.insert((face(p + 1), foot), Vec::new());
            out.corners.insert((self.wall, foot), Vec::new());
            out.beside.insert(foot);
            out.moved.remove(&(at, foot));
            out.gone.insert(edges::key(before, foot));
            before = foot;
        }
        let at = self.seams[owner - 1].at.expect("not hidden");
        out.corners.insert((face(owner), at), vec![end]);
        if before == self.v {
            out.moved.insert((self.v, self.beside[side]), end);
        } else {
            out.moved.remove(&(self.v, self.beside[side]));
            let next = work.along_wall(face(owner), self.wall, before);
            out.moved.insert((before, next.ok_or(TOO_LARGE)?), end);
        }
        for f in vanished {
            // Only what lies between the run and the wall may go.
            if !work.mesh.faces[f]
                .loops()
                .flatten()
                .all(|v| lost.contains(v))
            {
                return Err(TOO_LARGE);
            }
            out.vanished.insert(f);
        }
        Ok(())
    }
}
