//! Finds the people in a frame with Apple's Vision framework, on the device (ADR-128).

use std::ptr;

use objc2::rc::{Allocated, Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow,
    CVPixelBufferGetHeight, CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress,
    CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress, kCVPixelFormatType_OneComponent8,
};
use objc2_foundation::{NSArray, NSDictionary, NSError, NSString};
use sc_geometry::SizePx;
use sc_platform::{Error, FrameBuffer, Mask, PeopleFinder, Result};

use crate::text::copied;

/// `VNGeneratePersonSegmentationRequestQualityLevelAccurate`: 42 ms a frame on an M-series Mac.
const ACCURATE: usize = 0;
/// `…QualityLevelBalanced`: 12 ms, quick enough to play.
const BALANCED: usize = 1;

#[derive(Debug, Default)]
pub struct VisionPeople;

impl PeopleFinder for VisionPeople {
    fn mask(&self, frame: &FrameBuffer, finely: bool) -> Result<Mask> {
        let quality = if finely { ACCURATE } else { BALANCED };
        autoreleasepool(|_| match frame.0.cv_pixel_buffer() {
            // SAFETY: the frame keeps its pixel buffer alive for this call.
            Some(p) => find(unsafe { p.cast().as_ref() }, quality),
            None => find(&*copied(frame)?, quality),
        })
    }
}

fn find(pb: &CVPixelBuffer, quality: usize) -> Result<Mask> {
    // SAFETY: Vision's documented selectors with the types its headers give; the objects are
    // used on this thread only.
    unsafe {
        let request: Retained<AnyObject> =
            msg_send![class!(VNGeneratePersonSegmentationRequest), new];
        let _: () = msg_send![&*request, setQualityLevel: quality];
        let _: () = msg_send![&*request, setOutputPixelFormat: kCVPixelFormatType_OneComponent8];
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
            return Err(Error::Other(format!("find people: {why}")));
        }
        let results: Option<Retained<NSArray<AnyObject>>> = msg_send![&*request, results];
        let Some(found) = results.and_then(|r| r.firstObject()) else {
            return Ok(nobody());
        };
        let mask: Option<Retained<CVPixelBuffer>> = msg_send![&*found, pixelBuffer];
        mask.map_or_else(|| Ok(nobody()), |m| read(&m))
    }
}

fn nobody() -> Mask {
    Mask {
        size: SizePx { w: 1, h: 1 },
        stride: 1,
        data: vec![0],
    }
}

fn read(pb: &CVPixelBuffer) -> Result<Mask> {
    let (w, h) = (CVPixelBufferGetWidth(pb), CVPixelBufferGetHeight(pb));
    // SAFETY: the rows are read while the buffer is locked, and no further than it is long.
    let data = unsafe {
        let locked = CVPixelBufferLockBaseAddress(pb, CVPixelBufferLockFlags::ReadOnly);
        if locked != 0 {
            return Err(Error::Other(format!("find people: lock {locked}")));
        }
        let stride = CVPixelBufferGetBytesPerRow(pb);
        let base = CVPixelBufferGetBaseAddress(pb).cast::<u8>();
        let mut data = Vec::with_capacity(w * h);
        if !base.is_null() && stride >= w {
            for y in 0..h {
                data.extend_from_slice(std::slice::from_raw_parts(base.add(y * stride), w));
            }
        }
        CVPixelBufferUnlockBaseAddress(pb, CVPixelBufferLockFlags::ReadOnly);
        data
    };
    if data.len() != w * h || data.is_empty() {
        return Err(Error::Other("find people: an empty mask".into()));
    }
    Ok(Mask {
        size: SizePx {
            w: w as u32,
            h: h as u32,
        },
        stride: w,
        data,
    })
}
