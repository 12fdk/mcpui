//! The MCP tools. Every call is checked against the shared state (Run/Stop and
//! takeover), logged to the activity log, and run on a blocking thread.

use std::io::Cursor;
use std::sync::Arc;

use base64::Engine;
use image::ImageFormat;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig};
use rmcp::{ErrorData, ServerHandler, schemars, tool, tool_handler, tool_router};
use serde::Deserialize;
use serde_json::json;

use crate::desktop::{Button, Desktop, Display};
use crate::geometry;
use crate::keys::{KeyCombo, Modifier};
use crate::state::AppState;

const INSTRUCTIONS: &str = "MCPUI controls the user's Mac. Take a screenshot first. \
All x/y coordinates are pixels in the screenshot image of the given display \
(default: the main display); they are mapped to the screen for you. \
If a call says the user is active, the user is using the mouse or keyboard: wait and retry. \
The user can stop control at any time. \
If a call says control is stopped, do not retry: ask the user to press Run in the MCPUI menu.";

const STOPPED: &str =
    "control is stopped by the user; ask them to press Run in the MCPUI menu-bar app";

#[derive(Clone)]
pub struct Tools {
    state: Arc<AppState>,
    desktop: Arc<dyn Desktop>,
}

type ToolResult = Result<CallToolResult, ErrorData>;

fn fail(msg: impl Into<String>) -> ToolResult {
    Ok(CallToolResult::error(vec![ContentBlock::text(msg.into())]))
}

fn ok_json(value: serde_json::Value) -> ToolResult {
    Ok(CallToolResult::success(vec![ContentBlock::text(
        value.to_string(),
    )]))
}

