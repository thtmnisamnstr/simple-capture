//! The edited timeline's pictures: the screen segment frame, the camera frame and its placement
//! at any timeline time, ready for the compositor. The editor preview, thumbnails and every
//! export use this, so they show the same thing.

use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use sc_core::camera::{CameraPlacement, camera_at};
use sc_core::edit::{Doc, locate_in, starts};
use sc_core::image::RgbaImage;
use sc_core::pointer::{LOOKS_DIR, Log, Look, is_apart, section_rect};
use sc_core::project::{Annotation, Canvas, Fit, FrameStyle, PointerStyle, ProjectV1};
use sc_core::zoom::{sections, view_at};
use sc_decode::{SegmentFrame, SegmentFrameSource, TrackFrameSource};
use sc_geometry::{
    PointF, Ratio, RectF, RectPx, SizePx, camera_rects, contain_fit, cover_src_rect,
};
use sc_platform::{Decoder, Error, FrameBuffer, Result};
use sc_render::{FrameJob, Redact, ScreenLayer, ScreenStyle, TextLayer};
use sc_text::shape::{Shape, rasterize_shape};
use sc_text::{BackgroundCache, TextEngine, TextFrame};

pub struct TimelineVideo {
    source: SegmentFrameSource,
    /// Camera tracks by id, opened when first shown (`None`: the project has no such track).
    cameras: std::collections::HashMap<String, Option<TrackFrameSource>>,
    /// The recording's own camera track (ADR-080: not a take), shown by clips without a source.
    main_camera: Option<String>,
    project: ProjectV1,
    decoder: Arc<dyn Decoder>,
    doc: Doc,
    starts: Vec<i64>,
    camera_starts: Vec<i64>,
    backgrounds: BackgroundCache,
    project_dir: PathBuf,
    segment_sizes: Vec<SizePx>,
    text: Option<TextEngine>,
    text_failed: bool,
    pointer: Log,
    /// Rings were asked for before recording, where the system could not draw them.
    own_clicks: bool,
    looks: Option<Looks>,
    /// When each section began and where its picture was on screen then.
    sections: std::collections::HashMap<String, (i64, sc_geometry::RectPt)>,
    /// Drawn in place of the recording's own camera while its track is not in the project yet
    /// (a phone's camera before the merge, ADR-088). The editor sets it; exports never do.
    stand_in: Option<FrameBuffer>,
    /// The last frame's annotations, so one that has not moved is not drawn again.
    marks: std::collections::HashMap<u64, Arc<RgbaImage>>,
}

/// How long a click's ring shows after the press.
pub const CLICK_SHOW_NS: i64 = 450_000_000;

/// A click ring on the canvas: centre in canvas pixels and how far through its fade it is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClickMark {
    pub x: f32,
    pub y: f32,
    pub age: f32,
}

pub struct Composed {
    pub rec_ns: i64,
    /// Recording time of the camera picture (a take's own time for a take); `None` in a gap on
    /// an unlinked camera track.
    pub camera_rec_ns: Option<i64>,
    /// The overlay placing that camera picture: the take's own for a take.
    pub camera_overlay: Option<String>,
    pub screen: Option<SegmentFrame>,
    pub camera: Option<(FrameBuffer, CameraPlacement)>,
    /// `camera` is the stand-in set with [`TimelineVideo::set_camera_stand_in`] (ADR-088).
    pub camera_stand_in: bool,
    pub text: Vec<TextFrame>,
    pub marks: Vec<Mark>,
    pub redact: Vec<Redact>,
    /// Where `screen` is drawn; `None` when there is nothing to draw.
    pub placed: Option<Placed>,
    pub clicks: Vec<ClickMark>,
    pub pointer: Option<Drawn>,
    /// The part of the canvas the camera fills, below the screen, instead of being a bubble.
    pub camera_panel: Option<RectPx>,
    canvas_short: u32,
}

/// An annotation drawn for one frame, at `at` on the canvas.
#[derive(Debug, Clone)]
pub struct Mark {
    pub image: Arc<RgbaImage>,
    pub key: u64,
    pub at: (i32, i32),
    pub opacity: f32,
}

