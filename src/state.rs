//! State shared between the menu (main thread), the MCP server and the takeover monitor.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::activity::Activity;

/// How long agent input is refused after the user's own input.
pub const TAKEOVER_PAUSE: Duration = Duration::from_secs(3);

pub struct AppState {
    enabled: AtomicBool,
    last_call: Mutex<Instant>,
    user_active_until: Mutex<Option<Instant>>,
    pub activity: Activity,
}

impl AppState {
    pub fn new(activity: Activity) -> Self {
        Self {
            enabled: AtomicBool::new(false),
            last_call: Mutex::new(Instant::now()),
            user_active_until: Mutex::new(None),
            activity,
        }
    }

    pub fn enabled(&self) -> bool {
        self.enabled.load(Ordering::SeqCst)
    }

    pub fn set_enabled(&self, on: bool) {
        self.enabled.store(on, Ordering::SeqCst);
        if on {
            self.touch();
        }
    }

    /// Record a tool call (for idle auto-stop).
    pub fn touch(&self) {
        *self.last_call.lock().unwrap() = Instant::now();
    }

    pub fn idle_for(&self) -> Duration {
        self.last_call.lock().unwrap().elapsed()
    }

    /// Called by the takeover monitor on physical input.
    pub fn mark_user_active(&self) {
        *self.user_active_until.lock().unwrap() = Some(Instant::now() + TAKEOVER_PAUSE);
    }

    /// Time left before agent input is allowed again, if the user is active.
    pub fn user_active_remaining(&self) -> Option<Duration> {
        let until = (*self.user_active_until.lock().unwrap())?;
        until
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
    }

    /// Whether agent input may be posted right now.
    pub fn input_allowed(&self) -> bool {
        self.enabled() && self.user_active_remaining().is_none()
    }
}
