//! The pointer as the compositor sends it beside the picture (`SPA_META_Cursor`), for streams
//! picked with the portal's metadata cursor mode. Positions and sizes are in the picture's pixels.

use std::hash::{Hash, Hasher};
use std::sync::{Mutex, MutexGuard, PoisonError};

use pipewire::spa::buffer::meta::MetaCursor;
use pipewire::spa::param::video::VideoFormat;
use sc_core::image::RgbaImage;
use sc_geometry::{PointF, RectPt, SizePx};
use sc_platform::{LookNow, Pointer, PointerLook, StreamTag};

/// The widest pointer read; compositors send at most 384.
const MAX: u32 = 1024;

struct Seen {
    stream: StreamTag,
    node: u32,
    picture: SizePx,
    at: Option<PointF>,
    /// In the stream's own pixels, of which a recorded one is `scale`.
    look: Option<PointerLook>,
    scale: f64,
}

/// The streams running now that carry a pointer, the latest last.
static LIVE: Mutex<Vec<Seen>> = Mutex::new(Vec::new());

fn live() -> MutexGuard<'static, Vec<Seen>> {
    LIVE.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn begin(stream: StreamTag, node: u32, picture: SizePx) {
    live().push(Seen {
        stream,
        node,
        picture,
        at: None,
        look: None,
        scale: 1.0,
    });
}

pub fn end(stream: StreamTag) {
    live().retain(|s| s.stream != stream);
}

/// Takes up what a buffer says of the pointer; its picture is `picture` big, `corner` into it, and
/// is recorded `out` big.
pub fn note(
    stream: StreamTag,
    corner: (u32, u32),
    picture: SizePx,
    out: SizePx,
    cursor: Option<&MetaCursor>,
) {
    let Some(cursor) = cursor else { return };
    let mut all = live();
    let Some(seen) = all.iter_mut().find(|s| s.stream == stream) else {
        return;
    };
    seen.picture = out;
    seen.scale = scale(picture, out);
    if !cursor.is_valid() {
        seen.at = None;
        return;
    }
    let p = cursor.position();
    let at = PointF {
        x: f64::from(p.x) - f64::from(corner.0),
        y: f64::from(p.y) - f64::from(corner.1),
    };
    seen.at = Some(fitted(at, picture, out));
    let Some(bitmap) = cursor.bitmap() else {
        return;
    };
    let (size, stride) = (bitmap.size(), bitmap.stride());
    if size.width > MAX || size.height > MAX || stride.unsigned_abs() > MAX * 4 {
        return;
    }
    let size = SizePx {
        w: size.width,
        h: size.height,
    };
    let hot = cursor.hotspot();
    let image = bitmap
        .bitmap_data()
        .zip(order(bitmap.format()))
        .and_then(|(data, order)| rgba(data, stride.unsigned_abs() as usize, size, order));
    // A bitmap without data means the app hides the pointer.
    seen.look = image.map(|i| look(i, (hot.x, hot.y)));
}

fn sides(s: SizePx) -> (f64, f64) {
    (f64::from(s.w.max(1)), f64::from(s.h.max(1)))
}

fn scale(picture: SizePx, out: SizePx) -> f64 {
    let ((w, h), (ow, oh)) = (sides(picture), sides(out));
    (ow / w).min(oh / h)
}

/// Where `fit_packed` puts a point: a window that was resized is recorded at its first size.
fn fitted(p: PointF, picture: SizePx, out: SizePx) -> PointF {
    let ((w, h), (ow, oh)) = (sides(picture), sides(out));
    let k = scale(picture, out);
    PointF {
        x: p.x * k + (ow - w * k) / 2.0,
        y: p.y * k + (oh - h * k) / 2.0,
    }
}

/// Where red, green, blue and alpha are in a pixel.
fn order(f: VideoFormat) -> Option<[usize; 4]> {
    Some(match f {
        VideoFormat::RGBA => [0, 1, 2, 3],
        VideoFormat::BGRA => [2, 1, 0, 3],
        VideoFormat::ARGB => [1, 2, 3, 0],
        VideoFormat::ABGR => [3, 2, 1, 0],
        _ => return None,
    })
}

fn rgba(data: &[u8], stride: usize, size: SizePx, order: [usize; 4]) -> Option<RgbaImage> {
    let row = size.w as usize * 4;
    if size.w == 0 || size.h == 0 || stride < row || data.len() < stride * size.h as usize {
        return None;
    }
    let rows = data.chunks(stride).take(size.h as usize);
    let pixels = rows.flat_map(|r| r[..row].as_chunks::<4>().0);
    Some(RgbaImage {
        size,
        stride: row,
        data: pixels.flat_map(|p| order.map(|i| p[i])).collect(),
    })
}

fn look(image: RgbaImage, hot: (i32, i32)) -> PointerLook {
    let mut h = std::hash::DefaultHasher::new();
    (&image.data, image.stride, hot).hash(&mut h);
    PointerLook {
        id: h.finish(),
        size: PointF {
            x: f64::from(image.size.w),
            y: f64::from(image.size.h),
        },
        hot: PointF {
            x: f64::from(hot.0),
            y: f64::from(hot.1),
        },
        image,
    }
}

