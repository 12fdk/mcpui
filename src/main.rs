// Much of the shared code is only used by the macOS app.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

mod activity;
mod config;
mod desktop;
mod fake;
mod geometry;
mod keys;
#[cfg(target_os = "macos")]
mod macos;
mod server;
mod state;
mod tools;

#[cfg(test)]
mod tests;

fn init_tracing() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
}

#[cfg(target_os = "macos")]
fn main() {
    init_tracing();
    if std::env::args().any(|a| a == "--dev") {
        dev();
    } else {
        macos::app::run();
    }
}

#[cfg(not(target_os = "macos"))]
fn main() {
    init_tracing();
    dev();
}

/// Headless dev mode: serve the MCP tools against the fake desktop, enabled at
/// once, with the token from `MCPUI_TOKEN` (or a fresh one printed to stderr).
/// For testing the MCP layer only; it never touches the real desktop.
fn dev() {
    use std::sync::Arc;
    let cfg = config::Config::load();
    let token = std::env::var("MCPUI_TOKEN").unwrap_or_else(|_| {
        let t = server::new_token();
        eprintln!("dev token: {t}");
        t
    });
    let state = Arc::new(state::AppState::new(activity::Activity::new(None)));
    state.set_enabled(true);
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    rt.block_on(async {
        let desktop: Arc<dyn desktop::Desktop> = Arc::new(fake::FakeDesktop::default());
        let srv = server::Server::start(cfg.port, token, state, desktop)
            .await
            .expect("start server");
        eprintln!(
            "dev server (fake desktop) on http://{}/mcp — ctrl+c to stop",
            srv.addr
        );
        let _ = tokio::signal::ctrl_c().await;
        srv.stop().await;
    });
}
