# Direct modeling with Bodies, not parametric history

Cadget models directly (draw Faces, push/pull), plus booleans between Bodies, and deliberately has no feature history or constraint solver. Parametric CAD is more powerful but much harder to learn and to implement; the target is quick functional prints. Geometry lives in Bodies that never merge on contact, because geometry that sticks together constantly breaks printable solids.

## Considered Options
- Parametric feature tree: rejected for complexity and learning curve.
- Direct modeling where everything that touches merges: rejected because touching parts must stay separate solids for printing and booleans.
