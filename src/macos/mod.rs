//! Everything that talks to macOS.

pub mod app;
mod apps;
mod desktop;
mod icons;
mod input;
mod keychain;
mod login;
mod permissions;
mod screen;
mod takeover;
mod update;

/// Stamped into `kCGEventSourceUserData` of every event we post, so the
/// takeover monitor can tell our events from the user's ("MCPU").
pub const EVENT_MARKER: i64 = 0x4D43_5055;
