//! The Preview window's renderer (ADR-043): the composed output (source in its frame, the
//! letterbox background, the camera). The source refreshes from a snapshot once a second; the
//! camera is live. A frame is rendered only when something it shows changed.
//!
//! On macOS it draws at the display's pixel size into a `CAMetalLayer` under the page (ADR-007),
//! and the page only learns the frame size. Elsewhere, or with `SC_PREVIEW=webview`, it renders
//! at the window's size in points and sends I420 frames to the page ("webview frames").

use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use sc_core::camera::camera_at;
use sc_core::image::RgbaImage;
use sc_core::project::Background;
use sc_geometry::{Ratio, RectPx, SizePx, camera_rects, even_round};
use sc_platform::FrameBuffer;
use sc_render::{Backend, Compositor, FrameJob, ScreenLayer};

use crate::core::Core;
use crate::phone_cam::{Feed, Shows};
use crate::preview::StageFrame;
use crate::sink::Sink;
use crate::still::{plain_background, rgba_to_nv12};

/// At most 60 draws a second: a 30 fps cap beat against the camera's own 30 fps and skipped
/// about one frame in five; between new frames the loop waits on the camera instead.
const FRAME_INTERVAL: Duration = Duration::from_millis(16);
const IDLE_WAIT: Duration = Duration::from_millis(30);
const SNAPSHOT_EVERY: Duration = Duration::from_millis(1000);
const OFFSCREEN_POLL: Duration = Duration::from_millis(100);
const CLEAR: [u8; 3] = [0x11, 0x11, 0x11];

/// The largest even-sized `ratio` rectangle inside `inner`.
pub fn fit(ratio: Ratio, inner: SizePx) -> SizePx {
    let r = ratio.as_f64();
    let (w, h) = (f64::from(inner.w), f64::from(inner.h));
    let (fw, fh) = if w / h > r { (h * r, h) } else { (w, w / r) };
    let even_cap = |v: u32| (v & !1).max(2);
    SizePx {
        w: even_round(fw).min(even_cap(inner.w)),
        h: even_round(fh).min(even_cap(inner.h)),
    }
}

pub struct StageInputs {
    pub source: Option<sc_platform::SourceSpec>,
    pub aspect: sc_geometry::Aspect,
    pub fit: sc_core::project::Fit,
    pub background: Background,
    /// The folder `background`'s image is read from.
    pub background_dir: PathBuf,
    pub key: Option<sc_core::project::CameraKey>,
    /// The phone chosen as the camera (ADR-088): its picture or a placeholder takes the camera's
    /// place.
    pub phone: Option<String>,
}

struct Snap {
    at: Instant,
    frame: Option<FrameBuffer>,
    size: Option<SizePx>,
}

#[derive(PartialEq)]
struct Shown {
    camera: Option<sc_core::time::HostTime>,
    phone: Option<Shows>,
    device: Option<sc_core::time::HostTime>,
    key: Option<sc_core::project::CameraKey>,
    background: u64,
    snapshot: Option<Instant>,
    canvas: SizePx,
    drawable: SizePx,
}