/// What the activity log shows for an `open`/`activate_app` target: URLs keep only
/// scheme and host, because userinfo, path, query and fragment can carry secrets.
fn log_target(target: &str) -> String {
    let Some((scheme, rest)) = target.split_once("://") else {
        return target.to_string();
    };
    if scheme.is_empty()
        || !scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
    {
        return "<redacted>".into();
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    format!("{scheme}://{host}")
}

fn ok() -> ToolResult {
    Ok(CallToolResult::success(vec![ContentBlock::text("ok")]))
}

#[derive(Deserialize, schemars::JsonSchema, Default)]
pub struct ScreenshotArgs {
    /// Display id from list_displays. Default: the main display.
    pub display: Option<u32>,
    /// "jpeg" (default, smaller) or "png".
    pub format: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct MoveArgs {
    pub x: f64,
    pub y: f64,
    /// Display id the coordinates refer to. Default: the main display.
    pub display: Option<u32>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct ClickArgs {
    pub x: f64,
    pub y: f64,
    pub display: Option<u32>,
    /// left (default), right or middle.
    #[serde(default)]
    pub button: Button,
    /// 1 (default), 2 for double-click, 3 for triple-click.
    pub count: Option<u8>,
    /// Modifiers held during the click, e.g. ["cmd"] or ["shift"].
    #[serde(default)]
    pub modifiers: Vec<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct DragArgs {
    pub from_x: f64,
    pub from_y: f64,
    pub to_x: f64,
    pub to_y: f64,
    pub display: Option<u32>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct ScrollArgs {
    pub x: f64,
    pub y: f64,
    pub display: Option<u32>,
    /// Horizontal lines; positive scrolls right.
    #[serde(default)]
    pub dx: i32,
    /// Vertical lines; positive scrolls down.
    #[serde(default)]
    pub dy: i32,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct TextArgs {
    pub text: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct KeyArgs {
    /// A key with optional modifiers, e.g. "return", "cmd+c", "cmd+shift+t", "escape".
    pub keys: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct AppArgs {
    /// App name (e.g. "Safari") or bundle id (e.g. "com.apple.Safari").
    pub app: String,
}

#[derive(Deserialize, schemars::JsonSchema, Default)]
pub struct WindowsArgs {
    /// Only windows of this app name.
    pub app: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct OpenArgs {
    /// A URL, a file path, or an app name/path.
    pub target: String,
}

impl Tools {
    pub fn new(state: Arc<AppState>, desktop: Arc<dyn Desktop>) -> Self {
        Self { state, desktop }
    }

    /// Run a desktop call on a blocking thread. Connections stay open in Stop, so
    /// this checks again: no call starts, and no result is returned, after Stop.
    async fn run<T: Send + 'static>(
        &self,
        f: impl FnOnce(&dyn Desktop) -> anyhow::Result<T> + Send + 'static,
    ) -> Result<anyhow::Result<T>, ErrorData> {
        let (state, desktop) = (self.state.clone(), self.desktop.clone());
        tokio::task::spawn_blocking(move || {
            anyhow::ensure!(state.enabled(), STOPPED);
            let result = f(desktop.as_ref());
            anyhow::ensure!(state.enabled(), STOPPED);
            result
        })
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))
    }

    /// Common start of every tool: record the call, refuse if stopped, and for
    /// input tools refuse while the user is using the mouse or keyboard.
    fn begin(&self, what: String, input: bool) -> Option<ToolResult> {
        self.state.touch();
        if !self.state.enabled() {
            self.state.activity.record(format!("refused: {what}"));
            return Some(fail(STOPPED));
        }
        self.state.activity.record(what);
        if input && let Some(rem) = self.state.user_active_remaining() {
            return Some(fail(format!(
                "user is active (using mouse/keyboard); retry in {}s",
                rem.as_secs() + 1
            )));
        }
        None
    }

    async fn display(&self, id: Option<u32>) -> Result<Result<Display, String>, ErrorData> {
        let displays = match self.run(|d| d.displays()).await? {
            Ok(ds) => ds,
            Err(e) => return Ok(Err(e.to_string())),
        };
        let found = match id {
            Some(id) => displays.into_iter().find(|d| d.id == id),
            None => displays.into_iter().find(|d| d.main),
        };
        Ok(found
            .ok_or_else(|| format!("no display {}", id.map_or("main".into(), |i| i.to_string()))))
    }

    /// Resolve image coordinates on a display to a global point, checking bounds.
    async fn point(
        &self,
        display: Option<u32>,
        x: f64,
        y: f64,
    ) -> Result<Result<crate::desktop::Point, String>, ErrorData> {
        let d = match self.display(display).await? {
            Ok(d) => d,
            Err(e) => return Ok(Err(e)),
        };
        let (w, h) = geometry::image_size(&d);
        if !(0.0..=w as f64).contains(&x) || !(0.0..=h as f64).contains(&y) {
            return Ok(Err(format!(
                "({x}, {y}) is outside the {w}x{h} screenshot of display {}",
                d.id
            )));
        }
        Ok(Ok(geometry::to_global(&d, x, y)))
    }

    fn done(r: anyhow::Result<()>) -> ToolResult {
        match r {
            Ok(()) => ok(),
            Err(e) => fail(e.to_string()),
        }
    }
}

macro_rules! tri {
    ($e:expr) => {
        match $e {
            Ok(v) => v,
            Err(msg) => return fail(msg),
        }
    };
}

#[tool_router]
impl Tools {
    #[tool(
        description = "List displays with id, size in points, pixel size, screenshot size and which is main."
    )]
    async fn list_displays(&self) -> ToolResult {
        if let Some(r) = self.begin("list_displays".into(), false) {
            return r;
        }
        let ds = tri!(self.run(|d| d.displays()).await?.map_err(|e| e.to_string()));
        let list: Vec<_> = ds
            .iter()
            .map(|d| {
                let (w, h) = geometry::image_size(d);
                json!({"id": d.id, "main": d.main, "points": [d.width, d.height],
                       "pixels": [d.pixel_width, d.pixel_height], "screenshot_size": [w, h]})
            })
            .collect();
        ok_json(json!(list))
    }

    #[tool(
        description = "Capture a display. Returns the image; all other tools take x/y in this image's pixels."
    )]
    async fn screenshot(&self, Parameters(a): Parameters<ScreenshotArgs>) -> ToolResult {
        if let Some(r) = self.begin("screenshot".into(), false) {
            return r;
        }
        let d = tri!(self.display(a.display).await?);
        let png = matches!(a.format.as_deref(), Some("png"));
        let (w, h) = geometry::image_size(&d);
        let id = d.id;
        let encoded = tri!(
            self.run(move |desk| {
                let img = desk.capture(id, w, h)?;
                let mut buf = Cursor::new(Vec::new());
                if png {
                    img.write_to(&mut buf, ImageFormat::Png)?;
                } else {
                    image::DynamicImage::ImageRgba8(img)
                        .to_rgb8()
                        .write_to(&mut buf, ImageFormat::Jpeg)?;
                }
                Ok(base64::engine::general_purpose::STANDARD.encode(buf.into_inner()))
            })
            .await?
            .map_err(|e| e.to_string())
        );
        let mime = if png { "image/png" } else { "image/jpeg" };
        Ok(CallToolResult::success(vec![
            ContentBlock::image(encoded, mime),
            ContentBlock::text(json!({"display": id, "width": w, "height": h}).to_string()),
        ]))
    }

    #[tool(description = "Current mouse position, in screenshot pixels of the display it is on.")]
    async fn cursor_position(&self) -> ToolResult {
        if let Some(r) = self.begin("cursor_position".into(), false) {
            return r;
        }
        let (p, ds) = tri!(
            self.run(|d| Ok((d.cursor()?, d.displays()?)))
                .await?
                .map_err(|e| e.to_string())
        );
        let Some(d) = ds.iter().find(|d| geometry::contains(d, p)) else {
            return fail("cursor is not on any display");
        };
        let (x, y) = geometry::to_image(d, p);
        ok_json(json!({"x": x.round(), "y": y.round(), "display": d.id}))
    }

    #[tool(description = "Move the mouse to (x, y).")]
    async fn mouse_move(&self, Parameters(a): Parameters<MoveArgs>) -> ToolResult {
        if let Some(r) = self.begin(format!("mouse_move {},{}", a.x, a.y), true) {
            return r;
        }
        let p = tri!(self.point(a.display, a.x, a.y).await?);
        Self::done(self.run(move |d| d.mouse_move(p)).await?)
    }

    #[tool(
        description = "Click at (x, y). Supports right/middle button, double/triple click and held modifiers."
    )]
    async fn mouse_click(&self, Parameters(a): Parameters<ClickArgs>) -> ToolResult {
        let count = a.count.unwrap_or(1).clamp(1, 3);
        if let Some(r) = self.begin(
            format!("mouse_click {:?} x{count} at {},{}", a.button, a.x, a.y),
            true,
        ) {
            return r;
        }
        let mut mods = Vec::new();
        for m in &a.modifiers {
            mods.push(tri!(
                Modifier::parse(&m.to_lowercase()).ok_or(format!("unknown modifier '{m}'"))
            ));
        }
        let p = tri!(self.point(a.display, a.x, a.y).await?);
        let button = a.button;
        Self::done(
            self.run(move |d| d.mouse_click(p, button, count, &mods))
                .await?,
        )
    }

    #[tool(description = "Drag with the left button from (from_x, from_y) to (to_x, to_y).")]
    async fn mouse_drag(&self, Parameters(a): Parameters<DragArgs>) -> ToolResult {
        if let Some(r) = self.begin(
            format!(
                "mouse_drag {},{} -> {},{}",
                a.from_x, a.from_y, a.to_x, a.to_y
            ),
            true,
        ) {
            return r;
        }
        let from = tri!(self.point(a.display, a.from_x, a.from_y).await?);
        let to = tri!(self.point(a.display, a.to_x, a.to_y).await?);
        Self::done(self.run(move |d| d.mouse_drag(from, to)).await?)
    }

    #[tool(description = "Scroll at (x, y) by dx/dy lines (positive dy scrolls down).")]
    async fn scroll(&self, Parameters(a): Parameters<ScrollArgs>) -> ToolResult {
        if let Some(r) = self.begin(format!("scroll {},{} by {},{}", a.x, a.y, a.dx, a.dy), true) {
            return r;
        }
        let p = tri!(self.point(a.display, a.x, a.y).await?);
        let (dx, dy) = (a.dx.clamp(-100, 100), a.dy.clamp(-100, 100));
        Self::done(self.run(move |d| d.scroll(p, dx, dy)).await?)
    }

    #[tool(
        description = "Type text into the focused element (any characters; newlines press Return)."
    )]
    async fn type_text(&self, Parameters(a): Parameters<TextArgs>) -> ToolResult {
        // Never log what is typed, only how much.
        if let Some(r) = self.begin(
            format!("type_text ({} chars)", a.text.chars().count()),
            true,
        ) {
            return r;
        }
        Self::done(self.run(move |d| d.type_text(&a.text)).await?)
    }

    #[tool(
        description = "Press a key or shortcut, e.g. \"return\", \"escape\", \"cmd+c\", \"cmd+shift+t\"."
    )]
    async fn key_press(&self, Parameters(a): Parameters<KeyArgs>) -> ToolResult {
        if let Some(r) = self.begin(format!("key_press {}", a.keys), true) {
            return r;
        }
        let combo = tri!(KeyCombo::parse(&a.keys).map_err(|e| e.to_string()));
        Self::done(self.run(move |d| d.key_press(&combo)).await?)
    }

    #[tool(description = "List running apps (name, bundle id, pid, active).")]
    async fn list_apps(&self) -> ToolResult {
        if let Some(r) = self.begin("list_apps".into(), false) {
            return r;
        }
        let apps = tri!(
            self.run(|d| d.list_apps())
                .await?
                .map_err(|e| e.to_string())
        );
        ok_json(json!(apps))
    }

    #[tool(description = "Bring an app to the front (launches it if needed).")]
    async fn activate_app(&self, Parameters(a): Parameters<AppArgs>) -> ToolResult {
        if let Some(r) = self.begin(format!("activate_app {}", log_target(&a.app)), true) {
            return r;
        }
        Self::done(self.run(move |d| d.activate_app(&a.app)).await?)
    }

    #[tool(
        description = "List on-screen windows (app, title, bounds in screenshot pixels of their display)."
    )]
    async fn list_windows(&self, Parameters(a): Parameters<WindowsArgs>) -> ToolResult {
        if let Some(r) = self.begin("list_windows".into(), false) {
            return r;
        }
        let (wins, ds) = tri!(
            self.run(move |d| Ok((d.list_windows(a.app.as_deref())?, d.displays()?)))
                .await?
                .map_err(|e| e.to_string())
        );
        let list: Vec<_> = wins
            .iter()
            .map(|w| {
                let tl = crate::desktop::Point { x: w.x, y: w.y };
                let mut v = json!({"app": w.app, "pid": w.pid, "title": w.title});
                if let Some(d) = ds.iter().find(|d| geometry::contains(d, tl)) {
                    let (x, y) = geometry::to_image(d, tl);
                    let (x2, y2) = geometry::to_image(
                        d,
                        crate::desktop::Point {
                            x: w.x + w.width,
                            y: w.y + w.height,
                        },
                    );
                    v["display"] = json!(d.id);
                    v["bounds"] = json!([x.round(), y.round(), (x2 - x).round(), (y2 - y).round()]);
                }
                v
            })
            .collect();
        ok_json(json!(list))
    }

    #[tool(description = "Open a URL, a file, or an app.")]
    async fn open(&self, Parameters(a): Parameters<OpenArgs>) -> ToolResult {
        if let Some(r) = self.begin(format!("open {}", log_target(&a.target)), true) {
            return r;
        }
        Self::done(self.run(move |d| d.open(&a.target)).await?)
    }

    #[tool(description = "Read the clipboard as text.")]
    async fn clipboard_get(&self) -> ToolResult {
        if let Some(r) = self.begin("clipboard_get".into(), false) {
            return r;
        }
        let text = tri!(
            self.run(|d| d.clipboard_get())
                .await?
                .map_err(|e| e.to_string())
        );
        Ok(CallToolResult::success(vec![ContentBlock::text(text)]))
    }

    #[tool(description = "Put text on the clipboard.")]
    async fn clipboard_set(&self, Parameters(a): Parameters<TextArgs>) -> ToolResult {
        if let Some(r) = self.begin(
            format!("clipboard_set ({} chars)", a.text.chars().count()),
            false,
        ) {
            return r;
        }
        Self::done(self.run(move |d| d.clipboard_set(&a.text)).await?)
    }
}

