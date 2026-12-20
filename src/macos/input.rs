//! Mouse and keyboard input via CGEvent. Every event is stamped with
//! `EVENT_MARKER`. Long actions check `allowed()` between steps and always
//! release what they pressed.

use std::thread::sleep;
use std::time::Duration;

use anyhow::{Result, anyhow, bail};
use objc2_core_foundation::{CFRetained, CGPoint};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventSource, CGEventSourceStateID, CGEventTapLocation,
    CGEventType, CGMouseButton, CGScrollEventUnit,
};

use super::EVENT_MARKER;
use crate::desktop::{Button, Point};
use crate::keys::{Key, KeyCombo, Modifier};

const STEP: Duration = Duration::from_millis(12);

fn source() -> Option<CFRetained<CGEventSource>> {
    CGEventSource::new(CGEventSourceStateID::HIDSystemState)
}

fn post(ev: &CFRetained<CGEvent>) {
    CGEvent::set_integer_value_field(Some(ev), CGEventField::EventSourceUserData, EVENT_MARKER);
    CGEvent::post(CGEventTapLocation::HIDEventTap, Some(ev));
}

fn cg(p: Point) -> CGPoint {
    CGPoint { x: p.x, y: p.y }
}

fn mouse_event(ty: CGEventType, p: Point, button: CGMouseButton) -> Result<CFRetained<CGEvent>> {
    CGEvent::new_mouse_event(source().as_deref(), ty, cg(p), button)
        .ok_or_else(|| anyhow!("cannot create mouse event"))
}

fn flags(mods: &[Modifier]) -> CGEventFlags {
    mods.iter().fold(CGEventFlags::empty(), |f, m| {
        f | match m {
            Modifier::Cmd => CGEventFlags::MaskCommand,
            Modifier::Shift => CGEventFlags::MaskShift,
            Modifier::Option => CGEventFlags::MaskAlternate,
            Modifier::Control => CGEventFlags::MaskControl,
            Modifier::Fn => CGEventFlags::MaskSecondaryFn,
        }
    })
}

pub fn cursor() -> Result<Point> {
    let ev = CGEvent::new(None).ok_or_else(|| anyhow!("cannot read cursor"))?;
    let p = CGEvent::location(Some(&ev));
    Ok(Point { x: p.x, y: p.y })
}

pub fn mouse_move(to: Point) -> Result<()> {
    post(&mouse_event(
        CGEventType::MouseMoved,
        to,
        CGMouseButton::Left,
    )?);
    sleep(STEP);
    Ok(())
}

pub fn mouse_click(at: Point, button: Button, count: u8, mods: &[Modifier]) -> Result<()> {
    let (down, up, b) = match button {
        Button::Left => (
            CGEventType::LeftMouseDown,
            CGEventType::LeftMouseUp,
            CGMouseButton::Left,
        ),
        Button::Right => (
            CGEventType::RightMouseDown,
            CGEventType::RightMouseUp,
            CGMouseButton::Right,
        ),
        Button::Middle => (
            CGEventType::OtherMouseDown,
            CGEventType::OtherMouseUp,
            CGMouseButton::Center,
        ),
    };
    mouse_move(at)?;
    sleep(STEP * 2);
    let f = flags(mods);
    for click in 1..=count as i64 {
        for ty in [down, up] {
            let ev = mouse_event(ty, at, b)?;
            CGEvent::set_integer_value_field(Some(&ev), CGEventField::MouseEventClickState, click);
            CGEvent::set_flags(Some(&ev), f);
            post(&ev);
            sleep(STEP);
        }
    }
    Ok(())
}

pub fn mouse_drag(from: Point, to: Point, allowed: &dyn Fn() -> bool) -> Result<()> {
    mouse_move(from)?;
    post(&mouse_event(
        CGEventType::LeftMouseDown,
        from,
        CGMouseButton::Left,
    )?);
    sleep(STEP * 4);
    let steps = 24;
    let mut last = from;
    let mut interrupted = false;
    for i in 1..=steps {
        if !allowed() {
            interrupted = true;
            break;
        }
        let t = i as f64 / steps as f64;
        last = Point {
            x: from.x + (to.x - from.x) * t,
            y: from.y + (to.y - from.y) * t,
        };
        post(&mouse_event(
            CGEventType::LeftMouseDragged,
            last,
            CGMouseButton::Left,
        )?);
        sleep(STEP);
    }
    // Always let go of the button.
    post(&mouse_event(
        CGEventType::LeftMouseUp,
        last,
        CGMouseButton::Left,
    )?);
    if interrupted {
        bail!("interrupted: control stopped or user took over");
    }
    Ok(())
}

pub fn scroll(at: Point, dx: i32, dy: i32) -> Result<()> {
    mouse_move(at)?;
    // CG: positive wheel1 scrolls up, positive wheel2 scrolls left.
    let ev = CGEvent::new_scroll_wheel_event2(
        source().as_deref(),
        CGScrollEventUnit::Line,
        2,
        -dy,
        -dx,
        0,
    )
    .ok_or_else(|| anyhow!("cannot create scroll event"))?;
    post(&ev);
    sleep(STEP);
    Ok(())
}

fn key_event(code: u16, down: bool, f: CGEventFlags) -> Result<CFRetained<CGEvent>> {
    let ev = CGEvent::new_keyboard_event(source().as_deref(), code, down)
        .ok_or_else(|| anyhow!("cannot create key event"))?;
    CGEvent::set_flags(Some(&ev), f);
    Ok(ev)
}

