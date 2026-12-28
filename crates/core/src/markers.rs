//! Markers edited after the recording, and the chapter list they make (ADR-111).

use serde::Serialize;

use crate::edit::{Doc, TimelineMarker};
use crate::project::Marker;
use crate::{Error, Result};

const MAX_LABEL: usize = 100;
const YOUTUBE_CHAPTERS: usize = 3;
const YOUTUBE_CHAPTER_S: i64 = 10;
const S: i64 = 1_000_000_000;

pub(crate) fn upsert(d: &mut Doc, m: &Marker, rec_len_ns: i64) -> Result<()> {
    if m.id.is_empty() || !(0..=rec_len_ns).contains(&m.t_rec_ns) {
        return Err(Error::Invalid(
            "a marker must be inside the recording".into(),
        ));
    }
    let label = m.label.as_deref().map(clean).filter(|l| !l.is_empty());
    let m = Marker { label, ..m.clone() };
    d.markers.retain(|o| o.id != m.id);
    d.markers.push(m);
    d.markers
        .sort_by(|a, b| a.t_rec_ns.cmp(&b.t_rec_ns).then_with(|| a.id.cmp(&b.id)));
    Ok(())
}

fn clean(label: &str) -> String {
    let one_line = label.split_whitespace().collect::<Vec<_>>().join(" ");
    one_line.chars().take(MAX_LABEL).collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Chapters {
    /// One line per named marker, `1:23 Name`, starting at 0:00; empty without named markers.
    pub text: String,
    /// Whether YouTube would show them: three or more, each at least ten seconds long.
    pub youtube: bool,
}

pub fn chapters(markers: &[TimelineMarker], duration_ns: i64) -> Chapters {
    let mut rows: Vec<(i64, &str)> = Vec::new();
    for m in markers {
        let at = m.tl_ns / S;
        if let Some(label) = m.label.as_deref()
            && rows.last().is_none_or(|r| r.0 < at)
        {
            rows.push((at, label));
        }
    }
    if rows.first().is_some_and(|r| r.0 > 0) {
        rows.insert(0, (0, "Intro"));
    }
    let ends = rows.iter().skip(1).map(|r| r.0).chain([duration_ns / S]);
    let youtube = rows.len() >= YOUTUBE_CHAPTERS
        && rows
            .iter()
            .zip(ends)
            .all(|(r, end)| end - r.0 >= YOUTUBE_CHAPTER_S);
    let line = |(t, label): &(i64, &str)| {
        let (h, m, s) = (t / 3600, t / 60 % 60, t % 60);
        if h > 0 {
            format!("{h}:{m:02}:{s:02} {label}")
        } else {
            format!("{m}:{s:02} {label}")
        }
    };
    Chapters {
        text: rows.iter().map(line).collect::<Vec<_>>().join("\n"),
        youtube,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: i64, label: &str) -> TimelineMarker {
        TimelineMarker {
            id: format!("{s}"),
            tl_ns: s * S + S / 2,
            label: (!label.is_empty()).then(|| label.to_string()),
        }
    }

    #[test]
    fn named_markers_make_a_chapter_list() {
        let c = chapters(
            &[
                at(12, "Setup"),
                at(30, ""),
                at(75, "Build"),
                at(75, "Again"),
                at(3_700, "End"),
            ],
            3_800 * S,
        );
        assert_eq!(c.text, "0:00 Intro\n0:12 Setup\n1:15 Build\n1:01:40 End");
        assert!(c.youtube);
        let first = chapters(&[at(0, "Hello"), at(15, "Rest")], 60 * S);
        assert_eq!(
            (&*first.text, first.youtube),
            ("0:00 Hello\n0:15 Rest", false)
        );
        assert!(!chapters(&[at(12, "A"), at(20, "B"), at(40, "C")], 60 * S).youtube);
        assert!(
            !chapters(&[at(12, "A"), at(30, "B")], 35 * S).youtube,
            "a short last one"
        );
        assert_eq!(chapters(&[at(5, "")], 60 * S).text, "");
    }
}
