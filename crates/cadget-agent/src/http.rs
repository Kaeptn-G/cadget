//! MCP over Streamable HTTP, served from inside the running app (ADR 0006).
//!
//! Binds only to loopback addresses and requires `Authorization: Bearer <token>`
//! on every request. rmcp additionally rejects non-loopback `Host` headers,
//! which blocks DNS-rebinding attacks from web pages.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use axum::extract::{Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use tokio_util::sync::CancellationToken;

use crate::mcp::CadgetMcp;
use crate::tools::Session;

/// The path the MCP endpoint is served at.
pub const MCP_PATH: &str = "/mcp";

/// A running HTTP MCP server; stops when dropped.
pub struct HttpServer {
    addr: SocketAddr,
    cancel: CancellationToken,
}

impl HttpServer {
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// The endpoint URL, e.g. `http://127.0.0.1:7280/mcp`.
    pub fn url(&self) -> String {
        format!("http://{}{MCP_PATH}", self.addr)
    }

    pub fn stop(&self) {
        self.cancel.cancel();
    }
}

impl Drop for HttpServer {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

/// Starts serving `session` on `addr` (must be a loopback address). Call
/// inside a Tokio runtime; the server runs as a task on it.
pub async fn serve_http(
    session: Arc<Mutex<Session>>,
    addr: SocketAddr,
    token: &str,
) -> std::io::Result<HttpServer> {
    if !addr.ip().is_loopback() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "the MCP server only listens on loopback addresses",
        ));
    }
    if token.len() < 16 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "the MCP token must be at least 16 characters",
        ));
    }
    let cancel = CancellationToken::new();
    let service: StreamableHttpService<CadgetMcp, LocalSessionManager> = StreamableHttpService::new(
        move || Ok(CadgetMcp::new(session.clone())),
        Default::default(),
        StreamableHttpServerConfig::default().with_cancellation_token(cancel.child_token()),
    );
    let router =
        axum::Router::new()
            .route_service(MCP_PATH, service)
            .layer(middleware::from_fn_with_state(
                Arc::<str>::from(token),
                require_token,
            ));
    let listener = tokio::net::TcpListener::bind(addr).await?;
    let addr = listener.local_addr()?;
    let ct = cancel.clone();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router)
            .with_graceful_shutdown(async move { ct.cancelled_owned().await })
            .await;
    });
    Ok(HttpServer { addr, cancel })
}

async fn require_token(State(token): State<Arc<str>>, req: Request, next: Next) -> Response {
    let given = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("");
    if constant_time_eq(given.as_bytes(), token.as_bytes()) {
        next.run(req).await
    } else {
        (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, "Bearer")],
            "missing or wrong token",
        )
            .into_response()
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// A fresh random token (64 hex characters).
pub fn generate_token() -> String {
    let mut buf = [0u8; 32];
    getrandom::fill(&mut buf).expect("the OS provides randomness");
    buf.iter().map(|b| format!("{b:02x}")).collect()
}
