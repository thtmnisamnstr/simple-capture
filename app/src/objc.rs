//! The few AppKit calls the shell makes itself, through the Objective-C runtime (the app crate
//! has no objc2 dependency).
// Most of this module is window and menu introspection for the debug driver.
#![cfg_attr(not(debug_assertions), allow(dead_code))]

use std::ffi::{CStr, c_void};

type Id = *mut c_void;
type Sel = *mut c_void;

#[link(name = "objc")]
unsafe extern "C" {
    fn sel_registerName(name: *const std::ffi::c_char) -> Sel;
    fn objc_getClass(name: *const std::ffi::c_char) -> Id;
    fn objc_msgSend();
    fn object_getClass(obj: Id) -> Id;
    fn class_getInstanceMethod(cls: Id, name: Sel) -> Id;
    fn class_addMethod(
        cls: Id,
        name: Sel,
        imp: *const c_void,
        types: *const std::ffi::c_char,
    ) -> bool;
    fn method_setImplementation(m: Id, imp: *const c_void) -> *const c_void;
    fn objc_allocateClassPair(superclass: Id, name: *const std::ffi::c_char, extra: usize) -> Id;
    fn objc_registerClassPair(cls: Id);
}

unsafe extern "C" {
    static _dispatch_main_q: c_void;
    fn dispatch_async_f(queue: *const c_void, ctx: *mut c_void, work: extern "C" fn(*mut c_void));
}

fn sel(name: &CStr) -> Sel {
    unsafe { sel_registerName(name.as_ptr()) }
}

unsafe fn send0(obj: Id, name: &CStr) -> Id {
    let f: unsafe extern "C" fn(Id, Sel) -> Id =
        unsafe { std::mem::transmute(objc_msgSend as *const ()) };
    unsafe { f(obj, sel(name)) }
}

/// Shows a window without making it key or activating the app.
///
/// # Safety
/// `ns_window` is a live NSWindow; main thread only.
pub unsafe fn order_front_regardless(ns_window: Id) {
    if !ns_window.is_null() {
        unsafe { send0(ns_window, c"orderFrontRegardless") };
    }
}

/// Closes the status item's menu if it is open. Runs on the main dispatch queue, which AppKit
/// drains during menu tracking.
pub fn cancel_status_item_menu(status_item: usize) {
    extern "C" fn work(ctx: *mut c_void) {
        unsafe {
            let menu = send0(ctx, c"menu");
            if !menu.is_null() {
                send0(menu, c"cancelTracking");
            }
        }
    }
    if status_item == 0 {
        return;
    }
    unsafe {
        dispatch_async_f(
            &raw const _dispatch_main_q,
            status_item as *mut c_void,
            work,
        )
    };
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFArrayGetCount(a: *const c_void) -> isize;
    fn CFArrayGetValueAtIndex(a: *const c_void, i: isize) -> *const c_void;
    fn CFDictionaryGetValue(d: *const c_void, key: *const c_void) -> *const c_void;
    fn CFNumberGetValue(n: *const c_void, kind: isize, out: *mut c_void) -> bool;
    fn CFRelease(cf: *const c_void);
}

#[repr(C)]
#[derive(Default)]
struct CgRect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> *const c_void;
    fn CGRectMakeWithDictionaryRepresentation(d: *const c_void, rect: *mut CgRect) -> bool;
    static kCGWindowNumber: *const c_void;
    static kCGWindowOwnerPID: *const c_void;
    static kCGWindowLayer: *const c_void;
    static kCGWindowBounds: *const c_void;
}

/// An on-screen window of this process, from the window server's list (no permission needed
/// for numbers, layers and bounds).
#[derive(Debug, Clone, serde::Serialize)]
pub struct OwnWindow {
    pub id: u32,
    pub layer: i64,
    /// Global top-left points.
    pub rect_pt: [f64; 4],
}

