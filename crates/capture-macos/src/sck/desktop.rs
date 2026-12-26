use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{
    NSBitmapImageRep, NSColor, NSColorSampler, NSColorSpace, NSCursor, NSModalResponseOK,
    NSOpenPanel, NSPasteboard, NSPasteboardWriting, NSWorkspace,
};
use objc2_foundation::{NSArray, NSPoint, NSSize, NSString, NSURL};
use sc_platform::{Desktop, Error, LookNow, Pointer, PointerLook, Result, RgbaImage};

#[repr(C)]
#[derive(Clone, Copy)]
struct CgPoint {
    x: f64,
    y: f64,
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventCreate(source: *const std::ffi::c_void) -> *const std::ffi::c_void;
    fn CGEventGetLocation(event: *const std::ffi::c_void) -> CgPoint;
    fn CGEventSourceButtonState(state: i32, button: u32) -> bool;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(cf: *const std::ffi::c_void);
}

/// kCGEventSourceStateCombinedSessionState.
const COMBINED_SESSION: i32 = 0;

use super::glue::main_async;

#[derive(Debug, Default)]
pub struct MacDesktop {
    _priv: (),
}

impl MacDesktop {
    pub fn new() -> MacDesktop {
        MacDesktop::default()
    }
}

/// The pointer's picture at its smallest, which tells looks apart, and at its largest.
fn cursor_images() -> Option<(RgbaImage, NSSize, NSPoint, Retained<NSBitmapImageRep>)> {
    #[allow(deprecated)]
    let cursor = NSCursor::currentSystemCursor()?;
    let image = cursor.image();
    let mut reps: Vec<_> = image
        .representations()
        .iter()
        .filter_map(|r| r.downcast::<NSBitmapImageRep>().ok())
        .filter(|r| r.pixelsWide() > 0 && r.pixelsWide() <= 1024)
        .collect();
    reps.sort_by_key(|r| r.pixelsWide());
    let small = super::stream::cgimage_to_rgba(&*reps.first()?.CGImage()?).ok()?;
    Some((small, image.size(), cursor.hotSpot(), reps.pop()?))
}

fn choose_file(types: &'static [&'static str], done: Box<dyn FnOnce(Option<PathBuf>) + Send>) {
    main_async(move |mtm| {
        let panel = NSOpenPanel::openPanel(mtm);
        panel.setCanChooseFiles(true);
        panel.setCanChooseDirectories(false);
        panel.setAllowsMultipleSelection(false);
        let types: Vec<_> = types.iter().map(|t| NSString::from_str(t)).collect();
        #[allow(deprecated)]
        panel.setAllowedFileTypes(Some(&NSArray::from_retained_slice(&types)));
        let cell = std::sync::Mutex::new(Some(done));
        let p2 = panel.clone();
        let blk = block2::RcBlock::new(move |resp: isize| {
            let path = (resp == NSModalResponseOK)
                .then(|| {
                    p2.URL()
                        .and_then(|u| u.path())
                        .map(|s| PathBuf::from(s.to_string()))
                })
                .flatten();
            if let Some(d) = cell.lock().ok().and_then(|mut c| c.take()) {
                d(path);
            }
        });
        panel.beginWithCompletionHandler(&blk);
    });
}

impl Desktop for MacDesktop {
    fn pointer(&self) -> Result<Pointer> {
        // SAFETY: CGEventCreate(NULL) returns a fresh event we release; the state queries take
        // plain values. None of these need a permission (no event tap).
        unsafe {
            let e = CGEventCreate(std::ptr::null());
            if e.is_null() {
                return Err(Error::Other("pointer: no event".into()));
            }
            let at = CGEventGetLocation(e);
            CFRelease(e);
            let left = CGEventSourceButtonState(COMBINED_SESSION, 0);
            let right = CGEventSourceButtonState(COMBINED_SESSION, 1);
            Ok(Pointer {
                at: sc_geometry::PointF { x: at.x, y: at.y },
                buttons: Some(u8::from(left) | (u8::from(right) << 1)),
            })
        }
    }

    /// Asked each time: Apple says a later macOS will stop answering, and then the pointer has to
    /// stay in the picture.
    fn sees_pointer(&self) -> bool {
        objc2::rc::autoreleasepool(|_| cursor_images().is_some())
    }

    fn pointer_look(&self, last: Option<u64>) -> Result<LookNow> {
        objc2::rc::autoreleasepool(|_| {
            let (small, size, hot, large) =
                cursor_images().ok_or(Error::Unsupported("see the pointer"))?;
            let mut h = std::hash::DefaultHasher::new();
            small.data.hash(&mut h);
            for v in [size.width, size.height, hot.x, hot.y] {
                v.to_bits().hash(&mut h);
            }
            let id = h.finish();
            if last == Some(id) {
                return Ok(LookNow::Same);
            }
            let image = large
                .CGImage()
                .and_then(|i| super::stream::cgimage_to_rgba(&i).ok())
                .unwrap_or(small);
            let point = |x, y| sc_geometry::PointF { x, y };
            Ok(LookNow::New(PointerLook {
                id,
                image,
                size: point(size.width, size.height),
                hot: point(hot.x, hot.y),
            }))
        })
    }

