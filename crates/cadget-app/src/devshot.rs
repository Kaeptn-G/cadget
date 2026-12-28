//! For working on the look of the app: with `CADGET_SCREENSHOT=out.png`
//! set, the app saves a picture of its window once it has settled and
//! quits. (`cadget part.cadget` with it shows that file.) `CADGET_THEME`
//! set to `light`, `dark` or `system` picks the theme for this run only, `CADGET_LANGUAGE` set to
//! `en` or `de` the language; `CADGET_TRANSPARENT` starts
//! with transparent Bodies, `CADGET_SECTION` with the section view, `CADGET_FIND` with the search for a
//! command open and its value typed into it; a line break at its end takes the first thing found.

use std::path::PathBuf;

use eframe::egui;
use std::sync::Arc;

/// Frames to wait before taking the picture: fonts, panels and the
/// viewport texture need a few to settle.
const SETTLE_FRAMES: u32 = 20;

/// The theme `CADGET_THEME` asks for, if any. Not saved in the settings.
pub fn theme_override() -> Option<crate::theme::ThemeChoice> {
    crate::theme::ThemeChoice::parse(&std::env::var("CADGET_THEME").ok()?)
}

/// The language `CADGET_LANGUAGE` asks for, if any. Not saved in the settings.
pub fn language_override() -> Option<crate::lang::LanguageChoice> {
    crate::lang::LanguageChoice::parse(&std::env::var("CADGET_LANGUAGE").ok()?)
}

/// Whether `CADGET_TRANSPARENT` is set.
pub fn transparent() -> bool {
    std::env::var_os("CADGET_TRANSPARENT").is_some()
}

/// Whether `CADGET_SECTION` is set.
pub fn section() -> bool {
    std::env::var_os("CADGET_SECTION").is_some()
}

/// What `CADGET_FIND` types into the search for a command, and whether to
/// take the first thing found.
pub fn find() -> Option<(String, bool)> {
    let value = std::env::var("CADGET_FIND").ok()?;
    Some(match value.strip_suffix('\n') {
        Some(query) => (query.into(), true),
        None => (value, false),
    })
}

pub struct DevShot {
    path: PathBuf,
    frames: u32,
}

impl DevShot {
    /// `Some` if `CADGET_SCREENSHOT` names a file.
    pub fn from_env() -> Option<Self> {
        let path = std::env::var_os("CADGET_SCREENSHOT")?;
        Some(DevShot {
            path: path.into(),
            frames: 0,
        })
    }

    /// Call once per frame.
    pub fn frame(&mut self, ctx: &egui::Context) {
        self.frames += 1;
        ctx.request_repaint();
        if self.frames != SETTLE_FRAMES {
            return;
        }
        let path = self.path.clone();
        let window = ctx.clone();
        ctx.request_screenshot(move |image| {
            match save(&path, &image) {
                Ok(()) => eprintln!("screenshot saved to {}", path.display()),
                Err(e) => eprintln!("screenshot failed: {e}"),
            }
            // Not `process::exit`: other threads still use the window's connection.
            window.send_viewport_cmd(egui::ViewportCommand::Close);
        });
    }
}

fn save(path: &PathBuf, image: &Arc<egui::ColorImage>) -> Result<(), String> {
    let [w, h] = image.resolution();
    let rgba: Vec<u8> = image.pixels().iter().flat_map(|c| c.to_array()).collect();
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w as u32, h as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(&rgba).map_err(|e| e.to_string())
}
