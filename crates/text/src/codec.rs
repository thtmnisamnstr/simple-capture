use sc_core::image::{PNG_SIG, RgbaImage, push_png_chunk};
use sc_core::{Error, Result};
use skia_safe::{AlphaType, ColorType, Data, Image, ImageInfo, Pixmap, jpeg_encoder, png_encoder};

use crate::raster::{check_layout, read_rgba};

/// PNG with an sRGB chunk and no ICC profile.
pub fn encode_png(img: &RgbaImage) -> Result<Vec<u8>> {
    // Untagged, so with_srgb_chunk adds the only colour chunk.
    let png = encode(img, AlphaType::Premul, |pixels, out| {
        png_encoder::encode(pixels, out, &png_encoder::Options::default())
    })?;
    with_srgb_chunk(&png)
}

/// `quality` goes from 0 to 100. What can be seen through is black.
pub fn encode_jpeg(img: &RgbaImage, quality: u32) -> Result<Vec<u8>> {
    let options = jpeg_encoder::Options {
        quality: quality.min(100),
        ..Default::default()
    };
    encode(img, AlphaType::Opaque, |pixels, out| {
        jpeg_encoder::encode(pixels, out, &options)
    })
}

fn encode(
    img: &RgbaImage,
    alpha: AlphaType,
    with: impl FnOnce(&Pixmap, &mut Vec<u8>) -> bool,
) -> Result<Vec<u8>> {
    check_layout(img)?;
    let size = (img.size.w as i32, img.size.h as i32);
    let info = ImageInfo::new(size, ColorType::RGBA8888, alpha, None);
    let mut pixels = img.data.clone();
    let pixmap = Pixmap::new(&info, &mut pixels, img.stride).ok_or_else(|| {
        Error::Invalid(format!("Skia takes no picture of {} x {}", size.0, size.1))
    })?;
    let mut out = Vec::new();
    if !with(&pixmap, &mut out) {
        return Err(Error::Other(format!(
            "Skia could not encode a picture of {} x {}",
            size.0, size.1
        )));
    }
    Ok(out)
}

/// PNG/JPEG through Skia, to premultiplied RGBA8 sRGB.
pub fn decode_image(bytes: &[u8]) -> Result<RgbaImage> {
    let image = Image::from_encoded(Data::new_copy(bytes)).ok_or_else(|| {
        Error::Invalid(format!(
            "decode_image: {} bytes are not an image this Skia build decodes (PNG, JPEG)",
            bytes.len()
        ))
    })?;
    read_rgba(&image)
}

pub(crate) fn with_srgb_chunk(png: &[u8]) -> Result<Vec<u8>> {
    let bad = |why: &str| Error::Other(format!("encode_png: malformed encoder output: {why}"));
    if png.len() < 8 || &png[..8] != PNG_SIG {
        return Err(bad("no PNG signature"));
    }
    let mut out = Vec::with_capacity(png.len() + 13);
    out.extend_from_slice(PNG_SIG);
    let mut pos = 8;
    let mut saw_ihdr = false;
    while pos < png.len() {
        if png.len() - pos < 12 {
            return Err(bad("truncated chunk header"));
        }
        let len = u32::from_be_bytes([png[pos], png[pos + 1], png[pos + 2], png[pos + 3]]) as usize;
        let end = pos
            .checked_add(12)
            .and_then(|p| p.checked_add(len))
            .filter(|&e| e <= png.len())
            .ok_or_else(|| bad("chunk runs past the end"))?;
        let kind = &png[pos + 4..pos + 8];
        match kind {
            b"iCCP" | b"sRGB" | b"gAMA" | b"cHRM" => {}
            _ => out.extend_from_slice(&png[pos..end]),
        }
        if kind == b"IHDR" {
            saw_ihdr = true;
            push_png_chunk(&mut out, b"sRGB", &[0]);
        }
        pos = end;
    }
    if !saw_ihdr {
        return Err(bad("no IHDR chunk"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_png() {
        assert!(with_srgb_chunk(b"not a png").is_err());
    }

    #[test]
    fn a_photo_taken_upright_is_decoded_upright() {
        let size = sc_geometry::SizePx { w: 32, h: 16 };
        let row = |v: u8| [v, v, v, 255].repeat(32);
        let lying = RgbaImage {
            size,
            stride: 32 * 4,
            data: [row(255).repeat(8), row(0).repeat(8)].concat(),
        };
        let mut jpeg = encode_jpeg(&lying, 95).expect("jpeg");
        // An iPhone held upright: the picture lies on its side, with "turn it right" (6) beside it.
        let exif = b"\xff\xe1\0\x22Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";
        jpeg.splice(2..2, exif.iter().copied());
        let up = decode_image(&jpeg).expect("decodes");
        assert_eq!((up.size.w, up.size.h), (16, 32));
        let at = |x: usize| up.data[16 * up.stride + x * 4];
        assert!(at(1) < 40 && at(14) > 215, "{} {}", at(1), at(14));
    }
}
