//! A Windows pointer as an image with alpha. Old pointers have no alpha, only a mask that can also
//! invert what is under them, so each is drawn on black and on white and compared.

use sc_platform::RgbaImage;

/// `black` and `white` are the pointer drawn on those colours, BGRX rows without padding. Where it
/// inverts the screen it becomes black.
pub fn from_black_and_white(size: sc_geometry::SizePx, black: &[u8], white: &[u8]) -> RgbaImage {
    let data = black
        .as_chunks::<4>()
        .0
        .iter()
        .zip(white.as_chunks::<4>().0)
        .flat_map(|(b, w)| {
            let through = (0..3).map(|c| i32::from(w[c]) - i32::from(b[c])).min();
            let through = through.unwrap_or(0);
            if through < 0 {
                return [0, 0, 0, 255];
            }
            let alpha = 255 - through as u8;
            [b[2].min(alpha), b[1].min(alpha), b[0].min(alpha), alpha]
        })
        .collect();
    RgbaImage {
        size,
        stride: size.w as usize * 4,
        data,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solid_soft_empty_and_inverting_pixels() {
        let black = [
            [10, 20, 30, 0],
            [0, 0, 128, 0],
            [0, 0, 0, 0],
            [255, 255, 255, 0],
        ];
        let white = [
            [10, 20, 30, 0],
            [127, 127, 255, 0],
            [255, 255, 255, 0],
            [0, 0, 0, 0],
        ];
        let size = sc_geometry::SizePx { w: 4, h: 1 };
        let i = from_black_and_white(size, black.as_flattened(), white.as_flattened());
        assert_eq!(
            i.data.as_chunks::<4>().0,
            [
                [30, 20, 10, 255],
                [128, 0, 0, 128],
                [0, 0, 0, 0],
                [0, 0, 0, 255]
            ]
        );
    }
}
