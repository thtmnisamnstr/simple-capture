//! A phone camera's picture or placeholder for the camera bubble (ADR-088). Pictures stay in
//! memory and are never written anywhere.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use sc_core::image::RgbaImage;
use sc_geometry::SizePx;
use sc_platform::FrameBuffer;

use crate::still::rgba_to_nv12;

/// The largest picture taken from a phone (`CapturePreviewLimits.maxJPEGBytes`).
pub const MAX_JPEG_BYTES: usize = 256 * 1024;
/// A picture older than this is no longer live: the placeholder shows again.
pub const STALE_AFTER: Duration = Duration::from_secs(2);
/// Pictures larger than this on either side are not drawn.
const MAX_SIDE: u32 = 1024;
const PLACEHOLDER_SIDE: u32 = 360;
const FILL: [u8; 3] = [0x3a, 0x3a, 0x3c];
const GLYPH: [u8; 3] = [0xd1, 0xd1, 0xd6];
const GLYPH_LOST: [u8; 3] = [0x8e, 0x8e, 0x93];

/// A phone's newest preview picture, as the helper passed it on.
#[derive(Debug, Clone)]
pub struct PhonePicture {
    pub seq: i64,
    pub jpeg: Arc<Vec<u8>>,
    /// Flipped left to right compared with the recorded file; drawn flipped back.
    pub mirrored: bool,
    pub at: Instant,
}

/// What the link knows about the phone chosen as the camera.
#[derive(Debug, Clone, Default)]
pub struct PhoneView {
    pub name: String,
    pub picture: Option<PhonePicture>,
    /// The picture is recent and still coming.
    pub live: bool,
    /// The phone can't be reached.
    pub lost: bool,
}

/// What the camera bubble shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shows {
    /// The phone's picture with this `seq`.
    Picture(i64),
    Placeholder,
    /// The placeholder, struck through: the phone is lost.
    Lost,
}

/// Decodes a phone's pictures as they change and hands out the frame for the bubble.
#[derive(Default)]
pub struct Feed {
    decoded: Option<(i64, FrameBuffer)>,
}

impl Feed {
    /// The frame to draw for `view` and what it is. `last`: show the newest picture however old
    /// (the editor's still between Stop and the merge); otherwise only a live one.
    pub fn frame(&mut self, view: &PhoneView, last: bool) -> (FrameBuffer, Shows) {
        if let Some(p) = view.picture.as_ref().filter(|_| view.live || last) {
            if self.decoded.as_ref().is_none_or(|(seq, _)| *seq != p.seq) {
                match decode(&p.jpeg, p.mirrored) {
                    Ok(f) => self.decoded = Some((p.seq, f)),
                    Err(e) => {
                        tracing::debug!("camera preview: {e}");
                        self.decoded = None;
                    }
                }
            }
            if let Some((seq, f)) = &self.decoded
                && *seq == p.seq
            {
                return (f.clone(), Shows::Picture(*seq));
            }
        }
        if view.lost {
            (placeholder(true), Shows::Lost)
        } else {
            (placeholder(false), Shows::Placeholder)
        }
    }
}

/// A phone's JPEG as a camera frame, flipped back when `mirrored`.
pub fn decode(jpeg: &[u8], mirrored: bool) -> Result<FrameBuffer, String> {
    if jpeg.len() > MAX_JPEG_BYTES {
        return Err(format!("a {} byte picture is too large", jpeg.len()));
    }
    let mut img = sc_text::decode_image(jpeg).map_err(|e| e.to_string())?;
    if img.size.w > MAX_SIDE || img.size.h > MAX_SIDE || img.size.w < 2 || img.size.h < 2 {
        return Err(format!("a {}×{} picture", img.size.w, img.size.h));
    }
    if mirrored {
        flip(&mut img);
    }
    Ok(FrameBuffer(Arc::new(rgba_to_nv12(&img))))
}

fn flip(img: &mut RgbaImage) {
    let w = img.size.w as usize;
    for y in 0..img.size.h as usize {
        let row = &mut img.data[y * img.stride..y * img.stride + w * 4];
        for x in 0..w / 2 {
            for c in 0..4 {
                row.swap(x * 4 + c, (w - 1 - x) * 4 + c);
            }
        }
    }
}

/// The placeholder frame: a neutral fill with a phone glyph in the middle (dimmed and struck
/// through when `lost`). Square, so every bubble shape crops it around the glyph.
pub fn placeholder(lost: bool) -> FrameBuffer {
    static PLAIN: OnceLock<FrameBuffer> = OnceLock::new();
    static LOST: OnceLock<FrameBuffer> = OnceLock::new();
    let cell = if lost { &LOST } else { &PLAIN };
    cell.get_or_init(|| FrameBuffer(Arc::new(rgba_to_nv12(&placeholder_image(lost)))))
        .clone()
}

