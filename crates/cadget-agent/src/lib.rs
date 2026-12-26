//! Agent access to a Cadget document (ADR 0006).
//!
//! [`tools`] is the transport-independent tool layer, generated from the
//! Command specs; [`mcp`] exposes it over the Model Context Protocol. The
//! built-in chat will reuse [`tools`] as well.

pub mod http;
pub mod mcp;
pub mod tools;

pub use tools::{
    Session, ToolDef, ToolOutput, call_tool, lock_session, render_scene_view, run_detached,
    run_detached_in, set_template_folder, tool_defs,
};