impl TimelineVideo {
    pub fn open(
        project: &ProjectV1,
        dir: &Path,
        decoder: Arc<dyn Decoder>,
        doc: Doc,
    ) -> Result<TimelineVideo> {
        let mut cameras = std::collections::HashMap::new();
        let main_camera = main_camera_track(project, &doc);
        if let Some(id) = &main_camera {
            cameras.insert(
                id.clone(),
                TrackFrameSource::open(project, dir, decoder.clone(), id)?,
            );
        }
        Ok(TimelineVideo {
            source: SegmentFrameSource::open(project, dir, decoder.clone())?,
            cameras,
            main_camera,
            project: project.clone(),
            decoder,
            starts: starts(&doc.edl),
            camera_starts: starts(doc.camera_clips()),
            doc,
            backgrounds: BackgroundCache::new(2),
            project_dir: dir.to_path_buf(),
            segment_sizes: project
                .recording
                .screen
                .segments
                .iter()
                .map(|s| SizePx {
                    w: s.content_px.w,
                    h: s.content_px.h,
                })
                .collect(),
            text: None,
            text_failed: false,
            own_clicks: own_clicks(project),
            looks: is_apart(project).then(|| Looks::new(project, dir)),
            pointer: if own_clicks(project) || is_apart(project) {
                Log::read(dir)
            } else {
                Log::default()
            },
            sections: project
                .recording
                .screen
                .segments
                .iter()
                .filter_map(|s| Some((s.id.clone(), (s.start_rec_ns, section_rect(s)?))))
                .collect(),
            stand_in: None,
            marks: std::collections::HashMap::new(),
        })
    }

    /// A frame to show, placed by the recording's own camera overlay, while that camera's track
    /// is missing (ADR-088); `None` shows nothing there, as before.
    pub fn set_camera_stand_in(&mut self, frame: Option<FrameBuffer>) {
        self.stand_in = frame;
    }

    /// Takes up a project whose tracks changed (a camera take was added); cameras reopen when
    /// next shown.
    pub fn set_project(&mut self, project: &ProjectV1) {
        if self.project.recording.tracks != project.recording.tracks {
            self.project = project.clone();
            self.cameras.clear();
        }
    }

    pub fn set_doc(&mut self, doc: Doc) {
        self.main_camera = main_camera_track(&self.project, &doc);
        self.starts = starts(&doc.edl);
        self.camera_starts = starts(doc.camera_clips());
        self.doc = doc;
    }

    pub fn duration(&self) -> i64 {
        *self.starts.last().unwrap_or(&0)
    }

    pub fn canvas_ratio(&self) -> Ratio {
        let c = &self.doc.output.canvas;
        let reference = sc_geometry::reference_canvas_size(c.aspect, c.ratio, &self.segment_sizes);
        c.aspect.ratio().unwrap_or(Ratio::of(reference))
    }

    /// The frame at `tl_ns` on a `canvas`; past the end, the last frame.
    pub fn compose(&mut self, tl_ns: i64, canvas: SizePx) -> Result<Composed> {
        let end = self.duration();
        if end <= 0 {
            return Err(Error::Other("sc_player: the timeline is empty".into()));
        }
        let tl = tl_ns.clamp(0, end - 1);
        let loc = locate_in(&self.doc.edl, &self.starts, tl)
            .ok_or_else(|| Error::Other(format!("sc_player: no clip at {tl} ns")))?;
        let rec = loc.rec_ns;
        let screen_shown = !self.doc.edl.clips[loc.index].hidden;
        let mut screen = if screen_shown {
            self.source.frame_at(rec)?
        } else {
            None
        };
        let shown = match &self.doc.camera_edl {
            None => self.main_camera.clone().map(|t| (t, rec)),
            Some(cam) => locate_in(cam, &self.camera_starts, tl)
                .filter(|l| !cam.clips[l.index].hidden)
                .and_then(|l| {
                    let track = cam.clips[l.index]
                        .source
                        .clone()
                        .or_else(|| self.main_camera.clone())?;
                    Some((track, l.rec_ns))
                }),
        };
        let camera_rec = match &self.doc.camera_edl {
            None => Some(rec),
            Some(_) => shown.as_ref().map(|s| s.1),
        };
        let overlay = shown.as_ref().and_then(|(track, _)| {
            self.doc
                .camera_layout
                .overlays
                .iter()
                .find(|o| &o.track_id == track)
        });
        let camera_overlay = overlay.map(|o| o.id.clone());
        let keys = overlay.map(|o| o.keyframes.clone());
        let mut camera = None;
        let mut camera_stand_in = false;
        let mut camera_panel = None;
        let mut area = whole_of(canvas);
        if let Some((_, cam_rec)) = &shown
            && screen_shown
            && let Some((above, below)) = halves(&self.doc.output.canvas, canvas)
            && keys
                .as_ref()
                .is_some_and(|k| camera_at(k, *cam_rec).is_some())
        {
            (area, camera_panel) = (above, Some(below));
        }
        let stand_in = shown
            .as_ref()
            .filter(|(t, _)| self.main_camera.as_ref() == Some(t))
            .and_then(|_| self.stand_in.clone());
        if let Some((track, cam_rec)) = shown
            && let Some((f, standing_in)) = match self.camera_source(&track)? {
                Some(src) => src.frame_at(cam_rec)?.map(|f| (f, false)),
                None => stand_in.map(|f| (f, true)),
            }
        {
            let placement = keys.and_then(|k| camera_at(&k, cam_rec));
            if screen_shown {
                camera = placement.map(|p| (f, p));
                camera_stand_in = standing_in && camera.is_some();
            } else {
                screen = Some(full_frame(f));
            }
        }
        let text = self.text_at(tl_ns.clamp(0, end), canvas);
        let placed = screen
            .as_ref()
            .filter(|f| f.content_px.w > 0 && f.content_px.h > 0)
            .map(|f| {
                let mut p = Placed::new(&self.doc, &f.segment_id, rec, canvas, area, f.content_px);
                if !screen_shown {
                    p.style.view = None;
                }
                p
            });
        let on_screen = placed.filter(|_| screen_shown);
        let clicks = match (screen.as_ref(), &on_screen) {
            (Some(f), Some(p)) => self.click_marks(rec, &f.segment_id, p),
            _ => Vec::new(),
        };
        let pointer = match (screen.as_ref(), &on_screen) {
            (Some(f), Some(p)) => self.pointer_at(rec, &f.segment_id, p),
            _ => None,
        };
        let marks = on_screen.map_or_else(Vec::new, |p| self.marks_at(rec, &p, canvas));
        let redact = on_screen.map_or_else(Vec::new, |p| {
            recrop(&redactions_at(&self.doc, rec), p.content, p.src)
        });
        Ok(Composed {
            rec_ns: rec,
            camera_rec_ns: camera_rec,
            camera_overlay,
            screen,
            camera,
            camera_stand_in,
            text,
            marks,
            redact,
            placed,
            clicks,
            pointer,
            camera_panel,
            canvas_short: canvas.w.min(canvas.h),
        })
    }

