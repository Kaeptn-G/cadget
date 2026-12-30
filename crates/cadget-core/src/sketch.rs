//! Loose Edges and the Sketch Faces they form.
//!
//! Drawn segments become loose Edges. In every plane a new Edge lies in
//! (the plane of a Sketch Face, or one spanned with an Edge it touches),
//! the Edges and Sketch Faces are arranged together: closed loops become
//! Faces, lines across a Face split it, loops inside a Face cut a hole.

use glam::{DVec2, DVec3};

use crate::arrange::{Region, arrange};
use crate::command::Outcome;
use crate::draw::drawing_axes;
use crate::mesh::{Face, FaceMesh, Ring};
use crate::scene::{EntityId, Scene, SketchEdge, SketchFace};
use crate::tolerance::MERGE_TOLERANCE;
use crate::triangulate::{point_in_polygon, point_segment_distance, triangulate_with_holes};

/// What a drawing changed from `before` to `after`: Sketch Faces and loose
/// Edges created, modified or removed; Bodies whose Faces were split are
/// modified and their new Faces created.
pub(crate) fn changes(before: &Scene, after: &Scene) -> Outcome {
    let mut out = Outcome::default();
    for f in &after.sketch {
        match before.sketch.iter().find(|g| g.id == f.id) {
            None => out.created.push(f.id),
            Some(g) if g != f => out.modified.push(f.id),
            Some(_) => {}
        }
    }
    for b in &after.bodies {
        if let Some(old) = before.body(b.id)
            && old.mesh != b.mesh
        {
            out.modified.push(b.id);
            out.created.extend(
                b.mesh
                    .faces
                    .iter()
                    .map(|f| f.id)
                    .filter(|id| old.mesh.face_index(*id).is_none()),
            );
        }
    }
    out.created.extend(
        after
            .edges
            .iter()
            .map(|e| e.id)
            .filter(|id| !before.edges.iter().any(|e| e.id == *id)),
    );
    out.removed.extend(
        before
            .sketch
            .iter()
            .map(|f| f.id)
            .chain(before.edges.iter().map(|e| e.id))
            .filter(|id| !after.contains(*id)),
    );
    out
}

/// A plane `normal · p = offset` with a unit normal.
#[derive(Clone, Copy, Debug)]
struct Plane {
    normal: DVec3,
    offset: f64,
}

impl Plane {
    fn through(normal: DVec3, p: DVec3) -> Plane {
        Plane {
            // Adding zero turns -0.0 into 0.0, for tidy normals.
            normal: normal + DVec3::ZERO,
            offset: normal.dot(p),
        }
    }

    fn contains(&self, p: DVec3) -> bool {
        (self.normal.dot(p) - self.offset).abs() < MERGE_TOLERANCE
    }

    /// The same plane with the normal pointing up, else towards +Y, else +X.
    fn canonical(self) -> Plane {
        let n = self.normal;
        let key = [n.z, n.y, n.x]
            .into_iter()
            .find(|c| c.abs() > 1e-9)
            .unwrap_or(1.0);
        if key < 0.0 {
            Plane {
                normal: -n + DVec3::ZERO,
                offset: -self.offset,
            }
        } else {
            self
        }
    }

    fn same(&self, other: &Plane) -> bool {
        let (a, b) = (self.canonical(), other.canonical());
        a.normal.abs_diff_eq(b.normal, 1e-9) && (a.offset - b.offset).abs() < MERGE_TOLERANCE
    }
}

/// Adds the polyline through `points` as loose Edges and lets them form
/// Faces. Callers check that consecutive points differ.
pub fn draw_line(scene: &mut Scene, points: &[DVec3]) {
    let mut new = Vec::new();
    for w in points.windows(2) {
        let id = scene.alloc_id();
        scene.edges.push(SketchEdge {
            id,
            a: w[0],
            b: w[1],
        });
        new.push((w[0], w[1]));
    }
    split_body_faces(scene);
    for plane in planes(scene, &new) {
        arrange_plane(scene, plane);
    }
}

