//! Colors of Bodies, for multi-color prints.

use std::borrow::Cow;
use std::fmt;
use std::str::FromStr;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};

/// A color without opacity: red, green and blue. As text it is `#RRGGBB`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Color(pub [u8; 3]);

impl Color {
    /// Whether dark lines on it could hardly be seen.
    pub fn is_dark(self) -> bool {
        let [r, g, b] = self.0.map(u32::from);
        // How bright it looks, of 255.
        (299 * r + 587 * g + 114 * b) / 1000 < 60
    }
}

impl fmt::Display for Color {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [r, g, b] = self.0;
        write!(f, "#{r:02X}{g:02X}{b:02X}")
    }
}

impl FromStr for Color {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let digits = (s.strip_prefix('#'))
            .filter(|d| d.len() == 6 && d.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or_else(|| format!("'{s}' is not a color like #D92B2B"))?;
        let n = u32::from_str_radix(digits, 16).expect("six hex digits");
        let [_, r, g, b] = n.to_be_bytes();
        Ok(Color([r, g, b]))
    }
}

impl TryFrom<String> for Color {
    type Error = String;

    fn try_from(s: String) -> Result<Self, String> {
        s.parse()
    }
}

impl From<Color> for String {
    fn from(c: Color) -> String {
        c.to_string()
    }
}

impl JsonSchema for Color {
    fn schema_name() -> Cow<'static, str> {
        "Color".into()
    }

    fn inline_schema() -> bool {
        true
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({ "type": "string", "pattern": "^#[0-9A-Fa-f]{6}$" })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_and_back() {
        let c: Color = "#d92b0A".parse().unwrap();
        assert_eq!((c, c.to_string()), (Color([217, 43, 10]), "#D92B0A".into()));
        for bad in ["", "d92b0a", "#d92b0", "#d92b0ag", "#+92b0a", "#ä2b0a"] {
            assert!(bad.parse::<Color>().is_err(), "{bad}");
        }
    }

    #[test]
    fn dark_ones_need_light_lines() {
        assert!(Color([0, 0, 0]).is_dark() && Color([0, 0, 255]).is_dark());
        assert!(!Color([255, 0, 0]).is_dark() && !Color([128, 128, 128]).is_dark());
    }
}