    fn camera_source(&mut self, track: &str) -> Result<Option<&mut TrackFrameSource>> {
        if !self.cameras.contains_key(track) {
            let src = TrackFrameSource::open(
                &self.project,
                &self.project_dir,
                self.decoder.clone(),
                track,
            )?;
            self.cameras.insert(track.to_string(), src);
        }
        Ok(self.cameras.get_mut(track).and_then(Option::as_mut))
    }

    /// Rings for the presses of the last [`CLICK_SHOW_NS`] that fall inside this picture.
    fn click_marks(&self, rec: i64, segment: &str, placed: &Placed) -> Vec<ClickMark> {
        let Some((since, on)) = self.sections.get(segment) else {
            return Vec::new();
        };
        let wanted = match self.looks {
            Some(_) => self.doc.pointer.click == PointerStyle::RING,
            None => self.own_clicks,
        };
        if !wanted {
            return Vec::new();
        }
        let presses = &self.pointer.presses;
        let from = presses.partition_point(|c| c.t_rec_ns < rec - CLICK_SHOW_NS);
        presses[from..]
            .iter()
            .take_while(|c| c.t_rec_ns <= rec)
            .filter_map(|c| {
                let p = placed.point(self.pointer.press_in(c, *since, *on)?)?;
                Some(ClickMark {
                    x: p.x as f32,
                    y: p.y as f32,
                    age: ((rec - c.t_rec_ns) as f64 / CLICK_SHOW_NS as f64) as f32,
                })
            })
            .collect()
    }

    /// The pointer as the project draws it, when it was recorded apart from the picture.
    fn pointer_at(&mut self, rec: i64, segment: &str, placed: &Placed) -> Option<Drawn> {
        let style = self.doc.pointer.checked();
        let looks = self.looks.as_mut()?;
        if !style.shown {
            return None;
        }
        let (since, on) = *self.sections.get(segment)?;
        let look = self.pointer.look(rec)?;
        let span = looks
            .spans
            .iter()
            .find(|s| s.0 <= rec && rec < s.1)
            .filter(|_| style.smooth)
            .copied();
        let at = self.pointer.at(rec, since, on, span)?;
        let opacity = if style.hide_still {
            self.pointer.in_use(rec) as f32
        } else {
            1.0
        };
        if opacity <= 0.0 {
            return None;
        }
        let pressed = if style.click == PointerStyle::PRESS {
            self.pointer.pressed(rec)
        } else {
            0.0
        };
        let whole = placed.whole();
        let k = style.size * (1.0 - PRESS_SHRINK * pressed);
        let (px, py) = (whole.w / on.w * k, whole.h / on.h * k);
        let (key, image) = looks.image(&look, look.w * px)?;
        Some(Drawn {
            to_canvas: [
                (look.w * px / f64::from(image.size.w)) as f32,
                0.0,
                0.0,
                (look.h * py / f64::from(image.size.h)) as f32,
                (whole.x + at.x * whole.w - look.x * px) as f32,
                (whole.y + at.y * whole.h - look.y * py) as f32,
            ],
            image,
            key,
            opacity,
        })
    }

