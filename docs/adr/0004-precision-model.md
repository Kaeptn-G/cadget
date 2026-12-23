# Precision: f64 millimetres, tiny merge tolerance, chord tolerance for curves

Coordinates are `f64` in millimetres with a Merge Tolerance of about 1e-5 mm; input, display and grid default to 0.01 mm. What destroys fine features is not coarse display but merging nearby vertices, so the tolerance is kept far below the smallest modelled feature. Curves are faceted by a Chord Tolerance (default 0.01 mm) instead of a fixed segment count, so small holes and large arcs are both accurate enough for printing. Inches are not supported.
