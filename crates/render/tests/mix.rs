//! One picture coming in over another: what the CPU reference draws, and that the GPU draws the
//! same. Without a wgpu adapter the GPU half prints `SKIPPED:` and passes, unless
//! `SC_REQUIRE_GPU=1`.

use std::sync::Arc;

use sc_core::image::RgbaImage;
use sc_geometry::{RectPx, SizePx};
use sc_platform::{CpuNv12Frame, FrameBuffer};
use sc_render::{
    Backend, CameraLayer, Compositor, FrameJob, Mix, MixKind, OutputFormat, ScreenLayer, TextLayer,
    cpu, diff,
};

const CANVAS: SizePx = SizePx { w: 64, h: 40 };
const BIG: SizePx = SizePx { w: 640, h: 360 };
const KINDS: [MixKind; 4] = [
    MixKind::Dissolve,
    MixKind::SlideLeft,
    MixKind::SlideUp,
    MixKind::Wipe,
];

fn gpu() -> Option<Compositor> {
    let require = std::env::var("SC_REQUIRE_GPU").is_ok_and(|v| v == "1");
    match Compositor::new(Backend::Auto) {
        Ok(c) if c.adapter().is_some() => Some(c),
        Ok(_) if require => panic!("SC_REQUIRE_GPU=1 but no wgpu adapter"),
        Err(e) if require => panic!("SC_REQUIRE_GPU=1 but Compositor::new failed: {e}"),
        _ => {
            println!("SKIPPED: no wgpu adapter");
            None
        }
    }
}

fn solid(size: SizePx, rgba: [u8; 4]) -> RgbaImage {
    RgbaImage {
        size,
        stride: size.w as usize * 4,
        data: rgba.repeat((size.w * size.h) as usize),
    }
}

/// Every pixel says where it is: x, y, and which picture.
fn map(mark: u8) -> RgbaImage {
    let mut img = solid(CANVAS, [0, 0, mark, 255]);
    for (i, px) in img.data.chunks_mut(4).enumerate() {
        px[0] = (i % CANVAS.w as usize) as u8;
        px[1] = (i / CANVAS.w as usize) as u8;
    }
    img
}

fn plain(background: &RgbaImage) -> FrameJob<'_> {
    FrameJob {
        canvas: CANVAS,
        background,
        background_key: None,
        screen: None,
        pointer: None,
        camera: None,
        text: &[],
        mix: None,
    }
}

fn mixed(a: &RgbaImage, b: &RgbaImage, kind: MixKind, amount: f32) -> Vec<u8> {
    let job = FrameJob {
        mix: Some(Mix {
            from: Box::new(plain(a)),
            kind,
            amount,
            camera: None,
            over: &[],
        }),
        ..plain(b)
    };
    cpu::render_cpu(&job, OutputFormat::Rgba8)
        .expect("cpu")
        .data
}

fn px(data: &[u8], x: u32, y: u32) -> [u8; 3] {
    let o = ((y * CANVAS.w + x) * 4) as usize;
    [data[o], data[o + 1], data[o + 2]]
}

#[test]
fn every_kind_starts_on_the_old_picture_and_ends_on_the_new_one() {
    let (a, b) = (map(10), map(200));
    for kind in KINDS {
        assert_eq!(mixed(&a, &b, kind, 0.0), a.data, "{kind:?} at 0");
        assert_eq!(mixed(&a, &b, kind, 1.0), b.data, "{kind:?} at 1");
        assert_eq!(mixed(&a, &b, kind, f32::NAN), b.data, "{kind:?} at NaN");
    }
}

#[test]
fn half_way_each_kind_shows_its_own_parts_of_both() {
    let (a, b) = (map(10), map(200));
    let dissolve = mixed(&a, &b, MixKind::Dissolve, 0.5);
    assert_eq!(px(&dissolve, 5, 7), [5, 7, 105]);
    let left = mixed(&a, &b, MixKind::SlideLeft, 0.25);
    assert_eq!(px(&left, 0, 3), [16, 3, 10], "the old one has moved left");
    assert_eq!(px(&left, 47, 3), [63, 3, 10]);
    assert_eq!(px(&left, 48, 3), [0, 3, 200], "the new one follows it");
    let up = mixed(&a, &b, MixKind::SlideUp, 0.25);
    assert_eq!(px(&up, 9, 0), [9, 10, 10]);
    assert_eq!(px(&up, 9, 30), [9, 0, 200]);
    let wipe = mixed(&a, &b, MixKind::Wipe, 0.25);
    assert_eq!(px(&wipe, 15, 3), [15, 3, 200], "nothing moves");
    assert_eq!(px(&wipe, 16, 3), [16, 3, 10]);
}