    fn marks_at(&mut self, rec: i64, placed: &Placed, canvas: SizePx) -> Vec<Mark> {
        let mut drawn = std::collections::HashMap::new();
        let mut out = Vec::new();
        for a in &self.doc.annotations {
            if rec < a.start_rec_ns || a.end_rec_ns <= rec {
                continue;
            }
            let shape = placed.shape(a, canvas);
            let Some(area) = shape.area(placed.dst) else {
                continue;
            };
            let key = mark_key(&shape, area);
            let image = match self.marks.get(&key) {
                Some(i) => i.clone(),
                None => match rasterize_shape(&shape, area) {
                    Ok(i) => Arc::new(i),
                    Err(e) => {
                        tracing::warn!("sc_player: annotation: {e}");
                        continue;
                    }
                },
            };
            drawn.insert(key, image.clone());
            let edge = (rec - a.start_rec_ns).min(a.end_rec_ns - rec);
            out.push(Mark {
                image,
                key,
                at: (area.x, area.y),
                opacity: ((edge + 1) as f32 / MARK_FADE_NS as f32).min(1.0),
            });
        }
        self.marks = drawn;
        out
    }

    fn text_at(&mut self, tl: i64, canvas: SizePx) -> Vec<TextFrame> {
        if self.doc.text.is_empty() || self.text_failed {
            return Vec::new();
        }
        if self.text.is_none() {
            match TextEngine::new() {
                Ok(e) => self.text = Some(e),
                Err(e) => {
                    tracing::warn!("sc_player: no text engine, text is not drawn: {e}");
                    self.text_failed = true;
                    return Vec::new();
                }
            }
        }
        let Some(engine) = self.text.as_mut() else {
            return Vec::new();
        };
        engine
            .frames(&self.doc.text, tl, canvas)
            .unwrap_or_else(|e| {
                tracing::warn!("sc_player: text: {e}");
                Vec::new()
            })
    }

    pub fn background(&mut self, canvas: SizePx) -> Result<Arc<RgbaImage>> {
        self.backgrounds
            .get(
                &self.doc.output.canvas.background,
                canvas,
                &self.project_dir,
            )
            .map_err(|e| Error::Other(format!("sc_player: background: {e}")))
    }
}

/// The recording's own camera track: the track of the first overlay that is not a camera take's.
pub fn main_camera_track(project: &ProjectV1, doc: &Doc) -> Option<String> {
    let is_take = |id: &str| {
        project
            .recording
            .tracks
            .iter()
            .any(|t| t.id == id && t.take.is_some())
    };
    doc.camera_layout
        .overlays
        .iter()
        .find(|o| !is_take(&o.track_id))
        .map(|o| o.track_id.clone())
}

/// How much smaller the pointer gets while a button is down.
const PRESS_SHRINK: f64 = 0.25;

/// A pointer placed on the canvas: image pixels to canvas pixels by `to_canvas`.
#[derive(Debug, Clone)]
pub struct Drawn {
    pub image: Arc<RgbaImage>,
    pub key: u64,
    pub to_canvas: [f32; 6],
    pub opacity: f32,
}

/// The pictures of a pointer recorded apart, each read when first shown.
struct Looks {
    dir: PathBuf,
    spans: Vec<(i64, i64)>,
    /// By number: the picture, then its halves, down to a few pixels.
    read: std::collections::HashMap<u32, (u64, Vec<Arc<RgbaImage>>)>,
}

impl Looks {
    fn new(project: &ProjectV1, dir: &Path) -> Looks {
        Looks {
            dir: dir.join(LOOKS_DIR),
            spans: sections(project),
            read: std::collections::HashMap::new(),
        }
    }

    /// The picture to draw `width` canvas pixels wide without shrinking it past half, and its key.
    fn image(&mut self, look: &Look, width: f64) -> Option<(u64, Arc<RgbaImage>)> {
        let dir = &self.dir;
        let (key, sizes) = self.read.entry(look.n).or_insert_with(|| {
            let read = std::fs::read(dir.join(format!("{}.png", look.n)))
                .map_err(|e| e.to_string())
                .and_then(|b| sc_text::decode_image(&b).map_err(|e| e.to_string()));
            match read {
                Ok(i) => (look_key(&i), halves_of(i)),
                Err(e) => {
                    tracing::warn!("sc_player: pointer {}: {e}", look.n);
                    (0, Vec::new())
                }
            }
        });
        let i = sizes
            .iter()
            .rposition(|i| f64::from(i.size.w) >= width)
            .unwrap_or(0);
        Some((key.wrapping_add(i as u64), sizes.get(i)?.clone()))
    }
}

