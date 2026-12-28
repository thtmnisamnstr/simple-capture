//! The voice model, through the library third_party/voice builds.

use std::path::Path;

/// Samples a second it makes, one channel.
pub const RATE: u32 = 24_000;
/// Samples in one step of the lengths it gives.
pub const STEP: usize = 600;
/// Sounds it takes at once.
pub const MOST_SOUNDS: usize = 510;
/// Numbers in a voice for each count of sounds.
pub const STYLE: usize = 256;

/// Whether this build can speak.
pub const fn is_built() -> bool {
    cfg!(voice_library)
}

pub struct Spoken {
    pub samples: Vec<f32>,
    /// How many steps each id lasts.
    pub lengths: Vec<i64>,
}

#[cfg(voice_library)]
mod library {
    use std::ffi::{CStr, CString, c_char, c_int};
    use std::path::Path;
    use std::ptr::NonNull;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use super::Spoken;

    #[repr(C)]
    struct ScVoice {
        _private: [u8; 0],
    }

    unsafe extern "C" {
        fn sc_voice_open(
            model: *const c_char,
            threads: c_int,
            err: *mut c_char,
            err_len: usize,
        ) -> *mut ScVoice;
        fn sc_voice_say(
            v: *mut ScVoice,
            ids: *const i64,
            ids_n: usize,
            style: *const f32,
            style_n: usize,
            speed: f32,
            samples: *mut *const f32,
            samples_n: *mut usize,
            lengths: *mut *const i64,
            lengths_n: *mut usize,
            err: *mut c_char,
            err_len: usize,
        ) -> c_int;
        fn sc_voice_stop(v: *mut ScVoice, stop: c_int);
        fn sc_voice_close(v: *mut ScVoice);
    }

    pub struct Model(NonNull<ScVoice>);

    // SAFETY: the library has no tie to the thread that opened the model.
    unsafe impl Send for Model {}

    struct Raw(NonNull<ScVoice>);
    // SAFETY: only `sc_voice_stop` is called through it, which any thread may do.
    unsafe impl Send for Raw {}

    struct Complaint([c_char; 512]);

    impl Complaint {
        fn text(&self) -> String {
            // SAFETY: the library ends what it writes with 0, and the buffer started as zeros.
            let text = unsafe { CStr::from_ptr(self.0.as_ptr()) };
            text.to_string_lossy().into_owned()
        }
    }

    impl Model {
        pub fn open(path: &Path) -> Result<Model, String> {
            let path = path.to_str().and_then(|p| CString::new(p).ok());
            let path = path.ok_or("the path of the voice model isn't text")?;
            let cores = std::thread::available_parallelism().map_or(2, usize::from);
            let threads = (cores / 2).clamp(1, 4) as c_int;
            let mut err = Complaint([0; 512]);
            // SAFETY: the path ends with 0, and the buffer is as long as it says.
            let v =
                unsafe { sc_voice_open(path.as_ptr(), threads, err.0.as_mut_ptr(), err.0.len()) };
            NonNull::new(v).map(Model).ok_or_else(|| err.text())
        }

        /// None when `cancel` said so before it was done.
        pub fn say(
            &mut self,
            ids: &[i64],
            style: &[f32],
            speed: f32,
            cancel: &(dyn Fn() -> bool + Sync),
        ) -> Result<Option<Spoken>, String> {
            let done = AtomicBool::new(false);
            let (raw, done) = (Raw(self.0), &done);
            let (said, stopped) = std::thread::scope(|s| {
                let watch = s.spawn(move || {
                    let raw = raw;
                    while !done.load(Ordering::Acquire) {
                        if cancel() {
                            // SAFETY: the model lives until this scope ends.
                            unsafe { sc_voice_stop(raw.0.as_ptr(), 1) };
                            return true;
                        }
                        std::thread::park_timeout(Duration::from_millis(50));
                    }
                    false
                });
                let said = self.say_now(ids, style, speed);
                done.store(true, Ordering::Release);
                watch.thread().unpark();
                (said, watch.join().unwrap_or(false))
            });
            if stopped {
                // SAFETY: nothing runs on the model now.
                unsafe { sc_voice_stop(self.0.as_ptr(), 0) };
                return Ok(None);
            }
            said.map(Some)
        }

        fn say_now(&mut self, ids: &[i64], style: &[f32], speed: f32) -> Result<Spoken, String> {
            let mut err = Complaint([0; 512]);
            let (mut samples, mut lengths) = (std::ptr::null(), std::ptr::null());
            let (mut samples_n, mut lengths_n) = (0, 0);
            // SAFETY: every pointer goes with its length, and outlives the call.
            let failed = unsafe {
                sc_voice_say(
                    self.0.as_ptr(),
                    ids.as_ptr(),
                    ids.len(),
                    style.as_ptr(),
                    style.len(),
                    speed,
                    &raw mut samples,
                    &raw mut samples_n,
                    &raw mut lengths,
                    &raw mut lengths_n,
                    err.0.as_mut_ptr(),
                    err.0.len(),
                )
            };
            if failed != 0 || samples.is_null() || lengths.is_null() {
                return Err(err.text());
            }
            // SAFETY: what the library gave lasts until its next call, which needs `&mut self`.
            let (samples, lengths) = unsafe {
                (
                    std::slice::from_raw_parts(samples, samples_n).to_vec(),
                    std::slice::from_raw_parts(lengths, lengths_n).to_vec(),
                )
            };
            Ok(Spoken { samples, lengths })
        }
    }

    impl Drop for Model {
        fn drop(&mut self) {
            // SAFETY: it came from `sc_voice_open` and is closed once.
            unsafe { sc_voice_close(self.0.as_ptr()) };
        }
    }
}

#[cfg(not(voice_library))]
mod library {
    use std::path::Path;

    use super::Spoken;

    pub struct Model;

    impl Model {
        pub fn open(_: &Path) -> Result<Model, String> {
            Err("speech isn't part of this build".into())
        }

        pub fn say(
            &mut self,
            _: &[i64],
            _: &[f32],
            _: f32,
            _: &(dyn Fn() -> bool + Sync),
        ) -> Result<Option<Spoken>, String> {
            Err("speech isn't part of this build".into())
        }
    }
}

pub use library::Model;

/// A voice file: [`STYLE`] numbers for every count of sounds up to [`MOST_SOUNDS`].
pub struct Style(Vec<f32>);

impl Style {
    pub fn open(path: &Path) -> Result<Style, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        if bytes.len() != MOST_SOUNDS * STYLE * 4 {
            return Err(format!("{}: not a voice", path.display()));
        }
        let (all, _) = bytes.as_chunks::<4>();
        Ok(Style(all.iter().map(|b| f32::from_le_bytes(*b)).collect()))
    }

    pub fn of(&self, sounds: usize) -> &[f32] {
        let row = sounds.clamp(1, MOST_SOUNDS) - 1;
        &self.0[row * STYLE..(row + 1) * STYLE]
    }
}
