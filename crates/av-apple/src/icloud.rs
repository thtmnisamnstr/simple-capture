//! The app's iCloud folder as a [`sc_core::cloud::Drive`] (ADR-101). Only file calls: the system
//! moves the bytes, and nothing here talks to the network.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use block2::RcBlock;
use dispatch2::DispatchQueue;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2_foundation::{
    NSArray, NSCocoaErrorDomain, NSError, NSFileCoordinator, NSFileCoordinatorWritingOptions,
    NSFileManager, NSFileNoSuchFileError, NSFileReadNoSuchFileError, NSMetadataItem,
    NSMetadataItemFSNameKey, NSMetadataItemPathKey, NSMetadataQuery,
    NSMetadataQueryDidFinishGatheringNotification, NSMetadataQueryDidUpdateNotification,
    NSMetadataQueryUbiquitousDocumentsScope, NSMetadataUbiquitousItemPercentDownloadedKey,
    NSMetadataUbiquitousItemPercentUploadedKey, NSNotification, NSNotificationCenter, NSNumber,
    NSPredicate, NSString, NSURL, NSURLResourceKey, NSURLUbiquitousItemDownloadingErrorKey,
    NSURLUbiquitousItemDownloadingStatusKey, NSURLUbiquitousItemDownloadingStatusNotDownloaded,
    NSURLUbiquitousItemIsUploadedKey, NSURLUbiquitousItemUploadingErrorKey,
    NSUbiquitousFileNotUploadedDueToQuotaError, NSUbiquitousFileUbiquityServerNotAvailable,
};
use sc_core::cloud::{Drive, FileState, OUTBOX};

pub const CONTAINER: &str = "iCloud.com.simplecapture.desktop";
pub const FULL: &str = "iCloud is full. The recording is still on this device.";

/// Fractions downloaded and uploaded, by path below the outbox.
type Parts = Arc<Mutex<HashMap<String, (f64, f64)>>>;

pub struct ICloud {
    documents: OnceLock<PathBuf>,
    parts: Parts,
    watching: OnceLock<()>,
}

impl Default for ICloud {
    fn default() -> Self {
        ICloud::new()
    }
}

fn url(p: &Path) -> Option<Retained<NSURL>> {
    p.to_str()
        .map(|p| NSURL::fileURLWithPath(&NSString::from_str(p)))
}

fn below_outbox(path: &str) -> Option<String> {
    let (_, below) = path.rsplit_once(&format!("/{OUTBOX}/"))?;
    Some(below.to_owned())
}

fn is_cocoa(e: &NSError, codes: &[isize]) -> bool {
    // SAFETY: a constant of Foundation.
    *e.domain() == *unsafe { NSCocoaErrorDomain } && codes.contains(&e.code())
}

/// The problem to show; `None` for being offline, which only takes longer.
fn problem(e: &NSError) -> Option<String> {
    if is_cocoa(e, &[NSUbiquitousFileUbiquityServerNotAvailable]) {
        return None;
    }
    if is_cocoa(e, &[NSUbiquitousFileNotUploadedDueToQuotaError]) {
        return Some(FULL.into());
    }
    Some(e.localizedDescription().to_string())
}

impl ICloud {
    pub fn new() -> ICloud {
        ICloud {
            documents: OnceLock::new(),
            parts: Parts::default(),
            watching: OnceLock::new(),
        }
    }

    fn part(&self, file: &Path) -> Option<(f64, f64)> {
        let key = below_outbox(file.to_str()?)?;
        self.parts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&key)
            .copied()
    }
}

/// Keeps `parts` up to date while the app runs. The query also makes iOS look for new files.
fn watch(parts: Parts) {
    DispatchQueue::main().exec_async(move || {
        let query = NSMetadataQuery::new();
        // SAFETY: the scope and the predicate's argument are NSStrings, as each call wants.
        unsafe {
            query.setSearchScopes(&NSArray::from_slice(&[
                NSMetadataQueryUbiquitousDocumentsScope as &AnyObject,
            ]));
            query.setPredicate(Some(&NSPredicate::predicateWithFormat_argumentArray(
                &NSString::from_str("%K LIKE '*'"),
                Some(&NSArray::from_slice(&[
                    NSMetadataItemFSNameKey as &AnyObject
                ])),
            )));
        }
        let watched = query.clone();
        let changed = RcBlock::new(move |_: NonNull<NSNotification>| {
            watched.disableUpdates();
            let now = read_parts(&watched);
            watched.enableUpdates();
            *parts.lock().unwrap_or_else(PoisonError::into_inner) = now;
        });
        // SAFETY: constants of Foundation; without a queue the block runs on the main thread,
        // which posts the notifications and is where the query lives.
        let tokens = unsafe {
            [
                NSMetadataQueryDidFinishGatheringNotification,
                NSMetadataQueryDidUpdateNotification,
            ]
            .map(|name| {
                NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                    Some(name),
                    Some(&query),
                    None,
                    &changed,
                )
            })
        };
        if !query.startQuery() {
            tracing::warn!("the iCloud query did not start; progress is per file");
        }
        std::mem::forget((query, tokens));
    });
}

