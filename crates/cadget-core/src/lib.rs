//! Cadget core: geometry, scene, commands and undo.
//!
//! Every change to a [`Document`] goes through [`Document::execute`] with a
//! [`Command`] (ADR 0003). UI tools, scripts, MCP and chat all use this path.

pub mod arrange;
pub mod boolean;
pub mod cache;
pub mod color;
pub mod command;
mod crossings;
pub mod document;
pub mod draw;
mod edges;
pub mod import;
pub mod inference;
pub mod measure;
pub mod mesh;
pub mod outline;
pub mod pick;
pub mod pins;
mod repair;
pub mod rounding;
pub mod scene;
pub mod section;
pub mod select;
mod shells;
pub mod sight;
pub mod sketch;
mod taper;
pub mod thread;
mod tilt;
pub mod tolerance;
pub mod triangulate;
mod unite;
mod validate;

pub use color::Color;
pub use command::{Command, CommandError, CommandSpec, Outcome};
pub use document::{Document, Transform, template_of};
pub use glam;
pub use glam::DVec3;
pub use mesh::{Face, FaceMesh, Ring, Triangle};
pub use pick::{Hit, Ray};
pub use scene::{Body, BodyKind, EntityId, Group, Guide, Scene, SketchEdge, SketchFace};
