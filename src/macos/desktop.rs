//! The real `Desktop`, wired to the macOS modules.

use std::sync::Arc;

use anyhow::{Result, anyhow};
use image::RgbaImage;

use super::{apps, input, permissions::Permission, screen};
use crate::desktop::{AppInfo, Button, Desktop, Display, Point, WindowInfo};
use crate::keys::{KeyCombo, Modifier};
use crate::state::AppState;

pub struct MacDesktop {
    state: Arc<AppState>,
}

impl MacDesktop {
    pub fn new(state: Arc<AppState>) -> Self {
        Self { state }
    }

    fn need(p: Permission) -> Result<()> {
        if p.granted() {
            Ok(())
        } else {
            Err(anyhow!("permission missing: {}", p.label()))
        }
    }

    fn allowed(&self) -> impl Fn() -> bool + '_ {
        || self.state.input_allowed()
    }
}

impl Desktop for MacDesktop {
    fn displays(&self) -> Result<Vec<Display>> {
        screen::displays()
    }
    fn capture(&self, display_id: u32, width: u32, height: u32) -> Result<RgbaImage> {
        Self::need(Permission::ScreenRecording)?;
        screen::capture(display_id, width, height)
    }
    fn cursor(&self) -> Result<Point> {
        input::cursor()
    }
    fn mouse_move(&self, to: Point) -> Result<()> {
        Self::need(Permission::Accessibility)?;
        input::mouse_move(to)
    }
    fn mouse_click(
        &self,
        at: Point,
        button: Button,
        count: u8,
        modifiers: &[Modifier],
    ) -> Result<()> {
        Self::need(Permission::Accessibility)?;
        input::mouse_click(at, button, count, modifiers)
    }
    fn mouse_drag(&self, from: Point, to: Point) -> Result<()> {
        Self::need(Permission::Accessibility)?;
        input::mouse_drag(from, to, &self.allowed())
    }
    fn scroll(&self, at: Point, dx: i32, dy: i32) -> Result<()> {
        Self::need(Permission::Accessibility)?;
        input::scroll(at, dx, dy)
    }
    fn type_text(&self, text: &str) -> Result<()> {
        Self::need(Permission::Accessibility)?;
        input::type_text(text, &self.allowed())
    }
    fn key_press(&self, combo: &KeyCombo) -> Result<()> {
        Self::need(Permission::Accessibility)?;
        input::key_press(combo)
    }
    fn release_all(&self) {
        if Permission::Accessibility.granted() {
            input::release_all();
        }
    }
    fn list_apps(&self) -> Result<Vec<AppInfo>> {
        Ok(apps::list_apps())
    }
    fn activate_app(&self, app: &str) -> Result<()> {
        apps::activate_app(app)
    }
    fn list_windows(&self, app: Option<&str>) -> Result<Vec<WindowInfo>> {
        Ok(apps::list_windows(app))
    }
    fn open(&self, target: &str) -> Result<()> {
        apps::open_target(target)
    }
    fn clipboard_get(&self) -> Result<String> {
        Ok(arboard::Clipboard::new()?.get_text()?)
    }
    fn clipboard_set(&self, text: &str) -> Result<()> {
        Ok(arboard::Clipboard::new()?.set_text(text)?)
    }
}
