//! The cover picture (ADR-133): inside an exported MP4, where file managers and players look for
//! artwork, and as a JPEG beside it for the places that ask for one.

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use sc_core::image::RgbaImage;
use sc_core::project::{Background, Cover, Fit, ProjectV1};
use sc_geometry::{PointF, SizePx};
use sc_platform::{Decoder, Error, Result};
use sc_render::{Backend, OutputFormat};

const QUALITY: u32 = 92;

/// The project's cover at `size`; `None` when it has none.
pub fn picture(
    project: &ProjectV1,
    dir: &Path,
    decoder: Arc<dyn Decoder>,
    size: SizePx,
) -> Result<Option<RgbaImage>> {
    match &project.output.cover {
        Some(Cover { file: Some(f), .. }) => {
            let bg = Background::Image {
                asset: f.clone(),
                sha256: String::new(),
                fit: Fit::Cover,
                focus_norm: PointF { x: 0.5, y: 0.5 },
            };
            Ok(Some(sc_text::rasterize_background(&bg, size, dir)?))
        }
        Some(Cover {
            at_tl_ns: Some(t), ..
        }) => frame_unfaded(project, dir, decoder, *t, size).map(Some),
        _ => Ok(None),
    }
}

/// [`frame`] with the whole video's fades left out, which would make its ends black.
pub(crate) fn frame_unfaded(
    project: &ProjectV1,
    dir: &Path,
    decoder: Arc<dyn Decoder>,
    at_ns: i64,
    size: SizePx,
) -> Result<RgbaImage> {
    let mut project = project.clone();
    project.fades = Default::default();
    let last = sc_player::timeline_doc(&project).duration() - 1;
    frame(&project, dir, decoder, at_ns.clamp(0, last.max(0)), size)
}

/// The edited video's picture at `at_ns`.
pub(crate) fn frame(
    project: &ProjectV1,
    dir: &Path,
    decoder: Arc<dyn Decoder>,
    at_ns: i64,
    size: SizePx,
) -> Result<RgbaImage> {
    let mut r = crate::recipe::FrameRenderer::new(
        project,
        dir,
        decoder,
        size,
        Backend::Auto,
        OutputFormat::Rgba8,
    )?;
    let frame = r.render(at_ns)?.0;
    Ok(RgbaImage {
        size: frame.size,
        stride: frame.size.w as usize * 4,
        data: frame.data,
    })
}

pub fn jpeg(img: &RgbaImage) -> Result<Vec<u8>> {
    Ok(sc_text::encode_jpeg(img, QUALITY)?)
}

/// Where the JPEG beside the video `out` goes.
pub fn path_beside(out: &Path) -> Result<PathBuf> {
    let stem = out.file_stem().unwrap_or_default().to_string_lossy();
    let folder = out.parent().unwrap_or(Path::new("."));
    crate::plan::free_path(folder, &format!("{stem} cover"), "jpg")
}

/// Puts a JPEG into the MP4 `file` as its artwork, unless that makes it longer than `most` bytes.
/// The file is replaced only when that worked. Whether the picture is in it.
pub fn embed(file: &Path, jpeg: &[u8], most: Option<u64>) -> Result<bool> {
    let failed = |e: std::io::Error| Error::Other(format!("cover in {}: {e}", file.display()));
    let odd = |what: &str| Error::Other(format!("cover in {}: {what}", file.display()));
    let mut src = std::fs::File::open(file).map_err(failed)?;
    let len = src.metadata().map_err(failed)?.len();
    let (mut at, mut moov, mut data) = (0u64, None, None);
    while at + 8 <= len {
        let mut head = [0u8; 16];
        src.seek(SeekFrom::Start(at)).map_err(failed)?;
        let n = if at + 16 <= len { 16 } else { 8 };
        src.read_exact(&mut head[..n]).map_err(failed)?;
        let size = match be32(&head, 0) {
            0 => len - at,
            1 => be64(&head, 8),
            n => u64::from(n),
        };
        if size < 8 || size > len - at {
            return Err(odd("a part that runs past its end"));
        }
        match &head[4..8] {
            b"moov" => moov = Some((at, size)),
            b"mdat" => data = data.or(Some(at)),
            _ => {}
        }
        at += size;
    }
    let (at, size) = moov.ok_or_else(|| odd("no index"))?;
    if size > 256 << 20 {
        return Err(odd("its index is too large"));
    }
    let mut index = vec![0u8; size as usize];
    src.seek(SeekFrom::Start(at)).map_err(failed)?;
    src.read_exact(&mut index).map_err(failed)?;
    drop(src);
    let mut new = with_artwork(&index, jpeg).ok_or_else(|| odd("its index can't be read"))?;
    if most.is_some_and(|m| len - size + new.len() as u64 > m) {
        return Ok(false);
    }
    if data.is_some_and(|d| d > at) {
        let more = new.len() as u64 - size;
        shift_chunks(&mut new, more).ok_or_else(|| odd("too long for a cover"))?;
    }

    let mut name = file.as_os_str().to_owned();
    name.push(".cover");
    let next = PathBuf::from(name);
    let write = || -> std::io::Result<()> {
        let mut src = std::fs::File::open(file)?;
        let mut out = std::fs::File::create(&next)?;
        std::io::copy(&mut Read::by_ref(&mut src).take(at), &mut out)?;
        out.write_all(&new)?;
        src.seek(SeekFrom::Start(at + size))?;
        std::io::copy(&mut src, &mut out)?;
        out.sync_all()?;
        drop((src, out));
        std::fs::rename(&next, file)
    };
    write().map(|()| true).map_err(|e| {
        let _ = std::fs::remove_file(&next);
        failed(e)
    })
}