pub fn render_loop(core: Weak<Core>) {
    let mut compositor = match Compositor::new(Backend::Auto) {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!("stage renderer: {e}");
            return;
        }
    };
    let mut snap: Option<Snap> = None;
    let mut bg: Option<RgbaImage> = None;
    let mut bg_for: Option<(Background, PathBuf, SizePx)> = None;
    let mut bg_key = 0u64;
    let mut shown: Option<Shown> = None;
    let mut sink: Option<Sink> = None;
    let mut fitted: Option<f64> = None;
    let mut phone_feed = Feed::default();
    let mut told_phone: Option<serde_json::Value> = None;
    loop {
        let t0 = Instant::now();
        let Some(core) = core.upgrade() else { return };
        if core.exiting() {
            return;
        }
        let Some(inputs) = core.stage_inputs() else {
            snap = None;
            shown = None;
            fitted = None;
            told_phone = None;
            if let Some(sink) = &mut sink {
                sink.forget_page();
            }
            drop(core);
            std::thread::sleep(Duration::from_millis(200));
            continue;
        };
        let sink = sink.get_or_insert_with(|| {
            Sink::open(&compositor, "stage", || {
                #[cfg(target_os = "macos")]
                return core.stage_layer();
                #[cfg(not(target_os = "macos"))]
                Err("no native layer".into())
            })
        });
        let Some(page) = core.stage_page() else {
            drop(core);
            std::thread::sleep(Duration::from_millis(100));
            continue;
        };
        let drawable = sink.drawable(page);
        let camera_only = matches!(inputs.source, Some(sc_platform::SourceSpec::Camera { .. }));
        let device = matches!(inputs.source, Some(sc_platform::SourceSpec::Device { .. }));
        let device_seen = core.screens.frames_seen();
        let device_frame = device.then(|| core.screens.latest()).flatten();
        let window = SizePx {
            w: page.w.round() as u32,
            h: page.h.round() as u32,
        };
        if snap
            .as_ref()
            .is_none_or(|s| s.at.elapsed() >= SNAPSHOT_EVERY)
        {
            let img = inputs
                .source
                .as_ref()
                .filter(|_| !camera_only && !device)
                .and_then(|spec| {
                    core.platform
                        .screen()
                        .snapshot(
                            spec,
                            SizePx {
                                w: drawable.w.max(window.w).min(2560),
                                h: drawable.h.max(window.h).min(2560),
                            },
                        )
                        .map_err(|e| tracing::debug!("stage snapshot: {e}"))
                        .ok()
                });
            snap = Some(Snap {
                at: Instant::now(),
                size: img.as_ref().map(|i| i.size),
                frame: img.map(|i| FrameBuffer(Arc::new(rgba_to_nv12(&i)))),
            });
        }
        let cam_seen = core.camera.frames_seen();
        let cam_frame = core.camera.latest();
        let phone = inputs
            .phone
            .as_ref()
            .filter(|_| !camera_only)
            .map(|d| core.phone_view(d));
        let phone_frame = phone.as_ref().map(|v| phone_feed.frame(v, false));
        let label = phone
            .as_ref()
            .zip(phone_frame.as_ref())
            .map(|(v, (_, shows))| {
                serde_json::json!({
                    "name": v.name,
                    "picture": matches!(shows, Shows::Picture(_)),
                    "lost": *shows == Shows::Lost,
                })
            });
        if label != told_phone {
            core.emit(
                "stage-phone",
                label.clone().unwrap_or(serde_json::Value::Null),
            );
            told_phone = label;
        }
        let content = if camera_only {
            cam_frame.as_ref().map(|f| f.buffer.0.size())
        } else if device {
            device_frame.as_ref().map(|f| f.buffer.0.size())
        } else {
            snap.as_ref().and_then(|s| s.size)
        };
        let ratio = inputs
            .aspect
            .ratio()
            .or(content.map(Ratio::of))
            .unwrap_or(Ratio::new(16, 9));
        let r = ratio.as_f64();
        if (inputs.aspect.ratio().is_some() || content.is_some())
            && fitted.is_none_or(|f| (f - r).abs() > 0.01 * r)
        {
            fitted = Some(r);
            core.fit_stage_window(r);
        }
        let canvas = fit(ratio, drawable);
        if bg_for.as_ref().is_none_or(|(b, d, s)| {
            *b != inputs.background || *d != inputs.background_dir || *s != canvas
        }) {
            bg_for = Some((
                inputs.background.clone(),
                inputs.background_dir.clone(),
                canvas,
            ));
            bg = sc_text::rasterize_background(&inputs.background, canvas, &inputs.background_dir)
                .or_else(|e| {
                    tracing::warn!("stage background: {e}");
                    sc_text::rasterize_background(&plain_background(), canvas, Path::new("/"))
                })
                .map_err(|e| tracing::warn!("stage background: {e}"))
                .ok();
            bg_key += 1;
        }
        let now_showing = Shown {
            camera: cam_frame.as_ref().map(|f| f.pts),
            phone: phone_frame.as_ref().map(|(_, shows)| *shows),
            device: device_frame.as_ref().map(|f| f.pts),
            key: inputs.key.clone(),
            background: bg_key,
            snapshot: snap.as_ref().map(|s| s.at),
            canvas,
            drawable,
        };
        if shown.as_ref() == Some(&now_showing) {
            let (feed, seen) = if device {
                (core.screens.clone(), device_seen)
            } else {
                (core.camera.clone(), cam_seen)
            };
            drop(core);
            feed.wait_newer(seen, IDLE_WAIT);
            continue;
        }
        if let Some(background) = &bg {
            let main = if camera_only {
                cam_frame.as_ref().map(|f| &f.buffer)
            } else if device {
                device_frame.as_ref().map(|f| &f.buffer)
            } else {
                snap.as_ref().and_then(|s| s.frame.as_ref())
            };
            let screen = main.map(|f| {
                let size = f.0.size();
                let (src, dst) = sc_player::video::place(
                    inputs.fit,
                    sc_geometry::PointF { x: 0.5, y: 0.5 },
                    canvas,
                    RectPx {
                        x: 0,
                        y: 0,
                        w: size.w,
                        h: size.h,
                    },
                );
                ScreenLayer {
                    frame: f,
                    src,
                    dst,
                    redact: &[],
                }
            });
            let placement = inputs
                .key
                .as_ref()
                .filter(|_| !camera_only)
                .and_then(|k| camera_at(std::slice::from_ref(k), 0));
            let mut camera_dst = None;
            let camera_frame = match &phone_frame {
                Some((f, _)) => Some(f),
                None => cam_frame.as_ref().map(|f| &f.buffer),
            };
            let camera = camera_frame.zip(placement.as_ref()).map(|(f, p)| {
                let (layer, dst) = camera_layer(canvas, p, f);
                camera_dst = Some(dst);
                layer
            });
            let job = FrameJob {
                text: &[],
                background_key: Some(bg_key),
                canvas,
                background,
                screen,
                camera,
            };
            match sink.show(&core, &mut compositor, &job, drawable, None, CLEAR) {
                Ok(true) => {
                    shown = Some(now_showing);
                    core.stage_presented(StageFrame {
                        native: sink.native(),
                        drawable,
                        canvas,
                        camera: camera_dst,
                    });
                }
                Ok(false) => {
                    drop(core);
                    std::thread::sleep(OFFSCREEN_POLL);
                    continue;
                }
                Err(e) => tracing::warn!("stage render: {e}"),
            }
        }
        drop(core);
        std::thread::sleep(FRAME_INTERVAL.saturating_sub(t0.elapsed()));
    }
}

