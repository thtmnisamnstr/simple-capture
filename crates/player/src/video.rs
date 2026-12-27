//! The edited timeline's pictures: the screen segment frame, the camera frame and its placement
//! at any timeline time, ready for the compositor. The editor preview, thumbnails and every
//! export use this, so they show the same thing.

use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use sc_core::camera::{CameraPlacement, camera_at};
use sc_core::edit::{Doc, crossing, locate_in, starts};
use sc_core::effects::{Crop, Effects};
use sc_core::image::RgbaImage;
use sc_core::look::Look as Filtering;
use sc_core::pointer::{LOOKS_DIR, Log, Look, Mode, mode_of, section_rect};
use sc_core::project::{
    Annotation, AnnotationKind, Background, Canvas, Fit, FrameStyle, PointerStyle, ProjectV1, Rgba,
    Transition,
};
use sc_core::zoom::{sections, view_at};
use sc_decode::{SegmentFrame, SegmentFrameSource, TrackFrameSource};
use sc_geometry::{
    PointF, Ratio, RectF, RectPx, SizePx, camera_rects, contain_fit, cover_src_rect,
};
use sc_platform::{Decoder, Error, FrameBuffer, Result};
use sc_render::{
    CameraLayer, Finish, FrameJob, Grade, Mix, MixKind, Pixels, Redact, ScreenLayer, ScreenStyle,
    TextLayer, Turn,
};
use sc_text::shape::{Shape, rasterize_shape};
use sc_text::{BackgroundCache, TextEngine, TextFrame};

use crate::cutout::{Cutouts, Found};
pub use crate::laid::Laid;
use crate::laid::Overlays;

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
    overlays: Overlays,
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
    cutouts: Cutouts,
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
    screen_dress: Dress,
    camera_dress: Dress,
}

/// What is done to a picture before it is placed (ADR-126, ADR-128).
#[derive(Clone, Default)]
pub(crate) struct Dress {
    pub turn: Turn,
    pub angle_deg: f64,
    pub grade: Option<Grade>,
    pub cut: Option<Found>,
}

impl Dress {
    pub fn finish(&self) -> Finish<'_> {
        Finish {
            turn: self.turn,
            angle_deg: self.angle_deg,
            part: None,
            grade: self.grade.clone(),
            cut: self.cut.as_ref().map(Found::cut),
            radius_px: 0.0,
        }
    }
}

