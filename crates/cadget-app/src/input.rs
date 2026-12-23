//! Pure input helpers: parsing typed values and mouse-value rounding.

use glam::DVec3;

/// One typed value: a plain number, or a length with a unit (in mm).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Typed {
    Number(f64),
    Length(f64),
}

impl Typed {
    /// The value in mm; a plain number already counts as mm.
    pub fn mm(self) -> f64 {
        match self {
            Typed::Number(v) | Typed::Length(v) => v,
        }
    }
}

/// Units a typed length may carry, longest suffix first, with their size in mm.
const UNITS: [(&str, f64); 5] = [
    ("mm", 1.0),
    ("cm", 10.0),
    ("in", 25.4),
    ("m", 1000.0),
    ("\"", 25.4),
];

/// Parses typed measurements: values separated by `;`, decimal point `.` or
/// `,`, each optionally followed by a unit (`mm`, `cm`, `m`, `in`, `"`).
/// `"12,35"` → `[Number(12.35)]`, `"2cm; 5"` → `[Length(20.0), Number(5.0)]`.
pub fn parse_typed(text: &str) -> Option<Vec<Typed>> {
    let parts: Option<Vec<Typed>> = text
        .split(';')
        .map(|p| {
            let p = p.trim().to_ascii_lowercase();
            let (number, scale) = match UNITS.iter().find(|(u, _)| p.ends_with(u)) {
                Some((u, mm)) => (p[..p.len() - u.len()].trim_end(), Some(*mm)),
                None => (p.as_str(), None),
            };
            let v = number
                .replace(',', ".")
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())?;
            Some(match scale {
                Some(mm) => Typed::Length(v * mm),
                None => Typed::Number(v),
            })
        })
        .collect();
    parts.filter(|v| !v.is_empty())
}

/// Rounds a mouse-derived length to a step that fits the zoom level
/// (about four pixels), never finer than the display precision.
pub fn round_to_zoom(value: f64, mm_per_px: f64) -> f64 {
    let raw = (mm_per_px * 4.0).max(cadget_core::tolerance::DISPLAY_PRECISION);
    let step = 10f64.powf(raw.log10().floor());
    (value / step).round() * step
}

/// Formats a length with two decimals, as the UI shows every length.
pub fn fmt_mm(v: f64) -> String {
    format!("{v:.2} mm")
}

/// Signed angle in degrees from `from` to `to` around `axis` (right-hand
/// rule), in (−180, 180]. Both vectors should be perpendicular to `axis`.
pub fn signed_angle(from: DVec3, to: DVec3, axis: DVec3) -> f64 {
    let axis = axis.normalize();
    axis.dot(from.cross(to)).atan2(from.dot(to)).to_degrees()
}

/// Rounds a mouse-derived angle: to a multiple of 15° within 2° of one
/// (the protractor's ticks), otherwise to 0.1°.
pub fn round_angle(degrees: f64) -> f64 {
    let tick = (degrees / 15.0).round() * 15.0;
    if (degrees - tick).abs() <= 2.0 {
        tick
    } else {
        (degrees * 10.0).round() / 10.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_points_commas_and_lists() {
        use Typed::Number as N;
        assert_eq!(parse_typed("12.35"), Some(vec![N(12.35)]));
        assert_eq!(parse_typed("12,35"), Some(vec![N(12.35)]));
        assert_eq!(parse_typed("20; 15,5"), Some(vec![N(20.0), N(15.5)]));
        assert_eq!(parse_typed("-0.01"), Some(vec![N(-0.01)]));
        assert_eq!(parse_typed(""), None);
        assert_eq!(parse_typed("abc"), None);
        assert_eq!(parse_typed("1;;2"), None);
    }

    #[test]
    fn parses_units_into_mm() {
        use Typed::{Length as L, Number as N};
        let cases = [
            ("25mm", Some(vec![L(25.0)])),
            ("25 MM", Some(vec![L(25.0)])),
            ("1,5cm", Some(vec![L(15.0)])),
            ("0.1m", Some(vec![L(100.0)])),
            ("2in", Some(vec![L(50.8)])),
            ("1\"", Some(vec![L(25.4)])),
            ("-10mm", Some(vec![L(-10.0)])),
            ("25mm;10mm;5mm", Some(vec![L(25.0), L(10.0), L(5.0)])),
            ("25mm; 1; 2", Some(vec![L(25.0), N(1.0), N(2.0)])),
            ("mm", None),
            ("25km", None),
            ("25 m m", None),
        ];
        for (text, want) in cases {
            let got = parse_typed(text);
            match (&got, &want) {
                (Some(g), Some(w)) => {
                    assert_eq!(g.len(), w.len(), "{text}");
                    for (a, b) in g.iter().zip(w) {
                        let same = matches!((a, b), (L(_), L(_)) | (N(_), N(_)));
                        assert!(same && (a.mm() - b.mm()).abs() < 1e-9, "{text}: {got:?}");
                    }
                }
                _ => assert_eq!(got, want, "{text}"),
            }
        }
    }

    #[test]
    fn rounding_follows_zoom_but_never_below_a_hundredth() {
        assert!((round_to_zoom(12.3456, 0.0001) - 12.35).abs() < 1e-12);
        assert!((round_to_zoom(12.3456, 0.02) - 12.35).abs() < 1e-12);
        assert!((round_to_zoom(12.3456, 0.05) - 12.3).abs() < 1e-12);
        assert!((round_to_zoom(12.3456, 1.0) - 12.0).abs() < 1e-12);
        assert!((round_to_zoom(123.456, 5.0) - 120.0).abs() < 1e-12);
    }

    #[test]
    fn signed_angles_follow_the_right_hand_rule() {
        let a = signed_angle(DVec3::X, DVec3::Y, DVec3::Z);
        assert!((a - 90.0).abs() < 1e-12);
        let a = signed_angle(DVec3::X, DVec3::Y, DVec3::NEG_Z);
        assert!((a + 90.0).abs() < 1e-12);
        let a = signed_angle(DVec3::X, DVec3::new(-1.0, -1.0, 0.0), DVec3::Z);
        assert!((a + 135.0).abs() < 1e-12);
    }

    #[test]
    fn angles_snap_to_ticks_near_them() {
        assert_eq!(round_angle(44.0), 45.0);
        assert_eq!(round_angle(-91.5), -90.0);
        assert_eq!(round_angle(37.46), 37.5);
        assert_eq!(round_angle(0.8), 0.0);
    }
}