    fn can_watch_shortcuts(&self) -> bool {
        true
    }

    fn watch_shortcuts(
        &self,
        on: Box<dyn Fn(sc_core::keys::Shortcut) + Send>,
    ) -> Result<Box<dyn std::any::Any + Send>> {
        super::keys::watch(on)
    }

    fn trash(&self, path: &Path) -> Result<()> {
        let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
        objc2_foundation::NSFileManager::defaultManager()
            .trashItemAtURL_resultingItemURL_error(&url, None)
            .map_err(|e| Error::Other(format!("move to the Trash: {}", e.localizedDescription())))
    }

    fn reveal(&self, path: &Path) -> Result<()> {
        if !path.exists() {
            return Err(Error::NotFound(path.display().to_string()));
        }
        let p = path.to_string_lossy().into_owned();
        main_async(move |_| {
            let url = NSURL::fileURLWithPath(&NSString::from_str(&p));
            NSWorkspace::sharedWorkspace()
                .activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&[url]));
        });
        Ok(())
    }

    fn choose_image(&self, done: Box<dyn FnOnce(Option<PathBuf>) + Send>) {
        choose_file(&["png", "jpg", "jpeg"], done);
    }

    fn choose_file(
        &self,
        _: &'static str,
        types: &'static [&'static str],
        done: Box<dyn FnOnce(Option<PathBuf>) + Send>,
    ) {
        choose_file(types, done);
    }

    fn choose_folder(&self, done: Box<dyn FnOnce(Option<PathBuf>) + Send>) {
        main_async(move |mtm| {
            let panel = NSOpenPanel::openPanel(mtm);
            panel.setCanChooseFiles(false);
            panel.setCanChooseDirectories(true);
            panel.setCanCreateDirectories(true);
            panel.setAllowsMultipleSelection(false);
            let cell = std::sync::Mutex::new(Some(done));
            let p2 = panel.clone();
            let blk = block2::RcBlock::new(move |resp: isize| {
                let url = (resp == NSModalResponseOK).then(|| p2.URL()).flatten();
                if let Some(u) = &url {
                    crate::workspace::remember_pick(u);
                }
                let path = url
                    .and_then(|u| u.path())
                    .map(|s| PathBuf::from(s.to_string()));
                if let Some(d) = cell.lock().ok().and_then(|mut c| c.take()) {
                    d(path);
                }
            });
            panel.beginWithCompletionHandler(&blk);
        });
    }

    fn copy_file(&self, path: &Path) -> Result<()> {
        if !path.exists() {
            return Err(Error::NotFound(path.display().to_string()));
        }
        let p = path.to_string_lossy().into_owned();
        main_async(move |_| {
            let url = NSURL::fileURLWithPath(&NSString::from_str(&p));
            let pb = NSPasteboard::generalPasteboard();
            pb.clearContents();
            let item: &ProtocolObject<dyn NSPasteboardWriting> = ProtocolObject::from_ref(&*url);
            pb.writeObjects(&NSArray::from_slice(&[item]));
        });
        Ok(())
    }

    fn pick_color(&self, done: Box<dyn FnOnce(Option<[f64; 4]>) + Send>) {
        main_async(move |_| {
            let sampler = NSColorSampler::new();
            let cell = std::sync::Mutex::new(Some(done));
            let blk = block2::RcBlock::new(move |picked: *mut NSColor| {
                // SAFETY: AppKit passes a valid colour or nil.
                let rgba = unsafe { picked.as_ref() }
                    .and_then(|c| c.colorUsingColorSpace(&NSColorSpace::sRGBColorSpace()))
                    .map(|c| {
                        [
                            c.redComponent(),
                            c.greenComponent(),
                            c.blueComponent(),
                            c.alphaComponent(),
                        ]
                    });
                if let Some(d) = cell.lock().ok().and_then(|mut c| c.take()) {
                    d(rgba);
                }
            });
            // SAFETY: the block lives until AppKit calls it once.
            unsafe { sampler.showSamplerWithSelectionHandler(&blk) };
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pointers_look_is_read_once_per_look() {
        let d = MacDesktop::new();
        if !d.sees_pointer() {
            println!("SKIPPED: this session has no pointer to see");
            return;
        }
        let Ok(LookNow::New(l)) = d.pointer_look(None) else {
            panic!("a first look is new");
        };
        let ratio = |w: f64, h: f64| w / h;
        assert!(l.size.x >= 1.0 && l.hot.x <= l.size.x && l.hot.y <= l.size.y);
        assert!(f64::from(l.image.size.w) >= l.size.x);
        let shape = ratio(f64::from(l.image.size.w), f64::from(l.image.size.h));
        assert!((shape - ratio(l.size.x, l.size.y)).abs() < 0.2);
        assert!(l.image.data.as_chunks::<4>().0.iter().any(|p| p[3] > 0));
        match d.pointer_look(Some(l.id)).expect("a look") {
            LookNow::Same => {}
            LookNow::New(n) => assert_ne!(n.id, l.id, "the pointer changed meanwhile"),
            LookNow::Hidden => {}
        }
    }
}
