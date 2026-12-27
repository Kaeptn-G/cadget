//! MCP server over the tool layer.

use std::sync::{Arc, Mutex};

use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler, ServiceExt};

use base64::Engine;

use crate::tools::{Session, ToolOutput, call_tool, lock_session, render_scene_view, tool_defs};

const INSTRUCTIONS: &str = "Cadget is a push/pull CAD tool for 3D printing. All lengths are millimetres, \
precision 0.01 mm, Z is up. Typical flow: draw_rectangle or draw_circle -> push_pull the returned sketch face id \
into a Body -> get_scene to find face ids and normals -> draw on a Body face by passing a point on it and its \
normal (the shape is imprinted into the face) -> push_pull that new face outward for a boss or inward for a \
pocket or through-hole -> boolean (union/subtract/intersect) to combine separate Bodies -> chamfer_edges or round_edges last -> render_view to check \
visually -> export_3mf (or export_stl). For nuts, slots, keyholes and the like use draw_outline; list_templates shows these and what the user \
has saved. Use run_commands to make a multi-step change one undo step.";

#[derive(Clone)]
pub struct CadgetMcp {
    session: Arc<Mutex<Session>>,
}

impl CadgetMcp {
    pub fn new(session: Arc<Mutex<Session>>) -> Self {
        Self { session }
    }
}

impl ServerHandler for CadgetMcp {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("cadget", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let tools = tool_defs()
            .into_iter()
            .map(|t| {
                let schema = match t.input_schema {
                    serde_json::Value::Object(o) => o,
                    _ => Default::default(),
                };
                Tool::new(t.name, t.description, Arc::new(schema))
            })
            .collect();
        Ok(ListToolsResult::with_all_items(tools))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let args = request
            .arguments
            .map(serde_json::Value::Object)
            .unwrap_or_default();
        let session = self.session.clone();
        let name = request.name.to_string();
        // Tools are synchronous (geometry, files, GPU); keep them off the async workers.
        // Each works on a copy of the session, so the app stays responsive meanwhile.
        let result = tokio::task::spawn_blocking(move || {
            if name == "render_view" {
                let scene = lock_session(&session).doc.scene().clone();
                return render_scene_view(&scene, &args).map(ToolOutput::Png);
            }
            // On a copy: a long tool does not stall the app's window.
            crate::run_detached(&session, |s| call_tool(s, &name, args.clone()))?
        })
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
        Ok(match result {
            Ok(ToolOutput::Json(v)) => {
                CallToolResult::success(vec![ContentBlock::text(v.to_string())])
            }
            Ok(ToolOutput::Png(png)) => CallToolResult::success(vec![ContentBlock::image(
                base64::engine::general_purpose::STANDARD.encode(png),
                "image/png",
            )]),
            Err(msg) => CallToolResult::error(vec![ContentBlock::text(msg)]),
        }
        .into())
    }
}

/// Serves MCP on stdin/stdout until the client disconnects.
pub async fn serve_stdio(
    session: Arc<Mutex<Session>>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let service = CadgetMcp::new(session)
        .serve(rmcp::transport::stdio())
        .await?;
    service.waiting().await?;
    Ok(())
}
