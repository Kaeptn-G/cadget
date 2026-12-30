//! Booleans between Bodies (ADR 0008).
//!
//! A [`BooleanKernel`] works on triangle meshes whose triangles carry a tag
//! naming the Face they came from. [`boolean`] turns two [`FaceMesh`]es into
//! tagged triangles, runs the kernel and rebuilds polygon Faces (with holes)
//! from the tags, so Faces keep their ids through booleans.

use std::collections::HashMap;

use glam::{DVec2, DVec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::color::Color;
use crate::mesh::{Face, FaceMesh};
use crate::scene::EntityId;
use crate::triangulate::{plane_basis, point_in_polygon, signed_area2};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BooleanOp {
    /// Everything inside either Body.
    Union,
    /// The target minus the tool.
    Subtract,
    /// Only what is inside both Bodies.
    Intersect,
}

/// The colors of the result.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BooleanColors {
    /// Those of both Bodies; what is laid open gets that of the target.
    #[default]
    Keep,
    /// All of it in the color of the target Body.
    Target,
    /// All of it in the color of the (first) tool Body.
    Tool,
}

/// Triangles with one tag each (the Face they lie on).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TaggedMesh {
    pub vertices: Vec<DVec3>,
    pub triangles: Vec<[u32; 3]>,
    pub tags: Vec<u32>,
}

/// A boolean engine. Output triangles carry the tag of the input triangle they lie on.
pub trait BooleanKernel {
    fn apply(&self, a: &TaggedMesh, b: &TaggedMesh, op: BooleanOp) -> Result<TaggedMesh, String>;
}

/// The pure-Rust Manifold port.
pub struct ManifoldKernel;

impl BooleanKernel for ManifoldKernel {
    fn apply(&self, a: &TaggedMesh, b: &TaggedMesh, op: BooleanOp) -> Result<TaggedMesh, String> {
        use manifold_rust::manifold::Manifold;
        use manifold_rust::types::{Error, MeshGL64};
        let import = |m: &TaggedMesh| {
            let g = MeshGL64 {
                num_prop: 3,
                vert_properties: m.vertices.iter().flat_map(|v| v.to_array()).collect(),
                tri_verts: m.triangles.iter().flatten().map(|&i| i as u64).collect(),
                face_id: m.tags.iter().map(|&t| t as u64).collect(),
                ..Default::default()
            };
            let mf = Manifold::from_mesh_gl64(&g);
            match mf.status() {
                Error::NoError => Ok(mf),
                e => Err(format!("input is not a closed solid ({e:?})")),
            }
        };
        let (ma, mb) = (import(a)?, import(b)?);
        let r = match op {
            BooleanOp::Union => ma.union(&mb),
            BooleanOp::Subtract => ma.difference(&mb),
            BooleanOp::Intersect => ma.intersection(&mb),
        };
        if r.status() != Error::NoError {
            return Err(format!("boolean failed ({:?})", r.status()));
        }
        let g = r.get_mesh_gl64(-1);
        let np = g.num_prop as usize;
        Ok(TaggedMesh {
            vertices: g
                .vert_properties
                .chunks(np)
                .map(|c| DVec3::new(c[0], c[1], c[2]))
                .collect(),
            triangles: g
                .tri_verts
                .chunks(3)
                .map(|c| [c[0] as u32, c[1] as u32, c[2] as u32])
                .collect(),
            tags: g.face_id.iter().map(|&t| t as u32).collect(),
        })
    }
}

/// Where a tag came from.
#[derive(Clone, Copy)]
struct Source {
    face: EntityId,
    color: Option<Color>,
    operand: u8,
}

