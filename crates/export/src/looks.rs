//! What the editors show beside the controls for a clip's picture (ADR-126): the filters on a
//! picture of the person's own, and the whole picture its crop is drawn on.

use std::path::Path;
use std::sync::Arc;

use sc_core::image::RgbaImage;
use sc_core::look::Look;
use sc_core::project::ProjectV1;
use sc_decode::{SegmentFrame, SegmentFrameSource};
use sc_geometry::{RectPx, SizePx, even_round};
use sc_platform::{Decoder, Error, FrameBuffer, Result};
use sc_render::{
    Backend, Compositor, Film, Finish, FrameJob, Grade, OutputFormat, Pixels, TextLayer,
};
use sc_tracks::nv12::{PackedOrder, packed_to_nv12};

/// The screen as it was recorded at `rec_ns`; `None` where nothing was.
pub fn whole(
    project: &ProjectV1,
    dir: &Path,
    decoder: Arc<dyn Decoder>,
    rec_ns: i64,
) -> Result<Option<RgbaImage>> {
    let frame = SegmentFrameSource::open(project, dir, decoder)?.frame_at(rec_ns)?;
    let shows = |f: &SegmentFrame| f.content_px.w > 1 && f.content_px.h > 1;
    let Some(f) = frame.filter(shows) else {
        return Ok(None);
    };
    crate::film::still(&f.frame, Some(f.content_px)).map(Some)
}

/// `picture` side by side, `cell` large each: as it is, then with each filter in the order they
/// are listed.
pub fn strip(picture: &RgbaImage, cell: SizePx) -> Result<RgbaImage> {
    let even = SizePx {
        w: picture.size.w / 2 * 2,
        h: picture.size.h / 2 * 2,
    };
    if even.w == 0 || even.h == 0 || cell.w == 0 || cell.h == 0 {
        return Err(Error::Other("a picture without a size has no looks".into()));
    }
    let nv12 = packed_to_nv12(&picture.data, picture.stride, even, PackedOrder::Rgba);
    let frame = FrameBuffer(Arc::new(nv12));
    let mut grades = vec![None];
    grades.extend(sc_core::look::FILTERS.iter().map(|f| {
        Grade::of(&Look {
            filter: Some(f.id.into()),
            ..Look::default()
        })
    }));
    let k = (f64::from(cell.w) / f64::from(even.w)).max(f64::from(cell.h) / f64::from(even.h));
    let part = |side: u32, of: u32| even_round(f64::from(side) / k).clamp(2, of);
    let src = RectPx {
        w: part(cell.w, even.w),
        h: part(cell.h, even.h),
        x: ((even.w - part(cell.w, even.w)) / 4 * 2) as i32,
        y: ((even.h - part(cell.h, even.h)) / 4 * 2) as i32,
    };
    let canvas = SizePx {
        w: cell.w * grades.len() as u32,
        h: cell.h,
    };
    let background = RgbaImage {
        size: canvas,
        stride: canvas.w as usize * 4,
        data: [0, 0, 0, 255].repeat(canvas.w as usize * canvas.h as usize),
    };
    let (kx, ky) = (cell.w as f32 / src.w as f32, cell.h as f32 / src.h as f32);
    let layers: Vec<TextLayer> = grades
        .into_iter()
        .enumerate()
        .map(|(i, grade)| {
            let x = i as u32 * cell.w;
            TextLayer {
                pixels: Pixels::Film(Box::new(Film {
                    frame: &frame,
                    src,
                    finish: Finish {
                        grade,
                        ..Finish::default()
                    },
                })),
                key: i as u64,
                to_canvas: [kx, 0.0, 0.0, ky, x as f32, 0.0],
                opacity: 1.0,
                clip: Some(RectPx {
                    x: x as i32,
                    y: 0,
                    w: cell.w,
                    h: cell.h,
                }),
            }
        })
        .collect();
    let job = FrameJob {
        canvas,
        background: &background,
        background_key: None,
        screen: None,
        pointer: None,
        camera: None,
        text: &layers,
        mix: None,
    };
    let out = Compositor::new(Backend::Auto)?.render(&job, OutputFormat::Rgba8)?;
    Ok(RgbaImage {
        size: out.size,
        stride: out.size.w as usize * 4,
        data: out.data,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_filter_shows_beside_the_picture_as_it_is() {
        let size = SizePx { w: 171, h: 96 };
        let picture = RgbaImage {
            size,
            stride: size.w as usize * 4,
            data: [180, 90, 60, 255].repeat(size.w as usize * size.h as usize),
        };
        let cell = SizePx { w: 96, h: 64 };
        let s = strip(&picture, cell).expect("drawn");
        let filters = sc_core::look::FILTERS;
        assert_eq!(s.size.w, 96 * (filters.len() as u32 + 1));
        let at = |i: usize| {
            let o = 32 * s.stride + (i * 96 + 48) * 4;
            [s.data[o], s.data[o + 1], s.data[o + 2]].map(i32::from)
        };
        let plain = at(0);
        for (v, want) in plain.into_iter().zip([180, 90, 60]) {
            assert!((v - want).abs() <= 4, "{plain:?}");
        }
        for (i, f) in filters.iter().enumerate() {
            assert_ne!(at(i + 1), plain, "{}", f.id);
        }
    }
}
