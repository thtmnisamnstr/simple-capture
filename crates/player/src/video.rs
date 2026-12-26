//! The edited timeline's pictures: the screen segment frame, the camera frame and its placement
//! at any timeline time, ready for the compositor. The editor preview, thumbnails and every
//! export use this, so they show the same thing.

use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use sc_core::camera::{CameraPlacement, camera_at};
use sc_core::edit::{Doc, crossing, locate_in, starts};
use sc_core::image::RgbaImage;
use sc_core::pointer::{LOOKS_DIR, Log, Look, Mode, mode_of, section_rect};
use sc_core::project::{
    Annotation, Background, Canvas, Fit, FrameStyle, PointerStyle, ProjectV1, Rgba, Transition,
};
use sc_core::zoom::{sections, view_at};
use sc_decode::{SegmentFrame, SegmentFrameSource, TrackFrameSource};
use sc_geometry::{
    PointF, Ratio, RectF, RectPx, SizePx, camera_rects, contain_fit, cover_src_rect,
};
use sc_platform::{Decoder, Error, FrameBuffer, Result};
use sc_render::{CameraLayer, FrameJob, Mix, MixKind, Redact, ScreenLayer, ScreenStyle, TextLayer};
use sc_text::shape::{Shape, rasterize_shape};
use sc_text::{BackgroundCache, PictureCache, TextEngine, TextFrame};

pub struct TimelineVideo {
    main: Sources,
    /// The other clip's pictures while a transition plays.
    aside: Sources,
    /// The cut whose coming clip `aside` is ready to play.
    ready: Option<usize>,
    project: ProjectV1,
    decoder: Arc<dyn Decoder>,
    doc: Doc,
    show: Show,
    starts: Vec<i64>,
    camera_starts: Vec<i64>,
    backgrounds: BackgroundCache,
    pictures: PictureCache,
    project_dir: PathBuf,
    segment_sizes: Vec<SizePx>,
    text: Option<TextEngine>,
    text_failed: bool,
    pointer: Log,
    looks: Looks,
    sections: std::collections::HashMap<String, Section>,
    /// Drawn in place of the recording's own camera while its track is not in the project yet
    /// (a phone's camera before the merge, ADR-088). The editor sets it; exports never do.
    stand_in: Option<FrameBuffer>,
    /// The last frame's annotations, so one that has not moved is not drawn again.
    marks: std::collections::HashMap<u64, Arc<RgbaImage>>,
}

/// What of the video is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Show {
    #[default]
    All,
    /// The screen on its background, and what belongs to it: zooms, blur, drawings, the pointer.
    Screen,
    /// The camera's whole picture, black where there is none.
    Camera,
}

struct Sources {
    screen: SegmentFrameSource,
    /// Camera tracks by id, opened when first shown (`None`: the project has no such track).
    cameras: std::collections::HashMap<String, Option<TrackFrameSource>>,
}

impl Sources {
    fn open(project: &ProjectV1, dir: &Path, decoder: &Arc<dyn Decoder>) -> Result<Sources> {
        Ok(Sources {
            screen: SegmentFrameSource::open(project, dir, decoder.clone())?,
            cameras: std::collections::HashMap::new(),
        })
    }

    fn camera(
        &mut self,
        project: &ProjectV1,
        dir: &Path,
        decoder: &Arc<dyn Decoder>,
        track: &str,
    ) -> Result<Option<&mut TrackFrameSource>> {
        if !self.cameras.contains_key(track) {
            let src = TrackFrameSource::open(project, dir, decoder.clone(), track)?;
            self.cameras.insert(track.to_string(), src);
        }
        Ok(self.cameras.get_mut(track).and_then(Option::as_mut))
    }
}

/// A section of the screen: when it began, where its picture was on screen then, and what is
/// drawn over it from the pointer log.
#[derive(Clone, Copy)]
struct Section {
    since: i64,
    on: sc_geometry::RectPt,
    mode: Mode,
}

