//! The Library's poster: a small picture of the composed video.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use sc_core::project::ProjectV1;
use sc_platform::Decoder;

/// The cached poster's path in a project folder.
pub fn poster_path(dir: &Path) -> PathBuf {
    dir.join("thumbs").join("poster-v1.png")
}

/// A 480 px wide PNG of the composed video (screen, camera and background) at one second or a
/// third of the way in, whichever is earlier, cached at [`poster_path`].
pub fn poster(dir: &Path, decoder: Arc<dyn Decoder>) -> Result<PathBuf, String> {
    let file = poster_path(dir);
    if file.is_file() {
        return Ok(file);
    }
    let project = ProjectV1::load(dir).map_err(|e| e.to_string())?;
    let (_, ratio) = crate::plan::reference(&project);
    let w = 480u32;
    let h = ((f64::from(w) / ratio.as_f64()).round() as u32).max(2) & !1;
    let mut r = crate::recipe::FrameRenderer::new(
        &project,
        dir,
        decoder,
        sc_geometry::SizePx { w, h },
        sc_render::Backend::Auto,
        sc_render::OutputFormat::Rgba8,
    )
    .map_err(|e| e.to_string())?;
    let len = sc_player::timeline_doc(&project).duration();
    let at = (len / 3).clamp(0, 1_000_000_000);
    let frame = r.render(at).map_err(|e| e.to_string())?.0;
    let png = sc_text::encode_png(&sc_core::image::RgbaImage {
        size: frame.size,
        stride: frame.size.w as usize * 4,
        data: frame.data,
    })
    .map_err(|e| e.to_string())?;
    std::fs::create_dir_all(dir.join("thumbs")).map_err(|e| e.to_string())?;
    sc_core::fsio::atomic_write(&file, &png).map_err(|e| e.to_string())?;
    Ok(file)
}