/// A frame of the edited timeline: the scene the playhead is on, and what is laid over it.
pub struct Composed {
    pub scene: Scene,
    /// The other clip's, while one comes in over the other.
    other: Option<Other>,
    /// A plain colour over the scene, as in a dip to black, and how much of it.
    cover: Option<(&'static RgbaImage, u64, f32)>,
    pub pictures: Vec<Laid>,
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
    fx: Effects,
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
            starts: starts(&doc.edl),
            camera_starts: starts(doc.camera_clips()),
            segment_sizes: project.shapes(&doc.edl),
            cutouts: Cutouts::new(&*decoder),
            decoder,
            doc,
            show: Show::All,
            backgrounds: BackgroundCache::new(2),
            overlays: Overlays::default(),
            project_dir: dir.to_path_buf(),
            text: None,
            text_failed: false,
            looks: Looks::new(project, dir),
            pointer: pointer_log(&sections, dir),
            sections,
            stand_in: None,
            marks: std::collections::HashMap::new(),
        })
    }

    /// For pictures that are kept: cut-outs take longer and have better edges.
    pub fn finely(mut self) -> TimelineVideo {
        self.cutouts.finely = true;
        self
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
        if self.project.film_tracks != project.film_tracks {
            self.project.film_tracks = project.film_tracks.clone();
            self.overlays.close();
        }
        if self.project.recording == project.recording {
            return Ok(());
        }
        let dir = &self.project_dir;
        self.main = Sources::open(project, dir, &self.decoder)?;
        self.aside = Sources::open(project, dir, &self.decoder)?;
        self.ready = None;
        self.segment_sizes = project.shapes(&self.doc.edl);
        self.sections = sections_of(project);
        self.looks = Looks::new(project, dir);
        self.pointer = pointer_log(&self.sections, dir);
        self.project = project.clone();
        Ok(())
    }

    pub fn set_doc(&mut self, doc: Doc) {
        self.ready = None;
        self.overlays.retry();
        self.starts = starts(&doc.edl);
        self.camera_starts = starts(doc.camera_clips());
        self.segment_sizes = self.project.shapes(&doc.edl);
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
            pictures = self.overlays.at(
                &self.doc.pictures,
                tl,
                canvas,
                (&self.project, &self.project_dir, &self.decoder),
                &mut self.cutouts,
            );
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
        let clip = &self.doc.edl.clips[index];
        Moment {
            rec,
            fx: clip.fx.clone(),
            screen_shown: !clip.hidden,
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
        let turned = |quarters| Crop {
            quarter_turns: quarters,
            ..Crop::default()
        };
        let camera_crop = turned(overlay.map_or(0, |o| o.quarter_turns));
        let camera_style = overlay.map(|o| (o.look.clone(), o.cutout.clone()));
        let (camera_look, camera_cut) = camera_style.unwrap_or_default();
        let mut camera_dress = Dress::default();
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
                camera_dress = Dress {
                    turn: turn_of(&camera_crop),
                    angle_deg: 0.0,
                    grade: grade_of(camera_look.as_ref()),
                    cut: self
                        .cutouts
                        .find(camera_cut.as_ref(), &f, canvas, &self.project_dir),
                };
                if screen_shown {
                    let placement = keys.and_then(|k| camera_at(k, cam_rec));
                    camera = placement.map(|p| (f, p));
                    camera_stand_in = standing_in && camera.is_some();
                } else {
                    screen = Some(full_frame(f));
                }
            }
        }
        let crop = if screen_shown {
            at.fx.crop.as_ref()
        } else {
            Some(&camera_crop)
        };
        let placed = screen
            .as_ref()
            .filter(|f| f.content_px.w > 0 && f.content_px.h > 0)
            .map(|f| {
                if self.show == Show::Camera {
                    return Placed::plain(f, crop, canvas);
                }
                let zooms = screen_shown.then_some(rec);
                Placed::new(&self.doc, f, crop, zooms, canvas, area)
            });
        let screen_dress = if screen_shown {
            Dress {
                turn: crop.map_or_else(Turn::default, turn_of),
                angle_deg: crop.map_or(0.0, |c| c.angle_deg),
                grade: grade_of(at.fx.look.as_ref()),
                cut: screen.as_ref().and_then(|f| {
                    let dir = &self.project_dir;
                    self.cutouts
                        .find(at.fx.cutout.as_ref(), &f.frame, canvas, dir)
                }),
            }
        } else {
            camera_dress.clone()
        };
        let on_screen = placed.filter(|_| screen_shown);
        let (mut clicks, mut pointer) = (Vec::new(), None);
        if let (Some(f), Some(p)) = (screen.as_ref(), &on_screen)
            && let Some(section) = self.sections.get(&f.segment_id).copied()
        {
            clicks = self.click_marks(rec, section, p);
            pointer = self.pointer_at(rec, section, p);
        }
        let marks = on_screen.map_or_else(Vec::new, |p| self.marks_at(rec, &p, canvas, last_marks));
        let redact =
            on_screen.map_or_else(Vec::new, |p| p.covering(&redactions_at(&self.doc, rec)));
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
            screen_dress,
            camera_dress,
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
        let m = placed.to_canvas();
        let k = style.size * (1.0 - PRESS_SHRINK * pressed);
        let (px, py) = (k / on.w, k / on.h);
        let width = look.w * px * m[0].hypot(m[1]);
        let (key, image) = self.looks.image(&look, width)?;
        let (ix, iy) = (
            look.w * px / f64::from(image.size.w),
            look.h * py / f64::from(image.size.h),
        );
        let corner = through(
            &m,
            PointF {
                x: at.x - look.x * px,
                y: at.y - look.y * py,
            },
        );
        Some(Drawn {
            to_canvas: [
                m[0] * ix,
                m[1] * ix,
                m[2] * iy,
                m[3] * iy,
                corner.x,
                corner.y,
            ]
            .map(|v| v as f32),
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
        pixels: Pixels::Image(image),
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

pub(crate) fn turn_of(c: &Crop) -> Turn {
    Turn {
        quarters: c.quarter_turns,
        flip: c.flip,
    }
}

pub(crate) fn grade_of(look: Option<&Filtering>) -> Option<Grade> {
    Grade::of(look?)
}

/// `[a, b, c, d, e, f]`: a point goes to `(a·x + c·y + e, b·x + d·y + f)`.
fn through(m: &[f64; 6], p: PointF) -> PointF {
    PointF {
        x: m[0] * p.x + m[2] * p.y + m[4],
        y: m[1] * p.x + m[3] * p.y + m[5],
    }
}

/// A main picture placed on the canvas: its crop, where that is drawn, and the part of the crop
/// a zoom shows there. Sizes and places are in the frame once turned by quarters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    pub content: RectPx,
    pub src: RectPx,
    pub dst: RectPx,
    pub style: ScreenStyle,
    turn: Turn,
    angle_deg: f64,
    /// What the crop leaves of `src`, in fractions of it, when that is all of the picture.
    part: Option<[f64; 4]>,
    /// How much a zoom enlarges the picture.
    zoom: f64,
}

/// The picture `content` of a `frame` and the part of it that `crop` leaves, both in the frame
/// once turned.
pub(crate) fn cropped(content: RectPx, frame: SizePx, crop: &Crop) -> (RectPx, RectPx) {
    let r = crop.fitted(SizePx {
        w: content.w,
        h: content.h,
    });
    let content = turn_of(crop).rect_px(content, frame);
    let part = |from: i32, len: u32, at: f64, share: f64| {
        let w = ((share * f64::from(len)).round() as u32).clamp(1, len);
        let x = ((at * f64::from(len)).round() as i32).clamp(0, (len - w) as i32);
        (from + x, w)
    };
    let (x, w) = part(content.x, content.w, r.x, r.w);
    let (y, h) = part(content.y, content.h, r.y, r.h);
    (content, RectPx { x, y, w, h })
}

fn inside(part: RectPx, whole: RectPx) -> [f64; 4] {
    let (w, h) = (f64::from(whole.w.max(1)), f64::from(whole.h.max(1)));
    [
        f64::from(part.x - whole.x) / w,
        f64::from(part.y - whole.y) / h,
        f64::from(part.w) / w,
        f64::from(part.h) / h,
    ]
}

impl Placed {
    /// All of what `crop` leaves, fitted inside the canvas.
    fn plain(f: &SegmentFrame, crop: Option<&Crop>, canvas: SizePx) -> Placed {
        let whole = Crop::default();
        let crop = crop.unwrap_or(&whole);
        let (content, part) = cropped(f.content_px, f.frame_px, crop);
        let mid = PointF { x: 0.5, y: 0.5 };
        let (src, dst) = place(Fit::Contain, mid, None, canvas, part);
        Placed {
            content,
            src,
            dst,
            style: ScreenStyle::default(),
            turn: turn_of(crop),
            angle_deg: 0.0,
            part: None,
            zoom: 1.0,
        }
        .straightened(crop.angle_deg)
    }

    /// `f` where `doc` has it in the part `area` of the canvas, with the zoom at recording time
    /// `zooms`.
    fn new(
        doc: &Doc,
        f: &SegmentFrame,
        crop: Option<&Crop>,
        zooms: Option<i64>,
        canvas: SizePx,
        area: RectPx,
    ) -> Placed {
        let whole = Crop::default();
        let crop = crop.unwrap_or(&whole);
        let (content, part) = cropped(f.content_px, f.frame_px, crop);
        let turn = turn_of(crop);
        // A place in the picture as recorded, in fractions of a part of it.
        let within = |p: PointF, r: RectPx| {
            let p = turned_by(turn.point(p), content, crop.angle_deg);
            let at = |v: f64, from: i32, len: u32| (v - f64::from(from)) / f64::from(len.max(1));
            PointF {
                x: at(p.x, r.x, r.w),
                y: at(p.y, r.y, r.h),
            }
        };
        let (fit, mut focus) = framing(doc, Some(&f.segment_id));
        if focus != (PointF { x: 0.5, y: 0.5 }) {
            let p = within(focus, part);
            focus = PointF {
                x: p.x.clamp(0.0, 1.0),
                y: p.y.clamp(0.0, 1.0),
            };
        }
        let frame = doc
            .output
            .canvas
            .frame
            .as_ref()
            .and_then(FrameStyle::checked);
        let (src, dst) = place_in(fit, focus, frame.as_ref(), canvas, area, part);
        let view = zooms.and_then(|rec| view_at(&doc.zooms, rec, |p| within(p, src)));
        Placed {
            content,
            src,
            dst,
            style: ScreenStyle {
                view,
                ..frame_look(frame.as_ref(), canvas)
            },
            turn,
            angle_deg: 0.0,
            part: None,
            zoom: 1.0 / view.map_or(1.0, |v| v[2]),
        }
        .straightened(crop.angle_deg)
    }

    /// A picture turned by some degrees is drawn from all of it: what shows reaches into corners
    /// outside its own `src`.
    fn straightened(self, angle_deg: f64) -> Placed {
        if angle_deg == 0.0 {
            return self;
        }
        let part = inside(self.src, self.content);
        let [x, y, w, h] = part;
        let v = self.style.view.unwrap_or([0.0, 0.0, 1.0, 1.0]);
        Placed {
            src: self.content,
            angle_deg,
            part: Some(part),
            style: ScreenStyle {
                view: Some([x + v[0] * w, y + v[1] * h, v[2] * w, v[3] * h]),
                ..self.style
            },
            ..self
        }
    }

    /// Takes fractions of the whole picture as recorded to the canvas, past its edges when
    /// cropped or zoomed.
    pub fn to_canvas(&self) -> [f64; 6] {
        let [vx, vy, vw, vh] = self.style.view.unwrap_or([0.0, 0.0, 1.0, 1.0]);
        let (sw, sh) = (f64::from(self.src.w.max(1)), f64::from(self.src.h.max(1)));
        let (kx, ky) = (
            f64::from(self.dst.w) / (sw * vw),
            f64::from(self.dst.h) / (sh * vh),
        );
        let at = |x, y| {
            let p = turned_by(
                self.turn.point(PointF { x, y }),
                self.content,
                self.angle_deg,
            );
            PointF {
                x: f64::from(self.dst.x) + (p.x - f64::from(self.src.x) - vx * sw) * kx,
                y: f64::from(self.dst.y) + (p.y - f64::from(self.src.y) - vy * sh) * ky,
            }
        };
        let (o, x, y) = (at(0.0, 0.0), at(1.0, 0.0), at(0.0, 1.0));
        [x.x - o.x, x.y - o.y, y.x - o.x, y.y - o.y, o.x, o.y]
    }

    /// The box around the whole picture on the canvas.
    pub fn whole(&self) -> RectF {
        let m = self.to_canvas();
        let (w, h) = (m[0].abs() + m[2].abs(), m[1].abs() + m[3].abs());
        let mid = through(&m, PointF { x: 0.5, y: 0.5 });
        RectF {
            x: mid.x - w / 2.0,
            y: mid.y - h / 2.0,
            w,
            h,
        }
    }

    /// Where `a` is on the canvas, its line growing with a zoom like the picture under it. A box
    /// stays upright on a picture turned by some degrees.
    fn shape(&self, a: &Annotation, canvas: SizePx) -> Shape {
        let m = self.to_canvas();
        let (mut from, mut to) = (through(&m, a.from_norm), through(&m, a.to_norm));
        if self.angle_deg != 0.0 && a.kind != AnnotationKind::Arrow {
            let straight = Placed {
                angle_deg: 0.0,
                ..*self
            }
            .to_canvas();
            let (f, t) = (
                through(&straight, a.from_norm),
                through(&straight, a.to_norm),
            );
            let (hw, hh) = ((t.x - f.x) / 2.0, (t.y - f.y) / 2.0);
            let mid = PointF {
                x: (from.x + to.x) / 2.0,
                y: (from.y + to.y) / 2.0,
            };
            from = PointF {
                x: mid.x - hw,
                y: mid.y - hh,
            };
            to = PointF {
                x: mid.x + hw,
                y: mid.y + hh,
            };
        }
        let short = f64::from(canvas.w.min(canvas.h));
        Shape {
            kind: a.kind.clone(),
            from,
            to,
            width: a.width_1080 * short / 1080.0 * self.zoom,
            color: a.color,
        }
    }

    /// `at` (fractions of the whole picture) on the canvas; `None` where it is not shown.
    pub fn point(&self, at: PointF) -> Option<PointF> {
        let p = through(&self.to_canvas(), at);
        let d = self.dst;
        let inside = p.x >= f64::from(d.x)
            && p.y >= f64::from(d.y)
            && p.x <= f64::from(d.x) + f64::from(d.w)
            && p.y <= f64::from(d.y) + f64::from(d.h);
        inside.then_some(p)
    }

    /// Blur boxes given as fractions of the picture as recorded, as fractions of `src` instead
    /// (the renderer takes them as fractions of the drawn source).
    fn covering(&self, redact: &[Redact]) -> Vec<Redact> {
        let [ox, oy, w, h] = inside(self.src, self.content);
        redact
            .iter()
            .map(|r| {
                let t = self.turn.rect(r.rect);
                Redact {
                    rect: [(t[0] - ox) / w, (t[1] - oy) / h, t[2] / w, t[3] / h],
                    ..*r
                }
            })
            .collect()
    }
}

/// `p`, in fractions of `content`, in pixels once that is turned clockwise about its middle.
fn turned_by(p: PointF, content: RectPx, angle_deg: f64) -> PointF {
    let (w, h) = (f64::from(content.w), f64::from(content.h));
    let (x, y) = ((p.x - 0.5) * w, (p.y - 0.5) * h);
    let (sin, cos) = angle_deg.to_radians().sin_cos();
    PointF {
        x: f64::from(content.x) + w / 2.0 + cos * x - sin * y,
        y: f64::from(content.y) + h / 2.0 + sin * x + cos * y,
    }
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
            pixels: Pixels::Image(&m.image),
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
                pixels: Pixels::Image(ring_image()),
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
            let finish = self.camera_dress.finish();
            return Some(sc_render::camera_panel(p, f, panel, finish));
        }
        let rects = camera_rects(canvas, f.0.size(), p.shape.aspect(), &p.pose);
        let finish = self.camera_dress.finish();
        Some(sc_render::camera_layer(p, f, rects.dst, finish))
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
                finish: Finish {
                    part: p.part,
                    ..self.screen_dress.finish()
                },
            });
        let pointer = self.pointer.as_ref().map(|p| TextLayer {
            pixels: Pixels::Image(&p.image),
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
        pixels: Pixels::Image(&t.image),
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
        over.extend(self.pictures.iter().map(Laid::layer));
        over.extend(self.text.iter().map(placed_layer));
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
    use sc_core::project::RectNorm;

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
            turn: Turn::default(),
            angle_deg: 0.0,
            part: None,
            zoom: 1.0,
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

    fn frame(w: u32, h: u32, content_px: RectPx) -> SegmentFrame {
        let frame_px = SizePx { w, h };
        let black = sc_platform::CpuNv12Frame::black(SizePx { w: 2, h: 2 }, false);
        SegmentFrame {
            segment_id: "s".into(),
            frame_px,
            content_px,
            frame: FrameBuffer(Arc::new(black)),
            held: false,
        }
    }

    fn crop(x: f64, y: f64, w: f64, h: f64) -> Crop {
        Crop {
            rect_norm: RectNorm { x, y, w, h },
            ..Crop::default()
        }
    }

    #[test]
    fn blur_boxes_follow_the_crop() {
        let f = frame(1000, 500, rect(0, 0, 1000, 500));
        let c = crop(0.25, 0.0, 0.5, 1.0);
        let r = [Redact {
            rect: [0.5, 0.2, 0.1, 0.4],
            black: true,
        }];
        let boxed = |c: &Crop| {
            let p = Placed::plain(&f, Some(c), SizePx { w: 500, h: 500 });
            let r = p.covering(&r)[0];
            assert!(r.black);
            r.rect.map(|v| (v * 1000.0).round() / 1000.0)
        };
        assert_eq!(boxed(&c), [0.5, 0.2, 0.2, 0.4]);
        let flipped = Crop {
            flip: true,
            ..c.clone()
        };
        assert_eq!(boxed(&flipped), [0.3, 0.2, 0.2, 0.4]);
        let turned = Crop {
            quarter_turns: 1,
            ..Crop::default()
        };
        assert_eq!(boxed(&turned), [0.4, 0.5, 0.4, 0.1]);
    }

    #[test]
    fn what_is_on_the_picture_turns_with_it() {
        let f = frame(1040, 640, rect(20, 10, 1000, 600));
        let canvas = SizePx { w: 600, h: 1000 };
        let at = |c: &Crop, x, y| {
            let p = Placed::plain(&f, Some(c), canvas).point(PointF { x, y })?;
            Some((p.x.round(), p.y.round()))
        };
        let turn = |quarter_turns, flip| Crop {
            quarter_turns,
            flip,
            ..Crop::default()
        };
        assert_eq!(at(&turn(1, false), 0.1, 0.2), Some((480.0, 100.0)));
        assert_eq!(at(&turn(3, false), 0.1, 0.2), Some((120.0, 900.0)));
        assert_eq!(at(&turn(1, true), 0.1, 0.2), Some((120.0, 100.0)));
        let half = Crop {
            quarter_turns: 1,
            ..crop(0.0, 0.0, 0.5, 0.5)
        };
        assert_eq!(at(&half, 0.1, 0.2), None, "right of what is left");
        assert_eq!(at(&half, 0.1, 0.9), Some((120.0, 200.0)));
    }

    #[test]
    fn a_straightened_picture_turns_about_its_middle() {
        let f = frame(1000, 1000, rect(0, 0, 1000, 1000));
        let c = Crop {
            angle_deg: 30.0,
            ..Crop::default()
        };
        let p = Placed::plain(&f, Some(&c), SizePx { w: 500, h: 500 });
        assert_eq!(p.src, p.content);
        let mid = p.point(PointF { x: 0.5, y: 0.5 }).expect("on the canvas");
        assert!((mid.x - 250.0).abs() < 1.0 && (mid.y - 250.0).abs() < 1.0);
        let m = p.to_canvas();
        let (sin, cos) = 30f64.to_radians().sin_cos();
        assert!((m[1] / m[0] - sin / cos).abs() < 1e-6, "clockwise");
        for (x, y) in [(0.0, 0.0), (0.0, 500.0), (500.0, 0.0), (500.0, 500.0)] {
            let det = m[0] * m[3] - m[1] * m[2];
            let (dx, dy) = (x - m[4], y - m[5]);
            let (u, v) = ((m[3] * dx - m[2] * dy) / det, (m[0] * dy - m[1] * dx) / det);
            let on = |v: f64| (-0.002..=1.002).contains(&v);
            assert!(on(u) && on(v), "corner {x} {y} is at {u} {v}");
        }
    }

    #[test]
    fn a_vignette_is_around_what_the_crop_leaves() {
        let f = frame(1000, 1000, rect(0, 0, 1000, 1000));
        let canvas = SizePx { w: 500, h: 500 };
        let part = |angle_deg, rect: Crop| {
            let c = Crop { angle_deg, ..rect };
            Placed::plain(&f, Some(&c), canvas).part
        };
        let middle = || crop(0.25, 0.25, 0.5, 0.5);
        assert_eq!(part(0.0, middle()), None, "that is all it is drawn from");
        assert_eq!(part(1.0, middle()), Some([0.25, 0.25, 0.5, 0.5]));
    }
}