fn sections_of(project: &ProjectV1) -> std::collections::HashMap<String, Section> {
    let segments = project.recording.screen.segments.iter();
    segments
        .filter_map(|s| {
            let section = Section {
                since: s.start_rec_ns,
                on: section_rect(s)?,
                mode: mode_of(project, s),
            };
            Some((s.id.clone(), section))
        })
        .collect()
}

fn pointer_log(sections: &std::collections::HashMap<String, Section>, dir: &Path) -> Log {
    if sections.values().any(|s| s.mode != Mode::InPicture) {
        Log::read(dir)
    } else {
        Log::default()
    }
}

fn first_sizes(project: &ProjectV1) -> Vec<SizePx> {
    let sections = project.first_sections();
    sections
        .map(|s| SizePx {
            w: s.content_px.w,
            h: s.content_px.h,
        })
        .collect()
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

/// One moment of the recording, placed on the canvas.
pub struct Scene {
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
    pub marks: Vec<Mark>,
    pub redact: Vec<Redact>,
    /// Where `screen` is drawn; `None` when there is nothing to draw.
    pub placed: Option<Placed>,
    pub clicks: Vec<ClickMark>,
    pub pointer: Option<Drawn>,
    /// The part of the canvas the camera fills, below the screen, instead of being a bubble.
    pub camera_panel: Option<RectPx>,
}

/// A frame of the edited timeline: the scene the playhead is on, and what is laid over it.
pub struct Composed {
    pub scene: Scene,
    /// The other clip's, while one comes in over the other.
    other: Option<Other>,
    /// A plain colour over the scene, as in a dip to black, and how much of it.
    cover: Option<(&'static RgbaImage, u64, f32)>,
    pub pictures: Vec<TextFrame>,
    pub text: Vec<TextFrame>,
    /// How dark the whole frame is: the video fading in or out.
    pub dark: f32,
    canvas: SizePx,
}

struct Other {
    scene: Scene,
    kind: MixKind,
    amount: f32,
    before_cut: bool,
    /// The camera has a track of its own and plays on over both.
    camera_over: bool,
}

impl std::ops::Deref for Composed {
    type Target = Scene;

    fn deref(&self) -> &Scene {
        &self.scene
    }
}

/// What [`Composed::job`] draws from: each scene's own images, and those over everything.
#[derive(Default)]
pub struct Layers<'a> {
    scene: Vec<TextLayer<'a>>,
    other: Vec<TextLayer<'a>>,
    over: Vec<TextLayer<'a>>,
}

/// A moment of one clip.
struct Moment {
    rec: i64,
    screen_shown: bool,
    /// The camera track shown and its time.
    camera: Option<(String, i64)>,
    camera_rec: Option<i64>,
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
        let mut main = Sources::open(project, dir, &decoder)?;
        if let Some(id) = main_camera_track(project, &doc) {
            main.camera(project, dir, &decoder, &id)?;
        }
        let sections = sections_of(project);
        Ok(TimelineVideo {
            main,
            aside: Sources::open(project, dir, &decoder)?,
            ready: None,
            project: project.clone(),
            decoder,
            starts: starts(&doc.edl),
            camera_starts: starts(doc.camera_clips()),
            doc,
            show: Show::All,
            backgrounds: BackgroundCache::new(2),
            pictures: PictureCache::default(),
            project_dir: dir.to_path_buf(),
            segment_sizes: first_sizes(project),
            text: None,
            text_failed: false,
            looks: Looks::new(project, dir),
            pointer: pointer_log(&sections, dir),
            sections,
            stand_in: None,
            marks: std::collections::HashMap::new(),
        })
    }

    pub fn set_show(&mut self, show: Show) {
        self.show = show;
    }

    /// A frame to show, placed by the recording's own camera overlay, while that camera's track
    /// is missing (ADR-088); `None` shows nothing there, as before.
    pub fn set_camera_stand_in(&mut self, frame: Option<FrameBuffer>) {
        self.stand_in = frame;
    }

    /// Takes up a project whose recording changed (a camera take was added, another recording
    /// joined); its files reopen when next shown.
    pub fn set_project(&mut self, project: &ProjectV1) -> Result<()> {
        if self.project.recording == project.recording {
            return Ok(());
        }
        let dir = &self.project_dir;
        self.main = Sources::open(project, dir, &self.decoder)?;
        self.aside = Sources::open(project, dir, &self.decoder)?;
        self.ready = None;
        self.segment_sizes = first_sizes(project);
        self.sections = sections_of(project);
        self.looks = Looks::new(project, dir);
        self.pointer = pointer_log(&self.sections, dir);
        self.project = project.clone();
        Ok(())
    }

    pub fn set_doc(&mut self, doc: Doc) {
        self.ready = None;
        self.pictures.retry();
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
        let all = self.show == Show::All;
        let crossing = crossing(&self.doc.edl, &self.starts, tl)
            .filter(|_| all)
            .map(|c| {
                (
                    c.index,
                    mixing(c.kind, c.amount),
                    c.before_cut,
                    covering(c.kind, c.amount),
                )
            });
        let own_camera = self.doc.camera_edl.is_none();
        if let Some((index, Some(_), false, _)) = crossing
            && self.ready.take() == Some(index)
        {
            // The coming clip was waiting aside on its first frame and plays on from there, and
            // the one before is on its last: neither file has to be opened again at the cut.
            std::mem::swap(&mut self.main.screen, &mut self.aside.screen);
            if own_camera {
                std::mem::swap(&mut self.main.cameras, &mut self.aside.cameras);
            }
        }
        let last_marks = std::mem::take(&mut self.marks);
        let here = self.moment(loc.index, loc.rec_ns, tl);
        let scene = self.scene(false, here, canvas, &last_marks)?;
        let mut other = None;
        let mut cover = None;
        match crossing {
            Some((index, Some((kind, amount)), before_cut, _)) => {
                let clips = &self.doc.edl.clips;
                let (at, rec) = if before_cut {
                    (index, clips[index].rec_at(0))
                } else {
                    let c = &clips[index - 1];
                    (index - 1, c.rec_at((c.tl_len() - 1).max(0)))
                };
                let there = self.moment(at, rec, tl);
                other = Some(Other {
                    scene: self.scene(true, there, canvas, &last_marks)?,
                    kind,
                    amount,
                    before_cut,
                    camera_over: !own_camera,
                });
                self.ready = before_cut.then_some(index);
            }
            Some((_, None, _, Some((white, much)))) => {
                let (image, key) = plain(white);
                cover = Some((image, key, much));
            }
            _ => {}
        }
        let at = tl_ns.clamp(0, end);
        let (mut text, mut pictures) = (Vec::new(), Vec::new());
        if all {
            text = self.text_at(at, canvas);
            pictures =
                self.pictures
                    .frames(&self.doc.pictures, tl, canvas, &self.project_dir, |p, e| {
                        tracing::warn!("sc_player: picture {}: {e}", p.file);
                    });
        }
        let dark = if all {
            1.0 - self.doc.fades.at(at, end) as f32
        } else {
            0.0
        };
        Ok(Composed {
            scene,
            other,
            cover,
            pictures,
            text,
            dark,
            canvas,
        })
    }

    /// Clip `index` of the screen at recording time `rec`, with the camera at timeline time `tl`.
    fn moment(&self, index: usize, rec: i64, tl: i64) -> Moment {
        let own = |rec| self.project.camera_track_at(&self.doc.camera_layout, rec);
        let camera = match &self.doc.camera_edl {
            None => own(rec).map(|t| (t, rec)),
            Some(cam) => locate_in(cam, &self.camera_starts, tl)
                .filter(|l| !cam.clips[l.index].hidden)
                .and_then(|l| {
                    let track = cam.clips[l.index].source.clone();
                    Some((track.or_else(|| own(l.rec_ns))?, l.rec_ns))
                }),
        };
        Moment {
            rec,
            screen_shown: !self.doc.edl.clips[index].hidden,
            camera_rec: match &self.doc.camera_edl {
                None => Some(rec),
                Some(_) => camera.as_ref().map(|c| c.1),
            },
            camera,
        }
    }

    fn scene(
        &mut self,
        aside: bool,
        at: Moment,
        canvas: SizePx,
        last_marks: &std::collections::HashMap<u64, Arc<RgbaImage>>,
    ) -> Result<Scene> {
        let Moment {
            rec, camera_rec, ..
        } = at;
        let sources = if aside {
            &mut self.aside
        } else {
            &mut self.main
        };
        let screen_shown = at.screen_shown && self.show != Show::Camera;
        let shown = at.camera.filter(|_| self.show != Show::Screen);
        let mut screen = if screen_shown {
            sources.screen.frame_at(rec)?
        } else {
            None
        };
        let overlay = shown.as_ref().and_then(|(track, _)| {
            let mut all = self.doc.camera_layout.overlays.iter();
            all.find(|o| &o.track_id == track)
        });
        let camera_overlay = overlay.map(|o| o.id.clone());
        let keys = overlay.map(|o| &o.keyframes);
        let mut camera = None;
        let mut camera_stand_in = false;
        let mut camera_panel = None;
        let mut area = whole_of(canvas);
        if let Some((_, cam_rec)) = &shown
            && screen_shown
            && let Some((above, below)) = halves(&self.doc.output.canvas, canvas)
            && keys.is_some_and(|k| camera_at(k, *cam_rec).is_some())
        {
            (area, camera_panel) = (above, Some(below));
        }
        if let Some((track, cam_rec)) = shown {
            let source = sources.camera(&self.project, &self.project_dir, &self.decoder, &track)?;
            let frame = match source {
                Some(src) => src.frame_at(cam_rec)?.map(|f| (f, false)),
                None => {
                    let layout = &self.doc.camera_layout;
                    let own = self.project.camera_track_at(layout, cam_rec) == Some(track);
                    let frame = self.stand_in.clone().filter(|_| own);
                    frame.map(|f| (f, true))
                }
            };
            if let Some((f, standing_in)) = frame {
                if screen_shown {
                    let placement = keys.and_then(|k| camera_at(k, cam_rec));
                    camera = placement.map(|p| (f, p));
                    camera_stand_in = standing_in && camera.is_some();
                } else {
                    screen = Some(full_frame(f));
                }
            }
        }
        let placed = screen
            .as_ref()
            .filter(|f| f.content_px.w > 0 && f.content_px.h > 0)
            .map(|f| {
                if self.show == Show::Camera {
                    let mid = PointF { x: 0.5, y: 0.5 };
                    let (src, dst) = place(Fit::Contain, mid, None, canvas, f.content_px);
                    return Placed {
                        content: f.content_px,
                        src,
                        dst,
                        style: ScreenStyle::default(),
                    };
                }
                let mut p = Placed::new(&self.doc, &f.segment_id, rec, canvas, area, f.content_px);
                if !screen_shown {
                    p.style.view = None;
                }
                p
            });
        let on_screen = placed.filter(|_| screen_shown);
        let (mut clicks, mut pointer) = (Vec::new(), None);
        if let (Some(f), Some(p)) = (screen.as_ref(), &on_screen)
            && let Some(section) = self.sections.get(&f.segment_id).copied()
        {
            clicks = self.click_marks(rec, section, p);
            pointer = self.pointer_at(rec, section, p);
        }
        let marks = on_screen.map_or_else(Vec::new, |p| self.marks_at(rec, &p, canvas, last_marks));
        let redact = on_screen.map_or_else(Vec::new, |p| {
            recrop(&redactions_at(&self.doc, rec), p.content, p.src)
        });
        Ok(Scene {
            rec_ns: rec,
            camera_rec_ns: camera_rec,
            camera_overlay,
            screen,
            camera,
            camera_stand_in,
            marks,
            redact,
            placed,
            clicks,
            pointer,
            camera_panel,
        })
    }

    /// Rings for the presses of the last [`CLICK_SHOW_NS`] that fall inside this picture.
    fn click_marks(&self, rec: i64, section: Section, placed: &Placed) -> Vec<ClickMark> {
        let Section { since, on, mode } = section;
        let wanted = match mode {
            Mode::Apart => self.doc.pointer.click == PointerStyle::RING,
            Mode::Rings => true,
            Mode::InPicture => false,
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
                let p = placed.point(self.pointer.press_in(c, since, on)?)?;
                Some(ClickMark {
                    x: p.x as f32,
                    y: p.y as f32,
                    age: ((rec - c.t_rec_ns) as f64 / CLICK_SHOW_NS as f64) as f32,
                })
            })
            .collect()
    }

    /// The pointer as the project draws it, when it was recorded apart from the picture.
    fn pointer_at(&mut self, rec: i64, section: Section, placed: &Placed) -> Option<Drawn> {
        let style = self.doc.pointer.checked();
        let Section { since, on, mode } = section;
        if !style.shown || mode != Mode::Apart {
            return None;
        }
        let look = self.pointer.look(rec)?;
        let span = self
            .looks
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
        let (key, image) = self.looks.image(&look, look.w * px)?;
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

    fn marks_at(
        &mut self,
        rec: i64,
        placed: &Placed,
        canvas: SizePx,
        last: &std::collections::HashMap<u64, Arc<RgbaImage>>,
    ) -> Vec<Mark> {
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
            let image = match last.get(&key) {
                Some(i) => i.clone(),
                None => match rasterize_shape(&shape, area) {
                    Ok(i) => Arc::new(i),
                    Err(e) => {
                        tracing::warn!("sc_player: annotation: {e}");
                        continue;
                    }
                },
            };
            self.marks.insert(key, image.clone());
            let edge = (rec - a.start_rec_ns).min(a.end_rec_ns - rec);
            out.push(Mark {
                image,
                key,
                at: (area.x, area.y),
                opacity: ((edge + 1) as f32 / MARK_FADE_NS as f32).min(1.0),
            });
        }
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
        let black = Background::Solid {
            color: Rgba([0.0, 0.0, 0.0, 1.0]),
        };
        let shown = match self.show {
            Show::Camera => &black,
            _ => &self.doc.output.canvas.background,
        };
        self.backgrounds
            .get(shown, canvas, &self.project_dir)
            .map_err(|e| Error::Other(format!("sc_player: background: {e}")))
    }
}