pub fn own_windows_on_screen() -> Vec<OwnWindow> {
    const ON_SCREEN_ONLY: u32 = 1;
    const SINT64: isize = 4;
    let me = i64::from(std::process::id());
    let mut out = Vec::new();
    unsafe {
        let list = CGWindowListCopyWindowInfo(ON_SCREEN_ONLY, 0);
        if list.is_null() {
            return out;
        }
        let num = |d: *const c_void, key: *const c_void| -> Option<i64> {
            let v = CFDictionaryGetValue(d, key);
            let mut n: i64 = 0;
            (!v.is_null() && CFNumberGetValue(v, SINT64, (&raw mut n).cast())).then_some(n)
        };
        for i in 0..CFArrayGetCount(list) {
            let d = CFArrayGetValueAtIndex(list, i);
            if d.is_null() || num(d, kCGWindowOwnerPID) != Some(me) {
                continue;
            }
            let mut r = CgRect::default();
            let b = CFDictionaryGetValue(d, kCGWindowBounds);
            if b.is_null() || !CGRectMakeWithDictionaryRepresentation(b, &mut r) {
                continue;
            }
            out.push(OwnWindow {
                id: num(d, kCGWindowNumber)
                    .and_then(|n| u32::try_from(n).ok())
                    .unwrap_or(0),
                layer: num(d, kCGWindowLayer).unwrap_or(0),
                rect_pt: [r.x, r.y, r.w, r.h],
            });
        }
        CFRelease(list);
    }
    out
}

/// Shows the system share menu (`NSSharingServicePicker`: AirDrop, Messages, Mail …) for one
/// file or package, under the point `x, y` (top-left points in the window's content, from the
/// web view) of `ns_window`, whose content is `content_height` points tall (ADR-077). The menu
/// appears because the person clicked Share…; nothing here activates the app or makes a window
/// key. The picker is kept alive for the menu's lifetime by leaking one small object per share.
///
/// # Safety
/// `ns_window` is a live NSWindow; main thread only.
pub unsafe fn show_share_picker(ns_window: Id, path: &str, x: f64, y: f64, content_height: f64) {
    let Ok(c_path) = std::ffi::CString::new(path) else {
        return;
    };
    if ns_window.is_null() {
        return;
    }
    unsafe {
        let msg_ptr = objc_msgSend as *const ();
        let send_ptr: unsafe extern "C" fn(Id, Sel, *const std::ffi::c_char) -> Id =
            std::mem::transmute(msg_ptr);
        let send_id: unsafe extern "C" fn(Id, Sel, Id) -> Id = std::mem::transmute(msg_ptr);
        let send_bool: unsafe extern "C" fn(Id, Sel) -> bool = std::mem::transmute(msg_ptr);
        let show: unsafe extern "C" fn(Id, Sel, CgRect, Id, usize) = std::mem::transmute(msg_ptr);

        let string = send_ptr(
            objc_getClass(c"NSString".as_ptr()),
            sel(c"stringWithUTF8String:"),
            c_path.as_ptr(),
        );
        let url = send_id(
            objc_getClass(c"NSURL".as_ptr()),
            sel(c"fileURLWithPath:"),
            string,
        );
        let items = send_id(
            objc_getClass(c"NSArray".as_ptr()),
            sel(c"arrayWithObject:"),
            url,
        );
        let class = objc_getClass(c"NSSharingServicePicker".as_ptr());
        let view = send0(ns_window, c"contentView");
        if url.is_null() || items.is_null() || class.is_null() || view.is_null() {
            return;
        }
        let picker = send_id(send0(class, c"alloc"), sel(c"initWithItems:"), items);
        if picker.is_null() {
            return;
        }
        let flipped = send_bool(view, sel(c"isFlipped"));
        let rect = CgRect {
            x,
            y: if flipped { y } else { content_height - y },
            w: 1.0,
            h: 1.0,
        };
        // NSMinYEdge: below the point in a flipped view, above it otherwise; AppKit moves the
        // menu to fit the screen either way.
        show(
            picker,
            sel(c"showRelativeToRect:ofView:preferredEdge:"),
            rect,
            view,
            1,
        );
    }
}

