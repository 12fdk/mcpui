//! Settings from `~/Library/Application Support/MCPUI/config.toml`. Every field is
//! optional; a missing or broken file means defaults.

use std::path::PathBuf;
use std::time::Duration;

use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Config {
    pub port: u16,
    /// Auto-stop after this many minutes without a tool call. 0 disables it.
    pub idle_minutes: u64,
}

impl Default for Config {
    fn default() -> Self {
        Self { port: 47821, idle_minutes: 15 }
    }
}

impl Config {
    pub fn path() -> Option<PathBuf> {
        Some(dirs::config_dir()?.join("MCPUI").join("config.toml"))
    }

    pub fn load() -> Self {
        let Some(path) = Self::path() else { return Self::default() };
        match std::fs::read_to_string(&path) {
            Ok(text) => toml::from_str(&text).unwrap_or_else(|e| {
                tracing::warn!("ignoring {}: {e}", path.display());
                Self::default()
            }),
            Err(_) => Self::default(),
        }
    }

    pub fn idle_timeout(&self) -> Option<Duration> {
        (self.idle_minutes > 0).then(|| Duration::from_secs(self.idle_minutes * 60))
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}/mcp", self.port)
    }

    /// The command that registers MCPUI with Claude Code.
    pub fn setup_command(&self, token: &str) -> String {
        format!(
            "claude mcp add --transport http --scope user mcpui {} --header \"Authorization: Bearer {token}\"",
            self.url()
        )
    }
}