#[tool_handler]
impl ServerHandler for Tools {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("mcpui", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::activity::Activity;
    use crate::fake::FakeDesktop;

    #[tokio::test]
    async fn stop_during_a_call_drops_its_result() {
        let state = Arc::new(AppState::new(Activity::new(None)));
        state.set_enabled(true);
        let tools = Tools::new(state.clone(), Arc::new(FakeDesktop::default()));
        let s = state.clone();
        let r = tools.run(move |_| {
            s.set_enabled(false);
            Ok("screen contents")
        });
        assert_eq!(r.await.unwrap().unwrap_err().to_string(), STOPPED);

        // A call that passed `begin` just before Stop never reaches the desktop.
        let r = tools.run(|_| -> anyhow::Result<()> { panic!("ran after stop") });
        assert_eq!(r.await.unwrap().unwrap_err().to_string(), STOPPED);
    }

    #[test]
    fn log_target_keeps_only_scheme_and_host_of_urls() {
        let cases = [
            (
                "https://example.com/reset?token=abc#x",
                "https://example.com",
            ),
            (
                "https://user:pass@example.com:8443/p",
                "https://example.com:8443",
            ),
            ("https://a@b@example.com", "https://example.com"),
            ("http://example.com?q=secret", "http://example.com"),
            ("file:///Users/me/secret.txt", "file://"),
            ("x-app://", "x-app://"),
            ("/tmp/a?token=x://b", "<redacted>"),
            ("://host/path", "<redacted>"),
            ("Safari", "Safari"),
            ("com.apple.Safari", "com.apple.Safari"),
            (
                "/Users/me/Documents/report.pdf",
                "/Users/me/Documents/report.pdf",
            ),
        ];
        for (input, want) in cases {
            assert_eq!(log_target(input), want, "input: {input}");
        }
    }
}
