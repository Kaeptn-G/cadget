//! The config directory (OS convention, e.g. `~/.config/cadget/`) and the
//! settings the app needs from it so far.

use std::path::PathBuf;

use cadget_core::pins::PinSize;
use cadget_core::rounding::EdgeShape;
use cadget_core::thread::ThreadSize;

use crate::dialog::ExportFormat;
use crate::lang::LanguageChoice;
use crate::theme::ThemeChoice;

/// Default port of the local MCP server.
pub const DEFAULT_MCP_PORT: u16 = 7280;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct McpOptions {
    /// `false` keeps the server off for this run, whatever the settings say.
    pub enabled: bool,
    pub port: u16,
}

impl Default for McpOptions {
    fn default() -> Self {
        McpOptions {
            enabled: true,
            port: DEFAULT_MCP_PORT,
        }
    }
}

pub fn config_dir() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("cadget"))
}

/// Where the user's templates are, for all projects.
pub fn template_folder() -> Option<cadget_io::TemplateFolder> {
    config_dir().map(|d| cadget_io::TemplateFolder::new(d.join("templates")))
}

/// The MCP bearer token, kept in the config directory so agent setups survive
/// restarts. Created on first use or when `renew` is set. Readable only by
/// the user on Unix.
pub fn mcp_token(renew: bool) -> std::io::Result<String> {
    let dir = config_dir().ok_or_else(|| std::io::Error::other("no config directory"))?;
    let path = dir.join("mcp-token");
    // Tests must not touch the token of whoever runs them.
    if cfg!(test) {
        return Ok(cadget_agent::http::generate_token());
    }
    if !renew
        && let Ok(t) = std::fs::read_to_string(&path)
        && t.trim().len() >= 32
    {
        return Ok(t.trim().to_string());
    }
    std::fs::create_dir_all(&dir)?;
    let token = cadget_agent::http::generate_token();
    write_private(&path, &token)?;
    Ok(token)
}

#[cfg(unix)]
fn write_private(path: &std::path::Path, content: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?;
    f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    f.write_all(content.as_bytes())
}

#[cfg(not(unix))]
fn write_private(path: &std::path::Path, content: &str) -> std::io::Result<()> {
    // On Windows the per-user AppData directory is already private to the user.
    std::fs::write(path, content)
}

/// UI settings remembered in `settings.json` in the config directory.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub auto_snap: bool,
    /// Two fingers on a touchpad move the view, instead of a wheel that zooms.
    pub touchpad: bool,
    pub theme: ThemeChoice,
    pub language: LanguageChoice,
    /// Whether agents can connect to the running app over MCP.
    pub mcp: bool,
    /// Sizes of the pins set when cutting.
    pub pins: PinSize,
    /// Size of the last thread.
    pub thread: ThreadSize,
    /// What the Edges tool made last, and its size in mm.
    pub edge_shape: EdgeShape,
    pub edge_size: f64,
    /// The format of the last export.
    pub export_format: ExportFormat,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            auto_snap: true,
            touchpad: false,
            theme: ThemeChoice::System,
            language: LanguageChoice::System,
            mcp: true,
            pins: PinSize::default(),
            thread: ThreadSize::default(),
            edge_shape: EdgeShape::Chamfer,
            edge_size: 1.0,
            export_format: ExportFormat::default(),
        }
    }
}

impl Settings {
    fn from_json(v: &serde_json::Value) -> Self {
        let d = Settings::default();
        Settings {
            auto_snap: v["auto_snap"].as_bool().unwrap_or(d.auto_snap),
            touchpad: v["touchpad"].as_bool().unwrap_or(d.touchpad),
            theme: v["theme"]
                .as_str()
                .and_then(ThemeChoice::parse)
                .unwrap_or(d.theme),
            language: v["language"]
                .as_str()
                .and_then(LanguageChoice::parse)
                .unwrap_or(d.language),
            mcp: v["mcp"].as_bool().unwrap_or(d.mcp),
            pins: {
                let get = |key: &str, default| v["pins"][key].as_f64().unwrap_or(default);
                let pins = PinSize {
                    diameter: get("diameter", d.pins.diameter),
                    depth: get("depth", d.pins.depth),
                    clearance: get("clearance", d.pins.clearance),
                };
                match pins.check() {
                    Ok(()) => pins,
                    Err(_) => d.pins,
                }
            },
            thread: {
                let get = |key: &str, default| v["thread"][key].as_f64().unwrap_or(default);
                let thread = ThreadSize {
                    diameter: get("diameter", d.thread.diameter),
                    pitch: get("pitch", d.thread.pitch),
                    clearance: get("clearance", d.thread.clearance),
                };
                match thread.check() {
                    Ok(()) => thread,
                    Err(_) => d.thread,
                }
            },
            edge_shape: match v["edges"]["shape"].as_str() {
                Some("chamfer") => EdgeShape::Chamfer,
                Some("rounding") => EdgeShape::Rounding,
                _ => d.edge_shape,
            },
            edge_size: (v["edges"]["size"].as_f64())
                .filter(|s| (0.01..=1000.0).contains(s))
                .unwrap_or(d.edge_size),
            export_format: v["export_format"]
                .as_str()
                .and_then(ExportFormat::parse)
                .unwrap_or(d.export_format),
        }
    }