fn read_parts(query: &NSMetadataQuery) -> HashMap<String, (f64, f64)> {
    // SAFETY: constants of Foundation.
    let (path, down, up) = unsafe {
        (
            NSMetadataItemPathKey,
            NSMetadataUbiquitousItemPercentDownloadedKey,
            NSMetadataUbiquitousItemPercentUploadedKey,
        )
    };
    (0..query.resultCount())
        .filter_map(|i| {
            let item = query.resultAtIndex(i).downcast::<NSMetadataItem>().ok()?;
            let at = item
                .valueForAttribute(path)?
                .downcast::<NSString>()
                .ok()?
                .to_string();
            let part = |key: &NSString| {
                item.valueForAttribute(key)
                    .and_then(|v| v.downcast::<NSNumber>().ok())
                    .map_or(0.0, |n| (n.doubleValue() / 100.0).clamp(0.0, 1.0))
            };
            Some((below_outbox(&at)?, (part(down), part(up))))
        })
        .collect()
}

impl Drive for ICloud {
    fn documents(&self) -> Option<PathBuf> {
        autoreleasepool(|_| {
            let files = NSFileManager::defaultManager();
            files.ubiquityIdentityToken()?;
            if self.documents.get().is_none() {
                let root = files
                    .URLForUbiquityContainerIdentifier(Some(&NSString::from_str(CONTAINER)))?
                    .path()?
                    .to_string();
                let _ = self.documents.set(Path::new(&root).join("Documents"));
            }
            self.watching.get_or_init(|| watch(self.parts.clone()));
            self.documents.get().cloned()
        })
    }

    fn state(&self, file: &Path) -> FileState {
        autoreleasepool(|_| {
            // SAFETY: constants of Foundation.
            let (status, uploaded, down_error, up_error, elsewhere) = unsafe {
                (
                    NSURLUbiquitousItemDownloadingStatusKey,
                    NSURLUbiquitousItemIsUploadedKey,
                    NSURLUbiquitousItemDownloadingErrorKey,
                    NSURLUbiquitousItemUploadingErrorKey,
                    NSURLUbiquitousItemDownloadingStatusNotDownloaded,
                )
            };
            let keys: [&NSURLResourceKey; 4] = [status, uploaded, down_error, up_error];
            let Some(values) = url(file).and_then(|u| {
                u.resourceValuesForKeys_error(&NSArray::from_slice(&keys))
                    .ok()
            }) else {
                return FileState::default();
            };
            let (down, up) = self.part(file).unwrap_or_default();
            let here = file.exists()
                && !values
                    .objectForKey(status)
                    .and_then(|s| s.downcast::<NSString>().ok())
                    .is_some_and(|s| *s == *elsewhere);
            let sent = values
                .objectForKey(uploaded)
                .and_then(|v| v.downcast::<NSNumber>().ok())
                .is_some_and(|n| n.boolValue());
            let error = [down_error, up_error]
                .into_iter()
                .filter_map(|k| values.objectForKey(k)?.downcast::<NSError>().ok())
                .find_map(|e| problem(&e));
            FileState {
                here: if here { 1.0 } else { down.min(0.99) },
                sent: if sent { 1.0 } else { up.min(0.99) },
                problem: error,
            }
        })
    }

    fn download(&self, file: &Path) -> Result<(), String> {
        autoreleasepool(|_| {
            let Some(u) = url(file) else { return Ok(()) };
            match NSFileManager::defaultManager().startDownloadingUbiquitousItemAtURL_error(&u) {
                // Its name has not arrived yet; the wait asks again.
                Err(e) if is_cocoa(&e, &[NSFileNoSuchFileError, NSFileReadNoSuchFileError]) => {
                    Ok(())
                }
                Err(e) => problem(&e).map_or(Ok(()), Err),
                Ok(()) => Ok(()),
            }
        })
    }

    fn alone(&self, path: &Path, f: &mut dyn FnMut() -> Result<(), String>) -> Result<(), String> {
        autoreleasepool(|_| {
            let at = url(path).ok_or("not a path the system can use")?;
            let f = RefCell::new(f);
            let done = RefCell::new(None);
            let mut error = None;
            NSFileCoordinator::new().coordinateWritingItemAtURL_options_error_byAccessor(
                &at,
                NSFileCoordinatorWritingOptions::ForDeleting,
                Some(&mut error),
                &block2::StackBlock::new(|_: NonNull<NSURL>| {
                    *done.borrow_mut() = Some((f.borrow_mut())());
                }),
            );
            done.into_inner().unwrap_or_else(|| {
                Err(error.map_or_else(
                    || "iCloud did not answer".into(),
                    |e| e.localizedDescription().to_string(),
                ))
            })
        })
    }
}