fn halves_of(image: RgbaImage) -> Vec<Arc<RgbaImage>> {
    let mut out = vec![Arc::new(image)];
    while let Some(last) = out.last().filter(|l| l.size.w >= 16 && l.size.h >= 16) {
        let size = SizePx {
            w: last.size.w / 2,
            h: last.size.h / 2,
        };
        let stride = size.w as usize * 4;
        let mut data = vec![0u8; stride * size.h as usize];
        for (y, row) in data.chunks_mut(stride).enumerate() {
            for (i, v) in row.iter_mut().enumerate() {
                let (x, c) = (i / 4, i % 4);
                let at = |dx, dy| {
                    u32::from(last.data[(2 * y + dy) * last.stride + (2 * x + dx) * 4 + c])
                };
                *v = ((at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1) + 2) / 4) as u8;
            }
        }
        out.push(Arc::new(RgbaImage { size, stride, data }));
    }
    out
}

/// By what it looks like: a compositor outlives the project, and every project numbers its own.
fn look_key(i: &RgbaImage) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    ("pointer", i.size.w, i.size.h, i.stride).hash(&mut h);
    i.data.hash(&mut h);
    h.finish()
}

const MARK_FADE_NS: i64 = 150_000_000;

fn mark_key(s: &Shape, area: RectPx) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.kind.hash(&mut h);
    let place = [s.from.x, s.from.y, s.to.x, s.to.y, s.width];
    for v in place.iter().chain(&s.color.0) {
        v.to_bits().hash(&mut h);
    }
    (area.x, area.y, area.w, area.h).hash(&mut h);
    h.finish()
}

const RING_PX: u32 = 128;
const RING_KEY: u64 = 0x5c_c11c_4116;

/// A soft yellow ring with a faint fill, drawn at each click.
fn ring_image() -> &'static RgbaImage {
    static RING: std::sync::OnceLock<RgbaImage> = std::sync::OnceLock::new();
    RING.get_or_init(|| {
        let n = RING_PX as usize;
        let mut data = vec![0u8; n * n * 4];
        let c = n as f32 / 2.0;
        let (outer, width) = (c - 2.0, 9.0f32);
        for y in 0..n {
            for x in 0..n {
                let d = ((x as f32 + 0.5 - c).powi(2) + (y as f32 + 0.5 - c).powi(2)).sqrt();
                let edge = (outer - d).clamp(0.0, 1.0);
                let ring = edge * (d - (outer - width) + 1.0).clamp(0.0, 1.0);
                let fill = edge * 0.22;
                let a = (ring * 0.95 + fill * (1.0 - ring)).clamp(0.0, 1.0);
                let i = (y * n + x) * 4;
                data[i] = (255.0 * a) as u8;
                data[i + 1] = (214.0 * a) as u8;
                data[i + 2] = (10.0 * a) as u8;
                data[i + 3] = (255.0 * a) as u8;
            }
        }
        RgbaImage {
            size: SizePx {
                w: RING_PX,
                h: RING_PX,
            },
            stride: n * 4,
            data,
        }
    })
}

fn own_clicks(project: &ProjectV1) -> bool {
    let screen = &project.recording.screen;
    screen.click_highlight && screen.extra.get("own_clicks") == Some(&serde_json::Value::Bool(true))
}

/// The framing of the section `segment`: its own, or the canvas default with a centred crop.
pub fn framing(doc: &Doc, segment: Option<&str>) -> (Fit, PointF) {
    let centre = PointF { x: 0.5, y: 0.5 };
    segment
        .and_then(|id| doc.output.segment_framing.as_ref()?.get(id))
        .map_or((doc.output.canvas.fit, centre), |f| (f.fit, f.focus_norm))
}

/// Source crop and canvas destination of a main picture: all of it fitted inside, or cropped
/// around `focus` (fractions of the picture) to fill the whole canvas, less the frame's padding.
pub fn place(
    fit: Fit,
    focus: PointF,
    frame: Option<&FrameStyle>,
    canvas: SizePx,
    content: RectPx,
) -> (RectPx, RectPx) {
    place_in(fit, focus, frame, canvas, whole_of(canvas), content)
}

fn whole_of(size: SizePx) -> RectPx {
    RectPx {
        x: 0,
        y: 0,
        w: size.w,
        h: size.h,
    }
}

/// Where the screen and the camera go in a tall frame with the screen above the camera.
fn halves(c: &Canvas, canvas: SizePx) -> Option<(RectPx, RectPx)> {
    let share = c.checked().screen_above.filter(|_| canvas.h > canvas.w)?;
    let above = ((f64::from(canvas.h) * share / 2.0).round() as u32 * 2).min(canvas.h - 1);
    let part = |y, h| RectPx {
        x: 0,
        y,
        w: canvas.w,
        h,
    };
    Some((part(0, above), part(above as i32, canvas.h - above)))
}

