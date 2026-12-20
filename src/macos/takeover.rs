//! Notice the user's own mouse and keyboard input with a listen-only event tap,
//! so agent input pauses while the user is working. Our own events carry
//! `EVENT_MARKER` and are ignored.

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicPtr, Ordering};
use std::sync::{Arc, OnceLock};

use objc2_core_foundation::{CFMachPort, CFRunLoop, kCFRunLoopCommonModes};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventMask, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
    CGEventTapProxy, CGEventType,
};

use super::EVENT_MARKER;
use crate::state::AppState;

static STATE: OnceLock<Arc<AppState>> = OnceLock::new();
static TAP: AtomicPtr<CFMachPort> = AtomicPtr::new(std::ptr::null_mut());

const WATCHED: [CGEventType; 14] = [
    CGEventType::LeftMouseDown,
    CGEventType::LeftMouseUp,
    CGEventType::RightMouseDown,
    CGEventType::RightMouseUp,
    CGEventType::MouseMoved,
    CGEventType::LeftMouseDragged,
    CGEventType::RightMouseDragged,
    CGEventType::KeyDown,
    CGEventType::KeyUp,
    CGEventType::FlagsChanged,
    CGEventType::ScrollWheel,
    CGEventType::OtherMouseDown,
    CGEventType::OtherMouseUp,
    CGEventType::OtherMouseDragged,
];

unsafe extern "C-unwind" fn on_event(
    _proxy: CGEventTapProxy,
    ty: CGEventType,
    event: NonNull<CGEvent>,
    _info: *mut c_void,
) -> *mut CGEvent {
    if ty == CGEventType::TapDisabledByTimeout || ty == CGEventType::TapDisabledByUserInput {
        let tap = TAP.load(Ordering::SeqCst);
        if !tap.is_null() {
            CGEvent::tap_enable(unsafe { &*tap }, true);
        }
        return event.as_ptr();
    }
    let ev = unsafe { event.as_ref() };
    if CGEvent::integer_value_field(Some(ev), CGEventField::EventSourceUserData) != EVENT_MARKER
        && let Some(state) = STATE.get()
    {
        state.mark_user_active();
    }
    event.as_ptr()
}

/// Start the monitor thread once. Returns false if the tap could not be created
/// (missing permission); call again later.
pub fn start(state: Arc<AppState>) -> bool {
    if !TAP.load(Ordering::SeqCst).is_null() {
        return true;
    }
    let _ = STATE.set(state);
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("takeover".into())
        .spawn(move || {
            let mask: CGEventMask = WATCHED.iter().fold(0, |m, t| m | (1u64 << t.0));
            let tap = unsafe {
                CGEvent::tap_create(
                    CGEventTapLocation::SessionEventTap,
                    CGEventTapPlacement::HeadInsertEventTap,
                    CGEventTapOptions::ListenOnly,
                    mask,
                    Some(on_event),
                    std::ptr::null_mut(),
                )
            };
            let Some(tap) = tap else {
                let _ = tx.send(false);
                return;
            };
            let Some(source) = CFMachPort::new_run_loop_source(None, Some(&tap), 0) else {
                let _ = tx.send(false);
                return;
            };
            let run_loop = CFRunLoop::current().expect("current run loop");
            run_loop.add_source(Some(&source), unsafe { kCFRunLoopCommonModes });
            CGEvent::tap_enable(&tap, true);
            // The tap lives for the rest of the process.
            TAP.store(
                objc2_core_foundation::CFRetained::into_raw(tap).as_ptr(),
                Ordering::SeqCst,
            );
            let _ = tx.send(true);
            CFRunLoop::run();
        })
        .expect("spawn takeover thread");
    let ok = rx.recv().unwrap_or(false);
    if !ok {
        tracing::warn!("takeover monitor unavailable (event tap not permitted)");
    }
    ok
}