fn be32(b: &[u8], at: usize) -> u32 {
    let mut v = [0; 4];
    v.copy_from_slice(&b[at..at + 4]);
    u32::from_be_bytes(v)
}

fn be64(b: &[u8], at: usize) -> u64 {
    u64::from(be32(b, at)) << 32 | u64::from(be32(b, at + 4))
}

fn boxed(kind: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
    let len: usize = 8 + parts.iter().map(|p| p.len()).sum::<usize>();
    let mut b = Vec::with_capacity(len);
    b.extend((len as u32).to_be_bytes());
    b.extend(kind);
    parts.iter().for_each(|p| b.extend(*p));
    b
}

/// The boxes in `b`, each whole. `None` when they don't add up.
fn children(b: &[u8]) -> Option<Vec<&[u8]>> {
    let (mut at, mut v) = (0, Vec::new());
    // QuickTime ends some lists of boxes with four zero bytes.
    while at + 8 <= b.len() {
        let size = be32(b, at) as usize;
        v.push(b.get(at..at + size).filter(|c| c.len() >= 8)?);
        at += size;
    }
    Some(v)
}

/// `outer`, whose boxes start after `head` bytes, with its box `kind` made anew by `change`.
fn with(
    outer: &[u8],
    head: usize,
    kind: &[u8; 4],
    change: impl FnOnce(Option<&[u8]>) -> Option<Vec<u8>>,
) -> Option<Vec<u8>> {
    let all = children(outer.get(head..)?)?;
    let old = all.iter().position(|c| &c[4..8] == kind);
    let new = change(old.map(|i| all[i]))?;
    let mut parts: Vec<&[u8]> = vec![&outer[8..head]];
    parts.extend(
        all.iter()
            .enumerate()
            .filter(|(i, _)| Some(*i) != old)
            .map(|(_, c)| *c),
    );
    parts.push(&new);
    let name: &[u8; 4] = outer[4..8].try_into().ok()?;
    Some(boxed(name, &parts))
}

/// `moov` with the picture at `udta/meta/ilst/covr`, where iTunes put it first.
fn with_artwork(moov: &[u8], jpeg: &[u8]) -> Option<Vec<u8>> {
    const JPEG: [u8; 8] = [0, 0, 0, 13, 0, 0, 0, 0];
    let covr = boxed(b"covr", &[&boxed(b"data", &[&JPEG, jpeg])]);
    let handler: &[u8] = b"\0\0\0\0\0\0\0\0mdirappl\0\0\0\0\0\0\0\0\0";
    let meta = boxed(
        b"meta",
        &[&[0; 4], &boxed(b"hdlr", &[handler]), &boxed(b"ilst", &[])],
    );
    let udta = boxed(b"udta", &[]);
    with(moov, 8, b"udta", |old| {
        with(old.unwrap_or(&udta), 8, b"meta", |old| {
            with(old.unwrap_or(&meta), 12, b"ilst", |old| {
                let list = old.map_or_else(|| boxed(b"ilst", &[]), <[u8]>::to_vec);
                with(&list, 8, b"covr", |_| Some(covr))
            })
        })
    })
}