/// The planes worth arranging after `new` segments were added.
fn planes(scene: &Scene, new: &[(DVec3, DVec3)]) -> Vec<Plane> {
    let mut out: Vec<Plane> = Vec::new();
    let mut add = |p: Plane| {
        if !out.iter().any(|q| q.same(&p)) {
            out.push(p);
        }
    };
    for s in &scene.sketch {
        let plane = Plane::through(s.normal.normalize(), s.outline[0]);
        if new
            .iter()
            .any(|(a, b)| plane.contains(*a) && plane.contains(*b))
        {
            add(plane);
        }
    }
    // A new segment and an Edge it touches span a plane.
    let touches = |p: DVec3, q: DVec3| p.distance(q) < MERGE_TOLERANCE;
    for &(a, b) in new {
        for e in &scene.edges {
            let shared = [e.a, e.b].iter().any(|p| touches(*p, a) || touches(*p, b));
            let n = (b - a).cross(e.b - e.a);
            if shared && n.length() > MERGE_TOLERANCE * (b - a).length().max(1.0) {
                add(Plane::through(n.normalize(), a));
            }
        }
    }
    out
}

/// Re-arranges the Sketch Faces and loose Edges lying in `plane`.
fn arrange_plane(scene: &mut Scene, plane: Plane) {
    let faces: Vec<usize> = (0..scene.sketch.len())
        .filter(|&i| {
            let s = &scene.sketch[i];
            s.normal.normalize().dot(plane.normal).abs() > 1.0 - 1e-9
                && s.loops().flatten().all(|p| plane.contains(*p))
        })
        .collect();
    let edges: Vec<usize> = (0..scene.edges.len())
        .filter(|&i| plane.contains(scene.edges[i].a) && plane.contains(scene.edges[i].b))
        .collect();
    let normal = faces.first().map_or(plane.canonical().normal, |&i| {
        scene.sketch[i].normal.normalize()
    });
    let (u, v) = drawing_axes(normal, None).expect("unit normal");
    let offset = normal.dot(plane.normal) * plane.offset;
    let flat = |p: DVec3| DVec2::new(p.dot(u), p.dot(v));
    // Known points keep their exact coordinates when lifted back.
    let known: Vec<DVec3> = faces
        .iter()
        .flat_map(|&i| {
            scene.sketch[i]
                .loops()
                .flatten()
                .copied()
                .collect::<Vec<_>>()
        })
        .chain(
            edges
                .iter()
                .flat_map(|&i| [scene.edges[i].a, scene.edges[i].b]),
        )
        .collect();
    let lift = |q: DVec2| {
        known
            .iter()
            .find(|p| flat(**p).distance(q) < MERGE_TOLERANCE)
            .copied()
            .unwrap_or(u * q.x + v * q.y + normal * offset)
    };
    let ring2 = |r: &[DVec3]| r.iter().map(|p| flat(*p)).collect::<Vec<_>>();
    let old: Vec<(SketchFace, Vec<Vec<DVec2>>)> = faces
        .iter()
        .map(|&i| {
            let s = scene.sketch[i].clone();
            let loops = s.loops().map(|l| ring2(l)).collect();
            (s, loops)
        })
        .collect();
    let loose: Vec<[DVec2; 2]> = edges
        .iter()
        .map(|&i| [flat(scene.edges[i].a), flat(scene.edges[i].b)])
        .collect();
    let mut segs: Vec<[DVec2; 2]> = loose.clone();
    for (_, loops) in &old {
        for l in loops {
            segs.extend((0..l.len()).map(|k| [l[k], l[(k + 1) % l.len()]]));
        }
    }
    let arr = arrange(&segs);
    if arr.regions.is_empty() && faces.is_empty() {
        return;
    }
    let lift_ring = |r: &[DVec2]| r.iter().map(|q| lift(*q)).collect::<Vec<DVec3>>();
    let mut regions: Vec<(f64, Region)> = arr
        .regions
        .into_iter()
        .map(|r| (crate::triangulate::signed_area2(&r.outer), r))
        .collect();
    regions.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut used: Vec<EntityId> = Vec::new();
    let mut new_faces = Vec::new();
    for (_, region) in regions {
        let outline = lift_ring(&region.outer);
        let holes: Vec<Vec<DVec3>> = region.holes.iter().map(|h| lift_ring(h)).collect();
        let Some(inside) = interior_point(&outline, &holes, normal).map(flat) else {
            continue;
        };
        let owner = old.iter().find(|(s, loops)| {
            !used.contains(&s.id)
                && point_in_polygon(inside, &loops[0])
                && !loops[1..].iter().any(|h| point_in_polygon(inside, h))
        });
        let drawn = std::iter::once(&region.outer)
            .chain(&region.holes)
            .any(|r| (0..r.len()).any(|k| on_any(&loose, (r[k] + r[(k + 1) % r.len()]) / 2.0)));
        match owner {
            Some((s, loops)) if same_loops(loops, &region) => {
                used.push(s.id);
                new_faces.push(s.clone());
            }
            Some((s, _)) => {
                used.push(s.id);
                new_faces.push(SketchFace {
                    id: s.id,
                    outline,
                    holes,
                    normal,
                });
            }
            None if drawn => new_faces.push(SketchFace {
                id: scene.alloc_id(),
                outline,
                holes,
                normal,
            }),
            None => {}
        }
    }
    let old_edges: Vec<SketchEdge> = edges.iter().map(|&i| scene.edges[i].clone()).collect();
    let mut new_edges = Vec::new();
    for [a, b] in arr.dangling {
        let (a, b) = (lift(a), lift(b));
        let same = |e: &&SketchEdge| {
            (e.a.distance(a) < MERGE_TOLERANCE && e.b.distance(b) < MERGE_TOLERANCE)
                || (e.a.distance(b) < MERGE_TOLERANCE && e.b.distance(a) < MERGE_TOLERANCE)
        };
        match old_edges.iter().find(same) {
            Some(e) => new_edges.push(e.clone()),
            None => new_edges.push(SketchEdge {
                id: scene.alloc_id(),
                a,
                b,
            }),
        }
    }
    let mut k = 0;
    scene.sketch.retain(|_| {
        k += 1;
        !faces.contains(&(k - 1))
    });
    scene.sketch.extend(new_faces);
    let mut k = 0;
    scene.edges.retain(|_| {
        k += 1;
        !edges.contains(&(k - 1))
    });
    scene.edges.extend(new_edges);
}