#[test]
fn a_mix_of_two_sizes_is_an_error() {
    let (a, b) = (map(10), map(200));
    let mut from = plain(&a);
    from.canvas = SizePx { w: 32, h: 40 };
    let job = FrameJob {
        mix: Some(Mix {
            from: Box::new(from),
            kind: MixKind::Dissolve,
            amount: 0.5,
            camera: None,
            over: &[],
        }),
        ..plain(&b)
    };
    assert!(cpu::render_cpu(&job, OutputFormat::Rgba8).is_err());
}

fn frame(size: SizePx, seed: usize) -> FrameBuffer {
    let (w, h) = (size.w as usize, size.h as usize);
    FrameBuffer(Arc::new(CpuNv12Frame {
        size,
        y: (0..w * h).map(|i| (16 + (i * seed) % 219) as u8).collect(),
        uv: (0..w * h.div_ceil(2))
            .map(|i| (64 + (i * seed) % 128) as u8)
            .collect(),
        full_range: false,
    }))
}

#[test]
fn gpu_and_cpu_mix_whole_pictures_the_same() {
    let Some(mut gpu) = gpu() else { return };
    let canvas = SizePx { w: 320, h: 180 };
    let whole = RectPx {
        x: 0,
        y: 0,
        w: 640,
        h: 360,
    };
    let (one, two) = (frame(BIG, 3), frame(BIG, 7));
    let face = frame(SizePx { w: 160, h: 120 }, 5);
    let (bg_a, bg_b) = (
        solid(canvas, [20, 30, 40, 255]),
        solid(canvas, [90, 10, 60, 255]),
    );
    let label = solid(SizePx { w: 40, h: 12 }, [120, 60, 0, 128]);
    let layer = |key, x| TextLayer {
        pixels: sc_render::Pixels::Image(&label),
        key,
        to_canvas: [1.5, 0.2, -0.2, 1.5, x, 20.0],
        opacity: 0.8,
        clip: None,
    };
    let (under, over) = ([layer(1, 30.0)], [layer(1, 200.0), layer(2, 90.0)]);
    let camera = |x| CameraLayer {
        finish: Default::default(),
        frame: &face,
        src: RectPx {
            x: 20,
            y: 0,
            w: 120,
            h: 120,
        },
        dst: RectPx {
            x,
            y: 100,
            w: 70,
            h: 70,
        },
        radius_px: 35,
        mirror: true,
        border: Some((3, [255, 255, 255])),
        shadow: 120,
    };
    let screen = |frame, w| ScreenLayer {
        finish: Default::default(),
        frame,
        src: whole,
        dst: RectPx {
            x: 10,
            y: 10,
            w,
            h: w * 9 / 16,
        },
        redact: &[],
        style: Default::default(),
    };
    let job = |background, key, frame, w, x| FrameJob {
        canvas,
        background,
        background_key: Some(key),
        screen: Some(screen(frame, w)),
        pointer: Some(layer(3, 5.0)),
        camera: Some(camera(x)),
        text: &under,
        mix: None,
    };
    for kind in KINDS {
        for amount in [0.0, 0.3, 0.77, 1.0] {
            let mix = FrameJob {
                mix: Some(Mix {
                    from: Box::new(job(&bg_a, 1, &one, 256, 20)),
                    kind,
                    amount,
                    camera: Some(camera(120)),
                    over: &over,
                }),
                ..job(&bg_b, 2, &two, 200, 220)
            };
            for out in [OutputFormat::Rgba8, OutputFormat::I420Bt709Limited] {
                let g = gpu.render(&mix, out).expect("gpu");
                let c = cpu::render_cpu(&mix, out).expect("cpu");
                let d = diff(&g, &c);
                assert!(d.max <= 3, "{kind:?} {amount} {out:?}: {d:?}");
            }
        }
        let after = job(&bg_a, 1, &one, 256, 20);
        let g = gpu.render(&after, OutputFormat::Rgba8).expect("gpu");
        let c = cpu::render_cpu(&after, OutputFormat::Rgba8).expect("cpu");
        assert!(diff(&g, &c).max <= 2, "a plain picture after a mix");
    }
}