/// The camera bubble on a `canvas`: the same for a Mac camera's frame, a phone's picture and the
/// phone placeholder (ADR-088), so they share shape, size, corners, border and shadow.
pub fn camera_layer<'a>(
    canvas: SizePx,
    p: &sc_core::camera::CameraPlacement,
    f: &'a FrameBuffer,
) -> (sc_render::CameraLayer<'a>, sc_geometry::RectF) {
    let rects = camera_rects(canvas, f.0.size(), p.shape.aspect(), &p.pose);
    (sc_render::camera_layer(p, f, rects.dst), rects.dst)
}

pub fn spawn(core: &Arc<Core>) {
    let weak = Arc::downgrade(core);
    if let Err(e) = std::thread::Builder::new()
        .name("sc-stage".into())
        .spawn(move || render_loop(weak))
    {
        tracing::warn!("stage renderer thread: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_keeps_the_frame_shape_inside_the_window() {
        assert_eq!(
            fit(Ratio::new(16, 9), SizePx { w: 960, h: 960 }),
            SizePx { w: 960, h: 540 }
        );
        assert_eq!(
            fit(Ratio::new(9, 16), SizePx { w: 960, h: 600 }),
            SizePx { w: 338, h: 600 }
        );
        assert_eq!(
            fit(Ratio::new(1, 1), SizePx { w: 3, h: 3 }),
            SizePx { w: 2, h: 2 }
        );
    }
}

#[cfg(test)]
mod phone_tests {
    use super::*;
    use crate::phone_cam::{Feed, PhonePicture, PhoneView, Shows};
    use sc_core::camera::camera_at;
    use sc_core::project::CameraKey;
    use sc_render::OutputFormat;

    const CANVAS: SizePx = SizePx { w: 640, h: 360 };
    const BG: [u8; 3] = [0x20, 0x80, 0x20];

    fn render(camera: Option<(&FrameBuffer, &sc_core::camera::CameraPlacement)>) -> Vec<u8> {
        let mut c = Compositor::new(Backend::CpuOnly).expect("cpu");
        let bg = RgbaImage {
            size: CANVAS,
            stride: CANVAS.w as usize * 4,
            data: [BG[0], BG[1], BG[2], 255].repeat((CANVAS.w * CANVAS.h) as usize),
        };
        let job = FrameJob {
            text: &[],
            background_key: None,
            canvas: CANVAS,
            background: &bg,
            screen: None,
            camera: camera.map(|(f, p)| camera_layer(CANVAS, p, f).0),
        };
        c.render(&job, OutputFormat::Rgba8).expect("render").data
    }

    fn at(img: &[u8], x: f64, y: f64) -> [u8; 3] {
        let i = (y as usize * CANVAS.w as usize + x as usize) * 4;
        [img[i], img[i + 1], img[i + 2]]
    }

    fn near(a: [u8; 3], b: [u8; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 12)
    }

    fn key() -> sc_core::camera::CameraPlacement {
        let k = CameraKey {
            mirror: false,
            ..CameraKey::default_placement()
        };
        camera_at(&[k], 0).expect("placement")
    }

    /// ADR-088: a phone camera's bubble, with its picture or the placeholder, has a Mac camera's
    /// place and shape; without a picture the placeholder fills it, never a hole.
    #[test]
    fn a_phone_camera_bubble_is_drawn_like_a_mac_camera_with_and_without_a_picture() {
        let p = key();
        let mac = FrameBuffer(Arc::new(sc_platform::CpuNv12Frame::black(
            SizePx { w: 1280, h: 720 },
            false,
        )));
        let mut feed = Feed::default();
        let mut view = PhoneView {
            name: "Ada’s iPhone".into(),
            ..Default::default()
        };
        let (none, shows) = feed.frame(&view, false);
        assert_eq!(shows, Shows::Placeholder);
        let (_, mac_dst) = camera_layer(CANVAS, &p, &mac);
        let (_, phone_dst) = camera_layer(CANVAS, &p, &none);
        assert_eq!(
            mac_dst, phone_dst,
            "the same place and size as a Mac camera"
        );

        let blank = render(None);
        let (cx, cy) = (mac_dst.x + mac_dst.w / 2.0, mac_dst.y + mac_dst.h / 2.0);
        assert!(near(at(&blank, cx, cy), BG));
        let drawn = render(Some((&none, &p)));
        assert!(
            near(at(&drawn, cx, cy), [0x3a, 0x3a, 0x3c]),
            "the placeholder fills the bubble: {:?}",
            at(&drawn, cx, cy)
        );
        assert!(near(at(&drawn, 4.0, 4.0), BG), "outside the bubble");

        view.picture = Some(PhonePicture {
            seq: 1,
            jpeg: Arc::new(crate::phone_cam::tests::JPEG.to_vec()),
            mirrored: false,
            at: std::time::Instant::now(),
        });
        view.live = true;
        let (pic, shows) = feed.frame(&view, false);
        assert_eq!(shows, Shows::Picture(1));
        let (_, pic_dst) = camera_layer(CANVAS, &p, &pic);
        assert_eq!(pic_dst, mac_dst);
        let drawn = render(Some((&pic, &p)));
        let (lx, rx) = (cx - mac_dst.w * 0.2, cx + mac_dst.w * 0.2);
        let (l, r) = (at(&drawn, lx, cy), at(&drawn, rx, cy));
        assert!(l[0] > 150 && l[2] < 100, "red on the left: {l:?}");
        assert!(r[2] > 150 && r[0] < 100, "blue on the right: {r:?}");

        view.picture.as_mut().expect("picture").mirrored = true;
        view.picture.as_mut().expect("picture").seq = 2;
        let (flipped, _) = feed.frame(&view, false);
        let drawn = render(Some((&flipped, &p)));
        assert!(
            at(&drawn, lx, cy)[2] > 150,
            "a mirrored picture is flipped back"
        );
    }
}
