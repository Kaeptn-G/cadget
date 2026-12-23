---
status: accepted
---
# Booleans via manifold-rust, behind a trait

Boolean operations go through a trait in `cadget-core` and are implemented with `manifold-rust`, a pure-Rust port of the Manifold kernel. A spike (`spikes/booleans/REPORT.md`) showed it passes every 0.01 mm coplanar/coincident case, is the only candidate that handles messy imported STLs correctly (its robust engine), and keeps per-triangle face IDs through booleans — while avoiding a C++ toolchain on all three platforms. The C++ Manifold bindings (`manifold3d`) were 2–3× faster with identical results and remain the drop-in fallback behind the same trait if performance ever matters.

## Considered Options
- `manifold3d` (C++ via FFI): fastest, but C++/cmake build on every platform and no messy-input path.
- `boolmesh` (pure Rust): cannot return empty results, no messy-input path, MPL-2.0.
- `csgrs` (BSP): not robust on coplanar faces.
