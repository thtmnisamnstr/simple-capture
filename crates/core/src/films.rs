//! Videos laid over the video (ADR-129): a [`Picture`] that plays a file in `film_tracks`, with
//! that file's sound.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::edit::{Doc, EditOp, Limits, MIN_TEXT_NS, src_of, tl_of};
use crate::fsio::Placed;
use crate::pictures::Picture;
use crate::project::{
    Extra, ProjectV1, Speed, Track, TrackHealth, TrackKind, VideoInfo, container_codec,
};
use crate::sounds::{Sound, VoiceFile, import_sound};
use crate::takes::{Joined, ext_of, fresh_id, join};
use crate::{Error, Result};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Film {
    /// The `film_tracks` entry it shows.
    pub track_id: String,
    /// The `sound_tracks` entry it plays; its level is that track's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound_id: Option<String>,
    /// Where it starts, in the time of its own file.
    #[serde(default)]
    pub src_in_ns: i64,
    #[serde(default = "one")]
    pub speed: Speed,
    #[serde(flatten)]
    pub extra: Extra,
}

fn one() -> Speed {
    Speed::ONE
}

impl Film {
    /// The moment of its file that shows `into_ns` after it starts.
    pub fn src_at(&self, into_ns: i64) -> i64 {
        self.src_in_ns + src_of(into_ns.max(0), self.speed)
    }

    /// With a start inside the file and a speed it can play at, for a picture `len_ns` long, and
    /// how long that can be.
    pub(crate) fn checked(&self, len_ns: i64, lim: &Limits) -> Result<(Film, i64)> {
        let Some(&has) = lim.films.get(&self.track_id) else {
            return Err(Error::Invalid("That video isn't in this recording.".into()));
        };
        if self.speed.den == 0 || !Sound::SPEED.contains(&self.speed.factor()) {
            return Err(Error::Invalid("a video can't play at that speed".into()));
        }
        let latest = has - src_of(MIN_TEXT_NS, self.speed) - 1;
        let film = Film {
            src_in_ns: self.src_in_ns.clamp(0, latest.max(0)),
            sound_id: self
                .sound_id
                .clone()
                .filter(|id| lim.sounds.contains_key(id)),
            ..self.clone()
        };
        let left = tl_of(has - film.src_in_ns, film.speed);
        Ok((film, len_ns.min(left)))
    }

    /// Its sound where `p`, which it is the film of, is on the timeline.
    fn sound(&self, p: &Picture) -> Option<Sound> {
        let (from, to) = (p.start_tl_ns, p.end_tl_ns);
        Some(Sound {
            id: p.id.clone(),
            track_id: self.sound_id.clone()?,
            start_tl_ns: from,
            src_in_ns: self.src_in_ns,
            src_out_ns: self.src_at(to - from),
            fade_in_ns: p.fade_ns,
            fade_out_ns: p.fade_ns,
            duck_db: 0.0,
            speed: self.speed,
            extra: Extra::new(),
        })
    }
}

/// Everything heard besides the clips: the sounds laid over them and those of the films.
pub fn sounds(doc: &Doc) -> Vec<Sound> {
    let films = doc.pictures.iter();
    let films = films.filter_map(|p| p.film.as_ref()?.sound(p));
    doc.sounds.iter().cloned().chain(films).collect()
}

/// A video written for a project and not yet in it.
#[derive(Debug, Clone, PartialEq)]
pub struct FilmFile {
    pub name: String,
    pub file: PathBuf,
    pub video: VideoInfo,
    pub duration_ns: i64,
    pub sound: Option<(VoiceFile, PathBuf)>,
}

