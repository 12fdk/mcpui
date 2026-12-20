//! Running apps (NSWorkspace), on-screen windows (CGWindowList), and opening
//! things with /usr/bin/open (no shell).

use std::process::Command;

use anyhow::{Result, bail};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{NSApplicationActivationPolicy, NSWorkspace};
use objc2_core_foundation::CFArray;
use objc2_core_graphics::{CGWindowListCopyWindowInfo, CGWindowListOption};
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString};

use crate::desktop::{AppInfo, WindowInfo};

pub fn list_apps() -> Vec<AppInfo> {
    let ws = NSWorkspace::sharedWorkspace();
    ws.runningApplications()
        .iter()
        .filter(|a| a.activationPolicy() == NSApplicationActivationPolicy::Regular)
        .map(|a| AppInfo {
            name: a.localizedName().map(|s| s.to_string()).unwrap_or_default(),
            bundle_id: a.bundleIdentifier().map(|s| s.to_string()),
            pid: a.processIdentifier(),
            active: a.isActive(),
        })
        .collect()
}

fn open(args: &[&str]) -> Result<()> {
    let out = Command::new("/usr/bin/open").args(args).output()?;
    if !out.status.success() {
        bail!(
            "open failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(())
}

/// Bring an app to the front by bundle id or name, launching it if needed.
pub fn activate_app(app: &str) -> Result<()> {
    let by_bundle = app.contains('.') && !app.contains(' ') && !app.ends_with(".app");
    if by_bundle {
        open(&["-b", app])
    } else {
        open(&["-a", app])
    }
}

/// Open a URL, an existing file, or an app by name.
pub fn open_target(target: &str) -> Result<()> {
    if target.starts_with('-') {
        bail!("invalid target");
    }
    if target.contains("://") || std::path::Path::new(target).exists() {
        open(&[target])
    } else {
        open(&["-a", target])
    }
}

fn get(dict: &NSDictionary<NSString, AnyObject>, key: &str) -> Option<Retained<AnyObject>> {
    dict.objectForKey(&NSString::from_str(key))
}

fn string(dict: &NSDictionary<NSString, AnyObject>, key: &str) -> Option<String> {
    get(dict, key)?
        .downcast::<NSString>()
        .ok()
        .map(|s| s.to_string())
}

fn number(dict: &NSDictionary<NSString, AnyObject>, key: &str) -> Option<f64> {
    get(dict, key)?
        .downcast::<NSNumber>()
        .ok()
        .map(|n| n.doubleValue())
}

/// Normal (layer 0) on-screen windows, front to back.
pub fn list_windows(app: Option<&str>) -> Vec<WindowInfo> {
    let options =
        CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements;
    let Some(list) = CGWindowListCopyWindowInfo(options, 0) else {
        return Vec::new();
    };
    // CFArray of CFDictionary is toll-free bridged to NSArray of NSDictionary.
    let list: &NSArray<AnyObject> =
        unsafe { &*(&*list as *const CFArray as *const NSArray<AnyObject>) };
    let mut out = Vec::new();
    for item in list.iter() {
        let dict: &NSDictionary<NSString, AnyObject> =
            unsafe { &*(Retained::as_ptr(&item) as *const NSDictionary<NSString, AnyObject>) };
        if number(dict, "kCGWindowLayer") != Some(0.0) {
            continue;
        }
        let owner = string(dict, "kCGWindowOwnerName").unwrap_or_default();
        if let Some(filter) = app
            && !owner.eq_ignore_ascii_case(filter)
        {
            continue;
        }
        let Some(bounds) = get(dict, "kCGWindowBounds") else {
            continue;
        };
        let bounds: &NSDictionary<NSString, AnyObject> =
            unsafe { &*(Retained::as_ptr(&bounds) as *const NSDictionary<NSString, AnyObject>) };
        out.push(WindowInfo {
            app: owner,
            pid: number(dict, "kCGWindowOwnerPID").unwrap_or(0.0) as i32,
            title: string(dict, "kCGWindowName").filter(|t| !t.is_empty()),
            x: number(bounds, "X").unwrap_or(0.0),
            y: number(bounds, "Y").unwrap_or(0.0),
            width: number(bounds, "Width").unwrap_or(0.0),
            height: number(bounds, "Height").unwrap_or(0.0),
        });
    }
    out
}
