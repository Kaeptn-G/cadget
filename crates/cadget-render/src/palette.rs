//! The colours the viewport draws with, one set per UI theme.

use cadget_core::Color;

/// Viewport colours, RGBA as shown on screen (see [`hex`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub background: [f32; 4],
    /// Body Faces before lighting.
    pub body: [f32; 4],
    pub sketch: [f32; 4],
    /// Material cut by the section view.
    pub section: [f32; 4],
    pub edge: [f32; 4],
    /// Edges of Bodies whose own color is so dark that `edge` would not be seen on it.
    pub edge_on_dark: [f32; 4],
    /// Body edges when seeing through Bodies: they stand against the background
    /// then rather than against Faces.
    pub glass_edge: [f32; 4],
    pub guide: [f32; 4],
    /// Edges where a Body is not Manifold.
    pub problem: [f32; 4],
    pub grid: [f32; 4],
    pub grid_major: [f32; 4],
    /// X, Y and Z axes.
    pub axes: [[f32; 4]; 3],
    /// Selected things; Faces mix it in by its alpha, lines take it whole.
    pub select: [f32; 4],
    /// Things under the cursor, mixed in like `select`.
    pub hover: [f32; 4],
}

/// `0xRRGGBB` as RGBA with alpha `a`. The values are taken as they are,
/// not linearized: the viewport texture is shown in egui value for value,
/// so a colour here looks like the same hex code in the design.
pub fn hex(rgb: u32, a: f32) -> [f32; 4] {
    let c = |v: u32| (v & 0xff) as f32 / 255.0;
    [c(rgb >> 16), c(rgb >> 8), c(rgb), a]
}

/// `c` as the viewport draws it.
pub fn rgba(c: Color) -> [f32; 4] {
    let [r, g, b] = c.0;
    hex(u32::from_be_bytes([0, r, g, b]), 1.0)
}

impl Palette {
    /// Light grey ground, blue selection.
    pub fn light() -> Self {
        Palette {
            background: hex(0xECEEF1, 1.0),
            body: hex(0xCED2D9, 1.0),
            sketch: hex(0xB9CBF1, 1.0),
            section: hex(0xE8A77C, 1.0),
            edge: hex(0x2B2E34, 1.0),
            edge_on_dark: hex(0x9BA1AB, 1.0),
            glass_edge: hex(0x2B2E34, 1.0),
            guide: hex(0x6B717C, 1.0),
            problem: hex(0xD92D2D, 1.0),
            grid: hex(0xDADDE2, 1.0),
            grid_major: hex(0xC3C7CE, 1.0),
            axes: [hex(0xD9473F, 1.0), hex(0x3E9D52, 1.0), hex(0x3F6FD8, 1.0)],
            select: hex(0x2F6FEB, 0.45),
            hover: hex(0x2F6FEB, 0.2),
        }
    }

    /// Dark grey ground, orange selection.
    pub fn dark() -> Self {
        Palette {
            background: hex(0x25282D, 1.0),
            body: hex(0xAEB4BD, 1.0),
            sketch: hex(0x6A5332, 1.0),
            section: hex(0x5E8FA8, 1.0),
            edge: hex(0x0E1013, 1.0),
            edge_on_dark: hex(0x9BA1AB, 1.0),
            glass_edge: hex(0xD5DAE2, 1.0),
            guide: hex(0x8A919C, 1.0),
            problem: hex(0xFF4D4D, 1.0),
            grid: hex(0x2F3338, 1.0),
            grid_major: hex(0x3B4047, 1.0),
            axes: [hex(0xE0605A, 1.0), hex(0x5DB872, 1.0), hex(0x5C8BEA, 1.0)],
            select: hex(0xF0A63C, 0.5),
            hover: hex(0xF0A63C, 0.22),
        }
    }
}

impl Default for Palette {
    fn default() -> Self {
        Palette::light()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_splits_the_channels() {
        assert_eq!(hex(0xFFFFFF, 1.0), [1.0, 1.0, 1.0, 1.0]);
        assert_eq!(hex(0x000000, 0.5), [0.0, 0.0, 0.0, 0.5]);
        assert_eq!(hex(0xFF0033, 1.0), [1.0, 0.0, 0.2, 1.0]);
        assert_eq!(rgba(Color([255, 0, 51])), hex(0xFF0033, 1.0));
    }

    #[test]
    fn themes_differ_where_the_eye_sees_them() {
        let (l, d) = (Palette::light(), Palette::dark());
        assert!(l.background[0] > 0.5 && d.background[0] < 0.2);
        assert_ne!(l.select, d.select);
    }
}