/// [`place`] in the part `area` of the canvas.
fn place_in(
    fit: Fit,
    focus: PointF,
    frame: Option<&FrameStyle>,
    canvas: SizePx,
    area: RectPx,
    content: RectPx,
) -> (RectPx, RectPx) {
    let size = SizePx {
        w: content.w,
        h: content.h,
    };
    let pad = frame.map_or(0, |f| in_px(f.padding_1080, canvas));
    let pad = pad.min(area.w.min(area.h).div_ceil(4));
    let inside = SizePx {
        w: area.w.saturating_sub(2 * pad).max(2),
        h: area.h.saturating_sub(2 * pad).max(2),
    };
    let set_in = |r: RectPx| RectPx {
        x: area.x + r.x + pad as i32,
        y: area.y + r.y + pad as i32,
        ..r
    };
    match fit {
        Fit::Contain => (content, set_in(contain_fit(inside, size))),
        Fit::Cover => {
            let c = cover_src_rect(size, inside, focus);
            let src = RectPx {
                x: content.x + c.x.round() as i32,
                y: content.y + c.y.round() as i32,
                w: (c.w.round() as u32).clamp(1, content.w),
                h: (c.h.round() as u32).clamp(1, content.h),
            };
            let dst = set_in(RectPx {
                x: 0,
                y: 0,
                w: inside.w,
                h: inside.h,
            });
            (src, dst)
        }
    }
}

/// A length in 1080ths of the canvas's short side, in its pixels.
fn in_px(v_1080: f64, canvas: SizePx) -> u32 {
    (v_1080 * f64::from(canvas.w.min(canvas.h)) / 1080.0).round() as u32
}

/// Rounded corners and a shadow for a frame on `canvas`.
pub fn frame_look(frame: Option<&FrameStyle>, canvas: SizePx) -> ScreenStyle {
    frame.map_or_else(ScreenStyle::default, |f| ScreenStyle {
        view: None,
        radius_px: in_px(f.radius_1080, canvas),
        shadow: (f.shadow.clamp(0.0, 1.0) * 255.0).round() as u8,
    })
}

/// A main picture placed on the canvas: its crop, where that is drawn, and the part of the crop
/// a zoom shows there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    pub content: RectPx,
    pub src: RectPx,
    pub dst: RectPx,
    pub style: ScreenStyle,
}

impl Placed {
    pub fn new(
        doc: &Doc,
        segment: &str,
        rec: i64,
        canvas: SizePx,
        area: RectPx,
        content: RectPx,
    ) -> Placed {
        let (fit, focus) = framing(doc, Some(segment));
        let frame = doc
            .output
            .canvas
            .frame
            .as_ref()
            .and_then(FrameStyle::checked);
        let (src, dst) = place_in(fit, focus, frame.as_ref(), canvas, area, content);
        let within = |at: f64, from: i32, len: u32, src0: i32, src_len: u32| {
            (f64::from(from) + at * f64::from(len) - f64::from(src0)) / f64::from(src_len.max(1))
        };
        let view = view_at(&doc.zooms, rec, |p| PointF {
            x: within(p.x, content.x, content.w, src.x, src.w),
            y: within(p.y, content.y, content.h, src.y, src.h),
        });
        Placed {
            content,
            src,
            dst,
            style: ScreenStyle {
                view,
                ..frame_look(frame.as_ref(), canvas)
            },
        }
    }

    /// Where the whole picture would land on the canvas, past its edges when cropped or zoomed.
    pub fn whole(&self) -> RectF {
        let [vx, vy, vw, vh] = self.style.view.unwrap_or([0.0, 0.0, 1.0, 1.0]);
        let (kx, ky) = (
            f64::from(self.dst.w) / (f64::from(self.src.w.max(1)) * vw),
            f64::from(self.dst.h) / (f64::from(self.src.h.max(1)) * vh),
        );
        RectF {
            x: f64::from(self.dst.x)
                - (f64::from(self.src.x - self.content.x) + vx * f64::from(self.src.w)) * kx,
            y: f64::from(self.dst.y)
                - (f64::from(self.src.y - self.content.y) + vy * f64::from(self.src.h)) * ky,
            w: f64::from(self.content.w) * kx,
            h: f64::from(self.content.h) * ky,
        }
    }

    /// Where `a` is on the canvas, its line growing with a zoom like the picture under it.
    fn shape(&self, a: &Annotation, canvas: SizePx) -> Shape {
        let r = self.whole();
        let at = |p: PointF| PointF {
            x: r.x + p.x * r.w,
            y: r.y + p.y * r.h,
        };
        let short = f64::from(canvas.w.min(canvas.h));
        let zoom = 1.0 / self.style.view.map_or(1.0, |v| v[2]);
        Shape {
            kind: a.kind.clone(),
            from: at(a.from_norm),
            to: at(a.to_norm),
            width: a.width_1080 * short / 1080.0 * zoom,
            color: a.color,
        }
    }