/// How `kind` puts one clip's picture over the other's and how far it is; `None` for one that
/// covers both.
fn mixing(kind: &str, amount: f64) -> Option<(MixKind, f32)> {
    let kind = match kind {
        Transition::DISSOLVE => return Some((MixKind::Dissolve, amount as f32)),
        Transition::SLIDE => MixKind::SlideLeft,
        Transition::SLIDE_UP => MixKind::SlideUp,
        Transition::WIPE => MixKind::Wipe,
        _ => return None,
    };
    Some((kind, (amount * amount * (3.0 - 2.0 * amount)) as f32))
}

/// Black or white over the picture and how much of it, all of it at the cut.
fn covering(kind: &str, amount: f64) -> Option<(bool, f32)> {
    let much = (1.0 - (2.0 * amount - 1.0).abs()) as f32;
    match kind {
        Transition::BLACK => Some((false, much)),
        Transition::WHITE => Some((true, much)),
        _ => None,
    }
}

const PLAIN_PX: u32 = 4;

fn plain(white: bool) -> (&'static RgbaImage, u64) {
    static PLAIN: std::sync::OnceLock<[RgbaImage; 2]> = std::sync::OnceLock::new();
    let both = PLAIN.get_or_init(|| {
        [0, 255].map(|v| RgbaImage {
            size: SizePx {
                w: PLAIN_PX,
                h: PLAIN_PX,
            },
            stride: PLAIN_PX as usize * 4,
            data: [v, v, v, 255].repeat((PLAIN_PX * PLAIN_PX) as usize),
        })
    });
    (&both[usize::from(white)], 0x5c_f1a7 + u64::from(white))
}

