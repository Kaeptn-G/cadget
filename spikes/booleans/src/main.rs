//! Spike: compare mesh boolean libraries for Cadget (see docs/adr/0008).
//! Run: cargo run --release

use std::collections::HashMap;
use std::time::Instant;

#[derive(Clone, Default)]
struct Mesh {
    v: Vec<[f64; 3]>,
    t: Vec<[u32; 3]>,
}

#[derive(Clone, Copy, Debug)]
enum Op {
    Union,
    Subtract,
    Intersect,
}

// ---------- geometry helpers ----------

fn boxm(min: [f64; 3], max: [f64; 3]) -> Mesh {
    let [x0, y0, z0] = min;
    let [x1, y1, z1] = max;
    let v = vec![
        [x0, y0, z0], [x1, y0, z0], [x1, y1, z0], [x0, y1, z0],
        [x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1],
    ];
    let t = vec![
        [0, 2, 1], [0, 3, 2], // bottom
        [4, 5, 6], [4, 6, 7], // top
        [0, 1, 5], [0, 5, 4], // front
        [1, 2, 6], [1, 6, 5], // right
        [2, 3, 7], [2, 7, 6], // back
        [3, 0, 4], [3, 4, 7], // left
    ];
    Mesh { v, t }
}

fn cylinder(c: [f64; 2], r: f64, z0: f64, z1: f64, n: u32) -> Mesh {
    let mut v = Vec::new();
    for i in 0..n {
        let a = std::f64::consts::TAU * i as f64 / n as f64;
        let (x, y) = (c[0] + r * a.cos(), c[1] + r * a.sin());
        v.push([x, y, z0]);
        v.push([x, y, z1]);
    }
    let cb = v.len() as u32;
    v.push([c[0], c[1], z0]);
    v.push([c[0], c[1], z1]);
    let mut t = Vec::new();
    for i in 0..n {
        let j = (i + 1) % n;
        let (b0, t0, b1, t1) = (2 * i, 2 * i + 1, 2 * j, 2 * j + 1);
        t.push([b0, b1, t1]);
        t.push([b0, t1, t0]);
        t.push([cb, b1, b0]);
        t.push([cb + 1, t0, t1]);
    }
    Mesh { v, t }
}

fn sphere(c: [f64; 3], r: f64, stacks: u32, slices: u32) -> Mesh {
    let mut v = vec![[c[0], c[1], c[2] - r]];
    for i in 1..stacks {
        let phi = std::f64::consts::PI * i as f64 / stacks as f64 - std::f64::consts::FRAC_PI_2;
        for j in 0..slices {
            let th = std::f64::consts::TAU * j as f64 / slices as f64;
            v.push([c[0] + r * phi.cos() * th.cos(), c[1] + r * phi.cos() * th.sin(), c[2] + r * phi.sin()]);
        }
    }
    let top = v.len() as u32;
    v.push([c[0], c[1], c[2] + r]);
    let ring = |i: u32, j: u32| 1 + (i - 1) * slices + (j % slices);
    let mut t = Vec::new();
    for j in 0..slices {
        t.push([0, ring(1, j + 1), ring(1, j)]);
        t.push([top, ring(stacks - 1, j), ring(stacks - 1, j + 1)]);
    }
    for i in 1..stacks - 1 {
        for j in 0..slices {
            let (a, b, cc, d) = (ring(i, j), ring(i, j + 1), ring(i + 1, j + 1), ring(i + 1, j));
            t.push([a, b, cc]);
            t.push([a, cc, d]);
        }
    }
    Mesh { v, t }
}

fn volume(m: &Mesh) -> f64 {
    m.t.iter()
        .map(|tr| {
            let [a, b, c] = tr.map(|i| m.v[i as usize]);
            (a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
                + a[2] * (b[0] * c[1] - b[1] * c[0]))
                / 6.0
        })
        .sum()
}

