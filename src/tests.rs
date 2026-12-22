//! End-to-end tests of the MCP server against the fake desktop.

use std::sync::Arc;

use reqwest::StatusCode;
use serde_json::{Value, json};

use crate::activity::Activity;
use crate::desktop::Desktop;
use crate::fake::FakeDesktop;
use crate::server::Server;
use crate::state::AppState;

const TOKEN: &str = "test-token";

struct Harness {
    srv: Server,
    state: Arc<AppState>,
    fake: Arc<FakeDesktop>,
    http: reqwest::Client,
    session: Option<String>,
}

impl Harness {
    async fn new() -> Self {
        let state = Arc::new(AppState::new(Activity::new(None)));
        state.set_enabled(true);
        let fake = Arc::new(FakeDesktop::default());
        let desktop: Arc<dyn Desktop> = fake.clone();
        let srv = Server::start(0, TOKEN.into(), state.clone(), desktop)
            .await
            .unwrap();
        Self {
            srv,
            state,
            fake,
            http: reqwest::Client::new(),
            session: None,
        }
    }

    fn url(&self) -> String {
        format!("http://{}/mcp", self.srv.addr)
    }

    fn post(&self, body: &Value) -> reqwest::RequestBuilder {
        let mut req = self
            .http
            .post(self.url())
            .header("accept", "application/json, text/event-stream")
            .header("content-type", "application/json")
            .bearer_auth(TOKEN)
            .body(body.to_string());
        if let Some(s) = &self.session {
            req = req.header("mcp-session-id", s);
        }
        req
    }

    /// Send a JSON-RPC request and return the response message (SSE or JSON).
    async fn rpc(&mut self, id: u64, method: &str, params: Value) -> Value {
        let resp = self
            .post(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "{method}");
        if let Some(s) = resp.headers().get("mcp-session-id") {
            self.session = Some(s.to_str().unwrap().to_string());
        }
        let text = resp.text().await.unwrap();
        let data = text
            .lines()
            .filter_map(|l| l.strip_prefix("data:"))
            .map(str::trim)
            .find(|d| d.contains(&format!("\"id\":{id}")))
            .map(str::to_string)
            .unwrap_or(text);
        serde_json::from_str(&data).unwrap()
    }

    async fn initialize(&mut self) {
        let init = self
            .rpc(1, "initialize", json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "0"}}))
            .await;
        assert_eq!(init["result"]["serverInfo"]["name"], "mcpui");
        let resp = self
            .post(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
            .send()
            .await
            .unwrap();
        assert!(resp.status().is_success());
    }

    async fn call(&mut self, id: u64, name: &str, args: Value) -> Value {
        self.rpc(id, "tools/call", json!({"name": name, "arguments": args}))
            .await["result"]
            .clone()
    }
}

