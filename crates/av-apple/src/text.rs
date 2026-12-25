//! Reads the text in a frame with Apple's Vision framework, on the device.

use std::ptr;
use std::sync::Arc;

use objc2::rc::{Allocated, Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_core_foundation::{CFRetained, CGRect};
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferCreate, kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
};
use objc2_foundation::{NSArray, NSDictionary, NSError, NSRange, NSString};
use sc_core::project::RectNorm;
use sc_core::sensitive::{TextLine, TextWord};
use sc_platform::{Error, FrameBuffer, Result, TextReader};

use crate::writer::write_nv12;

#[link(name = "Vision", kind = "framework")]
unsafe extern "C" {}

/// `VNRequestTextRecognitionLevelAccurate`; the fast level misses small interface text.
const ACCURATE: isize = 0;

#[derive(Debug, Default)]
pub struct VisionReader;

pub fn text_reader() -> Arc<dyn TextReader> {
    Arc::new(VisionReader)
}

impl TextReader for VisionReader {
    fn read(&self, frame: &FrameBuffer) -> Result<Vec<TextLine>> {
        autoreleasepool(|_| match frame.0.cv_pixel_buffer() {
            // SAFETY: the frame keeps its pixel buffer alive for this call.
            Some(p) => read(unsafe { p.cast().as_ref() }),
            None => read(&*copied(frame)?),
        })
    }
}

fn copied(frame: &FrameBuffer) -> Result<CFRetained<CVPixelBuffer>> {
    let size = frame.0.size();
    let mut out: *mut CVPixelBuffer = ptr::null_mut();
    // SAFETY: `out` receives a +1 buffer when the call succeeds.
    let pb = unsafe {
        CVPixelBufferCreate(
            None,
            size.w as usize,
            size.h as usize,
            kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
            None,
            ptr::NonNull::from(&mut out),
        );
        ptr::NonNull::new(out).map(|p| CFRetained::from_raw(p))
    }
    .ok_or_else(|| Error::Other("read text: no pixel buffer".into()))?;
    let mut res = Ok(());
    frame.0.with_nv12(&mut |v| res = write_nv12(&pb, &v))?;
    res.map(|()| pb)
}

fn read(pb: &CVPixelBuffer) -> Result<Vec<TextLine>> {
    // SAFETY: Vision's documented selectors with the types its headers give; the objects are
    // used on this thread only.
    unsafe {
        let request: Retained<AnyObject> = msg_send![class!(VNRecognizeTextRequest), new];
        let _: () = msg_send![&*request, setRecognitionLevel: ACCURATE];
        let _: () = msg_send![&*request, setUsesLanguageCorrection: false];
        let handler: Allocated<AnyObject> = msg_send![class!(VNImageRequestHandler), alloc];
        let options = NSDictionary::<NSString, AnyObject>::new();
        let handler: Retained<AnyObject> =
            msg_send![handler, initWithCVPixelBuffer: pb, options: &*options];
        let requests = NSArray::from_retained_slice(std::slice::from_ref(&request));
        let mut error: *mut NSError = ptr::null_mut();
        let ok: bool = msg_send![&*handler, performRequests: &*requests, error: &mut error];
        if !ok {
            let why = error
                .as_ref()
                .map_or_else(String::new, |e| e.localizedDescription().to_string());
            return Err(Error::Other(format!("read text: {why}")));
        }
        let results: Option<Retained<NSArray<AnyObject>>> = msg_send![&*request, results];
        Ok(results
            .iter()
            .flat_map(|r| r.iter())
            .filter_map(|line| words(&line))
            .collect())
    }
}

/// # Safety
/// `line` is a `VNRecognizedTextObservation`.
unsafe fn words(line: &AnyObject) -> Option<TextLine> {
    // SAFETY: as `read`; every range is inside the candidate's own string.
    unsafe {
        let best: Retained<NSArray<AnyObject>> = msg_send![line, topCandidates: 1usize];
        let best = best.firstObject()?;
        let text: Retained<NSString> = msg_send![&*best, string];
        let text = text.to_string();
        let mut at = 0;
        let mut out = Vec::new();
        for part in text.split_inclusive(char::is_whitespace) {
            let word = part.trim_end();
            let range = NSRange::new(at, word.encode_utf16().count());
            at += part.encode_utf16().count();
            if word.is_empty() {
                continue;
            }
            let no_error: *mut *mut NSError = ptr::null_mut();
            let found: Option<Retained<AnyObject>> =
                msg_send![&*best, boundingBoxForRange: range, error: no_error];
            let Some(found) = found else { continue };
            let b: CGRect = msg_send![&*found, boundingBox];
            out.push(TextWord {
                text: word.to_string(),
                rect: RectNorm {
                    x: b.origin.x,
                    y: 1.0 - b.origin.y - b.size.height,
                    w: b.size.width,
                    h: b.size.height,
                },
            });
        }
        Some(out)
    }
}