    /// Reads the settings; missing or unreadable values fall back to defaults.
    pub fn load() -> Self {
        config_dir()
            .and_then(|d| std::fs::read_to_string(d.join("settings.json")).ok())
            .and_then(|t| serde_json::from_str(&t).ok())
            .map(|v| Self::from_json(&v))
            .unwrap_or_default()
    }

    /// Writes the settings, keeping keys this version does not know.
    pub fn save(&self) -> std::io::Result<()> {
        // Tests must not change the settings of whoever runs them.
        if cfg!(test) {
            return Ok(());
        }
        let dir = config_dir().ok_or_else(|| std::io::Error::other("no config directory"))?;
        std::fs::create_dir_all(&dir)?;
        let path = dir.join("settings.json");
        let mut v: serde_json::Value = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .filter(serde_json::Value::is_object)
            .unwrap_or_else(|| serde_json::json!({}));
        self.write_into(&mut v);
        std::fs::write(path, serde_json::to_string_pretty(&v)? + "\n")
    }

    fn write_into(&self, v: &mut serde_json::Value) {
        v["auto_snap"] = self.auto_snap.into();
        v["touchpad"] = self.touchpad.into();
        v["theme"] = self.theme.as_str().into();
        v["language"] = self.language.as_str().into();
        v["mcp"] = self.mcp.into();
        v["pins"] = serde_json::json!({
            "diameter": self.pins.diameter,
            "depth": self.pins.depth,
            "clearance": self.pins.clearance,
        });
        v["thread"] = serde_json::json!({
            "diameter": self.thread.diameter,
            "pitch": self.thread.pitch,
            "clearance": self.thread.clearance,
        });
        v["edges"] = serde_json::json!({
            "shape": match self.edge_shape {
                EdgeShape::Chamfer => "chamfer",
                EdgeShape::Rounding => "rounding",
            },
            "size": self.edge_size,
        });
        v["export_format"] = self.export_format.extension().into();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_saved_is_read_again_and_unknown_keys_stay() {
        let changed = Settings {
            auto_snap: false,
            touchpad: true,
            theme: ThemeChoice::Dark,
            language: LanguageChoice::German,
            mcp: false,
            edge_shape: EdgeShape::Rounding,
            edge_size: 2.5,
            export_format: ExportFormat::Stl,
            ..Settings::default()
        };
        let mut v = serde_json::json!({ "later": 1 });
        changed.write_into(&mut v);
        assert_eq!(Settings::from_json(&v), changed);
        assert_eq!(v["later"], 1);
    }

    #[test]
    fn settings_fall_back_to_defaults() {
        assert_eq!(
            Settings::from_json(&serde_json::json!({})),
            Settings::default()
        );
        let off = Settings::from_json(&serde_json::json!({ "auto_snap": false }));
        assert!(!off.auto_snap);
        let dark = Settings::from_json(&serde_json::json!({ "theme": "dark" }));
        assert_eq!(dark.theme, ThemeChoice::Dark);
        let odd = Settings::from_json(&serde_json::json!({ "theme": 3 }));
        assert_eq!(odd.theme, ThemeChoice::System);
        let language = |v| Settings::from_json(&serde_json::json!({ "language": v })).language;
        assert_eq!(language("de"), LanguageChoice::German);
        assert_eq!(language("xx"), LanguageChoice::System);
        let pins = Settings::from_json(&serde_json::json!({ "pins": { "diameter": 3 } })).pins;
        assert_eq!((pins.diameter, pins.depth), (3.0, 8.0));
        let bad = Settings::from_json(&serde_json::json!({ "pins": { "diameter": -3 } }));
        assert_eq!(bad.pins, PinSize::default());
        let thread = |v| Settings::from_json(&serde_json::json!({ "thread": v })).thread;
        let m8 = thread(serde_json::json!({ "diameter": 8, "pitch": 1.25, "clearance": 0.4 }));
        assert_eq!((m8.diameter, m8.pitch, m8.clearance), (8.0, 1.25, 0.4));
        let steep = thread(serde_json::json!({ "pitch": 9 }));
        assert_eq!(steep, ThreadSize::default());
        let edges = |v| Settings::from_json(&serde_json::json!({ "edges": v })).edge_size;
        assert_eq!(edges(serde_json::json!({ "size": 3 })), 3.0);
        assert_eq!(edges(serde_json::json!({ "size": -3 })), 1.0);
        let format =
            |v| Settings::from_json(&serde_json::json!({ "export_format": v })).export_format;
        assert_eq!(format("stl"), ExportFormat::Stl);
        assert_eq!(format("3mf"), ExportFormat::ThreeMf);
        assert_eq!(format("obj"), ExportFormat::ThreeMf);
    }
}