fn tap_key(code: u16, f: CGEventFlags) -> Result<()> {
    post(&key_event(code, true, f)?);
    sleep(STEP);
    post(&key_event(code, false, f)?);
    sleep(STEP);
    Ok(())
}

pub fn type_text(text: &str, allowed: &dyn Fn() -> bool) -> Result<()> {
    let mut buf: Vec<u16> = Vec::new();
    let flush = |buf: &mut Vec<u16>| -> Result<()> {
        // Keyboard events carry at most ~20 UTF-16 units each.
        for chunk in buf.chunks(16) {
            for down in [true, false] {
                let ev = key_event(0, down, CGEventFlags::empty())?;
                unsafe {
                    CGEvent::keyboard_set_unicode_string(
                        Some(&ev),
                        chunk.len() as _,
                        chunk.as_ptr(),
                    )
                };
                post(&ev);
            }
            sleep(STEP);
        }
        buf.clear();
        Ok(())
    };
    for c in text.chars() {
        if !allowed() {
            bail!("interrupted: control stopped or user took over");
        }
        match c {
            '\n' => {
                flush(&mut buf)?;
                tap_key(keycode_named("return").unwrap(), CGEventFlags::empty())?;
            }
            '\t' => {
                flush(&mut buf)?;
                tap_key(keycode_named("tab").unwrap(), CGEventFlags::empty())?;
            }
            '\r' => {}
            c => {
                let mut units = [0u16; 2];
                buf.extend_from_slice(c.encode_utf16(&mut units));
                if buf.len() >= 16 {
                    flush(&mut buf)?;
                }
            }
        }
    }
    flush(&mut buf)
}

fn modifier_code(m: Modifier) -> u16 {
    match m {
        Modifier::Cmd => 55,
        Modifier::Shift => 56,
        Modifier::Option => 58,
        Modifier::Control => 59,
        Modifier::Fn => 63,
    }
}

pub fn key_press(combo: &KeyCombo) -> Result<()> {
    let code = match combo.key {
        Key::Named(n) => keycode_named(n),
        Key::Char(c) => keycode_char(c),
    }
    .ok_or_else(|| anyhow!("no key for {:?}; use type_text for characters", combo.key))?;
    // Press modifiers one by one, then the key, then release in reverse.
    let mut held = Vec::new();
    let result = (|| -> Result<()> {
        for &m in &combo.modifiers {
            held.push(m);
            post(&key_event(modifier_code(m), true, flags(&held))?);
            sleep(STEP);
        }
        tap_key(code, flags(&held))
    })();
    while let Some(m) = held.pop() {
        if let Ok(ev) = key_event(modifier_code(m), false, flags(&held)) {
            post(&ev);
            sleep(STEP);
        }
    }
    result
}

/// Release modifier keys and mouse buttons that are still down.
pub fn release_all() {
    for m in [
        Modifier::Cmd,
        Modifier::Shift,
        Modifier::Option,
        Modifier::Control,
    ] {
        if let Ok(ev) = key_event(modifier_code(m), false, CGEventFlags::empty()) {
            post(&ev);
        }
    }
    let Ok(at) = cursor() else { return };
    for (b, up) in [
        (CGMouseButton::Left, CGEventType::LeftMouseUp),
        (CGMouseButton::Right, CGEventType::RightMouseUp),
        (CGMouseButton::Center, CGEventType::OtherMouseUp),
    ] {
        if CGEventSource::button_state(CGEventSourceStateID::HIDSystemState, b)
            && let Ok(ev) = mouse_event(up, at, b)
        {
            post(&ev);
        }
    }
}

/// US-ANSI virtual key codes (physical positions).
fn keycode_named(name: &str) -> Option<u16> {
    Some(match name {
        "return" => 36,
        "tab" => 48,
        "space" => 49,
        "delete" => 51,
        "escape" => 53,
        "forwarddelete" => 117,
        "home" => 115,
        "end" => 119,
        "pageup" => 116,
        "pagedown" => 121,
        "left" => 123,
        "right" => 124,
        "down" => 125,
        "up" => 126,
        "f1" => 122,
        "f2" => 120,
        "f3" => 99,
        "f4" => 118,
        "f5" => 96,
        "f6" => 97,
        "f7" => 98,
        "f8" => 100,
        "f9" => 101,
        "f10" => 109,
        "f11" => 103,
        "f12" => 111,
        _ => return None,
    })
}

fn keycode_char(c: char) -> Option<u16> {
    Some(match c {
        'a' => 0,
        's' => 1,
        'd' => 2,
        'f' => 3,
        'h' => 4,
        'g' => 5,
        'z' => 6,
        'x' => 7,
        'c' => 8,
        'v' => 9,
        'b' => 11,
        'q' => 12,
        'w' => 13,
        'e' => 14,
        'r' => 15,
        'y' => 16,
        't' => 17,
        '1' => 18,
        '2' => 19,
        '3' => 20,
        '4' => 21,
        '6' => 22,
        '5' => 23,
        '=' => 24,
        '9' => 25,
        '7' => 26,
        '-' => 27,
        '8' => 28,
        '0' => 29,
        ']' => 30,
        'o' => 31,
        'u' => 32,
        '[' => 33,
        'i' => 34,
        'p' => 35,
        'l' => 37,
        'j' => 38,
        '\'' => 39,
        'k' => 40,
        ';' => 41,
        '\\' => 42,
        ',' => 43,
        '/' => 44,
        'n' => 45,
        'm' => 46,
        '.' => 47,
        '`' => 50,
        ' ' => 49,
        _ => return None,
    })
}
