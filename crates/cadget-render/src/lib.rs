//! Renders a Cadget scene into an offscreen texture (usable inside egui or headless).

mod camera;
mod geometry;
mod headless;
mod icon;
mod palette;
mod renderer;

pub use camera::{Camera, StandardView};
/// The wgpu version the renderer is built against (same as egui-wgpu's).
pub use egui_wgpu::wgpu;
pub use geometry::{
    BodyCache, BodyDraw, BodyGeometry, DrawUniform, FaceRanges, Highlight, SceneGeometry, Vertex,
    body_draws, body_geometry,
};
pub use headless::{ViewOptions, render_png};
pub use icon::{Icon, TOOLS, Tool};
pub use palette::{Palette, hex, rgba};
pub use renderer::{COLOR_FORMAT, Renderer};