/// Tags every triangle of `mesh` with `first_tag + face index`.
fn tagged(mesh: &FaceMesh, first_tag: u32, operand: u8, sources: &mut Vec<Source>) -> TaggedMesh {
    let mut map: HashMap<u32, u32> = HashMap::new();
    let mut out = TaggedMesh::default();
    for (fi, f) in mesh.faces.iter().enumerate() {
        sources.push(Source {
            face: f.id,
            color: f.color,
            operand,
        });
        for t in mesh.face_triangles(f) {
            let v = t.v.map(|i| {
                *map.entry(i).or_insert_with(|| {
                    out.vertices.push(mesh.vertices[i as usize]);
                    out.vertices.len() as u32 - 1
                })
            });
            out.triangles.push(v);
            out.tags.push(first_tag + fi as u32);
        }
    }
    out
}

/// Runs `op` between two Body meshes with the default kernel.
pub fn boolean(
    a: &FaceMesh,
    b: &FaceMesh,
    op: BooleanOp,
    next_id: impl FnMut() -> EntityId,
) -> Result<FaceMesh, String> {
    boolean_with(&ManifoldKernel, a, b, op, next_id)
}

/// Runs `op` between two Body meshes and rebuilds polygon Faces.
///
/// Faces keep their ids; a Face split into several pieces keeps its id on
/// the first piece. Adjacent coplanar Faces that came from different
/// operands are merged (two flush boxes get one top Face), unless their colors
/// differ. Every Face keeps its color, also those of a tool that is cut away.
pub fn boolean_with(
    kernel: &dyn BooleanKernel,
    a: &FaceMesh,
    b: &FaceMesh,
    op: BooleanOp,
    next_id: impl FnMut() -> EntityId,
) -> Result<FaceMesh, String> {
    let mut sources = Vec::new();
    let ta = tagged(a, 0, 0, &mut sources);
    let tb = tagged(b, a.faces.len() as u32, 1, &mut sources);
    let r = kernel.apply(&ta, &tb, op)?;
    if r.triangles.is_empty() {
        return Err("the result is empty".into());
    }
    let mesh = rebuild_faces(&r, &sources, next_id)?;
    mesh.check_manifold()
        .map_err(|e| format!("result is not manifold: {e}"))?;
    if mesh.volume() <= 0.0 {
        return Err("the result has no volume".into());
    }
    Ok(mesh)
}

/// Polygon Faces from triangles tagged `0..count` (each tag one planar
/// region), with a new id per tag and the color `colors` has for it.
pub(crate) fn faces_from_tags(
    r: &TaggedMesh,
    colors: &[Option<Color>],
    mut next_id: impl FnMut() -> EntityId,
) -> Result<FaceMesh, String> {
    let sources: Vec<Source> = (colors.iter())
        .map(|&color| Source {
            face: next_id(),
            color,
            operand: 0,
        })
        .collect();
    rebuild_faces(r, &sources, next_id)
}