fn on_any(segs: &[[DVec2; 2]], p: DVec2) -> bool {
    segs.iter()
        .any(|[a, b]| point_segment_distance(p, *a, *b) < MERGE_TOLERANCE)
}

/// A point strictly inside the polygon: the centroid of its largest triangle.
fn interior_point(outline: &[DVec3], holes: &[Vec<DVec3>], normal: DVec3) -> Option<DVec3> {
    let all: Vec<DVec3> = outline
        .iter()
        .chain(holes.iter().flatten())
        .copied()
        .collect();
    triangulate_with_holes(outline, holes, normal)
        .into_iter()
        .map(|[a, b, c]| {
            let (a, b, c) = (all[a], all[b], all[c]);
            ((b - a).cross(c - a).length(), (a + b + c) / 3.0)
        })
        .max_by(|x, y| x.0.total_cmp(&y.0))
        .map(|(_, p)| p)
}

/// True if `region` has the same rings as `loops` (outline first), up to
/// where each ring starts and the order of the holes.
fn same_loops(loops: &[Vec<DVec2>], region: &Region) -> bool {
    loops.len() == region.holes.len() + 1
        && same_ring(&loops[0], &region.outer)
        && region
            .holes
            .iter()
            .all(|h| loops[1..].iter().any(|l| same_ring(l, h)))
}

fn same_ring(a: &[DVec2], b: &[DVec2]) -> bool {
    a.len() == b.len()
        && (0..b.len()).any(|shift| {
            (0..a.len()).all(|i| a[i].distance(b[(i + shift) % b.len()]) < MERGE_TOLERANCE)
        })
}

/// Where a piece of a loose Edge lies relative to a Face.
#[derive(Clone, Copy, PartialEq)]
enum Side {
    Inside,
    Boundary,
    Outside,
}