fn ns_string(s: &str) -> Id {
    let Ok(c) = std::ffi::CString::new(s) else {
        return std::ptr::null_mut();
    };
    unsafe {
        let f: unsafe extern "C" fn(Id, Sel, *const std::ffi::c_char) -> Id =
            std::mem::transmute(objc_msgSend as *const ());
        f(
            objc_getClass(c"NSString".as_ptr()),
            sel(c"stringWithUTF8String:"),
            c.as_ptr(),
        )
    }
}

unsafe fn string_value(obj: Id) -> Option<String> {
    if obj.is_null() {
        return None;
    }
    unsafe {
        let is_kind: unsafe extern "C" fn(Id, Sel, Id) -> bool =
            std::mem::transmute(objc_msgSend as *const ());
        if !is_kind(
            obj,
            sel(c"isKindOfClass:"),
            objc_getClass(c"NSString".as_ptr()),
        ) {
            return None;
        }
        let utf8: unsafe extern "C" fn(Id, Sel) -> *const std::ffi::c_char =
            std::mem::transmute(objc_msgSend as *const ());
        let p = utf8(obj, sel(c"UTF8String"));
        (!p.is_null()).then(|| CStr::from_ptr(p).to_string_lossy().into_owned())
    }
}

/// Makes `kind` the current `NSUserActivity` for Handoff (not search or public indexing), with
/// string `info` as its `userInfo`, and attaches it to `ns_window` (0 for none) so AppKit makes it
/// current again whenever that window becomes key. Returns the retained activity, or 0.
///
/// # Safety
/// Main thread only; `ns_window` is 0 or a live NSWindow.
pub unsafe fn user_activity_start(
    kind: &str,
    title: &str,
    info: &[(&str, String)],
    ns_window: usize,
) -> usize {
    unsafe {
        let msg_ptr = objc_msgSend as *const ();
        let send_id: unsafe extern "C" fn(Id, Sel, Id) -> Id = std::mem::transmute(msg_ptr);
        let send_bool: unsafe extern "C" fn(Id, Sel, bool) = std::mem::transmute(msg_ptr);
        let kind = ns_string(kind);
        let dict = string_dictionary(info);
        if kind.is_null() || dict.is_null() {
            return 0;
        }
        let class = objc_getClass(c"NSUserActivity".as_ptr());
        let activity = send_id(send0(class, c"alloc"), sel(c"initWithActivityType:"), kind);
        if activity.is_null() {
            return 0;
        }
        let title = ns_string(title);
        if !title.is_null() {
            send_id(activity, sel(c"setTitle:"), title);
        }
        send_id(activity, sel(c"setUserInfo:"), dict);
        send_bool(activity, sel(c"setEligibleForHandoff:"), true);
        send_bool(activity, sel(c"setEligibleForSearch:"), false);
        send_bool(activity, sel(c"setEligibleForPublicIndexing:"), false);
        if ns_window != 0 {
            send_id(ns_window as Id, sel(c"setUserActivity:"), activity);
        }
        send0(activity, c"becomeCurrent");
        activity as usize
    }
}

unsafe fn string_dictionary(info: &[(&str, String)]) -> Id {
    unsafe {
        let send_2: unsafe extern "C" fn(Id, Sel, Id, Id) =
            std::mem::transmute(objc_msgSend as *const ());
        let dict = send0(
            objc_getClass(c"NSMutableDictionary".as_ptr()),
            c"dictionary",
        );
        if dict.is_null() {
            return dict;
        }
        for (k, v) in info {
            let (k, v) = (ns_string(k), ns_string(v));
            if !k.is_null() && !v.is_null() {
                send_2(dict, sel(c"setObject:forKey:"), v, k);
            }
        }
        dict
    }
}

/// # Safety
/// Main thread only; `activity` came from [`user_activity_start`] and was not stopped.
pub unsafe fn user_activity_update(activity: usize, info: &[(&str, String)]) {
    unsafe {
        let msg_ptr = objc_msgSend as *const ();
        let send_id: unsafe extern "C" fn(Id, Sel, Id) = std::mem::transmute(msg_ptr);
        let send_bool: unsafe extern "C" fn(Id, Sel, bool) = std::mem::transmute(msg_ptr);
        let dict = string_dictionary(info);
        if activity != 0 && !dict.is_null() {
            send_id(activity as Id, sel(c"setUserInfo:"), dict);
            send_bool(activity as Id, sel(c"setNeedsSave:"), true);
        }
    }
}

