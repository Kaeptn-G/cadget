# Spike: mesh boolean libraries (2026-12-18)

Question (ADR 0008): which boolean library should Cadget use — pure Rust or the C++ Manifold
via FFI — given 0.01 mm precision, coplanar/coincident cases and messy imported STLs?

Run: `cargo run --release` (all engines) or `cargo run --release -- manifold-rust` (one).
Machine: 6-core Linux laptop. Parallel features enabled for the Rust libraries.

## Candidates

| Crate | Version | Kind | License |
|---|---|---|---|
| `manifold-rust` | 0.19.9 | pure-Rust port of Manifold 3.5.4 + extra exact-arithmetic "robust" engine | Apache-2.0 |
| `boolmesh` | 0.2.3 | pure Rust, Manifold-inspired rewrite | MPL-2.0 |
| `manifold3d` | 0.5.1 | safe bindings to C++ Manifold | Apache-2.0 |

`csgrs` (BSP trees) was not tested: BSP CSG is known to fail on coplanar input.

## Results

PASS = volume within 1e-6 mm³ of the analytic value **and** output closed and consistently oriented.

| Case | manifold-rust | boolmesh | manifold3d (C++) |
|---|---|---|---|
| A cube − through-hole | PASS 1.7 ms | PASS | PASS |
| B pocket flush with top (coplanar) | PASS | PASS | PASS |
| C union, shared face | PASS | PASS | PASS |
| D 0.01 mm deep pocket, coplanar top | PASS | PASS | PASS |
| E cubes 0.01 mm apart stay separate | PASS | PASS | PASS |
| F cube − identical cube → empty | PASS | **ERROR** (cannot represent empty) | PASS |
| G 0.01 mm sliver | PASS | PASS | PASS |
| H 0.01 mm intersection | PASS | PASS | PASS |
| K messy STL (overlapping shells) − cube | strict: wrong volume; **robust/Auto engine: PASS** | wrong volume | wrong volume |
| I plate − 100 holes, sequential (26k tris) | 4.7 s (≈47 ms/op) | 4.6 s | **1.4 s** (≈14 ms/op) |
| J 1M-tri sphere − cube | 1.4 s | 2.9 s | **0.7 s** |

The robust-engine run shows small volume deltas in E/H/I only because the spike feeds that path
through the f32 import (`from_mesh_gl_robust` takes `MeshGL`); it is meant for imported mesh
soup, not for Cadget's own clean Bodies.

Build: `manifold3d` needs git, cmake, a C++ compiler and network on first build; the clean
release build of the spike took ~5 min, dominated by cloning and compiling C++ Manifold.

## Conclusion

**Use `manifold-rust`** behind Cadget's own boolean trait:
- passes every precision case at 0.01 mm, exact on clean geometry;
- the only candidate that gets messy imported STLs right (robust engine) — directly relevant
  for Mesh Bodies;
- pure Rust: trivial cross-platform builds and CI, no C++ toolchain;
- keeps a per-triangle `face_id` through booleans, which lets Cadget preserve its polygon Faces;
- 2–3× slower than C++ but well inside interactive budgets (~50 ms per op at 26k triangles).

`manifold3d` stays the fallback: it implements the same algorithm, so swapping it in behind the
trait (e.g. as a cargo feature) is cheap if performance ever matters. `boolmesh` is out
(no empty results, no messy-input path, MPL).

Risk: `manifold-rust` is young (0.x, frequent releases, one main maintainer). Mitigated by the
trait boundary, pinned versions and Cadget's own property tests.