pub fn pointer() -> Option<Pointer> {
    let at = live().last()?.at?;
    Some(Pointer { at, buttons: None })
}

/// Hidden too while no running stream carries a pointer.
pub fn look_now(last: Option<u64>) -> LookNow {
    let all = live();
    let shown = all.last().filter(|s| s.at.is_some());
    match shown.and_then(|s| Some(scaled(s.look.as_ref()?, s.scale))) {
        None => LookNow::Hidden,
        Some((id, ..)) if last == Some(id) => LookNow::Same,
        Some((id, l, k)) => {
            let small = |p: PointF| PointF {
                x: p.x * k,
                y: p.y * k,
            };
            LookNow::New(PointerLook {
                id,
                image: l.image.clone(),
                size: small(l.size),
                hot: small(l.hot),
            })
        }
    }
}

/// `l` with its own id at `scale`, in steps: each new size is another picture in the project, and
/// a window being resized goes through many.
fn scaled(l: &PointerLook, scale: f64) -> (u64, &PointerLook, f64) {
    let steps = (scale * 64.0).round().max(1.0);
    let mut h = std::hash::DefaultHasher::new();
    (l.id, steps as u64).hash(&mut h);
    (h.finish(), l, steps / 64.0)
}

pub fn picture_of(node: u32) -> Option<RectPt> {
    let all = live();
    let p = all.iter().rfind(|s| s.node == node)?.picture;
    Some(RectPt {
        x: 0.0,
        y: 0.0,
        w: f64::from(p.w),
        h: f64::from(p.h),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bitmap_is_read_in_its_own_order_without_its_padding() {
        let size = SizePx { w: 1, h: 2 };
        let data = [3, 2, 1, 4, 99, 99, 99, 99, 30, 20, 10, 40, 99, 99, 99, 99];
        let bgra = order(VideoFormat::BGRA).expect("known");
        let i = rgba(&data, 8, size, bgra).expect("an image");
        assert_eq!(i.data, [1, 2, 3, 4, 10, 20, 30, 40]);
        assert!(rgba(&data[..9], 8, size, bgra).is_none(), "cut short");
        assert!(order(VideoFormat::NV12).is_none());
    }

    #[test]
    fn the_pointer_follows_a_resized_window() {
        let (first, bigger) = (SizePx { w: 1000, h: 800 }, SizePx { w: 2000, h: 1600 });
        let at = |x, y, picture| {
            let p = fitted(PointF { x, y }, picture, first);
            (p.x, p.y)
        };
        assert_eq!(at(300.0, 200.0, first), (300.0, 200.0));
        assert_eq!(at(1000.0, 800.0, bigger), (500.0, 400.0));
        let wide = SizePx { w: 2000, h: 800 };
        assert_eq!(at(1000.0, 400.0, wide), (500.0, 400.0));
        assert_eq!(at(0.0, 0.0, wide), (0.0, 200.0));
    }

    #[test]
    fn a_pointer_shrinks_with_a_picture_that_is_recorded_smaller() {
        let (screen, out) = (SizePx { w: 3072, h: 1920 }, SizePx { w: 1920, h: 1200 });
        assert_eq!(scale(screen, out), 0.625);
        let image = RgbaImage {
            size: SizePx { w: 48, h: 48 },
            stride: 192,
            data: vec![9; 48 * 192],
        };
        let l = look(image, (8, 16));
        let at = |scale: f64| {
            let (id, l, k) = scaled(&l, scale);
            (id, l.size.x * k, l.hot.x * k, l.hot.y * k)
        };
        let (whole, small) = (at(1.0), at(0.625));
        assert_eq!((whole.1, whole.2, whole.3), (48.0, 8.0, 16.0));
        assert_eq!((small.1, small.2, small.3), (30.0, 5.0, 10.0));
        assert_ne!(whole.0, small.0, "a look of its own");
    }

    #[test]
    fn the_latest_stream_with_a_pointer_counts() {
        let size = SizePx { w: 100, h: 50 };
        begin(StreamTag(901), 7, size);
        begin(StreamTag(902), 8, size);
        assert_eq!(pointer(), None);
        assert_eq!(look_now(None), LookNow::Hidden);
        {
            let mut all = live();
            let s = all.iter_mut().find(|s| s.stream == StreamTag(902));
            let s = s.expect("running");
            s.at = Some(PointF { x: 5.0, y: 6.0 });
            let image = RgbaImage {
                size: SizePx { w: 1, h: 1 },
                stride: 4,
                data: vec![1, 2, 3, 4],
            };
            s.look = Some(look(image, (0, 0)));
        }
        let p = pointer().expect("a pointer");
        assert_eq!((p.at.x, p.buttons), (5.0, None));
        let LookNow::New(l) = look_now(None) else {
            panic!("a look");
        };
        assert_eq!(look_now(Some(l.id)), LookNow::Same);
        assert_eq!(picture_of(7).map(|r| r.w), Some(100.0));
        end(StreamTag(902));
        assert_eq!(pointer(), None);
        end(StreamTag(901));
        assert_eq!(picture_of(7), None);
    }
}
