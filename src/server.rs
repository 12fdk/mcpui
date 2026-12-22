//! The MCP server: Streamable HTTP on 127.0.0.1 only, behind a bearer token.
//! `Server::start` binds the port (app launch); `Server::stop` closes it and every
//! connection (Quit, Reset token). Run/Stop is `AppState::enabled`, checked in `tools`.

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use axum::Router;
use axum::extract::{Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use subtle::ConstantTimeEq;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::desktop::Desktop;
use crate::state::AppState;
use crate::tools::Tools;

pub struct Server {
    cancel: CancellationToken,
    task: JoinHandle<()>,
    pub addr: SocketAddr,
}

#[derive(Clone)]
struct Token(Arc<String>);

async fn require_token(State(token): State<Token>, req: Request, next: Next) -> Response {
    let given = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("");
    if bool::from(given.as_bytes().ct_eq(token.0.as_bytes())) {
        next.run(req).await
    } else {
        (StatusCode::UNAUTHORIZED, "missing or wrong bearer token").into_response()
    }
}

impl Server {
    /// Bind 127.0.0.1:`port` and serve. Errors if the port is taken.
    pub async fn start(
        port: u16,
        token: String,
        state: Arc<AppState>,
        desktop: Arc<dyn Desktop>,
    ) -> Result<Self> {
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let listener = tokio::net::TcpListener::bind(addr)
            .await
            .with_context(|| format!("cannot listen on {addr}"))?;
        let addr = listener.local_addr()?;

        let cancel = CancellationToken::new();
        // Host must be loopback (rmcp default) and any Origin header is refused:
        // Claude Code sends none, browsers always do.
        let config = StreamableHttpServerConfig::default()
            .with_cancellation_token(cancel.child_token())
            // No sessions: they expire after 5 idle minutes, and a client may wait
            // in Stop for hours. The tools keep no per-session state.
            .with_legacy_session_mode(false)
            .enforce_origin_validation();
        let mcp = StreamableHttpService::new(
            move || Ok(Tools::new(state.clone(), desktop.clone())),
            Arc::new(LocalSessionManager::default()),
            config,
        );
        let app = Router::new()
            .nest_service("/mcp", mcp)
            .layer(middleware::from_fn_with_state(
                Token(Arc::new(token)),
                require_token,
            ));

        let shutdown = cancel.clone();
        let task = tokio::spawn(async move {
            let serve = axum::serve(listener, app)
                .with_graceful_shutdown(async move { shutdown.cancelled().await });
            if let Err(e) = serve.await {
                tracing::error!("server error: {e}");
            }
        });
        tracing::info!("MCP server listening on http://{addr}/mcp");
        Ok(Self { cancel, task, addr })
    }

    /// Close the listener and all sessions. Open streams get two seconds to end,
    /// then the task is aborted, which drops the socket for certain.
    pub async fn stop(self) {
        self.cancel.cancel();
        let mut task = self.task;
        if tokio::time::timeout(Duration::from_secs(2), &mut task)
            .await
            .is_err()
        {
            task.abort();
            let _ = task.await;
        }
        tracing::info!("MCP server stopped");
    }
}

/// A random 32-byte token, base64url without padding.
pub fn new_token() -> String {
    use base64::Engine;
    let bytes: [u8; 32] = rand::random();
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}
