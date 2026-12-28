//! `sc://` scheme: compositor stills (`sc://still/<id>.png`, ARCHITECTURE §9), live frames
//! (`sc://live/<name>?after=<id>`, see `live.rs`) and phone posters (`sc://linkposter/…`, `link.rs`).

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use sc_geometry::SizePx;
use tauri::http::{Request, Response, StatusCode, header};
use tauri::{Manager, Runtime, UriSchemeContext, UriSchemeResponder};

use crate::core::Core;
use crate::still;

const STICKER_PX: u32 = 96;
/// Twice what the list of filters shows of each.
const LOOK_CELL: SizePx = SizePx { w: 144, h: 96 };

fn respond(
    status: StatusCode,
    ctype: &str,
    body: Cow<'static, [u8]>,
) -> Response<Cow<'static, [u8]>> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, ctype)
        .header(header::CACHE_CONTROL, "no-store")
        .body(body)
        .unwrap_or_else(|_| Response::new(Cow::Borrowed(&b""[..])))
}

fn served(ctype: &str, cache: &str, bytes: Vec<u8>) -> Response<Cow<'static, [u8]>> {
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, ctype)
        .header(header::CACHE_CONTROL, cache)
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .body(Cow::Owned(bytes))
        .unwrap_or_else(|_| Response::new(Cow::Borrowed(&b""[..])))
}

fn not_found() -> Response<Cow<'static, [u8]>> {
    let body = Cow::Borrowed(&b"not found"[..]);
    respond(StatusCode::NOT_FOUND, "text/plain", body)
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        if b[i] == b'%'
            && i + 2 < b.len()
            && let (Some(h), Some(l)) = (hex(b[i + 1]), b.get(i + 2).and_then(|c| hex(*c)))
        {
            out.push((h * 16 + l) as u8);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Which file of the project in `dir` is asked for, and what it is: a thumbnail
/// (`thumb/<step_ms>/<index>.png`, `cthumb` for the camera, `kthumb/<take>/…` for a camera take),
/// a picture (`asset/<name>`) or the loudness of a track (`peaks/…`).
fn project_file(dir: &Path, host: &str, path: &str) -> Option<(PathBuf, &'static str)> {
    use crate::editor_media::{Lane, lane_thumb_path, peaks_path, plain_id};
    let mut parts = path.split('/');
    let thumb = |lane, parts: &mut std::str::Split<'_, char>| {
        let step: i64 = parts.next()?.parse().ok()?;
        let index: i64 = parts.next()?.strip_suffix(".png")?.parse().ok()?;
        Some((lane_thumb_path(dir, lane, step, index), "image/png"))
    };
    match host {
        "thumb" => thumb(Lane::Screen, &mut parts),
        "cthumb" => thumb(Lane::Camera, &mut parts),
        "kthumb" => {
            let take = parts.next().filter(|t| plain_id(t))?;
            thumb(Lane::Take(take), &mut parts)
        }
        "asset" => {
            let name = percent_decode(path);
            let plain = !name.contains(['/', '\\']) && !name.starts_with('.');
            let kind = match name.rsplit_once('.')?.1 {
                "png" => "image/png",
                "jpg" => "image/jpeg",
                _ => return None,
            };
            plain.then(|| (dir.join("assets").join(name), kind))
        }
        "peaks" => Some((peaks_path(dir, path), "application/octet-stream")),
        _ => None,
    }
}

/// What the controls for effects show and play: `sticker/<id>.png`, `sfx/<id>.wav`,
/// `speech/<n>.wav`, `looks/<a picture as in [`project_file`]>`, that picture with each filter
/// side by side, and `whole/<rec_ns>.png`, the screen before any crop.
fn effect_file(
    core: &Core,
    host: &str,
    path: &str,
) -> Option<Result<(Vec<u8>, &'static str), String>> {
    let text = |e: sc_export::Error| e.to_string();
    match host {
        "whole" => {
            let rec: i64 = path.strip_suffix(".png")?.parse().ok()?;
            let (dir, p) = core
                .with_session(|s| Ok((s.dir.clone(), s.project.clone())))
                .ok()?;
            let decoder = core.platform.decoder();
            let img = sc_export::looks::whole(&p, &dir, decoder, rec).map_err(text);
            let png = match img {
                Ok(img) => sc_text::encode_png(&img?).map_err(|e| e.to_string()),
                Err(e) => Err(e),
            };
            Some(png.map(|b| (b, "image/png")))
        }
        "sticker" => {
            let id = percent_decode(path);
            let png = sc_text::stickers::picture(id.strip_suffix(".png")?, STICKER_PX)
                .and_then(|p| sc_text::encode_png(&p));
            Some(png.map(|b| (b, "image/png")).map_err(|e| e.to_string()))
        }
        "sfx" => {
            let wav = sc_core::sfx::wav(path.strip_suffix(".wav")?)?;
            Some(Ok((wav, "audio/wav")))
        }
        "speech" => {
            let wav = core.heard_speech(path.strip_suffix(".wav")?.parse().ok()?)?;
            Some(Ok((wav, "audio/wav")))
        }
        "looks" => {
            let (host, rest) = path.split_once('/')?;
            let (file, _) = project_file(&core.editor_dir()?, host, rest)?;
            let img = std::fs::read(&file).map_err(|e| e.to_string());
            let img = img.and_then(|b| sc_text::decode_image(&b).map_err(|e| e.to_string()));
            let strip = img.and_then(|i| sc_export::looks::strip(&i, LOOK_CELL).map_err(text));
            let png = strip.and_then(|s| sc_text::encode_png(&s).map_err(|e| e.to_string()));
            Some(png.map(|b| (b, "image/png")))
        }
        _ => None,
    }
}