/// A Face's rings in its plane, for clipping Edges against it.
struct FlatFace {
    u: DVec3,
    v: DVec3,
    loops: Vec<Vec<DVec2>>,
}

impl FlatFace {
    fn flat(&self, p: DVec3) -> DVec2 {
        DVec2::new(p.dot(self.u), p.dot(self.v))
    }

    fn segments(&self) -> impl Iterator<Item = [DVec2; 2]> + '_ {
        self.loops
            .iter()
            .flat_map(|l| (0..l.len()).map(move |k| [l[k], l[(k + 1) % l.len()]]))
    }

    fn side(&self, p: DVec2) -> Side {
        if self
            .segments()
            .any(|[a, b]| point_segment_distance(p, a, b) < MERGE_TOLERANCE)
        {
            Side::Boundary
        } else if point_in_polygon(p, &self.loops[0])
            && !self.loops[1..].iter().any(|h| point_in_polygon(p, h))
        {
            Side::Inside
        } else {
            Side::Outside
        }
    }

    /// Cuts the Edge a–b where it crosses or touches the Face's rings:
    /// (start, end, side) with start and end as parameters along a–b.
    fn clip(&self, a: DVec3, b: DVec3) -> Vec<(f64, f64, Side)> {
        let (a2, b2) = (self.flat(a), self.flat(b));
        let d = b2 - a2;
        let at = |p: DVec2| (p - a2).dot(d) / d.length_squared();
        let mut ts = vec![0.0, 1.0];
        for [c, e] in self.segments() {
            if let Some(x) = crate::arrange::crossing(a2, b2, c, e) {
                ts.push(at(x));
            }
            for p in [c, e] {
                if point_segment_distance(p, a2, b2) < MERGE_TOLERANCE {
                    ts.push(at(p));
                }
            }
        }
        ts.retain(|t| (0.0..=1.0).contains(t));
        ts.sort_by(f64::total_cmp);
        ts.dedup_by(|x, y| (*x - *y).abs() * d.length() < MERGE_TOLERANCE);
        ts.windows(2)
            .map(|w| (w[0], w[1], self.side(a2 + d * (w[0] + w[1]) / 2.0)))
            .collect()
    }
}

fn flat_face(mesh: &FaceMesh, face: &Face) -> FlatFace {
    let (u, v) = drawing_axes(mesh.face_normal(face), None).expect("unit normal");
    let mut f = FlatFace {
        u,
        v,
        loops: Vec::new(),
    };
    f.loops = face
        .loops()
        .map(|l| {
            l.iter()
                .map(|&i| f.flat(mesh.vertices[i as usize]))
                .collect()
        })
        .collect();
    f
}

/// The plane of a Body Face.
fn face_plane(mesh: &FaceMesh, face: &Face) -> Plane {
    Plane::through(
        mesh.face_normal(face),
        mesh.vertices[face.outer[0] as usize],
    )
}

/// True if part of the closed `outline` (drawn facing `normal`) runs
/// through the inside of a Body Face facing the same way.
pub(crate) fn crosses_body_face(scene: &Scene, outline: &[DVec3], normal: DVec3) -> bool {
    let editable = scene
        .bodies
        .iter()
        .filter(|b| b.kind == crate::scene::BodyKind::Editable);
    editable.into_iter().any(|b| {
        b.mesh.faces.iter().any(|f| {
            let plane = face_plane(&b.mesh, f);
            if plane.normal.dot(normal) < 1.0 - 1e-9 || !outline.iter().all(|p| plane.contains(*p))
            {
                return false;
            }
            let flat = flat_face(&b.mesh, f);
            (0..outline.len()).any(|k| {
                let (a, c) = (outline[k], outline[(k + 1) % outline.len()]);
                flat.clip(a, c).iter().any(|(_, _, s)| *s == Side::Inside)
            })
        })
    })
}