/// The placeholder as RGBA (premultiplied; every pixel opaque).
pub fn placeholder_image(lost: bool) -> RgbaImage {
    let side = PLACEHOLDER_SIDE;
    let n = side as usize;
    let mut data = vec![0u8; n * n * 4];
    let c = f64::from(side) / 2.0;
    let (hx, hy, r) = (34.0, 58.0, 10.0);
    let stroke = 5.0;
    let ink = if lost { GLYPH_LOST } else { GLYPH };
    for y in 0..n {
        for x in 0..n {
            let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
            let outline = stroke / 2.0 - rounded_rect(px - c, py - c, hx, hy, r).abs();
            let speaker = 2.0 - capsule(px - c, py - (c - hy + 12.0), 9.0);
            let mut cover = (outline + 0.5)
                .clamp(0.0, 1.0)
                .max((speaker + 0.5).clamp(0.0, 1.0));
            if lost {
                let slash = stroke / 2.0 - segment(px - c, py - c, (-48.0, -70.0), (48.0, 70.0));
                cover = cover.max((slash + 0.5).clamp(0.0, 1.0));
            }
            let i = (y * n + x) * 4;
            for k in 0..3 {
                let v = f64::from(FILL[k]) * (1.0 - cover) + f64::from(ink[k]) * cover;
                data[i + k] = v.round() as u8;
            }
            data[i + 3] = 255;
        }
    }
    RgbaImage {
        size: SizePx { w: side, h: side },
        stride: n * 4,
        data,
    }
}

/// Signed distance from (x, y) to a rectangle of half-size (hx, hy) with corner radius r, centred
/// on the origin.
fn rounded_rect(x: f64, y: f64, hx: f64, hy: f64, r: f64) -> f64 {
    let qx = x.abs() - hx + r;
    let qy = y.abs() - hy + r;
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

/// Distance from (x, y) to a horizontal segment of half-length `h` centred on the origin.
fn capsule(x: f64, y: f64, h: f64) -> f64 {
    (x.abs() - h).max(0.0).hypot(y)
}

fn segment(x: f64, y: f64, a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = (((x - a.0) * dx + (y - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    (x - a.0 - t * dx).hypot(y - a.1 - t * dy)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) const JPEG: &[u8] = include_bytes!("fixtures/phone_preview.jpg");

    fn px(img: &RgbaImage, x: usize, y: usize) -> [u8; 3] {
        let i = y * img.stride + x * 4;
        [img.data[i], img.data[i + 1], img.data[i + 2]]
    }

    fn picture(seq: i64, jpeg: &[u8]) -> PhonePicture {
        PhonePicture {
            seq,
            jpeg: Arc::new(jpeg.to_vec()),
            mirrored: false,
            at: Instant::now(),
        }
    }

    #[test]
    fn the_placeholder_is_a_neutral_square_with_a_phone_glyph() {
        let img = placeholder_image(false);
        assert_eq!(img.size, SizePx { w: 360, h: 360 });
        assert_eq!(px(&img, 2, 2), FILL, "neutral fill");
        assert_eq!(px(&img, 180, 180), FILL, "inside the phone");
        assert_eq!(px(&img, 180 + 34, 180), GLYPH, "the phone's outline");
        assert_eq!(px(&img, 180, 180 - 58), GLYPH);
        let lost = placeholder_image(true);
        assert_eq!(px(&lost, 2, 2), FILL);
        assert_eq!(px(&lost, 180, 180), GLYPH_LOST, "struck through");
        assert_eq!(px(&lost, 180 + 34, 180), GLYPH_LOST, "dimmed");
        assert!(img.data.chunks(4).all(|p| p[3] == 255), "opaque");
        assert_eq!(placeholder(false).0.size(), SizePx { w: 360, h: 360 });
    }

    #[test]
    fn a_picture_decodes_and_a_mirrored_one_is_flipped_back() {
        let f = decode(JPEG, false).expect("decode");
        assert_eq!(f.0.size(), SizePx { w: 64, h: 32 });
        let mut img = sc_text::decode_image(JPEG).expect("decode");
        assert!(
            px(&img, 4, 16)[0] > 180 && px(&img, 60, 16)[2] > 180,
            "red | blue"
        );
        flip(&mut img);
        assert!(
            px(&img, 4, 16)[2] > 180 && px(&img, 60, 16)[0] > 180,
            "blue | red"
        );
        assert!(decode(b"not a jpeg", false).is_err());
        assert!(decode(&vec![0u8; MAX_JPEG_BYTES + 1], false).is_err());
    }

    #[test]
    fn the_feed_shows_a_live_picture_else_the_placeholder() {
        let mut feed = Feed::default();
        let mut view = PhoneView {
            name: "Ada’s iPhone".into(),
            ..Default::default()
        };
        assert_eq!(feed.frame(&view, false).1, Shows::Placeholder);
        view.picture = Some(picture(3, JPEG));
        assert_eq!(
            feed.frame(&view, false).1,
            Shows::Placeholder,
            "not live: a stale picture is not shown in the Preview window"
        );
        assert_eq!(
            feed.frame(&view, true).1,
            Shows::Picture(3),
            "the editor shows the last one"
        );
        view.live = true;
        let (f, shows) = feed.frame(&view, false);
        assert_eq!(shows, Shows::Picture(3));
        assert_eq!(f.0.size(), SizePx { w: 64, h: 32 });
        view.picture = Some(picture(4, b"broken"));
        assert_eq!(feed.frame(&view, false).1, Shows::Placeholder);
        view.live = false;
        view.lost = true;
        let (f, shows) = feed.frame(&view, false);
        assert_eq!(shows, Shows::Lost);
        assert_eq!(f.0.size(), SizePx { w: 360, h: 360 });
    }
}