/// Anything else the pages show from files.
fn editor_file(
    core: &Core,
    host: Option<&str>,
    path: &str,
) -> Option<Response<Cow<'static, [u8]>>> {
    let (host, path) = match host {
        Some("localhost") | None => {
            let p = path.trim_start_matches('/');
            let (h, rest) = p.split_once('/').unwrap_or((p, ""));
            (h.to_string(), format!("/{rest}"))
        }
        Some(h) => (h.to_string(), path.to_string()),
    };
    if host == "font" {
        let name = percent_decode(path.trim_start_matches('/'));
        let name = name.as_str();
        let ok = sc_text::fonts::BUNDLED
            .iter()
            .flat_map(|f| f.faces)
            .any(|f| f.file == name);
        let bytes = ok
            .then(|| std::fs::read(sc_text::fonts::default_fonts_dir().join(name)).ok())
            .flatten()?;
        return Some(served("font/ttf", "max-age=86400", bytes));
    }
    if host == "poster" {
        let name = percent_decode(path.trim_start_matches('/'));
        let name = name.strip_suffix(".png")?;
        let dir = crate::library::project_in(&core.projects_dir(), name)?;
        return Some(
            match crate::library::poster(&dir, core.platform.decoder(), ()) {
                Ok(file) => match std::fs::read(&file) {
                    Ok(bytes) => served("image/png", "max-age=600", bytes),
                    Err(_) => not_found(),
                },
                Err(e) => {
                    tracing::warn!(name, "poster: {e}");
                    respond(
                        StatusCode::NOT_FOUND,
                        "text/plain",
                        Cow::Borrowed(&b"no poster"[..]),
                    )
                }
            },
        );
    }
    if host == "linkposter" {
        let rest = percent_decode(path.trim_start_matches('/'));
        let (device, file) = rest.split_once('/')?;
        let file = crate::link::poster_file(&core.data_dir, device, file.strip_suffix(".jpg")?)?;
        return Some(match std::fs::read(&file) {
            Ok(bytes) => served("image/jpeg", "no-store", bytes),
            Err(_) => not_found(),
        });
    }
    let path = path.trim_start_matches('/');
    if let Some(made) = effect_file(core, &host, path) {
        return Some(match made {
            Ok((bytes, ctype)) => served(ctype, "max-age=86400", bytes),
            Err(e) => {
                tracing::warn!("{host} {path}: {e}");
                not_found()
            }
        });
    }
    if host == "cover" {
        return Some(match core.editor_cover() {
            Ok(png) => served("image/png", "no-store", png),
            Err(e) => {
                tracing::warn!("cover: {e}");
                not_found()
            }
        });
    }
    let (file, ctype) = project_file(&core.editor_dir()?, &host, path)?;
    Some(match std::fs::read(&file) {
        Ok(bytes) => served(ctype, "max-age=3600", bytes),
        Err(_) => not_found(),
    })
}

pub fn handle<R: Runtime>(
    ctx: UriSchemeContext<'_, R>,
    req: Request<Vec<u8>>,
    responder: UriSchemeResponder,
) {
    let core = ctx
        .app_handle()
        .try_state::<Arc<Core>>()
        .map(|s| s.inner().clone());
    let uri = req.uri().clone();
    std::thread::spawn(move || {
        if let Some((name, after)) = crate::live::parse(uri.host(), uri.path(), uri.query()) {
            let frame = core.as_ref().and_then(|c| {
                c.live
                    .next(&name, after, std::time::Duration::from_millis(500))
            });
            let resp = match frame {
                Some(f) => Response::builder()
                    .status(StatusCode::OK)
                    .header(header::CONTENT_TYPE, "application/octet-stream")
                    .header(header::CACHE_CONTROL, "no-store")
                    .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
                    .body(Cow::Owned(f.body.to_vec()))
                    .unwrap_or_else(|_| Response::new(Cow::Borrowed(&b""[..]))),
                None => Response::builder()
                    .status(StatusCode::NO_CONTENT)
                    .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
                    .body(Cow::Borrowed(&b""[..]))
                    .unwrap_or_else(|_| Response::new(Cow::Borrowed(&b""[..]))),
            };
            responder.respond(resp);
            return;
        }
        if let Some(resp) = core
            .as_ref()
            .and_then(|c| editor_file(c, uri.host(), uri.path()))
        {
            responder.respond(resp);
            return;
        }
        let png = still::id_from_path(uri.host(), uri.path())
            .and_then(|id| core.as_ref().and_then(|c| c.still_png(&id)));
        let resp = match png {
            Some(bytes) => respond(StatusCode::OK, "image/png", Cow::Owned(bytes.to_vec())),
            None => not_found(),
        };
        responder.respond(resp);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_projects_own_pictures_are_given() {
        let dir = Path::new("/p/Rec.sc");
        let file = |host, path| project_file(dir, host, path).map(|(f, _)| f);
        let inside = |name| Some(dir.join(name));
        assert_eq!(
            file("asset", "picture-1.png"),
            inside("assets/picture-1.png")
        );
        assert_eq!(file("thumb", "1000/3.png"), inside("thumbs/t1000-3.png"));
        assert_eq!(
            file("kthumb", "cam-2/1000/3.png"),
            inside("thumbs/k-cam-2-1000-3.png")
        );
        for path in [
            "../project.json",
            "..%2Fproject.json",
            "..%5Cx.png",
            "a/b.png",
            ".x.png",
            "x.txt",
            "",
        ] {
            assert_eq!(file("asset", path), None, "{path}");
        }
        assert_eq!(file("thumb", "../1000/3.png"), None);
        assert_eq!(file("kthumb", "../1000/3.png"), None);
    }
}
