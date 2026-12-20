//! Screenshot sizing and the mapping between screenshot pixels and global points.
//!
//! The screenshot size of a display is a pure function of its size, so tools can
//! map coordinates without a screenshot having been taken first.

use crate::desktop::{Display, Point};

/// Longest edge sent to the model.
pub const MAX_EDGE: f64 = 1568.0;
/// Total pixel budget (about 1.15 megapixels) sent to the model.
pub const MAX_PIXELS: f64 = 1_150_000.0;

/// The screenshot image size for a display: its physical pixels scaled down
/// (never up) to fit both limits.
pub fn image_size(d: &Display) -> (u32, u32) {
    let (w, h) = (d.pixel_width as f64, d.pixel_height as f64);
    let s = (MAX_EDGE / w.max(h))
        .min((MAX_PIXELS / (w * h)).sqrt())
        .min(1.0);
    (
        ((w * s).round() as u32).max(1),
        ((h * s).round() as u32).max(1),
    )
}

/// Screenshot pixel (x, y) on display `d` to a global point.
pub fn to_global(d: &Display, x: f64, y: f64) -> Point {
    let (iw, ih) = image_size(d);
    Point {
        x: d.x + x * d.width / iw as f64,
        y: d.y + y * d.height / ih as f64,
    }
}

/// Global point to screenshot pixel on display `d`.
pub fn to_image(d: &Display, p: Point) -> (f64, f64) {
    let (iw, ih) = image_size(d);
    (
        (p.x - d.x) * iw as f64 / d.width,
        (p.y - d.y) * ih as f64 / d.height,
    )
}

pub fn contains(d: &Display, p: Point) -> bool {
    p.x >= d.x && p.x < d.x + d.width && p.y >= d.y && p.y < d.y + d.height
}

#[cfg(test)]
mod tests {
    use super::*;

    fn retina() -> Display {
        Display {
            id: 1,
            x: 0.0,
            y: 0.0,
            width: 1512.0,
            height: 982.0,
            pixel_width: 3024,
            pixel_height: 1964,
            main: true,
        }
    }

    #[test]
    fn fits_limits() {
        let (w, h) = image_size(&retina());
        assert!(w as f64 <= MAX_EDGE && (w * h) as f64 <= MAX_PIXELS * 1.001);
        let small = Display {
            pixel_width: 800,
            pixel_height: 600,
            ..retina()
        };
        assert_eq!(image_size(&small), (800, 600));
    }

    #[test]
    fn round_trips() {
        let d = Display {
            x: -1512.0,
            ..retina()
        };
        let (iw, ih) = image_size(&d);
        let p = to_global(&d, iw as f64, ih as f64);
        assert!((p.x - 0.0).abs() < 1e-9 && (p.y - 982.0).abs() < 1e-9);
        let (x, y) = to_image(&d, to_global(&d, 100.0, 50.0));
        assert!((x - 100.0).abs() < 1e-9 && (y - 50.0).abs() < 1e-9);
    }
}