/// Puts `film` into `<dir>/tracks/` and shows it as `item`, a picture of its first frame, for as
/// long as it plays or until the timeline ends.
pub fn join_film(
    p: &ProjectV1,
    doc: &Doc,
    rec_len_ns: i64,
    dir: &Path,
    film: &FilmFile,
    item: Picture,
) -> Result<Joined> {
    let mut p = p.clone();
    let tracks = dir.join("tracks");
    std::fs::create_dir_all(&tracks).map_err(|e| Error::io_at(e, "create folder", &tracks))?;
    let ext = ext_of(&film.file);
    let id = fresh_id(&p, dir, "film", &ext, 1, &film.file);
    let file = format!("tracks/{id}.{ext}");
    let mut files = Placed::default();
    files.add(&film.file, &dir.join(&file))?;
    let mut sound_id = None;
    if let Some((sound, from)) = &film.sound {
        let name = Some(film.name.as_str());
        let (track, more) = import_sound(&mut p, dir, sound, from, TrackKind::Music, name)?;
        files.and(more);
        sound_id = Some(track);
    }
    let (container, codec) = container_codec(&ext, true);
    let mut extra = Extra::new();
    extra.insert("name".into(), film.name.as_str().into());
    p.film_tracks.push(Track {
        id: id.clone(),
        kind: TrackKind::Camera,
        segment_id: None,
        file,
        container,
        codec,
        first_sample_offset_ns: 0,
        duration_ns: Some(film.duration_ns),
        video: Some(film.video.clone()),
        audio: None,
        device: None,
        health: TrackHealth {
            frames: 0,
            dropped: 0,
            writer_not_ready: 0,
            gaps: Vec::new(),
            extra: Extra::new(),
        },
        fragment_interval_s: 0.0,
        take: None,
        extra,
    });
    let end = (item.start_tl_ns + film.duration_ns)
        .min(doc.duration())
        .max(item.start_tl_ns + MIN_TEXT_NS);
    let item = Picture {
        end_tl_ns: end,
        fade_ns: 0,
        film: Some(Film {
            track_id: id,
            sound_id,
            src_in_ns: 0,
            speed: Speed::ONE,
            extra: Extra::new(),
        }),
        ..item
    };
    join(
        p,
        doc,
        rec_len_ns,
        dir,
        EditOp::UpsertPicture { item },
        files,
    )
}

#[cfg(test)]
mod tests {
    use sc_geometry::{PointF, SizePx};

    use super::*;
    use crate::edit::apply;
    use crate::motion::MotionKey;
    use crate::project::{Clip, Easing};

    const S: i64 = 1_000_000_000;

    fn clip(id: &str, from: i64, to: i64) -> Clip {
        Clip {
            id: id.into(),
            src_in_rec_ns: from * S,
            src_out_rec_ns: to * S,
            speed: Speed::ONE,
            muted: false,
            hidden: false,
            source: None,
            transition: None,
            fx: Default::default(),
            extra: Extra::new(),
        }
    }

    fn limits() -> Limits {
        Limits {
            rec_len_ns: 20 * S,
            films: [("film-1".to_string(), 10 * S)].into(),
            sounds: [("music-1".to_string(), 10 * S)].into(),
            ..Limits::default()
        }
    }

    fn film(at: i64, len: i64, src_in: i64) -> Picture {
        let px = SizePx { w: 1920, h: 1080 };
        Picture {
            id: "f".into(),
            end_tl_ns: (at + len) * S,
            film: Some(Film {
                track_id: "film-1".into(),
                sound_id: Some("music-1".into()),
                src_in_ns: src_in * S,
                speed: Speed::ONE,
                extra: Extra::new(),
            }),
            ..Picture::new("assets/film.png".into(), px, at * S, 20 * S)
        }
    }

    fn doc() -> Doc {
        let mut p = ProjectV1::new_recording(
            "id".into(),
            "Title".into(),
            "now".into(),
            "0".into(),
            crate::time::ClockKind::MachHost,
        );
        p.edl.clips = vec![clip("a", 0, 8), clip("b", 8, 20)];
        Doc::of(&p)
    }

    fn with(item: Picture) -> Doc {
        apply(&doc(), &EditOp::UpsertPicture { item }, &limits()).expect("added")
    }