/// Removes the loose Edges that were not there `before` and run along the
/// edge of a Body Face: a closed outline needs nothing there to close it.
pub(crate) fn drop_edges_on_bodies(scene: &mut Scene, before: &Scene) {
    let bodies = &scene.bodies;
    let on_body = |e: &SketchEdge| {
        bodies.iter().any(|b| {
            b.mesh.faces.iter().any(|f| {
                let plane = face_plane(&b.mesh, f);
                plane.contains(e.a)
                    && plane.contains(e.b)
                    && e_pieces(&flat_face(&b.mesh, f), e)
                        .iter()
                        .all(|(_, _, s)| *s == Side::Boundary)
            })
        })
    };
    scene
        .edges
        .retain(|e| before.edges.iter().any(|o| o.id == e.id) || !on_body(e));
}

/// Splits every Body Face along the loose Edges that run through it.
fn split_body_faces(scene: &mut Scene) {
    let edges = &scene.edges;
    let faces: Vec<(EntityId, EntityId)> = scene
        .bodies
        .iter()
        .filter(|b| b.kind == crate::scene::BodyKind::Editable)
        .flat_map(|b| {
            b.mesh.faces.iter().filter_map(move |f| {
                let plane = face_plane(&b.mesh, f);
                edges
                    .iter()
                    .any(|e| plane.contains(e.a) && plane.contains(e.b))
                    .then_some((b.id, f.id))
            })
        })
        .collect();
    for (body, face) in faces {
        split_face(scene, body, face);
    }
}