/// Ends an activity from [`user_activity_start`] and releases it.
///
/// # Safety
/// Main thread only; `activity` came from [`user_activity_start`] and is stopped once.
pub unsafe fn user_activity_stop(activity: usize, ns_window: usize) {
    if activity == 0 {
        return;
    }
    unsafe {
        let send_id: unsafe extern "C" fn(Id, Sel, Id) -> Id =
            std::mem::transmute(objc_msgSend as *const ());
        if ns_window != 0 && send0(ns_window as Id, c"userActivity") == activity as Id {
            send_id(
                ns_window as Id,
                sel(c"setUserActivity:"),
                std::ptr::null_mut(),
            );
        }
        send0(activity as Id, c"invalidate");
        send0(activity as Id, c"release");
    }
}

pub type ContinueHandler = fn(&str, Vec<(String, String)>) -> bool;

static CONTINUE_HANDLER: std::sync::OnceLock<ContinueHandler> = std::sync::OnceLock::new();
static CONTINUE_ORIGINAL: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

extern "C" fn continue_user_activity(
    this: Id,
    cmd: Sel,
    app: Id,
    activity: Id,
    handler: Id,
) -> bool {
    let ours = std::panic::catch_unwind(|| unsafe {
        let kind = string_value(send0(activity, c"activityType"))?;
        let mut info = Vec::new();
        let dict = send0(activity, c"userInfo");
        if !dict.is_null() {
            let keys = send0(dict, c"allKeys");
            let count: unsafe extern "C" fn(Id, Sel) -> usize =
                std::mem::transmute(objc_msgSend as *const ());
            let at: unsafe extern "C" fn(Id, Sel, usize) -> Id =
                std::mem::transmute(objc_msgSend as *const ());
            let get: unsafe extern "C" fn(Id, Sel, Id) -> Id =
                std::mem::transmute(objc_msgSend as *const ());
            let n = if keys.is_null() {
                0
            } else {
                count(keys, sel(c"count"))
            };
            for i in 0..n {
                let key = at(keys, sel(c"objectAtIndex:"), i);
                if let (Some(k), Some(v)) = (
                    string_value(key),
                    string_value(get(dict, sel(c"objectForKey:"), key)),
                ) {
                    info.push((k, v));
                }
            }
        }
        let handle = CONTINUE_HANDLER.get()?;
        Some(handle(&kind, info))
    });
    if matches!(ours, Ok(Some(true))) {
        return true;
    }
    let original = CONTINUE_ORIGINAL.load(std::sync::atomic::Ordering::SeqCst);
    if original == 0 {
        return false;
    }
    let original: extern "C" fn(Id, Sel, Id, Id, Id) -> bool =
        unsafe { std::mem::transmute(original as *const ()) };
    original(this, cmd, app, activity, handler)
}

/// Routes the app delegate's `application:continueUserActivity:restorationHandler:` to
/// `handler` with the activity type and its string `userInfo`; activities it declines go to the
/// delegate's own implementation (Tauri's handles web links). Installed once.
///
/// # Safety
/// Main thread only, after the app delegate is set.
pub unsafe fn install_continue_hook(handler: ContinueHandler) {
    if CONTINUE_HANDLER.set(handler).is_err() {
        return;
    }
    unsafe {
        let app = send0(
            objc_getClass(c"NSApplication".as_ptr()),
            c"sharedApplication",
        );
        let delegate = if app.is_null() {
            app
        } else {
            send0(app, c"delegate")
        };
        if delegate.is_null() {
            return;
        }
        let class = object_getClass(delegate);
        let name = sel(c"application:continueUserActivity:restorationHandler:");
        let imp = continue_user_activity as *const c_void;
        let method = class_getInstanceMethod(class, name);
        if method.is_null() {
            class_addMethod(class, name, imp, c"B@:@@@?".as_ptr());
        } else {
            let original = method_setImplementation(method, imp);
            CONTINUE_ORIGINAL.store(original as usize, std::sync::atomic::Ordering::SeqCst);
        }
    }
}