/// `plain` over all of the canvas, its own soft edges outside.
fn cover_layer<'a>(image: &'a RgbaImage, key: u64, much: f32, canvas: SizePx) -> TextLayer<'a> {
    let k = canvas.w.max(canvas.h) as f32 / 2.0;
    TextLayer {
        image,
        key,
        to_canvas: [k, 0.0, 0.0, k, -k, -k],
        opacity: much,
        clip: None,
    }
}

/// The recording's own camera track: the track of the first overlay that is not a camera take's.
pub fn main_camera_track(project: &ProjectV1, doc: &Doc) -> Option<String> {
    project.camera_track_at(&doc.camera_layout, 0)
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

impl Scene {
    /// The annotations, then any click rings on top.
    fn layers(&self, canvas: SizePx) -> Vec<TextLayer<'_>> {
        let marks = self.marks.iter().map(|m| TextLayer {
            image: &m.image,
            key: m.key,
            to_canvas: [1.0, 0.0, 0.0, 1.0, m.at.0 as f32, m.at.1 as f32],
            opacity: m.opacity,
            clip: None,
        });
        let rings = self.clicks.iter().map(|c| {
            let short = canvas.w.min(canvas.h);
            let d = short as f32 * 0.05 * (0.6 + 0.4 * c.age.min(1.0));
            let s = d / RING_PX as f32;
            TextLayer {
                image: ring_image(),
                key: RING_KEY,
                to_canvas: [s, 0.0, 0.0, s, c.x - d / 2.0, c.y - d / 2.0],
                opacity: (1.0 - c.age).clamp(0.0, 1.0),
                clip: self.placed.map(|p| p.dst),
            }
        });
        marks.chain(rings).collect()
    }

    fn camera_layer(&self, canvas: SizePx) -> Option<CameraLayer<'_>> {
        let (f, p) = self.camera.as_ref()?;
        if let Some(panel) = self.camera_panel {
            return Some(sc_render::camera_panel(p, f, panel));
        }
        let rects = camera_rects(canvas, f.0.size(), p.shape.aspect(), &p.pose);
        Some(sc_render::camera_layer(p, f, rects.dst))
    }

    fn job<'a>(
        &'a self,
        canvas: SizePx,
        (background, background_key): (&'a RgbaImage, Option<u64>),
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
            camera: self.camera_layer(canvas),
            text,
            mix: None,
        }
    }
}

