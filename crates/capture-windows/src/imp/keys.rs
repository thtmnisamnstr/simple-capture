use std::any::Any;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use sc_core::keys::{Held, Shortcut};
use sc_platform::{Error, Result};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, MAPVK_VK_TO_CHAR, MapVirtualKeyW,
};

const EVERY: Duration = Duration::from_millis(10);
const SHIFT: u16 = 0x10;
const CONTROL: u16 = 0x11;
const ALT: u16 = 0x12;
const RIGHT_ALT: u16 = 0xA5;
const WIN: [u16; 2] = [0x5B, 0x5C];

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

pub(super) fn watch(on: Box<dyn Fn(Shortcut) + Send>) -> Result<Box<dyn Any + Send>> {
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let join = std::thread::Builder::new()
        .name("sc-shortcuts".into())
        .spawn(move || {
            let keys = keys();
            let mut was = vec![true; keys.len()];
            while !flag.load(Ordering::Acquire) {
                for ((vk, code), was) in keys.iter().zip(&mut was) {
                    let now = down(*vk);
                    if now
                        && !std::mem::replace(was, now)
                        && let Some(s) =
                            held(down).and_then(|h| Shortcut::new(h, code, typed(*vk), false))
                    {
                        on(s);
                    }
                    *was = now;
                }
                std::thread::sleep(EVERY);
            }
        })
        .map_err(|e| Error::Other(format!("keyboard shortcuts: {e}")))?;
    Ok(Box::new(Watch {
        stop,
        join: Some(join),
    }))
}

fn down(vk: u16) -> bool {
    // SAFETY: a plain query of one key's state.
    unsafe { GetAsyncKeyState(i32::from(vk)) as u16 & 0x8000 != 0 }
}

/// `None` while AltGr is held: Windows reports it as Ctrl+Alt, but it types characters.
fn held(down: impl Fn(u16) -> bool) -> Option<Held> {
    let h = Held {
        control: down(CONTROL),
        alt: down(ALT),
        shift: down(SHIFT),
        meta: WIN.into_iter().any(&down),
    };
    (!(h.control && down(RIGHT_ALT))).then_some(h)
}

fn typed(vk: u16) -> Option<char> {
    // SAFETY: a plain lookup in the keyboard layout. The top bit marks a dead key.
    let c = unsafe { MapVirtualKeyW(u32::from(vk), MAPVK_VK_TO_CHAR) } & 0x7FFF_FFFF;
    char::from_u32(c).filter(|c| *c != '\0')
}

fn keys() -> Vec<(u16, String)> {
    let named = [
        (0x08, "Backspace"),
        (0x09, "Tab"),
        (0x0D, "Enter"),
        (0x1B, "Escape"),
        (0x20, "Space"),
        (0x21, "PageUp"),
        (0x22, "PageDown"),
        (0x23, "End"),
        (0x24, "Home"),
        (0x25, "ArrowLeft"),
        (0x26, "ArrowUp"),
        (0x27, "ArrowRight"),
        (0x28, "ArrowDown"),
        (0x2E, "Delete"),
        (0xBA, "Semicolon"),
        (0xBB, "Equal"),
        (0xBC, "Comma"),
        (0xBD, "Minus"),
        (0xBE, "Period"),
        (0xBF, "Slash"),
        (0xC0, "Backquote"),
        (0xDB, "BracketLeft"),
        (0xDC, "Backslash"),
        (0xDD, "BracketRight"),
        (0xDE, "Quote"),
    ];
    let letters = (b'A'..=b'Z').map(|c| (u16::from(c), format!("Key{}", char::from(c))));
    let digits = (b'0'..=b'9').map(|c| (u16::from(c), format!("Digit{}", char::from(c))));
    let functions = (1..=12).map(|n| (0x6F + n, format!("F{n}")));
    letters
        .chain(digits)
        .chain(functions)
        .chain(named.map(|(vk, c)| (vk, c.to_string())))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn altgr_types_and_control_does_not() {
        let with = |on: &'static [u16]| held(move |k| on.contains(&k));
        assert_eq!(with(&[CONTROL, ALT, RIGHT_ALT]), None);
        assert!(with(&[ALT, RIGHT_ALT]).is_some_and(|h| h.alt));
        assert!(with(&[CONTROL, SHIFT]).is_some_and(|h| h.control && h.shift && !h.alt));
        assert!(with(&[WIN[1]]).is_some_and(|h| h.meta));
        assert!(keys().iter().any(|k| *k == (0x7B, "F12".to_string())));
        assert_eq!(typed(u16::from(b'1')), Some('1'));
    }
}
