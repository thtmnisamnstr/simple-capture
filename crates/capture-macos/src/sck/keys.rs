use std::any::Any;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;

use objc2_core_foundation::{CFMachPort, CFRunLoop, kCFRunLoopDefaultMode};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventTapLocation, CGEventTapOptions,
    CGEventTapPlacement, CGEventTapProxy, CGEventType, CGPreflightListenEventAccess,
};
use sc_core::keys::{Held, Shortcut};
use sc_platform::{Error, PermissionKind, Result};

type Sink = Box<dyn Fn(Shortcut) + Send>;

struct Watch {
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

pub(super) fn allowed() -> bool {
    CGPreflightListenEventAccess()
}

pub(super) fn watch(on: Sink) -> Result<Box<dyn Any + Send>> {
    crate::tcc::guard("keyboard shortcuts")?;
    if !allowed() {
        return Err(Error::PermissionDenied(PermissionKind::Keyboard));
    }
    // Key names stay empty on every thread until the main one has asked for one.
    super::glue::main_async(|_| {
        typed(0);
    });
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let join = std::thread::Builder::new()
        .name("sc-shortcuts".into())
        .spawn(move || listen(&on, &flag))
        .map_err(|e| Error::Other(format!("keyboard shortcuts: {e}")))?;
    Ok(Box::new(Watch {
        stop,
        join: Some(join),
    }))
}

fn listen(on: &Sink, stop: &AtomicBool) {
    // SAFETY: `on` outlives the tap, which is invalidated before this returns, and `pressed` is
    // only called on this thread, inside `run_in_mode`.
    let tap = unsafe {
        CGEvent::tap_create(
            CGEventTapLocation::SessionEventTap,
            CGEventTapPlacement::HeadInsertEventTap,
            CGEventTapOptions::ListenOnly,
            1 << CGEventType::KeyDown.0,
            Some(pressed),
            std::ptr::from_ref(on).cast_mut().cast(),
        )
    };
    let source = tap
        .as_deref()
        .and_then(|t| CFMachPort::new_run_loop_source(None, Some(t), 0));
    let (Some(tap), Some(source), Some(run)) = (tap, source, CFRunLoop::current()) else {
        tracing::warn!("keyboard shortcuts: no event tap");
        return;
    };
    // SAFETY: a constant of CoreFoundation.
    let mode = unsafe { kCFRunLoopDefaultMode };
    run.add_source(Some(&source), mode);
    while !stop.load(Ordering::Acquire) {
        CFRunLoop::run_in_mode(mode, 0.1, false);
        if !CGEvent::tap_is_enabled(&tap) {
            CGEvent::tap_enable(&tap, true);
        }
    }
    tap.invalidate();
}

unsafe extern "C-unwind" fn pressed(
    _proxy: CGEventTapProxy,
    kind: CGEventType,
    event: NonNull<CGEvent>,
    on: *mut c_void,
) -> *mut CGEvent {
    if kind == CGEventType::KeyDown {
        // SAFETY: the system passes a live event, and `on` is `listen`'s sink.
        let (event, on) = unsafe { (event.as_ref(), &*on.cast::<Sink>()) };
        let field = |f| CGEvent::integer_value_field(Some(event), f);
        if field(CGEventField::KeyboardEventAutorepeat) == 0
            && let Ok(key) = u16::try_from(field(CGEventField::KeyboardEventKeycode))
            && let Some(s) = shortcut(CGEvent::flags(Some(event)), key)
        {
            on(s);
        }
    }
    event.as_ptr()
}

fn shortcut(flags: CGEventFlags, key: u16) -> Option<Shortcut> {
    let held = Held {
        control: flags.contains(CGEventFlags::MaskControl),
        alt: flags.contains(CGEventFlags::MaskAlternate),
        shift: flags.contains(CGEventFlags::MaskShift),
        meta: flags.contains(CGEventFlags::MaskCommand),
    };
    let code = code(key)?;
    Shortcut::new(held, code, None, true)?;
    Shortcut::new(held, code, typed(key), true)
}

/// The character on `key` in the keyboard layout in use.
fn typed(key: u16) -> Option<char> {
    let event = CGEvent::new_keyboard_event(None, key, true)?;
    CGEvent::set_flags(Some(&event), CGEventFlags::empty());
    let (mut n, mut buf) = (0, [0u16; 4]);
    // SAFETY: `n` and `buf` are valid for writes, and `buf` holds the length passed.
    unsafe { CGEvent::keyboard_get_unicode_string(Some(&event), 4, &mut n, buf.as_mut_ptr()) };
    char::decode_utf16(buf.into_iter().take(n as usize))
        .next()?
        .ok()
}

fn code(key: u16) -> Option<&'static str> {
    Some(match key {
        0 => "KeyA",
        1 => "KeyS",
        2 => "KeyD",
        3 => "KeyF",
        4 => "KeyH",
        5 => "KeyG",
        6 => "KeyZ",
        7 => "KeyX",
        8 => "KeyC",
        9 => "KeyV",
        11 => "KeyB",
        12 => "KeyQ",
        13 => "KeyW",
        14 => "KeyE",
        15 => "KeyR",
        16 => "KeyY",
        17 => "KeyT",
        18 => "Digit1",
        19 => "Digit2",
        20 => "Digit3",
        21 => "Digit4",
        22 => "Digit6",
        23 => "Digit5",
        24 => "Equal",
        25 => "Digit9",
        26 => "Digit7",
        27 => "Minus",
        28 => "Digit8",
        29 => "Digit0",
        30 => "BracketRight",
        31 => "KeyO",
        32 => "KeyU",
        33 => "BracketLeft",
        34 => "KeyI",
        35 => "KeyP",
        36 => "Enter",
        37 => "KeyL",
        38 => "KeyJ",
        39 => "Quote",
        40 => "KeyK",
        41 => "Semicolon",
        42 => "Backslash",
        43 => "Comma",
        44 => "Slash",
        45 => "KeyN",
        46 => "KeyM",
        47 => "Period",
        48 => "Tab",
        49 => "Space",
        50 => "Backquote",
        51 => "Backspace",
        53 => "Escape",
        76 => "NumpadEnter",
        96 => "F5",
        97 => "F6",
        98 => "F7",
        99 => "F3",
        100 => "F8",
        101 => "F9",
        103 => "F11",
        109 => "F10",
        111 => "F12",
        115 => "Home",
        116 => "PageUp",
        117 => "Delete",
        118 => "F4",
        119 => "End",
        120 => "F2",
        121 => "PageDown",
        122 => "F1",
        123 => "ArrowLeft",
        124 => "ArrowRight",
        125 => "ArrowDown",
        126 => "ArrowUp",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_press_with_command_is_a_shortcut_and_typing_is_not() {
        let command = CGEventFlags::MaskCommand | CGEventFlags::MaskShift;
        assert_eq!(shortcut(command, 48).expect("tab").shown, "⇧⌘⇥");
        let s = shortcut(command, 1).expect("s");
        assert_eq!(s.keys, "Shift+Super+KeyS");
        assert!(s.shown.chars().count() == 3, "{}", s.shown);
        for flags in [
            CGEventFlags::empty(),
            CGEventFlags::MaskShift,
            CGEventFlags::MaskAlternate,
        ] {
            assert_eq!(shortcut(flags, 1), None);
        }
    }
}