/// Splits one Body Face along the pieces of loose Edges inside it. Those
/// pieces are used up where they bound a new Face; pieces outside the Face
/// or on its boundary stay loose Edges.
fn split_face(scene: &mut Scene, body: EntityId, face_id: EntityId) {
    let Some(bi) = scene.bodies.iter().position(|b| b.id == body) else {
        return;
    };
    let mut mesh = (*scene.bodies[bi].mesh).clone();
    let Some(fi) = mesh.face_index(face_id) else {
        return;
    };
    let face = mesh.faces[fi].clone();
    let normal = mesh.face_normal(&face);
    let plane = face_plane(&mesh, &face);
    let flat = flat_face(&mesh, &face);
    let mut inside: Vec<[DVec2; 2]> = Vec::new();
    let mut touched: Vec<usize> = Vec::new();
    let mut kept: Vec<SketchEdge> = Vec::new();
    for (k, e) in scene.edges.iter().enumerate() {
        if !(plane.contains(e.a) && plane.contains(e.b)) {
            continue;
        }
        let pieces = e_pieces(&flat, e);
        if !pieces.iter().any(|(_, _, s)| *s == Side::Inside) {
            continue;
        }
        touched.push(k);
        for (t0, t1, side) in pieces {
            let (p, q) = (e.a.lerp(e.b, t0), e.a.lerp(e.b, t1));
            if side == Side::Inside {
                inside.push([flat.flat(p), flat.flat(q)]);
            } else {
                kept.push(SketchEdge {
                    id: e.id,
                    a: p,
                    b: q,
                });
            }
        }
    }
    if inside.is_empty() {
        return;
    }
    let mut segs: Vec<[DVec2; 2]> = flat.segments().collect();
    segs.extend(inside.iter().copied());
    let arr = arrange(&segs);
    let offset = normal.dot(mesh.vertices[face.outer[0] as usize]);
    let known: Vec<DVec3> = face
        .loops()
        .flatten()
        .map(|&i| mesh.vertices[i as usize])
        .chain(scene.edges.iter().flat_map(|e| [e.a, e.b]))
        .collect();
    let lift = |q: DVec2| {
        known
            .iter()
            .find(|p| flat.flat(**p).distance(q) < MERGE_TOLERANCE)
            .copied()
            .unwrap_or(flat.u * q.x + flat.v * q.y + normal * offset)
    };
    let mut regions: Vec<Region> = arr
        .regions
        .into_iter()
        .filter(|r| {
            let outline: Vec<DVec3> = r.outer.iter().map(|q| lift(*q)).collect();
            let holes: Vec<Vec<DVec3>> = r
                .holes
                .iter()
                .map(|h| h.iter().map(|q| lift(*q)).collect())
                .collect();
            interior_point(&outline, &holes, normal)
                .is_some_and(|p| flat.side(flat.flat(p)) == Side::Inside)
        })
        .collect();
    regions.sort_by(|a, b| {
        let area = |r: &Region| crate::triangulate::signed_area2(&r.outer);
        area(b).total_cmp(&area(a))
    });
    // Loose Edges: untouched ones, the kept pieces, and inside pieces that bound nothing.
    let old: Vec<SketchEdge> = touched.iter().map(|&k| scene.edges[k].clone()).collect();
    let mut k = 0;
    scene.edges.retain(|_| {
        k += 1;
        !touched.contains(&(k - 1))
    });
    let pieces: Vec<(DVec3, DVec3)> = kept
        .iter()
        .map(|e| (e.a, e.b))
        .chain(arr.dangling.iter().map(|[a, b]| (lift(*a), lift(*b))))
        .collect();
    for (a, b) in pieces {
        let same = old.iter().find(|e| {
            (e.a.distance(a) < MERGE_TOLERANCE && e.b.distance(b) < MERGE_TOLERANCE)
                || (e.a.distance(b) < MERGE_TOLERANCE && e.b.distance(a) < MERGE_TOLERANCE)
        });
        let id = match same {
            Some(e) => e.id,
            None => scene.alloc_id(),
        };
        scene.edges.push(SketchEdge { id, a, b });
    }
    if regions.len() == 1 && same_loops(&flat.loops, &regions[0]) {
        return;
    }
    // The new Faces, the largest keeping the Face's id.
    let before = mesh.vertices.len() as u32;
    let mut index = |q: DVec2| -> u32 {
        let p = lift(q);
        match mesh
            .vertices
            .iter()
            .position(|v| v.distance(p) < MERGE_TOLERANCE)
        {
            Some(i) => i as u32,
            None => {
                mesh.vertices.push(p);
                mesh.vertices.len() as u32 - 1
            }
        }
    };
    let mut new_faces = Vec::new();
    for (n, r) in regions.iter().enumerate() {
        let outer: Ring = r.outer.iter().map(|q| index(*q)).collect();
        let holes: Vec<Ring> = r
            .holes
            .iter()
            .map(|h| h.iter().map(|q| index(*q)).collect())
            .collect();
        let id = if n == 0 { face_id } else { scene.alloc_id() };
        new_faces.push(Face {
            id,
            outer,
            holes,
            color: face.color,
        });
    }
    let used: Vec<u32> = new_faces
        .iter()
        .flat_map(|f| f.loops().flatten().copied())
        .collect();
    let mut skip = vec![fi];
    mesh.faces[fi] = new_faces.remove(0);
    for f in new_faces {
        skip.push(mesh.faces.len());
        mesh.faces.push(f);
    }
    // Neighbours share the cut points on their common Edges.
    let fresh: Vec<u32> = used
        .into_iter()
        .filter(|&i| i >= before || !face.loops().flatten().any(|&j| j == i))
        .collect();
    for v in fresh {
        insert_on_edges(&mut mesh, v, &skip);
    }
    scene.bodies[bi].mesh = std::sync::Arc::new(mesh);
}

fn e_pieces(flat: &FlatFace, e: &SketchEdge) -> Vec<(f64, f64, Side)> {
    flat.clip(e.a, e.b)
}

/// Inserts vertex `v` into every ring Edge it lies on, except in `skip` Faces.
fn insert_on_edges(mesh: &mut FaceMesh, v: u32, skip: &[usize]) {
    let p = mesh.vertices[v as usize];
    let verts = mesh.vertices.clone();
    for (fi, f) in mesh.faces.iter_mut().enumerate() {
        if skip.contains(&fi) {
            continue;
        }
        for ring in std::iter::once(&mut f.outer).chain(f.holes.iter_mut()) {
            if ring.contains(&v) {
                continue;
            }
            let at = (0..ring.len()).find(|&k| {
                let (a, b) = (
                    verts[ring[k] as usize],
                    verts[ring[(k + 1) % ring.len()] as usize],
                );
                let ab = b - a;
                let t = (p - a).dot(ab) / ab.length_squared();
                t > 0.0 && t < 1.0 && (a + ab * t).distance(p) < MERGE_TOLERANCE
            });
            if let Some(k) = at {
                ring.insert(k + 1, v);
            }
        }
    }
}