/// Closed + consistently oriented: every directed edge appears exactly once
/// and its reverse exactly once. No degenerate (repeated-index) triangles.
fn is_manifold(m: &Mesh) -> Result<(), String> {
    let mut e: HashMap<(u32, u32), u32> = HashMap::new();
    for tr in &m.t {
        if tr[0] == tr[1] || tr[1] == tr[2] || tr[0] == tr[2] {
            return Err("degenerate triangle".into());
        }
        for k in 0..3 {
            *e.entry((tr[k], tr[(k + 1) % 3])).or_default() += 1;
        }
    }
    for (&(a, b), &n) in &e {
        if n != 1 {
            return Err(format!("directed edge {a}->{b} used {n}x"));
        }
        if e.get(&(b, a)) != Some(&1) {
            return Err(format!("edge {a}-{b} open/non-manifold"));
        }
    }
    Ok(())
}

// ---------- engines ----------

trait Engine {
    fn name(&self) -> &'static str;
    fn op(&self, a: &Mesh, b: &Mesh, op: Op) -> Result<Mesh, String>;
}

struct ManifoldRust;
impl Engine for ManifoldRust {
    fn name(&self) -> &'static str {
        "manifold-rust (pure Rust port)"
    }
    fn op(&self, a: &Mesh, b: &Mesh, op: Op) -> Result<Mesh, String> {
        use manifold_rust::manifold::Manifold;
        use manifold_rust::types::{Error, MeshGL64};
        let to = |m: &Mesh| {
            let mut g = MeshGL64::default();
            g.num_prop = 3;
            g.vert_properties = m.v.iter().flatten().copied().collect();
            g.tri_verts = m.t.iter().flatten().map(|&i| i as u64).collect();
            let mf = Manifold::from_mesh_gl64(&g);
            match mf.status() {
                Error::NoError => Ok(mf),
                e => Err(format!("import: {e:?}")),
            }
        };
        let (ma, mb) = (to(a)?, to(b)?);
        let r = match op {
            Op::Union => ma.union(&mb),
            Op::Subtract => ma.difference(&mb),
            Op::Intersect => ma.intersection(&mb),
        };
        if r.status() != Error::NoError {
            return Err(format!("op: {:?}", r.status()));
        }
        let g = r.get_mesh_gl64(-1);
        let np = g.num_prop as usize;
        Ok(Mesh {
            v: g.vert_properties.chunks(np).map(|c| [c[0], c[1], c[2]]).collect(),
            t: g.tri_verts.chunks(3).map(|c| [c[0] as u32, c[1] as u32, c[2] as u32]).collect(),
        })
    }
}

struct ManifoldRustAuto;
impl Engine for ManifoldRustAuto {
    fn name(&self) -> &'static str {
        "manifold-rust + robust/Auto engine"
    }
    fn op(&self, a: &Mesh, b: &Mesh, op: Op) -> Result<Mesh, String> {
        use manifold_rust::manifold::Manifold;
        use manifold_rust::types::{BooleanEngine, Error, MeshGL64, MeshGL};
        let to = |m: &Mesh| {
            let mut g = MeshGL::default();
            g.num_prop = 3;
            g.vert_properties = m.v.iter().flatten().map(|&x| x as f32).collect();
            g.tri_verts = m.t.iter().flatten().copied().collect();
            let mf = Manifold::from_mesh_gl_robust(&g);
            match mf.status() {
                Error::NoError => Ok(mf),
                e => Err(format!("import: {e:?}")),
            }
        };
        let _ = MeshGL64::default();
        let (ma, mb) = (to(a)?, to(b)?);
        let r = match op {
            Op::Union => ma.union_with_engine(&mb, BooleanEngine::Auto),
            Op::Subtract => ma.difference_with_engine(&mb, BooleanEngine::Auto),
            Op::Intersect => ma.intersection_with_engine(&mb, BooleanEngine::Auto),
        };
        if r.status() != Error::NoError {
            return Err(format!("op: {:?}", r.status()));
        }
        let g = r.get_mesh_gl64(-1);
        let np = g.num_prop as usize;
        Ok(Mesh {
            v: g.vert_properties.chunks(np).map(|c| [c[0], c[1], c[2]]).collect(),
            t: g.tri_verts.chunks(3).map(|c| [c[0] as u32, c[1] as u32, c[2] as u32]).collect(),
        })
    }
}