    /// `at` (fractions of the whole picture) on the canvas; `None` where it is not shown.
    pub fn point(&self, at: PointF) -> Option<PointF> {
        let r = self.whole();
        let p = PointF {
            x: r.x + at.x * r.w,
            y: r.y + at.y * r.h,
        };
        let d = self.dst;
        let inside = p.x >= f64::from(d.x)
            && p.y >= f64::from(d.y)
            && p.x <= f64::from(d.x) + f64::from(d.w)
            && p.y <= f64::from(d.y) + f64::from(d.h);
        inside.then_some(p)
    }
}

/// Blur boxes given as fractions of `whole`, as fractions of `crop` instead (the renderer takes
/// them as fractions of the drawn source).
fn recrop(redact: &[Redact], whole: RectPx, crop: RectPx) -> Vec<Redact> {
    if crop == whole {
        return redact.to_vec();
    }
    let (ox, oy) = (
        f64::from(crop.x - whole.x) / f64::from(whole.w),
        f64::from(crop.y - whole.y) / f64::from(whole.h),
    );
    let (sx, sy) = (
        f64::from(whole.w) / f64::from(crop.w),
        f64::from(whole.h) / f64::from(crop.h),
    );
    redact
        .iter()
        .map(|r| Redact {
            rect: [
                (r.rect[0] - ox) * sx,
                (r.rect[1] - oy) * sy,
                r.rect[2] * sx,
                r.rect[3] * sy,
            ],
            ..*r
        })
        .collect()
}

/// The camera filling the picture where the screen track has a gap.
fn full_frame(frame: FrameBuffer) -> SegmentFrame {
    let size = frame.0.size();
    SegmentFrame {
        segment_id: "camera".into(),
        frame_px: size,
        content_px: RectPx {
            x: 0,
            y: 0,
            w: size.w,
            h: size.h,
        },
        frame,
        held: false,
    }
}

/// The blur boxes over recording time `rec`, in the order they were added.
pub fn redactions_at(doc: &Doc, rec: i64) -> Vec<Redact> {
    doc.redactions
        .iter()
        .filter(|r| r.start_rec_ns <= rec && rec < r.end_rec_ns)
        .map(|r| Redact {
            rect: [r.rect_norm.x, r.rect_norm.y, r.rect_norm.w, r.rect_norm.h],
            black: r.style == sc_core::project::RedactStyle::Black,
        })
        .collect()
}

