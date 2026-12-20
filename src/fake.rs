//! A desktop that records calls instead of touching anything. Used by tests and
//! by `--dev` mode on non-macOS hosts to exercise the MCP layer.

use std::sync::Mutex;

use anyhow::Result;
use image::{Rgba, RgbaImage};

use crate::desktop::{AppInfo, Button, Desktop, Display, Point, WindowInfo};
use crate::keys::{KeyCombo, Modifier};

#[derive(Default)]
pub struct FakeDesktop {
    pub calls: Mutex<Vec<String>>,
    clipboard: Mutex<String>,
}

impl FakeDesktop {
    fn log(&self, s: String) {
        self.calls.lock().unwrap().push(s);
    }
}

impl Desktop for FakeDesktop {
    fn displays(&self) -> Result<Vec<Display>> {
        Ok(vec![Display {
            id: 1,
            x: 0.0,
            y: 0.0,
            width: 1512.0,
            height: 982.0,
            pixel_width: 3024,
            pixel_height: 1964,
            main: true,
        }])
    }
    fn capture(&self, _id: u32, width: u32, height: u32) -> Result<RgbaImage> {
        Ok(RgbaImage::from_pixel(
            width,
            height,
            Rgba([40, 40, 48, 255]),
        ))
    }
    fn cursor(&self) -> Result<Point> {
        Ok(Point { x: 100.0, y: 100.0 })
    }
    fn mouse_move(&self, to: Point) -> Result<()> {
        self.log(format!("move {:.0},{:.0}", to.x, to.y));
        Ok(())
    }
    fn mouse_click(
        &self,
        at: Point,
        button: Button,
        count: u8,
        modifiers: &[Modifier],
    ) -> Result<()> {
        self.log(format!(
            "click {button:?} x{count} {modifiers:?} {:.0},{:.0}",
            at.x, at.y
        ));
        Ok(())
    }
    fn mouse_drag(&self, from: Point, to: Point) -> Result<()> {
        self.log(format!(
            "drag {:.0},{:.0} {:.0},{:.0}",
            from.x, from.y, to.x, to.y
        ));
        Ok(())
    }
    fn scroll(&self, at: Point, dx: i32, dy: i32) -> Result<()> {
        self.log(format!("scroll {:.0},{:.0} {dx},{dy}", at.x, at.y));
        Ok(())
    }
    fn type_text(&self, text: &str) -> Result<()> {
        self.log(format!("type {}", text.len()));
        Ok(())
    }
    fn key_press(&self, combo: &KeyCombo) -> Result<()> {
        self.log(format!("key {combo:?}"));
        Ok(())
    }
    fn release_all(&self) {
        self.log("release_all".into());
    }
    fn list_apps(&self) -> Result<Vec<AppInfo>> {
        Ok(vec![AppInfo {
            name: "Finder".into(),
            bundle_id: Some("com.apple.finder".into()),
            pid: 1,
            active: true,
        }])
    }
    fn activate_app(&self, app: &str) -> Result<()> {
        self.log(format!("activate {app}"));
        Ok(())
    }
    fn list_windows(&self, _app: Option<&str>) -> Result<Vec<WindowInfo>> {
        Ok(vec![WindowInfo {
            app: "Finder".into(),
            pid: 1,
            title: Some("Desktop".into()),
            x: 100.0,
            y: 100.0,
            width: 800.0,
            height: 600.0,
        }])
    }
    fn open(&self, target: &str) -> Result<()> {
        self.log(format!("open {target}"));
        Ok(())
    }
    fn clipboard_get(&self) -> Result<String> {
        Ok(self.clipboard.lock().unwrap().clone())
    }
    fn clipboard_set(&self, text: &str) -> Result<()> {
        *self.clipboard.lock().unwrap() = text.into();
        Ok(())
    }
}