struct Boolmesh;
impl Engine for Boolmesh {
    fn name(&self) -> &'static str {
        "boolmesh (pure Rust)"
    }
    fn op(&self, a: &Mesh, b: &Mesh, op: Op) -> Result<Mesh, String> {
        use boolmesh::prelude::*;
        if a.t.is_empty() || b.t.is_empty() {
            return Err("empty input unsupported".into());
        }
        let to = |m: &Mesh| -> Result<Manifold, String> {
            let p: Vec<f64> = m.v.iter().flatten().copied().collect();
            let i: Vec<usize> = m.t.iter().flatten().map(|&i| i as usize).collect();
            Manifold::new(&p, &i)
        };
        let (ma, mb) = (to(a)?, to(b)?);
        let o = match op {
            Op::Union => OpType::Add,
            Op::Subtract => OpType::Subtract,
            Op::Intersect => OpType::Intersect,
        };
        let r = compute_boolean(&ma, &mb, o)?;
        let idx: Vec<u32> = r.hs.iter().map(|h| h.tail as u32).collect();
        Ok(Mesh {
            v: r.ps.iter().map(|p| [p.x, p.y, p.z]).collect(),
            t: idx.chunks(3).map(|c| [c[0], c[1], c[2]]).collect(),
        })
    }
}

struct Manifold3d;
impl Engine for Manifold3d {
    fn name(&self) -> &'static str {
        "manifold3d (C++ via FFI)"
    }
    fn op(&self, a: &Mesh, b: &Mesh, op: Op) -> Result<Mesh, String> {
        use manifold3d::Manifold;
        let to = |m: &Mesh| {
            let p: Vec<f64> = m.v.iter().flatten().copied().collect();
            let i: Vec<u64> = m.t.iter().flatten().map(|&i| i as u64).collect();
            Manifold::from_mesh_f64(&p, 3, &i).map_err(|e| format!("import: {e:?}"))
        };
        let (ma, mb) = (to(a)?, to(b)?);
        let r = match op {
            Op::Union => ma.union(&mb),
            Op::Subtract => ma.difference(&mb),
            Op::Intersect => ma.intersection(&mb),
        };
        r.status().map_err(|e| format!("op: {e:?}"))?;
        let (vp, np, tri) = r.to_mesh_f64();
        Ok(Mesh {
            v: vp.chunks(np).map(|c| [c[0], c[1], c[2]]).collect(),
            t: tri.chunks(3).map(|c| [c[0] as u32, c[1] as u32, c[2] as u32]).collect(),
        })
    }
}

// ---------- cases ----------

struct Case {
    name: &'static str,
    run: Box<dyn Fn(&dyn Engine) -> Result<Mesh, String>>,
    expected_volume: f64,
}

fn single(a: Mesh, b: Mesh, op: Op) -> Box<dyn Fn(&dyn Engine) -> Result<Mesh, String>> {
    Box::new(move |e| e.op(&a, &b, op))
}