fn find(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

fn rebuild_faces(
    r: &TaggedMesh,
    sources: &[Source],
    mut next_id: impl FnMut() -> EntityId,
) -> Result<FaceMesh, String> {
    // Plane (normal, offset) per tag, from the output triangles.
    let tri_pts = |t: usize| r.triangles[t].map(|i| r.vertices[i as usize]);
    // With it the first triangle of each tag, to take a point of the plane from.
    let mut normal_sum: HashMap<u32, (DVec3, usize)> = HashMap::new();
    for (t, &tag) in r.tags.iter().enumerate() {
        if tag as usize >= sources.len() {
            return Err(format!("kernel returned unknown face tag {tag}"));
        }
        let [p, q, s] = tri_pts(t);
        normal_sum.entry(tag).or_insert((DVec3::ZERO, t)).0 += (q - p).cross(s - p);
    }
    let planes: HashMap<u32, (DVec3, f64)> = normal_sum
        .into_iter()
        .map(|(tag, (sum, first))| {
            let n = sum.normalize_or_zero();
            (tag, (n, n.dot(tri_pts(first)[0])))
        })
        .collect();

    // Merge adjacent coplanar tags that came from different operands.
    let mut parent: Vec<usize> = (0..sources.len()).collect();
    let mut edge_tag: HashMap<(u32, u32), u32> = HashMap::new();
    for (t, tri) in r.triangles.iter().enumerate() {
        for k in 0..3 {
            edge_tag.insert((tri[k], tri[(k + 1) % 3]), r.tags[t]);
        }
    }
    for (&(a, b), &ta) in &edge_tag {
        let Some(&tb) = edge_tag.get(&(b, a)) else {
            return Err("kernel returned an open mesh".into());
        };
        let (sa, sb) = (sources[ta as usize], sources[tb as usize]);
        if ta == tb || sa.operand == sb.operand || sa.color != sb.color {
            continue;
        }
        let ((na, da), (nb, db)) = (planes[&ta], planes[&tb]);
        if na.dot(nb) > 1.0 - 1e-9 && (da - db).abs() < crate::tolerance::MERGE_TOLERANCE {
            let (ra, rb) = (
                find(&mut parent, ta as usize),
                find(&mut parent, tb as usize),
            );
            // Keep the lower tag as root: operand 0 (the target) wins.
            parent[ra.max(rb)] = ra.min(rb);
        }
    }

    let grouped = TaggedMesh {
        vertices: r.vertices.clone(),
        triangles: r.triangles.clone(),
        tags: r
            .tags
            .iter()
            .map(|&t| find(&mut parent, t as usize) as u32)
            .collect(),
    };
    let mut used = std::collections::HashSet::new();
    let faces = polygon_faces(&grouped, |tag| {
        let own = sources[tag as usize];
        let id = if used.insert(own.face) {
            own.face
        } else {
            next_id()
        };
        (id, own.color)
    })?;
    let mut mesh = FaceMesh {
        vertices: grouped.vertices,
        faces,
    };
    mesh.compact();
    Ok(mesh)
}

/// The polygon Faces the triangles of each tag form together (each tag one
/// planar region, perhaps in several pieces), over the same vertices.
/// `look_of` gives each Face its id and color, called with its tag, the largest piece first.
pub(crate) fn polygon_faces(
    r: &TaggedMesh,
    mut look_of: impl FnMut(u32) -> (EntityId, Option<Color>),
) -> Result<Vec<Face>, String> {
    let mut groups: HashMap<u32, Vec<[u32; 3]>> = HashMap::new();
    for (t, &tag) in r.triangles.iter().zip(&r.tags) {
        groups.entry(tag).or_default().push(*t);
    }
    let mut tags: Vec<u32> = groups.keys().copied().collect();
    tags.sort_unstable();
    let mut faces = Vec::new();
    for tag in tags {
        let tris = &groups[&tag];
        let normal: DVec3 = tris
            .iter()
            .map(|t| {
                let [p, q, s] = t.map(|i| r.vertices[i as usize]);
                (q - p).cross(s - p)
            })
            .sum();
        let (u, v) = plane_basis(normal.normalize_or(DVec3::Z));
        let p2 = |i: u32| {
            let p = r.vertices[i as usize];
            DVec2::new(p.dot(u), p.dot(v))
        };
        let loops = boundary_loops(tris.iter().copied(), &p2)?;
        for (outer, holes) in nest_loops(loops, &p2)? {
            let (id, color) = look_of(tag);
            faces.push(Face {
                id,
                outer: outer.into(),
                holes: holes.into_iter().map(Into::into).collect(),
                color,
            });
        }
    }
    Ok(faces)
}

/// An outline and its holes, as vertex indices.
pub(crate) type Region = (Vec<u32>, Vec<Vec<u32>>);

/// Sorts loops into outlines (counter-clockwise, largest first) and the
/// holes (clockwise) in each.
pub(crate) fn nest_loops(
    loops: Vec<Vec<u32>>,
    p2: &impl Fn(u32) -> DVec2,
) -> Result<Vec<Region>, String> {
    let (mut outers, mut holes): (Vec<_>, Vec<_>) = loops
        .into_iter()
        .map(|l| {
            let pts: Vec<DVec2> = l.iter().map(|&i| p2(i)).collect();
            (signed_area2(&pts), l, pts)
        })
        .partition(|(area, _, _)| *area > 0.0);
    outers.sort_by(|x, y| y.0.total_cmp(&x.0));
    let mut inside: Vec<Vec<Vec<u32>>> = vec![Vec::new(); outers.len()];
    // Each hole goes to the smallest outline containing it.
    holes.sort_by(|x, y| x.0.total_cmp(&y.0));
    for (_, hole, hpts) in holes {
        let probe = hpts[0];
        let owner = outers
            .iter()
            .enumerate()
            .filter(|(_, (_, _, opts))| point_in_polygon(probe, opts))
            .min_by(|x, y| x.1.0.total_cmp(&y.1.0))
            .map(|(i, _)| i)
            .ok_or("a hole lies outside every face")?;
        inside[owner].push(hole);
    }
    Ok(outers.into_iter().map(|(_, l, _)| l).zip(inside).collect())
}

/// Boundary loops of a set of triangles, as vertex index rings.
fn boundary_loops(
    tris: impl Iterator<Item = [u32; 3]>,
    p2: &impl Fn(u32) -> DVec2,
) -> Result<Vec<Vec<u32>>, String> {
    let mut directed: HashMap<(u32, u32), i32> = HashMap::new();
    for t in tris {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            if let Some(c) = directed.get_mut(&(b, a))
                && *c > 0
            {
                *c -= 1;
                continue;
            }
            *directed.entry((a, b)).or_default() += 1;
        }
    }
    trace_loops(&directed, p2)
}

