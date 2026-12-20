//! Displays (CoreGraphics) and screenshots (ScreenCaptureKit, macOS 14+).

use std::sync::mpsc;
use std::time::Duration;

use anyhow::{Result, anyhow, bail};
use block2::RcBlock;
use image::RgbaImage;
use objc2::AnyThread;
use objc2_core_graphics::{
    CGBitmapInfo, CGDataProvider, CGDirectDisplayID, CGDisplayBounds, CGDisplayCopyDisplayMode,
    CGDisplayMode, CGGetActiveDisplayList, CGImage, CGImageAlphaInfo, CGImageByteOrderInfo,
    CGMainDisplayID,
};
use objc2_foundation::NSError;
use objc2_screen_capture_kit::{
    SCContentFilter, SCScreenshotManager, SCShareableContent, SCStreamConfiguration,
};

use crate::desktop::Display;

pub fn displays() -> Result<Vec<Display>> {
    let mut ids = [0 as CGDirectDisplayID; 16];
    let mut count = 0u32;
    let err = unsafe { CGGetActiveDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut count) };
    if err.0 != 0 {
        bail!("CGGetActiveDisplayList failed ({})", err.0);
    }
    let main = CGMainDisplayID();
    Ok(ids[..count as usize]
        .iter()
        .map(|&id| {
            let b = CGDisplayBounds(id);
            let mode = CGDisplayCopyDisplayMode(id);
            let (pw, ph) = match mode.as_deref() {
                Some(m) => (
                    CGDisplayMode::pixel_width(Some(m)),
                    CGDisplayMode::pixel_height(Some(m)),
                ),
                None => (b.size.width as usize, b.size.height as usize),
            };
            Display {
                id,
                x: b.origin.x,
                y: b.origin.y,
                width: b.size.width,
                height: b.size.height,
                pixel_width: pw as u32,
                pixel_height: ph as u32,
                main: id == main,
            }
        })
        .collect())
}

/// Capture a display at `width` x `height`. Runs the two ScreenCaptureKit
/// callbacks (shareable content, then screenshot) and waits for the result.
pub fn capture(display_id: u32, width: u32, height: u32) -> Result<RgbaImage> {
    let (tx, rx) = mpsc::channel::<Result<RgbaImage, String>>();

    let on_content = RcBlock::new(
        move |content: *mut SCShareableContent, error: *mut NSError| {
            let tx = tx.clone();
            let content = match unsafe { content.as_ref() } {
                Some(c) => c,
                None => {
                    let _ = tx.send(Err(ns_error(
                        error,
                        "no shareable content (Screen Recording permission?)",
                    )));
                    return;
                }
            };
            let displays = unsafe { content.displays() };
            let Some(display) = displays
                .iter()
                .find(|d| unsafe { d.displayID() } == display_id)
            else {
                let _ = tx.send(Err(format!("display {display_id} not found")));
                return;
            };
            let filter = unsafe {
                SCContentFilter::initWithDisplay_excludingWindows(
                    SCContentFilter::alloc(),
                    &display,
                    &objc2_foundation::NSArray::new(),
                )
            };
            let config = unsafe { SCStreamConfiguration::new() };
            unsafe {
                config.setWidth(width as usize);
                config.setHeight(height as usize);
                config.setShowsCursor(true);
            }
            let on_image = RcBlock::new(move |image: *mut CGImage, error: *mut NSError| {
                let result = match unsafe { image.as_ref() } {
                    Some(img) => to_rgba(img).map_err(|e| e.to_string()),
                    None => Err(ns_error(error, "screenshot failed")),
                };
                let _ = tx.send(result);
            });
            unsafe {
                SCScreenshotManager::captureImageWithFilter_configuration_completionHandler(
                    &filter,
                    &config,
                    Some(&on_image),
                );
            }
        },
    );
    unsafe { SCShareableContent::getShareableContentWithCompletionHandler(&on_content) };

    rx.recv_timeout(Duration::from_secs(10))
        .map_err(|_| anyhow!("screenshot timed out"))?
        .map_err(|e| anyhow!(e))
}

fn ns_error(error: *mut NSError, fallback: &str) -> String {
    match unsafe { error.as_ref() } {
        Some(e) => format!("{fallback}: {}", e.localizedDescription()),
        None => fallback.to_string(),
    }
}

/// Copy a CGImage (8-bit BGRA or RGBA) into an RgbaImage.
fn to_rgba(img: &CGImage) -> Result<RgbaImage> {
    let w = CGImage::width(Some(img));
    let h = CGImage::height(Some(img));
    let bpr = CGImage::bytes_per_row(Some(img));
    if CGImage::bits_per_pixel(Some(img)) != 32 || CGImage::bits_per_component(Some(img)) != 8 {
        bail!("unsupported pixel format");
    }
    let info = CGImage::bitmap_info(Some(img));
    let alpha = CGImageAlphaInfo(info.bits() & CGBitmapInfo::AlphaInfoMask.bits());
    let alpha_first = matches!(
        alpha,
        CGImageAlphaInfo::First
            | CGImageAlphaInfo::PremultipliedFirst
            | CGImageAlphaInfo::NoneSkipFirst
    );
    let little = info.bits() & 0x7000 == CGImageByteOrderInfo::Order32Little.0;
    let provider = CGImage::data_provider(Some(img)).ok_or_else(|| anyhow!("no image data"))?;
    let data = CGDataProvider::data(Some(&provider)).ok_or_else(|| anyhow!("no image data"))?;
    let bytes = data.to_vec();

    let mut out = RgbaImage::new(w as u32, h as u32);
    for (y, row) in bytes.chunks(bpr).take(h).enumerate() {
        for x in 0..w {
            let p = &row[x * 4..x * 4 + 4];
            // Byte order in memory -> R, G, B.
            let (r, g, b) = match (little, alpha_first) {
                (true, true) => (p[2], p[1], p[0]),   // BGRA
                (true, false) => (p[3], p[2], p[1]),  // ABGR
                (false, true) => (p[1], p[2], p[3]),  // ARGB
                (false, false) => (p[0], p[1], p[2]), // RGBA
            };
            out.put_pixel(x as u32, y as u32, image::Rgba([r, g, b, 255]));
        }
    }
    Ok(out)
}
