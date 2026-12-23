//! MCP over local HTTP: a real rmcp client against the server, sharing the
//! session with "the app" (this test).

use std::sync::{Arc, Mutex};

use cadget_agent::Session;
use cadget_agent::http::{generate_token, serve_http};
use rmcp::ServiceExt;
use rmcp::model::CallToolRequestParams;
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use serde_json::json;

async fn client(
    url: String,
    token: &str,
) -> Result<rmcp::service::RunningService<rmcp::RoleClient, ()>, Box<dyn std::error::Error>> {
    let transport = StreamableHttpClientTransport::from_config(
        StreamableHttpClientTransportConfig::with_uri(url).auth_header(token.to_string()),
    );
    Ok(().serve(transport).await?)
}

fn args(v: serde_json::Value) -> serde_json::Map<String, serde_json::Value> {
    v.as_object().unwrap().clone()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn agent_over_http_changes_the_shared_session() {
    let session = Arc::new(Mutex::new(Session::default()));
    let token = generate_token();
    let server = serve_http(session.clone(), "127.0.0.1:0".parse().unwrap(), &token)
        .await
        .unwrap();

    assert!(
        client(server.url(), "wrong-token-wrong-token")
            .await
            .is_err(),
        "a wrong token is refused"
    );

    let c = client(server.url(), &token).await.unwrap();
    let tools = c.list_all_tools().await.unwrap();
    assert!(tools.iter().any(|t| t.name == "boolean"));

    let r = c
        .call_tool(
            CallToolRequestParams::new("run_commands").with_arguments(args(json!({
                "commands": [
                    {"command": "draw_rectangle", "corner": [0, 0, 0], "width": 10, "depth": 10},
                    {"command": "push_pull", "face": "$0", "distance": 4}
                ]
            }))),
        )
        .await
        .unwrap();
    assert_ne!(r.is_error, Some(true), "{r:?}");

    // The app sees the change at once, and one undo reverts the whole call.
    {
        let mut s = session.lock().unwrap();
        assert_eq!(s.doc.scene().bodies.len(), 1);
        assert!(s.doc.undo());
        assert!(s.doc.scene().bodies.is_empty());
    }

    let r = c
        .call_tool(CallToolRequestParams::new("render_view"))
        .await
        .unwrap();
    // An image, or on a machine without a GPU (CI) a clear error.
    match (r.content[0].as_image(), r.content[0].as_text()) {
        (Some(_), _) => {}
        (None, Some(t)) => assert!(
            t.text.contains("GPU") || t.text.contains("adapter"),
            "unexpected error: {}",
            t.text
        ),
        (None, None) => panic!("neither an image nor an error"),
    }

    c.cancel().await.unwrap();
    server.stop();
}

#[tokio::test]
async fn refuses_non_loopback_addresses_and_short_tokens() {
    let s = Arc::new(Mutex::new(Session::default()));
    assert!(
        serve_http(s.clone(), "0.0.0.0:0".parse().unwrap(), &generate_token())
            .await
            .is_err()
    );
    assert!(
        serve_http(s, "127.0.0.1:0".parse().unwrap(), "short")
            .await
            .is_err()
    );
}
