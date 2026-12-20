//! Accessibility (to post input) and Screen Recording (to capture the screen).

use objc2_application_services::AXIsProcessTrustedWithOptions;
use objc2_core_foundation::CFDictionary;
use objc2_core_graphics::{CGPreflightScreenCaptureAccess, CGRequestScreenCaptureAccess};
use objc2_foundation::{NSDictionary, NSNumber, NSString};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permission {
    Accessibility,
    ScreenRecording,
}

impl Permission {
    pub const ALL: [Permission; 2] = [Permission::Accessibility, Permission::ScreenRecording];

    pub fn label(self) -> &'static str {
        match self {
            Self::Accessibility => "Accessibility",
            Self::ScreenRecording => "Screen Recording",
        }
    }

    pub fn granted(self) -> bool {
        match self {
            Self::Accessibility => ax_trusted(false),
            Self::ScreenRecording => CGPreflightScreenCaptureAccess(),
        }
    }

    /// Show the system prompt (macOS shows each at most once per launch).
    pub fn request(self) {
        match self {
            Self::Accessibility => {
                ax_trusted(true);
            }
            Self::ScreenRecording => {
                CGRequestScreenCaptureAccess();
            }
        }
    }

    /// Open the matching pane of System Settings.
    pub fn open_settings(self) {
        let anchor = match self {
            Self::Accessibility => "Privacy_Accessibility",
            Self::ScreenRecording => "Privacy_ScreenCapture",
        };
        let url = format!("x-apple.systempreferences:com.apple.preference.security?{anchor}");
        let _ = std::process::Command::new("/usr/bin/open").arg(url).spawn();
    }
}

pub fn all_granted() -> bool {
    Permission::ALL.iter().all(|p| p.granted())
}

fn ax_trusted(prompt: bool) -> bool {
    // The value of kAXTrustedCheckOptionPrompt.
    let key = NSString::from_str("AXTrustedCheckOptionPrompt");
    let value = NSNumber::new_bool(prompt);
    let dict = NSDictionary::<NSString, NSNumber>::from_slices(&[&*key], &[&*value]);
    // NSDictionary and CFDictionary are toll-free bridged.
    let cf: &CFDictionary =
        unsafe { &*(&*dict as *const NSDictionary<NSString, NSNumber> as *const CFDictionary) };
    unsafe { AXIsProcessTrustedWithOptions(Some(cf)) }
}
