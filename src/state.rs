//! State shared between the menu (main thread), the MCP server and the takeover monitor.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::activity::Activity;

/// How long agent input is refused after the user's own input.
pub const TAKEOVER_PAUSE: Duration = Duration::from_secs(3);

/// Whether idle auto-stop should fire: control is running, a limit is set
/// (`None` = disabled), and no tool call came for at least that long.
pub fn idle_expired(running: bool, idle: Duration, limit: Option<Duration>) -> bool {
    running && limit.is_some_and(|limit| idle >= limit)
}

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

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: Duration = Duration::from_secs(60);

    #[test]
    fn idle_expired_fires_at_the_limit() {
        assert!(!idle_expired(
            true,
            15 * MIN - Duration::from_millis(1),
            Some(15 * MIN)
        ));
        assert!(idle_expired(true, 15 * MIN, Some(15 * MIN)));
        assert!(idle_expired(true, 16 * MIN, Some(15 * MIN)));
    }

    #[test]
    fn idle_expired_never_fires_when_stopped_or_disabled() {
        assert!(!idle_expired(false, 60 * MIN, Some(15 * MIN)));
        assert!(!idle_expired(true, 60 * MIN, None));
    }
}
