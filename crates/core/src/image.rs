use sc_geometry::SizePx;

/// Premultiplied RGBA8, sRGB.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RgbaImage {
    pub size: SizePx,
    pub stride: usize,
    pub data: Vec<u8>,
}

pub const PNG_SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

impl RgbaImage {
    /// An uncompressed PNG, for small pictures written where there is no image library. `None`
    /// when the pixels don't fill the size.
    pub fn to_plain_png(&self) -> Option<Vec<u8>> {
        let (w, h) = (self.size.w as usize, self.size.h as usize);
        if w == 0 || h == 0 || self.stride < w * 4 || self.data.len() < self.stride * h {
            return None;
        }
        let mut raw = Vec::with_capacity(h * (1 + w * 4));
        for row in self.data.chunks(self.stride).take(h) {
            raw.push(0);
            for p in row[..w * 4].as_chunks::<4>().0 {
                let a = u32::from(p[3]).max(1);
                let plain = |v: u8| ((u32::from(v) * 255 + a / 2) / a).min(255) as u8;
                raw.extend([plain(p[0]), plain(p[1]), plain(p[2]), p[3]]);
            }
        }
        let mut z = vec![0x78, 0x01];
        let mut blocks = raw.chunks(0xffff).peekable();
        while let Some(b) = blocks.next() {
            let n = b.len() as u16;
            z.push(u8::from(blocks.peek().is_none()));
            z.extend(n.to_le_bytes());
            z.extend((!n).to_le_bytes());
            z.extend(b);
        }
        let (mut a, mut b) = (1u32, 0u32);
        for v in &raw {
            a = (a + u32::from(*v)) % 65_521;
            b = (b + a) % 65_521;
        }
        z.extend((b << 16 | a).to_be_bytes());
        let mut out = PNG_SIG.to_vec();
        let size = [self.size.w.to_be_bytes(), self.size.h.to_be_bytes()].concat();
        push_png_chunk(&mut out, b"IHDR", &[&size[..], &[8, 6, 0, 0, 0]].concat());
        push_png_chunk(&mut out, b"sRGB", &[0]);
        push_png_chunk(&mut out, b"IDAT", &z);
        push_png_chunk(&mut out, b"IEND", &[]);
        Some(out)
    }
}

pub fn push_png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc32_matches_png_iend() {
        assert_eq!(crc32(b"IEND"), 0xAE42_6082);
    }
}
