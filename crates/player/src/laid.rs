//! Pictures and videos laid over the video (ADR-121, ADR-129) at one moment.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use sc_core::films::Film;
use sc_core::motion::Pose;
use sc_core::pictures::Picture;
use sc_core::project::ProjectV1;
use sc_decode::TrackFrameSource;
use sc_geometry::{RectPx, SizePx};
use sc_platform::{Decoder, FrameBuffer};
use sc_render::{Film as Drawn, Finish, Pixels, TextLayer};
use sc_text::pictures::{Spot, shown};
use sc_text::{PictureCache, TextFrame};

use crate::cutout::Cutouts;
use crate::video::{Dress, cropped, grade_of, turn_of};

/// One of them on the canvas.
pub struct Laid {
    pub id: String,
    /// Its corners on the canvas, clockwise from its own top left.
    pub quad: [(f32, f32); 4],
    pub opacity: f32,
    key: u64,
    to_canvas: [f32; 6],
    shows: Shows,
}

enum Shows {
    Image(Arc<sc_core::image::RgbaImage>),
    Film(Box<Playing>),
}

struct Playing {
    frame: FrameBuffer,
    src: RectPx,
    dress: Dress,
    radius_px: f64,
}

impl From<TextFrame> for Laid {
    fn from(t: TextFrame) -> Laid {
        Laid {
            id: t.id,
            quad: t.quad,
            opacity: t.opacity,
            key: t.key,
            to_canvas: t.to_canvas,
            shows: Shows::Image(t.image),
        }
    }
}

impl Laid {
    pub(crate) fn layer(&self) -> TextLayer<'_> {
        TextLayer {
            pixels: match &self.shows {
                Shows::Image(i) => Pixels::Image(i),
                Shows::Film(f) => Pixels::Film(Box::new(Drawn {
                    frame: &f.frame,
                    src: f.src,
                    finish: Finish {
                        radius_px: f.radius_px,
                        ..f.dress.finish()
                    },
                })),
            },
            key: self.key,
            to_canvas: self.to_canvas,
            opacity: self.opacity,
            clip: None,
        }
    }
}

/// The files and drawings of the ones that show or are about to.
#[derive(Default)]
pub(crate) struct Overlays {
    pictures: PictureCache,
    /// By the id of its picture: the track, and its frames when it can be read.
    films: HashMap<String, (String, Option<TrackFrameSource>)>,
}

impl Overlays {
    /// Tries again what could not be read.
    pub fn retry(&mut self) {
        self.pictures.retry();
        self.films.retain(|_, f| f.1.is_some());
    }

    pub fn close(&mut self) {
        self.films.clear();
    }

    pub fn at(
        &mut self,
        items: &[Picture],
        tl: i64,
        canvas: SizePx,
        (project, dir, decoder): (&ProjectV1, &Path, &Arc<dyn Decoder>),
        cutouts: &mut Cutouts,
    ) -> Vec<Laid> {
        const NEAR_NS: i64 = 1_000_000_000;
        self.films.retain(|id, _| {
            let mut its = items.iter().filter(|p| &p.id == id);
            its.any(|p| p.start_tl_ns - NEAR_NS <= tl && tl <= p.end_tl_ns + NEAR_NS)
        });
        let mut out = Vec::new();
        for (p, pose) in shown(items, tl) {
            let into = tl - p.start_tl_ns;
            let frame = p.film.as_ref().and_then(|f| {
                let open = || {
                    TrackFrameSource::open(project, dir, decoder.clone(), &f.track_id)
                        .unwrap_or_else(|e| {
                            tracing::warn!("sc_player: video {}: {e}", f.track_id);
                            None
                        })
                };
                self.frame(&p.id, f, into, open)
            });
            let laid = match frame {
                Some(frame) => {
                    let cut = cutouts.find(p.cutout.as_ref(), &frame, canvas, dir);
                    let dress = Dress {
                        turn: p.crop.as_ref().map(turn_of).unwrap_or_default(),
                        angle_deg: 0.0,
                        grade: grade_of(p.look.as_ref()),
                        cut,
                    };
                    Some(film(p, &pose, canvas, frame, dress))
                }
                None => self
                    .pictures
                    .frame((p, &pose), canvas, dir, |e| {
                        tracing::warn!("sc_player: picture {}: {e}", p.file);
                    })
                    .map(Laid::from),
            };
            out.extend(laid);
        }
        let drawn: Vec<u64> = out.iter().map(|l| l.key).collect();
        self.pictures.trim(&drawn);
        out
    }

    fn frame(
        &mut self,
        id: &str,
        f: &Film,
        into: i64,
        open: impl FnOnce() -> Option<TrackFrameSource>,
    ) -> Option<FrameBuffer> {
        if self
            .films
            .get(id)
            .is_none_or(|(track, _)| *track != f.track_id)
        {
            self.films.insert(id.into(), (f.track_id.clone(), open()));
        }
        let (_, source) = self.films.get_mut(id)?;
        source
            .as_mut()?
            .frame_at(f.src_at(into))
            .unwrap_or_else(|e| {
                tracing::warn!("sc_player: video {}: {e}", f.track_id);
                None
            })
    }
}

fn film(p: &Picture, pose: &Pose, canvas: SizePx, frame: FrameBuffer, dress: Dress) -> Laid {
    let size = frame.0.size();
    let whole = RectPx {
        x: 0,
        y: 0,
        w: size.w,
        h: size.h,
    };
    let (_, src) = cropped(whole, size, &p.crop.clone().unwrap_or_default());
    let drawn = SizePx { w: src.w, h: src.h };
    let spot = Spot::new(p, pose, canvas, drawn, 0.0);
    Laid {
        id: p.id.clone(),
        quad: spot.quad,
        opacity: pose.opacity as f32,
        key: 0,
        to_canvas: spot.to_canvas,
        shows: Shows::Film(Box::new(Playing {
            radius_px: p.corner_radius * f64::from(src.w.min(src.h)) / 2.0,
            frame,
            src,
            dress,
        })),
    }
}