fn placed_layer(t: &TextFrame) -> TextLayer<'_> {
    TextLayer {
        image: &t.image,
        key: t.key,
        to_canvas: t.to_canvas,
        opacity: t.opacity,
        clip: None,
    }
}

impl Composed {
    /// Each scene's own, then over them a colour that covers them, the pictures, the text, and
    /// black while the video fades in or out.
    pub fn layers(&self) -> Layers<'_> {
        let mut over = Vec::new();
        if let Some((image, key, much)) = self.cover {
            over.push(cover_layer(image, key, much, self.canvas));
        }
        over.extend(self.pictures.iter().chain(&self.text).map(placed_layer));
        if self.dark > 0.0 {
            let (image, key) = plain(false);
            over.push(cover_layer(image, key, self.dark, self.canvas));
        }
        let mut layers = Layers {
            scene: self.scene.layers(self.canvas),
            other: Vec::new(),
            over,
        };
        match &self.other {
            Some(o) => layers.other = o.scene.layers(self.canvas),
            None => layers.scene.append(&mut layers.over),
        }
        layers
    }

    pub fn job<'a>(
        &'a self,
        background: &'a RgbaImage,
        background_key: Option<u64>,
        layers: &'a Layers<'a>,
    ) -> FrameJob<'a> {
        let bg = (background, background_key);
        let here = self.scene.job(self.canvas, bg, &layers.scene);
        let Some(o) = &self.other else {
            return here;
        };
        let there = o.scene.job(self.canvas, bg, &layers.other);
        let (mut from, mut to) = if o.before_cut {
            (here, there)
        } else {
            (there, here)
        };
        let mut camera = None;
        if o.camera_over {
            from.camera = None;
            to.camera = None;
            camera = self.scene.camera_layer(self.canvas);
        }
        to.mix = Some(Mix {
            from: Box::new(from),
            kind: o.kind,
            amount: o.amount,
            camera,
            over: &layers.over,
        });
        to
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
