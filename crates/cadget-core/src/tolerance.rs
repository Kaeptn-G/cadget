//! Precision model (ADR 0004). All lengths are millimetres.

/// Distance below which two vertices are the same point.
pub const MERGE_TOLERANCE: f64 = 1e-5;

/// Smallest length the user works with; input, display and grid default to it.
pub const DISPLAY_PRECISION: f64 = 0.01;

/// True if `x` is too small to be a meaningful length.
pub fn is_negligible(x: f64) -> bool {
    x.abs() < MERGE_TOLERANCE
}

/// Default maximum distance between a Curve and its polygon (ADR 0004).
pub const CHORD_TOLERANCE: f64 = 0.01;