/// Joins directed Edges (with how often each occurs) into loops. At a vertex
/// where loops touch, a loop takes the sharpest left turn, which keeps every
/// loop simple.
pub(crate) fn trace_loops(
    directed: &HashMap<(u32, u32), i32>,
    p2: &impl Fn(u32) -> DVec2,
) -> Result<Vec<Vec<u32>>, String> {
    let mut outgoing: HashMap<u32, Vec<u32>> = HashMap::new();
    for (&(a, b), &c) in directed {
        for _ in 0..c {
            outgoing.entry(a).or_default().push(b);
        }
    }
    let mut starts: Vec<u32> = outgoing.keys().copied().collect();
    starts.sort_unstable();
    let mut loops = Vec::new();
    for start in starts {
        while outgoing.get(&start).is_some_and(|o| !o.is_empty()) {
            let mut ring = vec![start];
            let mut prev = start;
            let mut cur = outgoing
                .get_mut(&start)
                .expect("checked")
                .pop()
                .expect("checked");
            let mut guard = 0;
            while cur != start {
                guard += 1;
                if guard > directed.len() + 1 {
                    return Err("face boundary does not close".into());
                }
                ring.push(cur);
                let outs = outgoing.get_mut(&cur).ok_or("face boundary is open")?;
                let din = p2(cur) - p2(prev);
                let k = (0..outs.len())
                    .max_by(|&i, &j| {
                        let turn = |w: u32| {
                            let dout = p2(w) - p2(cur);
                            din.perp_dot(dout).atan2(din.dot(dout))
                        };
                        turn(outs[i]).total_cmp(&turn(outs[j]))
                    })
                    .ok_or("face boundary is open")?;
                prev = cur;
                cur = outs.swap_remove(k);
            }
            if ring.len() >= 3 {
                loops.push(ring);
            }
        }
    }
    Ok(loops)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids() -> impl FnMut() -> EntityId {
        let mut n = 1000;
        move || {
            n += 1;
            EntityId(n)
        }
    }

    fn cube(min: [f64; 3], size: [f64; 3], first_id: u64) -> FaceMesh {
        let o = DVec3::from_array(min);
        let outline = [
            o,
            o + DVec3::new(size[0], 0.0, 0.0),
            o + DVec3::new(size[0], size[1], 0.0),
            o + DVec3::new(0.0, size[1], 0.0),
        ];
        let mut n = first_id;
        FaceMesh::prism(&outline, DVec3::Z, size[2], || {
            n += 1;
            EntityId(n)
        })
    }

    #[test]
    fn through_hole_gives_a_top_face_with_a_hole() {
        let plate = cube([0.0, 0.0, 0.0], [20.0, 20.0, 5.0], 0);
        let pin = cube([9.0, 9.0, -1.0], [2.0, 2.0, 7.0], 100);
        let top_id = plate.faces[1].id;
        let r = boolean(&plate, &pin, BooleanOp::Subtract, ids()).unwrap();
        assert!((r.volume() - (2000.0 - 20.0)).abs() < 1e-9);
        assert_eq!(r.faces.len(), 6 + 4, "box faces + 4 hole walls");
        let top = &r.faces[r.face_index(top_id).expect("top keeps its id")];
        assert_eq!(top.holes.len(), 1);
    }

    #[test]
    fn hundredth_pocket_flush_with_the_top() {
        let plate = cube([0.0, 0.0, 0.0], [10.0, 10.0, 2.0], 0);
        let cutter = cube([2.0, 2.0, 1.99], [3.0, 3.0, 0.01], 100);
        let r = boolean(&plate, &cutter, BooleanOp::Subtract, ids()).unwrap();
        assert!((r.volume() - (200.0 - 0.09)).abs() < 1e-9);
    }

    #[test]
    fn flush_union_merges_coplanar_faces_from_both_bodies() {
        let a = cube([0.0, 0.0, 0.0], [10.0, 10.0, 10.0], 0);
        let b = cube([10.0, 0.0, 0.0], [10.0, 10.0, 10.0], 100);
        let r = boolean(&a, &b, BooleanOp::Union, ids()).unwrap();
        assert!((r.volume() - 2000.0).abs() < 1e-9);
        assert_eq!(r.faces.len(), 6, "two flush cubes become one box");
        assert!(r.face_index(a.faces[1].id).is_some(), "target ids win");
    }

    #[test]
    fn bodies_a_hundredth_apart_stay_two_shells() {
        let a = cube([0.0, 0.0, 0.0], [10.0, 10.0, 10.0], 0);
        let b = cube([10.01, 0.0, 0.0], [10.0, 10.0, 10.0], 100);
        let r = boolean(&a, &b, BooleanOp::Union, ids()).unwrap();
        assert_eq!(r.faces.len(), 12);
        assert!((r.volume() - 2000.0).abs() < 1e-9);
    }

    #[test]
    fn split_face_keeps_its_id_on_the_larger_piece() {
        let bar = cube([0.0, 0.0, 0.0], [30.0, 10.0, 10.0], 0);
        let slot = cube([10.0, -1.0, 5.0], [5.0, 12.0, 6.0], 100);
        let top_id = bar.faces[1].id;
        let r = boolean(&bar, &slot, BooleanOp::Subtract, ids()).unwrap();
        let tops: Vec<_> = r
            .faces
            .iter()
            .filter(|f| r.face_normal(f).z > 0.9 && r.face_points(f)[0].z > 9.0)
            .collect();
        assert_eq!(tops.len(), 2);
        assert!(tops.iter().any(|f| f.id == top_id));
        assert_ne!(tops[0].id, tops[1].id);
    }

    #[test]
    fn identical_cubes_subtract_to_empty_and_intersect_to_the_cube() {
        let a = cube([0.0, 0.0, 0.0], [1.0, 1.0, 1.0], 0);
        let b = cube([0.0, 0.0, 0.0], [1.0, 1.0, 1.0], 100);
        assert!(boolean(&a, &b, BooleanOp::Subtract, ids()).is_err());
        let r = boolean(&a, &b, BooleanOp::Intersect, ids()).unwrap();
        assert!((r.volume() - 1.0).abs() < 1e-12);
    }
}
