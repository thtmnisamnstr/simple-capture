//! What the pointer looks like now.

use std::hash::{Hash, Hasher};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use sc_geometry::{PointF, SizePx};
use sc_platform::{Error, LookNow, PointerLook, Result};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Graphics::Gdi::{
    BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
    DeleteDC, DeleteObject, GdiFlush, GetObjectW, HBITMAP, SelectObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CURSOR_SHOWING, CURSORINFO, DI_NORMAL, DrawIconEx, GetCursorInfo, GetIconInfo, HCURSOR, HICON,
    ICONINFO,
};

const MAX: i32 = 512;
/// A cursor is drawn again after this long: a new pointer scheme keeps the handles.
const TRUSTED: Duration = Duration::from_secs(1);

struct Drawn {
    cursor: usize,
    scale: f64,
    id: u64,
    at: Instant,
}

static LAST: Mutex<Option<Drawn>> = Mutex::new(None);

pub fn look(last: Option<u64>, scale: f64) -> Result<LookNow> {
    let mut info = CURSORINFO {
        cbSize: std::mem::size_of::<CURSORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: a plain query into a struct whose size it is told.
    unsafe { GetCursorInfo(&mut info) }.map_err(|e| Error::Other(format!("GetCursorInfo: {e}")))?;
    if info.flags.0 & CURSOR_SHOWING.0 == 0 || info.hCursor.is_invalid() {
        return Ok(LookNow::Hidden);
    }
    let cursor = info.hCursor.0 as usize;
    let mut drawn_last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    let same = drawn_last.as_ref().is_some_and(|d| {
        (d.cursor, d.scale, Some(d.id)) == (cursor, scale, last) && d.at.elapsed() < TRUSTED
    });
    if same {
        return Ok(LookNow::Same);
    }
    let (size, hot) = shape(info.hCursor)?;
    let black = drawn(info.hCursor, size, 0)?;
    let white = drawn(info.hCursor, size, 0xff)?;
    let mut h = std::hash::DefaultHasher::new();
    (&black, &white, hot, scale.to_bits()).hash(&mut h);
    let id = h.finish();
    *drawn_last = Some(Drawn {
        cursor,
        scale,
        id,
        at: Instant::now(),
    });
    if last == Some(id) {
        return Ok(LookNow::Same);
    }
    let points = |x: u32, y: u32| PointF {
        x: f64::from(x) / scale,
        y: f64::from(y) / scale,
    };
    Ok(LookNow::New(PointerLook {
        id,
        image: crate::cursor_pixels::from_black_and_white(size, &black, &white),
        size: points(size.w, size.h),
        hot: points(hot.0, hot.1),
    }))
}

fn shape(cursor: HCURSOR) -> Result<(SizePx, (u32, u32))> {
    let mut icon = ICONINFO::default();
    // SAFETY: the two bitmaps it returns are ours and freed below.
    unsafe { GetIconInfo(HICON(cursor.0), &mut icon) }
        .map_err(|e| Error::Other(format!("GetIconInfo: {e}")))?;
    let two_masks = icon.hbmColor.is_invalid();
    let picture = if two_masks {
        icon.hbmMask
    } else {
        icon.hbmColor
    };
    let mut b = BITMAP::default();
    // SAFETY: `b` has the size it is told, and both bitmaps are live until here.
    let got = unsafe {
        let got = GetObjectW(
            picture.into(),
            std::mem::size_of::<BITMAP>() as i32,
            Some((&raw mut b).cast()),
        );
        free(icon.hbmColor);
        free(icon.hbmMask);
        got
    };
    let h = if two_masks {
        b.bmHeight / 2
    } else {
        b.bmHeight
    };
    if got == 0 || !(1..=MAX).contains(&b.bmWidth) || !(1..=MAX).contains(&h) {
        return Err(Error::Other("the pointer has no size".into()));
    }
    let size = SizePx {
        w: b.bmWidth as u32,
        h: h as u32,
    };
    Ok((size, (icon.xHotspot, icon.yHotspot)))
}

/// # Safety
/// `b` is null or a bitmap nothing else uses.
unsafe fn free(b: HBITMAP) {
    if !b.is_invalid() {
        let _ = unsafe { DeleteObject(b.into()) };
    }
}

fn drawn(cursor: HCURSOR, size: SizePx, on: u8) -> Result<Vec<u8>> {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size.w as i32,
            biHeight: -(size.h as i32),
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    let len = size.w as usize * size.h as usize * 4;
    // SAFETY: the bitmap has `len` bytes at `bits` until it is deleted; it is deselected first.
    unsafe {
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() {
            return Err(Error::Other("CreateCompatibleDC".into()));
        }
        let mut bits = std::ptr::null_mut();
        let made = CreateDIBSection(
            Some(dc),
            &info,
            DIB_RGB_COLORS,
            &mut bits,
            None::<HANDLE>,
            0,
        );
        let bitmap = match made {
            Ok(b) if !bits.is_null() => b,
            _ => {
                let _ = DeleteDC(dc);
                return Err(Error::Other("CreateDIBSection".into()));
            }
        };
        let old = SelectObject(dc, bitmap.into());
        std::ptr::write_bytes(bits.cast::<u8>(), on, len);
        let ok = DrawIconEx(dc, 0, 0, HICON(cursor.0), 0, 0, 0, None, DI_NORMAL);
        let _ = GdiFlush();
        let out = std::slice::from_raw_parts(bits.cast::<u8>(), len).to_vec();
        SelectObject(dc, old);
        free(bitmap);
        let _ = DeleteDC(dc);
        ok.map_err(|e| Error::Other(format!("DrawIconEx: {e}")))?;
        Ok(out)
    }
}