fn cases() -> Vec<Case> {
    let cube = boxm([0.0; 3], [20.0; 3]);
    let n = 64;
    let cyl_area = |r: f64| 0.5 * n as f64 * r * r * (std::f64::consts::TAU / n as f64).sin();
    let mut v = vec![
        Case {
            name: "A  cube 20 - through-hole r1.5",
            run: single(cube.clone(), cylinder([10.0, 10.0], 1.5, -1.0, 21.0, n), Op::Subtract),
            expected_volume: 8000.0 - cyl_area(1.5) * 20.0,
        },
        Case {
            name: "B  pocket flush with top face (coplanar)",
            run: single(cube.clone(), boxm([5.0, 5.0, 10.0], [15.0, 15.0, 20.0]), Op::Subtract),
            expected_volume: 8000.0 - 1000.0,
        },
        Case {
            name: "C  union of two cubes sharing a face",
            run: single(cube.clone(), boxm([20.0, 0.0, 0.0], [40.0, 20.0, 20.0]), Op::Union),
            expected_volume: 16000.0,
        },
        Case {
            name: "D  0.01 mm deep pocket, flush top",
            run: single(cube.clone(), boxm([5.0, 5.0, 19.99], [10.0, 10.0, 20.0]), Op::Subtract),
            expected_volume: 8000.0 - 25.0 * 0.01,
        },
        Case {
            name: "E  union, cubes 0.01 mm apart (must stay 2 shells)",
            run: single(cube.clone(), boxm([20.01, 0.0, 0.0], [40.01, 20.0, 20.0]), Op::Union),
            expected_volume: 16000.0,
        },
        Case {
            name: "F  cube - identical cube (empty)",
            run: single(cube.clone(), cube.clone(), Op::Subtract),
            expected_volume: 0.0,
        },
        Case {
            name: "G  cube - cube shifted 0.01 mm (sliver)",
            run: single(cube.clone(), boxm([0.01, 0.0, 0.0], [20.01, 20.0, 20.0]), Op::Subtract),
            expected_volume: 20.0 * 20.0 * 0.01,
        },
        Case {
            name: "H  intersect cube with 0.01 mm overlap",
            run: single(cube.clone(), boxm([19.99, -1.0, -1.0], [30.0, 21.0, 21.0]), Op::Intersect),
            expected_volume: 0.01 * 400.0,
        },
    ];
    // K: messy input = two overlapping shells never unioned (typical downloaded STL)
    let mut soup = boxm([0.0; 3], [20.0; 3]);
    let other = boxm([10.0, 0.0, 0.0], [30.0, 20.0, 20.0]);
    let off = soup.v.len() as u32;
    soup.v.extend(other.v);
    soup.t.extend(other.t.iter().map(|t| t.map(|i| i + off)));
    v.push(Case {
        name: "K  overlapping-shell soup - 1mm cube",
        run: single(soup, boxm([-1.0, -1.0, -1.0], [1.0, 1.0, 1.0]), Op::Subtract),
        expected_volume: 30.0 * 20.0 * 20.0 - 1.0,
    });
    // I: sequential chain of 100 hole subtractions (interactive editing pattern)
    let plate = boxm([0.0, 0.0, 0.0], [100.0, 100.0, 5.0]);
    v.push(Case {
        name: "I  plate - 100 holes, sequential",
        run: Box::new(move |e| {
            let mut m = plate.clone();
            for i in 0..10 {
                for j in 0..10 {
                    let c = cylinder([5.0 + 10.0 * i as f64, 5.0 + 10.0 * j as f64], 1.0, -1.0, 6.0, 64);
                    m = e.op(&m, &c, Op::Subtract)?;
                }
            }
            Ok(m)
        }),
        expected_volume: 50000.0 - 100.0 * cyl_area(1.0) * 5.0,
    });
    // J: ~1M triangle sphere minus cube
    let s = sphere([0.0; 3], 30.0, 708, 708);
    let sv = volume(&s);
    v.push(Case {
        name: "J  1M-tri sphere - cube corner",
        run: single(s, boxm([0.0; 3], [40.0; 3]), Op::Subtract),
        expected_volume: sv * 7.0 / 8.0,
    });
    v
}

fn main() {
    let engines: Vec<Box<dyn Engine>> = vec![Box::new(ManifoldRust), Box::new(ManifoldRustAuto), Box::new(Boolmesh), Box::new(Manifold3d)];
    let only: Option<String> = std::env::args().nth(1);
    for case in cases() {
        println!("\n== {}  (expected volume {:.4})", case.name, case.expected_volume);
        for e in &engines {
            if let Some(o) = &only {
                if !e.name().starts_with(o.as_str()) {
                    continue;
                }
            }
            let t0 = Instant::now();
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (case.run)(e.as_ref())));
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            let line = match r {
                Err(_) => "PANIC".to_string(),
                Ok(Err(err)) => format!("ERROR {err}"),
                Ok(Ok(m)) => {
                    let vol = volume(&m);
                    let err = (vol - case.expected_volume).abs();
                    let ok_vol = err <= 1e-6_f64.max(case.expected_volume.abs() * 1e-9);
                    let man = if m.t.is_empty() { Ok(()) } else { is_manifold(&m) };
                    format!(
                        "{} vol={:.6} (Δ {:.2e}) tris={} manifold={}",
                        if ok_vol && man.is_ok() { "PASS" } else { "FAIL" },
                        vol,
                        err,
                        m.t.len(),
                        match man {
                            Ok(()) => "yes".into(),
                            Err(e) => e,
                        }
                    )
                }
            };
            println!("  {:34} {:>9.1} ms  {}", e.name(), ms, line);
        }
    }
}
