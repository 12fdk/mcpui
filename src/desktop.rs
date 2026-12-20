//! The platform boundary. Everything above this trait is plain Rust and runs
//! (and is tested) on any OS; the macOS implementation lives in `crate::macos`.

use anyhow::Result;
use image::RgbaImage;
use serde::Serialize;

use crate::keys::{KeyCombo, Modifier};

/// A display in macOS global coordinates (points, origin top-left of the main display).
#[derive(Debug, Clone, Serialize)]
pub struct Display {
    pub id: u32,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub pixel_width: u32,
    pub pixel_height: u32,
    pub main: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, schemars::JsonSchema, Default)]
#[serde(rename_all = "lowercase")]
pub enum Button {
    #[default]
    Left,
    Right,
    Middle,
}

#[derive(Debug, Clone, Serialize)]
pub struct AppInfo {
    pub name: String,
    pub bundle_id: Option<String>,
    pub pid: i32,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct WindowInfo {
    pub app: String,
    pub pid: i32,
    pub title: Option<String>,
    /// Bounds in global points.
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Everything MCPUI can do to the desktop. Input methods are synchronous and may
/// be slow (they sleep between events); callers run them on a blocking thread.
pub trait Desktop: Send + Sync + 'static {
    fn displays(&self) -> Result<Vec<Display>>;
    /// Capture a display scaled to exactly `width` x `height` pixels.
    fn capture(&self, display_id: u32, width: u32, height: u32) -> Result<RgbaImage>;
    fn cursor(&self) -> Result<Point>;

    fn mouse_move(&self, to: Point) -> Result<()>;
    fn mouse_click(
        &self,
        at: Point,
        button: Button,
        count: u8,
        modifiers: &[Modifier],
    ) -> Result<()>;
    fn mouse_drag(&self, from: Point, to: Point) -> Result<()>;
    fn scroll(&self, at: Point, dx: i32, dy: i32) -> Result<()>;
    fn type_text(&self, text: &str) -> Result<()>;
    fn key_press(&self, combo: &KeyCombo) -> Result<()>;
    /// Release any mouse buttons and modifier keys we may hold. Called on Stop.
    fn release_all(&self);

    fn list_apps(&self) -> Result<Vec<AppInfo>>;
    fn activate_app(&self, name_or_bundle_id: &str) -> Result<()>;
    fn list_windows(&self, app: Option<&str>) -> Result<Vec<WindowInfo>>;
    fn open(&self, target: &str) -> Result<()>;
    fn clipboard_get(&self) -> Result<String>;
    fn clipboard_set(&self, text: &str) -> Result<()>;
}