/// Moves where every sample is by `by` bytes.
fn shift_chunks(b: &mut [u8], by: u64) -> Option<()> {
    let mut at = 8;
    while at + 8 <= b.len() {
        let size = be32(b, at) as usize;
        let part = b.get_mut(at..at + size).filter(|c| c.len() >= 8)?;
        match &part[4..8] {
            b"trak" | b"mdia" | b"minf" | b"stbl" => shift_chunks(part, by)?,
            b"stco" => {
                for v in part.get_mut(16..)?.as_chunks_mut::<4>().0 {
                    let to = u64::from(u32::from_be_bytes(*v)) + by;
                    *v = u32::try_from(to).ok()?.to_be_bytes();
                }
            }
            b"co64" => {
                for v in part.get_mut(16..)?.as_chunks_mut::<8>().0 {
                    *v = (u64::from_be_bytes(*v) + by).to_be_bytes();
                }
            }
            _ => {}
        }
        at += size;
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mp4(udta: Option<Vec<u8>>, index_first: bool) -> Vec<u8> {
        let ftyp = boxed(b"ftyp", &[b"isom\0\0\0\0"]);
        let chunks = |first: u32| {
            let stco = boxed(
                b"stco",
                &[&[0; 4], &1u32.to_be_bytes(), &first.to_be_bytes()],
            );
            let stbl = boxed(b"stbl", &[&stco]);
            let trak = boxed(b"trak", &[&boxed(b"mdia", &[&boxed(b"minf", &[&stbl])])]);
            let mut parts: Vec<&[u8]> = vec![&trak];
            parts.extend(udta.as_deref());
            boxed(b"moov", &parts)
        };
        let mdat = boxed(b"mdat", &[b"the samples"]);
        let before = if index_first {
            ftyp.len() + chunks(0).len()
        } else {
            ftyp.len()
        };
        let moov = chunks(before as u32 + 8);
        if index_first {
            [ftyp, moov, mdat].concat()
        } else {
            [ftyp, mdat, moov].concat()
        }
    }

    fn find<'a>(b: &'a [u8], head: usize, path: &[&[u8; 4]]) -> Vec<&'a [u8]> {
        let Some((first, rest)) = path.split_first() else {
            return vec![b];
        };
        let all = children(&b[head..]).expect("boxes").into_iter();
        let head = if *first == b"meta" { 12 } else { 8 };
        all.filter(|c| &c[4..8] == *first)
            .flat_map(|c| find(c, head, rest))
            .collect()
    }

    #[test]
    fn the_picture_goes_in_and_the_samples_are_still_found() {
        let dir = std::env::temp_dir().join(format!("sc-cover-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let file = dir.join("v.mp4");
        let tool = boxed(
            b"\xa9too",
            &[&boxed(b"data", &[&[0, 0, 0, 1, 0, 0, 0, 0], b"Lavf"])],
        );
        let meta = boxed(
            b"meta",
            &[
                &[0; 4],
                &boxed(b"hdlr", &[&[0; 25]]),
                &boxed(b"ilst", &[&tool]),
            ],
        );
        for (udta, first) in [
            (None, true),
            (None, false),
            (Some(boxed(b"udta", &[&meta])), true),
            (Some(boxed(b"udta", &[&boxed(b"name", &[b"x"])])), true),
        ] {
            std::fs::write(&file, mp4(udta.clone(), first)).expect("write");
            for picture in [&b"\xff\xd8\xffone"[..], b"\xff\xd8\xffanother, longer one"] {
                assert!(embed(&file, picture, None).expect("embeds"));
                let b = std::fs::read(&file).expect("read");
                let stco = find(
                    &b,
                    0,
                    &[b"moov", b"trak", b"mdia", b"minf", b"stbl", b"stco"],
                );
                let at = be32(stco[0], 16) as usize;
                assert_eq!(&b[at..at + 11], b"the samples");
                let list = [b"moov", b"udta", b"meta", b"ilst"];
                let covr = find(&b, 0, &[&list[..], &[b"covr", b"data"]].concat());
                assert_eq!(covr.len(), 1, "one, also after a second time");
                assert_eq!(&covr[0][16..], picture);
                let kept = find(&b, 0, &[&list[..], &[b"\xa9too"]].concat());
                assert_eq!(
                    kept.len(),
                    usize::from(udta.as_ref().is_some_and(|u| u.len() > 40))
                );
            }
        }
        for bad in [
            &b"not a video"[..],
            &boxed(b"ftyp", &[b"isom"]),
            b"\0\0\0\x40moov",
        ] {
            std::fs::write(&file, bad).expect("write");
            assert!(embed(&file, b"\xff\xd8\xff", None).is_err());
            assert_eq!(std::fs::read(&file).expect("read"), bad);
        }
        let plain = mp4(None, true);
        let length = || std::fs::metadata(&file).expect("file").len();
        std::fs::write(&file, &plain).expect("write");
        assert!(embed(&file, b"\xff\xd8\xffone", None).expect("embeds"));
        let whole = length();
        for (most, goes_in) in [(whole, true), (whole - 1, false)] {
            std::fs::write(&file, &plain).expect("write");
            let done = embed(&file, b"\xff\xd8\xffone", Some(most)).expect("read");
            assert_eq!(done, goes_in);
            assert_eq!(length(), if goes_in { whole } else { plain.len() as u64 });
        }
        assert_eq!(std::fs::read_dir(&dir).expect("dir").count(), 1);
        std::fs::remove_dir_all(&dir).expect("removed");
    }
}