/// Whether this copy of the app is signed for iCloud. A build without the entitlement has no
/// iCloud folder whatever the person does, so it does not offer one.
#[cfg(target_os = "macos")]
pub fn entitled() -> bool {
    use objc2_core_foundation::{CFError, CFRetained, CFString, CFType};
    #[link(name = "Security", kind = "framework")]
    unsafe extern "C" {
        fn SecTaskCreateFromSelf(allocator: *const std::ffi::c_void) -> Option<NonNull<CFType>>;
        fn SecTaskCopyValueForEntitlement(
            task: &CFType,
            entitlement: &CFString,
            error: *mut *mut CFError,
        ) -> Option<NonNull<CFType>>;
    }
    let key = CFString::from_static_str("com.apple.developer.ubiquity-container-identifiers");
    // SAFETY: both functions return a new reference or null, which `from_raw` takes over.
    unsafe {
        let Some(task) = SecTaskCreateFromSelf(std::ptr::null()).map(|t| CFRetained::from_raw(t))
        else {
            return false;
        };
        SecTaskCopyValueForEntitlement(&task, &key, std::ptr::null_mut())
            .map(|v| CFRetained::from_raw(v))
            .is_some()
    }
}

/// This Mac's name as its owner sees it in System Settings.
#[cfg(target_os = "macos")]
pub fn computer_name() -> Option<String> {
    use objc2_core_foundation::{CFRetained, CFString};
    #[link(name = "SystemConfiguration", kind = "framework")]
    unsafe extern "C" {
        fn SCDynamicStoreCopyComputerName(
            store: *const std::ffi::c_void,
            encoding: *mut u32,
        ) -> Option<NonNull<CFString>>;
    }
    // SAFETY: the call returns a new reference or null, which `from_raw` takes over.
    let name = unsafe {
        CFRetained::from_raw(SCDynamicStoreCopyComputerName(
            std::ptr::null(),
            std::ptr::null_mut(),
        )?)
    };
    Some(name.to_string()).filter(|n| !n.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Tmp(PathBuf);

    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn tmp() -> Tmp {
        let d = std::env::temp_dir().join(format!("sc-icloud-{}", sc_core::ids::new_id()));
        std::fs::create_dir_all(&d).expect("tmp");
        Tmp(d)
    }

    #[test]
    fn a_plain_file_is_here_and_a_missing_one_is_not() {
        let t = tmp();
        let file = t.0.join("a.mov");
        std::fs::write(&file, b"x").expect("write");
        let drive = ICloud::new();
        assert!(drive.state(&file).is_here());
        let missing = drive.state(&t.0.join("b.mov"));
        assert!(!missing.is_here() && missing.problem.is_none());
    }

    #[test]
    fn changes_run_under_the_file_coordinator_and_keep_their_answer() {
        let t = tmp();
        let dir = t.0.join("copy");
        let drive = ICloud::new();
        drive
            .alone(&dir, &mut || {
                std::fs::create_dir(&dir).map_err(|e| e.to_string())
            })
            .expect("create");
        assert!(dir.is_dir());
        let said = drive.alone(&dir, &mut || Err("no".into()));
        assert_eq!(said, Err("no".into()));
        drive
            .alone(&dir, &mut || {
                std::fs::remove_dir(&dir).map_err(|e| e.to_string())
            })
            .expect("delete");
        assert!(!dir.exists());
    }

    #[test]
    fn a_full_icloud_says_so_and_being_offline_is_no_problem() {
        let error = |code| {
            // SAFETY: a constant of Foundation, and no user info.
            unsafe { NSError::errorWithDomain_code_userInfo(NSCocoaErrorDomain, code, None) }
        };
        assert_eq!(
            problem(&error(NSUbiquitousFileNotUploadedDueToQuotaError)).as_deref(),
            Some(FULL)
        );
        assert_eq!(
            problem(&error(NSUbiquitousFileUbiquityServerNotAvailable)),
            None
        );
        assert!(problem(&error(NSFileNoSuchFileError)).is_some());
    }

    #[test]
    fn paths_are_compared_below_the_outbox() {
        assert_eq!(
            below_outbox("/private/x/Documents/Outbox/p1-ab/files/a.mov").as_deref(),
            Some("p1-ab/files/a.mov")
        );
        assert_eq!(below_outbox("/x/Documents/other"), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_test_binary_is_not_signed_for_icloud() {
        assert!(!entitled());
    }
}