    /// Where each film is, and what of its file it shows, in seconds.
    fn parts(d: &Doc) -> Vec<(f64, f64, f64, f64)> {
        let s = |v: i64| v as f64 / S as f64;
        let one = |p: &Picture| {
            let f = p.film.as_ref().expect("a film");
            let len = p.end_tl_ns - p.start_tl_ns;
            (
                s(p.start_tl_ns),
                s(p.end_tl_ns),
                s(f.src_in_ns),
                s(f.src_at(len)),
            )
        };
        d.pictures.iter().map(one).collect()
    }

    #[test]
    fn a_film_shows_no_longer_than_its_file() {
        assert_eq!(parts(&with(film(2, 15, 0))), [(2.0, 12.0, 0.0, 10.0)]);
        assert_eq!(parts(&with(film(2, 15, 6))), [(2.0, 6.0, 6.0, 10.0)]);
        let mut fast = film(2, 15, 0);
        fast.film.as_mut().expect("a film").speed = Speed { num: 2, den: 1 };
        assert_eq!(parts(&with(fast)), [(2.0, 7.0, 0.0, 10.0)]);
        let mut lost = film(2, 5, 0);
        lost.film.as_mut().expect("a film").track_id = "film-9".into();
        assert!(apply(&doc(), &EditOp::UpsertPicture { item: lost }, &limits()).is_err());
    }

    #[test]
    fn its_sound_plays_the_same_part_at_the_same_speed() {
        let mut item = film(3, 4, 1);
        item.film.as_mut().expect("a film").speed = Speed { num: 3, den: 2 };
        let d = with(item);
        let [s] = sounds(&d).try_into().expect("one sound");
        assert_eq!((s.start_tl_ns, s.end_tl_ns()), (3 * S, 7 * S));
        assert_eq!((s.src_in_ns, s.src_out_ns), (S, 7 * S));
    }

    #[test]
    fn cutting_the_video_under_a_film_keeps_what_is_left_in_step() {
        let cut = |from: i64, to: i64| {
            let op = EditOp::DeleteRange {
                a_tl_ns: from * S,
                b_tl_ns: to * S,
            };
            parts(&apply(&with(film(4, 8, 1)), &op, &limits()).expect("cut"))
        };
        assert_eq!(cut(0, 2), [(2.0, 10.0, 1.0, 9.0)]);
        assert_eq!(cut(3, 6), [(3.0, 9.0, 3.0, 9.0)], "its start went");
        assert_eq!(cut(10, 14), [(4.0, 10.0, 1.0, 7.0)], "its end went");
        assert_eq!(cut(3, 13), []);
    }

    #[test]
    fn a_film_over_a_faster_clip_plays_on_as_it_was() {
        let op = EditOp::SetSpeed {
            ids: vec!["a".into()],
            speed: Speed { num: 2, den: 1 },
        };
        let d = apply(&with(film(6, 5, 1)), &op, &limits()).expect("faster");
        assert_eq!(parts(&d), [(3.0, 8.0, 1.0, 6.0)]);
    }

    #[test]
    fn a_split_film_plays_on_and_keeps_moving() {
        let key = |at: i64, x: f64| MotionKey {
            at_ns: at * S,
            center_norm: PointF { x, y: 0.5 },
            scale: 1.0,
            rotation_deg: 0.0,
            opacity: 1.0,
            easing: Easing::Linear,
            extra: Extra::new(),
        };
        let mut item = film(2, 8, 0);
        item.motion = vec![key(0, 0.0), key(8, 0.8)];
        let op = EditOp::SplitPicture {
            id: "f".into(),
            at_tl_ns: 5 * S,
        };
        let whole = with(item);
        let d = apply(&whole, &op, &limits()).expect("split");
        assert_eq!(parts(&d), [(2.0, 5.0, 0.0, 3.0), (5.0, 10.0, 3.0, 8.0)]);
        for at in [3 * S, 5 * S, 9 * S] {
            let x = |d: &Doc| {
                let on = d.pictures.iter().find_map(|p| p.pose_at(at));
                on.expect("it shows").center.x
            };
            assert!((x(&whole) - x(&d)).abs() < 1e-9);
        }
        assert_ne!(d.pictures[0].id, d.pictures[1].id);
    }
}