/// The keys of the display-only menus' items: `(item, key equivalent, modifier mask)`, the
/// item and string retained for the whole run.
static SHOWN_KEYS: std::sync::Mutex<Vec<(usize, usize, usize)>> = std::sync::Mutex::new(Vec::new());

/// Puts back (`show`) or takes off the keys of the items of `menu` (null: every display-only
/// menu).
unsafe fn show_keys(menu: Id, show: bool) {
    let keys = SHOWN_KEYS.lock().map(|k| k.clone()).unwrap_or_default();
    unsafe {
        let send_id: unsafe extern "C" fn(Id, Sel, Id) -> Id =
            std::mem::transmute(objc_msgSend as *const ());
        let send_mask: unsafe extern "C" fn(Id, Sel, usize) =
            std::mem::transmute(objc_msgSend as *const ());
        let empty = ns_string("");
        for (item, key, mask) in keys {
            let item = item as Id;
            if !menu.is_null() && send0(item, c"menu") != menu {
                continue;
            }
            send_id(
                item,
                sel(c"setKeyEquivalent:"),
                if show { key as Id } else { empty },
            );
            send_mask(
                item,
                sel(c"setKeyEquivalentModifierMask:"),
                if show { mask } else { 0 },
            );
        }
    }
}

extern "C" fn menu_will_open(_: Id, _: Sel, menu: Id) {
    unsafe { show_keys(menu, true) };
}

extern "C" fn menu_did_close(_: Id, _: Sel, menu: Id) {
    unsafe { show_keys(menu, false) };
}

/// Makes the main menu's submenus titled `titles` show their items' keys without taking them
/// (ADR-087). AppKit performs a menu item's key equivalent before the key window sees the key
/// (and a delegate answering NO to `menuHasKeyEquivalent:…` does not stop it), so the items
/// carry their keys only while their menu is open: set in `menuWillOpen:`, taken off in
/// `menuDidClose:`. A click still runs an item; a key press goes on to the key window (the
/// editor's web view), which ignores editor keys while a text field has focus.
///
/// # Safety
/// Main thread only, after the app menu is installed.
pub unsafe fn menus_keys_display_only(titles: &[&str]) {
    unsafe {
        let app = send0(
            objc_getClass(c"NSApplication".as_ptr()),
            c"sharedApplication",
        );
        if !app.is_null() {
            submenus_keys_display_only(send0(app, c"mainMenu"), titles);
        }
    }
}