fn text(result: &Value) -> String {
    result["content"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|c| c["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

#[tokio::test]
async fn rejects_missing_token_and_browser_origins() {
    let h = Harness::new().await;
    let body = json!({"jsonrpc": "2.0", "id": 1, "method": "ping"}).to_string();
    let no_token = h
        .http
        .post(h.url())
        .header("content-type", "application/json")
        .body(body.clone())
        .send()
        .await
        .unwrap();
    assert_eq!(no_token.status(), StatusCode::UNAUTHORIZED);
    let wrong = h
        .http
        .post(h.url())
        .bearer_auth("nope")
        .body(body.clone())
        .send()
        .await
        .unwrap();
    assert_eq!(wrong.status(), StatusCode::UNAUTHORIZED);
    let origin = h
        .post(&json!({"jsonrpc": "2.0", "id": 1, "method": "ping"}))
        .header("origin", "https://evil.example")
        .send()
        .await
        .unwrap();
    assert_eq!(origin.status(), StatusCode::FORBIDDEN);
    let host = h
        .post(&json!({"jsonrpc": "2.0", "id": 1, "method": "ping"}))
        .header("host", "evil.example")
        .send()
        .await
        .unwrap();
    assert_eq!(host.status(), StatusCode::FORBIDDEN);
    h.srv.stop().await;
}

#[tokio::test]
async fn tools_work_and_map_coordinates() {
    let mut h = Harness::new().await;
    h.initialize().await;

    let list = h.rpc(2, "tools/list", json!({})).await;
    let names: Vec<_> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect();
    for n in [
        "screenshot",
        "mouse_click",
        "key_press",
        "type_text",
        "list_windows",
        "clipboard_set",
    ] {
        assert!(names.contains(&n.to_string()), "missing {n}: {names:?}");
    }

    let shot = h.call(3, "screenshot", json!({})).await;
    assert_eq!(shot["content"][0]["type"], "image");
    assert_eq!(shot["content"][0]["mimeType"], "image/jpeg");
    let meta: Value = serde_json::from_str(shot["content"][1]["text"].as_str().unwrap()).unwrap();
    let (w, h_px) = (
        meta["width"].as_f64().unwrap(),
        meta["height"].as_f64().unwrap(),
    );

    // The bottom-right corner of the screenshot is the bottom-right of the display in points.
    let r = h
        .call(
            4,
            "mouse_click",
            json!({"x": w, "y": h_px, "count": 2, "modifiers": ["cmd"]}),
        )
        .await;
    assert_eq!(text(&r), "ok");
    assert_eq!(
        h.fake.calls.lock().unwrap().last().unwrap(),
        "click Left x2 [Cmd] 1512,982"
    );

    let r = h
        .call(5, "mouse_click", json!({"x": w + 10.0, "y": 0}))
        .await;
    assert_eq!(r["isError"], true);

    let r = h.call(6, "key_press", json!({"keys": "cmd+shift+t"})).await;
    assert_eq!(text(&r), "ok");

    h.call(7, "clipboard_set", json!({"text": "hej"})).await;
    assert_eq!(text(&h.call(8, "clipboard_get", json!({})).await), "hej");

    // Takeover: input tools are refused while the user is active, read-only ones are not.
    h.state.mark_user_active();
    let r = h.call(9, "mouse_move", json!({"x": 1, "y": 1})).await;
    assert!(text(&r).contains("user is active"), "{r}");
    assert_ne!(h.call(10, "list_apps", json!({})).await["isError"], true);

    // Typed text is never written to the activity log.
    h.state.set_enabled(true);
    let lines: Vec<_> = h
        .state
        .activity
        .recent(50)
        .into_iter()
        .map(|e| e.line)
        .collect();
    assert!(lines.iter().all(|l| !l.contains("hej")), "{lines:?}");
    h.srv.stop().await;
}

#[tokio::test]
async fn stopped_clients_can_connect_but_not_use_any_tool() {
    let mut h = Harness::new().await;
    h.state.set_enabled(false);
    h.initialize().await;

    let list = h.rpc(2, "tools/list", json!({})).await;
    let tools = list["result"]["tools"].as_array().unwrap().clone();
    assert_eq!(tools.len(), 15);
    // Every argument any tool needs; tools ignore the ones they do not know.
    let args = json!({"x": 1, "y": 1, "from_x": 1, "from_y": 1, "to_x": 2, "to_y": 2,
                      "text": "hej", "keys": "return", "app": "Finder", "target": "Finder"});
    for (n, tool) in tools.iter().enumerate() {
        let name = tool["name"].as_str().unwrap();
        let r = h.call(10 + n as u64, name, args.clone()).await;
        assert_eq!(r["isError"], true, "{name}: {r}");
        assert!(text(&r).contains("control is stopped"), "{name}: {r}");
    }
    assert!(h.fake.calls.lock().unwrap().is_empty());

    // Run: works without a reconnect, and there is no session that can expire.
    // Stop: refused again.
    assert!(h.session.is_none());
    h.state.set_enabled(true);
    assert_eq!(text(&h.call(50, "mouse_move", args.clone()).await), "ok");
    h.state.set_enabled(false);
    let r = h.call(51, "screenshot", json!({})).await;
    assert_eq!(r["isError"], true, "{r}");
    h.srv.stop().await;
}

#[tokio::test]
async fn server_stop_closes_the_port() {
    let mut h = Harness::new().await;
    h.initialize().await;
    let addr = h.srv.addr;
    h.srv.stop().await;
    assert!(
        tokio::net::TcpStream::connect(addr).await.is_err(),
        "port still open after stop"
    );
}