impl Composed {
    /// The annotations, then the text, then any click rings on top.
    pub fn text_layers(&self) -> Vec<TextLayer<'_>> {
        let marks = self.marks.iter().map(|m| TextLayer {
            image: &m.image,
            key: m.key,
            to_canvas: [1.0, 0.0, 0.0, 1.0, m.at.0 as f32, m.at.1 as f32],
            opacity: m.opacity,
            clip: None,
        });
        let text = self.text.iter().map(|t| TextLayer {
            image: &t.image,
            key: t.key,
            to_canvas: t.to_canvas,
            opacity: t.opacity,
            clip: None,
        });
        let mut layers: Vec<TextLayer<'_>> = marks.chain(text).collect();
        if !self.clicks.is_empty() {
            let canvas = self.canvas_short;
            let ring = ring_image();
            for c in &self.clicks {
                let d = canvas as f32 * 0.05 * (0.6 + 0.4 * c.age.min(1.0));
                let s = d / RING_PX as f32;
                layers.push(TextLayer {
                    image: ring,
                    key: RING_KEY,
                    to_canvas: [s, 0.0, 0.0, s, c.x - d / 2.0, c.y - d / 2.0],
                    opacity: (1.0 - c.age).clamp(0.0, 1.0),
                    clip: self.placed.map(|p| p.dst),
                });
            }
        }
        layers
    }

    pub fn job<'a>(
        &'a self,
        canvas: SizePx,
        background: &'a RgbaImage,
        background_key: Option<u64>,
        text: &'a [TextLayer<'a>],
    ) -> FrameJob<'a> {
        let screen = self
            .screen
            .as_ref()
            .zip(self.placed)
            .map(|(f, p)| ScreenLayer {
                frame: &f.frame,
                src: p.src,
                dst: p.dst,
                redact: &self.redact,
                style: p.style,
            });
        let camera = self.camera.as_ref().map(|(f, p)| {
            if let Some(panel) = self.camera_panel {
                return sc_render::camera_panel(p, f, panel);
            }
            let rects = camera_rects(canvas, f.0.size(), p.shape.aspect(), &p.pose);
            sc_render::camera_layer(p, f, rects.dst)
        });
        let pointer = self.pointer.as_ref().map(|p| TextLayer {
            image: &p.image,
            key: p.key,
            to_canvas: p.to_canvas,
            opacity: p.opacity,
            clip: self.placed.map(|p| p.dst),
        });
        FrameJob {
            canvas,
            background,
            background_key,
            screen,
            pointer,
            camera,
            text,
        }
    }

    /// Where the whole screen picture lands on the canvas; with Fill or a zoom it reaches past
    /// the edges.
    pub fn screen_dst(&self) -> Option<RectF> {
        self.placed.map(|p| p.whole())
    }

    /// Where the camera bubble is; `None` too when the camera fills [`Composed::camera_panel`].
    pub fn camera_dst(&self, canvas: SizePx) -> Option<RectF> {
        if self.camera_panel.is_some() {
            return None;
        }
        self.camera
            .as_ref()
            .map(|(f, p)| camera_rects(canvas, f.0.size(), p.shape.aspect(), &p.pose).dst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn rect(x: i32, y: i32, w: u32, h: u32) -> RectPx {
        RectPx { x, y, w, h }
    }

    #[test]
    fn fill_crops_the_middle_to_the_frame_shape() {
        let canvas = SizePx { w: 1080, h: 1920 };
        let mid = PointF { x: 0.5, y: 0.5 };
        let (src, dst) = place(Fit::Cover, mid, None, canvas, rect(0, 0, 1920, 1080));
        assert_eq!(dst, rect(0, 0, 1080, 1920));
        assert_eq!(src, rect(656, 0, 608, 1080));
        let (left, _) = place(
            Fit::Cover,
            PointF { x: 0.0, y: 0.5 },
            None,
            canvas,
            rect(0, 0, 1920, 1080),
        );
        assert_eq!(left.x, 0);
        let (src, dst) = place(Fit::Contain, mid, None, canvas, rect(0, 0, 1920, 1080));
        assert_eq!(src, rect(0, 0, 1920, 1080));
        assert_eq!(dst.w, 1080);
    }

    fn placed(canvas: SizePx, content: RectPx, fit: Fit, view: Option<[f64; 4]>) -> Placed {
        let mid = PointF { x: 0.5, y: 0.5 };
        let (src, dst) = place(fit, mid, None, canvas, content);
        Placed {
            content,
            src,
            dst,
            style: ScreenStyle {
                view,
                ..Default::default()
            },
        }
    }

    #[test]
    fn a_click_lands_where_it_was_in_the_picture() {
        let content = rect(0, 0, 800, 600);
        let wide = SizePx { w: 1600, h: 900 };
        let at = |p: &Placed, x, y| p.point(PointF { x, y }).map(|p| (p.x.round(), p.y.round()));
        let p = placed(wide, content, Fit::Contain, None);
        assert_eq!(at(&p, 0.5, 0.5), Some((800.0, 450.0)), "the centre");
        let p = placed(SizePx { w: 900, h: 1600 }, content, Fit::Cover, None);
        assert_eq!(at(&p, 0.02, 0.5), None, "cropped away by Fill");
        let p = placed(wide, content, Fit::Contain, Some([0.5, 0.5, 0.5, 0.5]));
        assert_eq!(at(&p, 0.75, 0.75), Some((800.0, 450.0)), "zoomed in on it");
        assert_eq!(at(&p, 0.25, 0.75), None, "outside the zoom");
    }

    #[test]
    fn padding_sets_the_picture_into_the_canvas() {
        let frame = FrameStyle {
            padding_1080: 108.0,
            radius_1080: 24.0,
            shadow: 0.5,
            extra: Default::default(),
        };
        let mid = PointF { x: 0.5, y: 0.5 };
        let canvas = SizePx { w: 960, h: 540 };
        let content = rect(0, 0, 1920, 1080);
        let (src, dst) = place(Fit::Cover, mid, Some(&frame), canvas, content);
        assert_eq!(dst, rect(54, 54, 852, 432));
        assert!(src.h < 1080 && src.w == 1920);
        let (src, dst) = place(Fit::Contain, mid, Some(&frame), canvas, content);
        assert_eq!((src, dst.y, dst.h), (content, 54, 432));
        let look = frame_look(Some(&frame), canvas);
        assert_eq!((look.radius_px, look.shadow), (12, 128));
    }

    #[test]
    fn blur_boxes_follow_the_crop() {
        let whole = rect(0, 0, 1000, 500);
        let crop = rect(250, 0, 500, 500);
        let r = recrop(
            &[Redact {
                rect: [0.5, 0.2, 0.1, 0.4],
                black: true,
            }],
            whole,
            crop,
        );
        let [x, y, w, h] = r[0].rect;
        assert!((x - 0.5).abs() < 1e-9 && (y - 0.2).abs() < 1e-9);
        assert!((w - 0.2).abs() < 1e-9 && (h - 0.4).abs() < 1e-9);
        assert!(r[0].black);
    }
}