/// The delegate is never released: NSMenu holds its delegate weakly.
unsafe fn submenus_keys_display_only(menu: Id, titles: &[&str]) {
    static DELEGATE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    if menu.is_null() {
        return;
    }
    unsafe {
        let mut delegate = DELEGATE.load(std::sync::atomic::Ordering::SeqCst) as Id;
        if delegate.is_null() {
            let name = c"SCDisplayOnlyKeysMenuDelegate";
            let mut class = objc_getClass(name.as_ptr());
            if class.is_null() {
                class =
                    objc_allocateClassPair(objc_getClass(c"NSObject".as_ptr()), name.as_ptr(), 0);
                if class.is_null() {
                    return;
                }
                class_addMethod(
                    class,
                    sel(c"menuWillOpen:"),
                    menu_will_open as *const c_void,
                    c"v@:@".as_ptr(),
                );
                class_addMethod(
                    class,
                    sel(c"menuDidClose:"),
                    menu_did_close as *const c_void,
                    c"v@:@".as_ptr(),
                );
                objc_registerClassPair(class);
            }
            delegate = send0(send0(class, c"alloc"), c"init");
            DELEGATE.store(delegate as usize, std::sync::atomic::Ordering::SeqCst);
        }
        let send_id: unsafe extern "C" fn(Id, Sel, Id) -> Id =
            std::mem::transmute(objc_msgSend as *const ());
        let send_at: unsafe extern "C" fn(Id, Sel, isize) -> Id =
            std::mem::transmute(objc_msgSend as *const ());
        let count: unsafe extern "C" fn(Id, Sel) -> isize =
            std::mem::transmute(objc_msgSend as *const ());
        let mask: unsafe extern "C" fn(Id, Sel) -> usize =
            std::mem::transmute(objc_msgSend as *const ());
        for title in titles {
            let holder = send_id(menu, sel(c"itemWithTitle:"), ns_string(title));
            let sub = if holder.is_null() {
                holder
            } else {
                send0(holder, c"submenu")
            };
            if sub.is_null() {
                continue;
            }
            let mut keys = Vec::new();
            for i in 0..count(sub, sel(c"numberOfItems")) {
                let item = send_at(sub, sel(c"itemAtIndex:"), i);
                let key = send0(item, c"keyEquivalent");
                if item.is_null() || key.is_null() || count(key, sel(c"length")) == 0 {
                    continue;
                }
                send0(item, c"retain");
                send0(key, c"retain");
                keys.push((
                    item as usize,
                    key as usize,
                    mask(item, sel(c"keyEquivalentModifierMask")),
                ));
            }
            if let Ok(mut all) = SHOWN_KEYS.lock() {
                all.extend(keys);
            }
            send_id(sub, sel(c"setDelegate:"), delegate);
            show_keys(sub, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe fn new(class: &CStr) -> Id {
        unsafe { send0(send0(objc_getClass(class.as_ptr()), c"alloc"), c"init") }
    }

    /// Adds a submenu titled `title` holding one item whose key is a plain `key` to `bar`;
    /// returns the submenu and the item.
    unsafe fn submenu(bar: Id, title: &str, key: &str) -> (Id, Id) {
        unsafe {
            let send_id: unsafe extern "C" fn(Id, Sel, Id) -> Id =
                std::mem::transmute(objc_msgSend as *const ());
            let send_mask: unsafe extern "C" fn(Id, Sel, usize) =
                std::mem::transmute(objc_msgSend as *const ());
            let sub = new(c"NSMenu");
            let item = new(c"NSMenuItem");
            send_id(item, sel(c"setTitle:"), ns_string("Split at Playhead"));
            send_id(item, sel(c"setKeyEquivalent:"), ns_string(key));
            send_mask(item, sel(c"setKeyEquivalentModifierMask:"), 0);
            send_id(sub, sel(c"addItem:"), item);
            let holder = new(c"NSMenuItem");
            send_id(holder, sel(c"setTitle:"), ns_string(title));
            send_id(holder, sel(c"setSubmenu:"), sub);
            send_id(bar, sel(c"addItem:"), holder);
            (sub, item)
        }
    }

    unsafe fn key(item: Id) -> Option<String> {
        unsafe { string_value(send0(item, c"keyEquivalent")) }
    }

    /// AppKit's key handling needs the main thread, which test threads are not, so this checks
    /// only that the keys come and go with the menu; MANUAL_TEST UX8 checks the key presses.
    #[test]
    fn display_only_menus_carry_their_keys_only_while_open() {
        unsafe {
            let bar = new(c"NSMenu");
            let (_, edit_item) = submenu(bar, "Edit", "e");
            let (timeline, split) = submenu(bar, "Timeline", "s");
            submenus_keys_display_only(bar, &["Timeline"]);
            assert_eq!(
                key(edit_item).as_deref(),
                Some("e"),
                "other menus keep their keys"
            );
            assert_eq!(key(split).as_deref(), Some(""), "closed: no key to take");
            let delegate = send0(timeline, c"delegate");
            assert!(!delegate.is_null());
            let send_id: unsafe extern "C" fn(Id, Sel, Id) -> Id =
                std::mem::transmute(objc_msgSend as *const ());
            send_id(delegate, sel(c"menuWillOpen:"), timeline);
            assert_eq!(key(split).as_deref(), Some("s"), "open: the key shows");
            send_id(delegate, sel(c"menuDidClose:"), timeline);
            assert_eq!(key(split).as_deref(), Some(""));
        }
    }
}
