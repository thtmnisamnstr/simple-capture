//! Pictures of the composed video: the Library's poster and a frame saved from the editor.
//! `gpu` is whatever keeps others off the GPU, let go of before the picture is encoded.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use sc_core::folder::sanitize_title;
use sc_core::project::ProjectV1;
use sc_geometry::SizePx;
use sc_platform::Decoder;

/// The cached poster's path in a project folder.
pub fn poster_path(dir: &Path) -> PathBuf {
    dir.join("thumbs").join("poster-v1.png")
}

/// A 480 px wide PNG of the video's cover, or without one of the composed video (screen, camera and
/// background) at one second or a third of the way in, whichever is earlier, cached at
/// [`poster_path`] until the project changes.
pub fn poster<G>(dir: &Path, decoder: Arc<dyn Decoder>, gpu: G) -> Result<PathBuf, String> {
    let file = poster_path(dir);
    let changed = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    if let Some(drawn) = changed(&file)
        && changed(&dir.join(ProjectV1::FILE_NAME)).is_none_or(|p| p <= drawn)
    {
        return Ok(file);
    }
    let project = ProjectV1::load(dir).map_err(|e| e.to_string())?;
    let (_, ratio) = crate::plan::reference(&project);
    let w = 480u32;
    let h = ((f64::from(w) / ratio.as_f64()).round() as u32).max(2) & !1;
    let size = SizePx { w, h };
    let own = crate::cover::picture(&project, dir, decoder.clone(), size).unwrap_or_else(|e| {
        tracing::warn!("the cover of {}: {e}", dir.display());
        None
    });
    let picture = match own {
        Some(p) => p,
        None => {
            let len = sc_player::timeline_doc(&project).duration();
            let at = (len / 3).clamp(0, 1_000_000_000);
            crate::cover::frame_unfaded(&project, dir, decoder, at, size)
                .map_err(|e| e.to_string())?
        }
    };
    drop(gpu);
    let png = sc_text::encode_png(&picture).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(dir.join("thumbs")).map_err(|e| e.to_string())?;
    sc_core::fsio::atomic_write(&file, &png).map_err(|e| e.to_string())?;
    Ok(file)
}

/// Saves the edited video's picture at timeline time `at_ns` as a full-size PNG in `out_dir`, or
/// next to the project, and returns its path.
pub fn save_frame<G>(
    dir: &Path,
    decoder: Arc<dyn Decoder>,
    at_ns: i64,
    out_dir: Option<&Path>,
    gpu: G,
) -> Result<PathBuf, String> {
    let project = ProjectV1::load(dir).map_err(|e| e.to_string())?;
    let len = sc_player::timeline_doc(&project).duration();
    let at = at_ns.clamp(0, (len - 1).max(0));
    let size = crate::plan::reference(&project).0;
    let frame = crate::cover::frame(&project, dir, decoder, at, size).map_err(|e| e.to_string())?;
    drop(gpu);
    let png = sc_text::encode_png(&frame).map_err(|e| e.to_string())?;
    let out = out_dir
        .or(dir.parent())
        .ok_or("the project has no folder")?;
    let title = sc_core::folder::titled_stem(dir, &project.title);
    let (s, tenths) = (at / 1_000_000_000, at / 100_000_000 % 10);
    let stem = sanitize_title(&format!("{title} at {}.{:02}.{tenths}", s / 60, s % 60));
    std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let file = crate::plan::free_path(out, &stem, "png").map_err(|e| e.to_string())?;
    sc_core::fsio::atomic_write(&file, &png).map_err(|e| e.to_string())?;
    Ok(file)
}
