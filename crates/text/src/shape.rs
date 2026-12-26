//! Arrows, boxes and highlights drawn over the screen picture (ADR-100).

use sc_core::image::RgbaImage;
use sc_core::project::{AnnotationKind, Rgba};
use sc_core::{Error, Result};
use sc_geometry::{PointF, RectPx};
use skia_safe::{
    BlurStyle, Canvas, Color4f, MaskFilter, Paint, PaintJoin, PaintStyle, Path, PathBuilder, Point,
    RRect, Rect,
};

use crate::raster::{blank, rgba_info};

/// A shape in canvas pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    pub kind: AnnotationKind,
    pub from: PointF,
    pub to: PointF,
    pub width: f64,
    pub color: Rgba,
}

const SHADOW: f64 = 0.35;
const HIGHLIGHT: f32 = 0.4;

impl Shape {
    /// The canvas pixels it can touch inside `within`; `None` when it is outside.
    pub fn area(&self, within: RectPx) -> Option<RectPx> {
        let room = match self.kind {
            AnnotationKind::Arrow => self.width * 5.0,
            AnnotationKind::Box => self.width * 2.5,
            _ => 1.0,
        };
        let span = |a: f64, b: f64, lo: i32, len: u32| {
            let hi = f64::from(lo) + f64::from(len);
            let from = (a.min(b) - room).floor().clamp(f64::from(lo), hi);
            let to = (a.max(b) + room).ceil().clamp(f64::from(lo), hi);
            (from as i32, (to - from) as u32)
        };
        let (x, w) = span(self.from.x, self.to.x, within.x, within.w);
        let (y, h) = span(self.from.y, self.to.y, within.y, within.h);
        (w > 0 && h > 0).then_some(RectPx { x, y, w, h })
    }
}

/// `shape` as a premultiplied image of `area` of the canvas.
pub fn rasterize_shape(shape: &Shape, area: RectPx) -> Result<RgbaImage> {
    let size = sc_geometry::SizePx {
        w: area.w,
        h: area.h,
    };
    let mut out = blank(size)?;
    let info = rgba_info(size)?;
    let stride = out.stride;
    let canvas = Canvas::from_raster_direct(&info, &mut out.data, Some(stride), None)
        .ok_or_else(|| Error::Other(format!("Skia rejected a {}x{} raster", size.w, size.h)))?;
    canvas.translate((-area.x as f32, -area.y as f32));
    let [r, g, b, a] = shape.color.0;
    let color = Color4f::new(r as f32, g as f32, b as f32, a as f32);
    let width = shape.width as f32;
    let rect = Rect::new(
        shape.from.x.min(shape.to.x) as f32,
        shape.from.y.min(shape.to.y) as f32,
        shape.from.x.max(shape.to.x) as f32,
        shape.from.y.max(shape.to.y) as f32,
    );
    let mut paint = Paint::new(color, None);
    paint.set_anti_alias(true);
    match shape.kind {
        AnnotationKind::Highlight => {
            paint.set_alpha_f(color.a * HIGHLIGHT);
            canvas.draw_rrect(RRect::new_rect_xy(rect, width, width), &paint);
        }
        AnnotationKind::Box => {
            paint.set_style(PaintStyle::Stroke);
            paint.set_stroke_width(width);
            let r = RRect::new_rect_xy(rect, width * 1.5, width * 1.5);
            canvas.draw_rrect(r, &shadow(&paint, width));
            canvas.draw_rrect(r, &paint);
        }
        AnnotationKind::Arrow => {
            paint.set_style(PaintStyle::StrokeAndFill);
            paint.set_stroke_width(width * 0.4);
            paint.set_stroke_join(PaintJoin::Round);
            if let Some(path) = arrow(shape) {
                canvas.draw_path(&path, &shadow(&paint, width));
                canvas.draw_path(&path, &paint);
            }
        }
        AnnotationKind::Other(_) => {}
    }
    drop(canvas);
    Ok(out)
}

/// Keeps a mark readable over a background of its own colour.
fn shadow(paint: &Paint, width: f32) -> Paint {
    let mut p = paint.clone();
    let a = paint.alpha_f();
    p.set_color4f(Color4f::new(0.0, 0.0, 0.0, a * SHADOW as f32), None);
    p.set_mask_filter(MaskFilter::blur(
        BlurStyle::Normal,
        (width * 0.4).max(0.5),
        true,
    ));
    p
}

fn arrow(s: &Shape) -> Option<Path> {
    let (dx, dy) = (s.to.x - s.from.x, s.to.y - s.from.y);
    let len = dx.hypot(dy);
    if len < 1e-6 {
        return None;
    }
    let (ux, uy) = (dx / len, dy / len);
    let head = (s.width * 4.0).min(len * 0.6);
    let half = head * 0.6;
    let shaft = (s.width * 0.3).min(half);
    let at = |along: f64, side: f64| {
        Point::new(
            (s.from.x + ux * along - uy * side) as f32,
            (s.from.y + uy * along + ux * side) as f32,
        )
    };
    let neck = len - head;
    let mut b = PathBuilder::new();
    b.move_to(at(0.0, shaft));
    for p in [
        at(neck, shaft),
        at(neck, half),
        at(len, 0.0),
        at(neck, -half),
        at(neck, -shaft),
        at(0.0, -shaft),
    ] {
        b.line_to(p);
    }
    b.close();
    Some(b.detach())
}

#[cfg(test)]
mod tests {
    use super::*;

    const CANVAS: RectPx = RectPx {
        x: 0,
        y: 0,
        w: 400,
        h: 200,
    };

    fn shape(kind: AnnotationKind, from: (f64, f64), to: (f64, f64)) -> Shape {
        Shape {
            kind,
            from: PointF {
                x: from.0,
                y: from.1,
            },
            to: PointF { x: to.0, y: to.1 },
            width: 10.0,
            color: Rgba([1.0, 0.0, 0.0, 1.0]),
        }
    }

    fn px(img: &RgbaImage, area: RectPx, x: i32, y: i32) -> [u8; 4] {
        let o = (y - area.y) as usize * img.stride + (x - area.x) as usize * 4;
        img.data[o..o + 4].try_into().expect("a pixel")
    }

    fn draw(s: &Shape) -> (RgbaImage, RectPx) {
        let area = s.area(CANVAS).expect("on the canvas");
        (rasterize_shape(s, area).expect("raster"), area)
    }

    #[test]
    fn each_kind_draws_where_it_is() {
        let red = [255, 0, 0, 255];
        let (img, a) = draw(&shape(AnnotationKind::Arrow, (50.0, 100.0), (350.0, 100.0)));
        assert_eq!(px(&img, a, 100, 100), red, "the shaft");
        assert_eq!(
            px(&img, a, 320, 112),
            red,
            "the head is wider than the shaft"
        );
        assert_ne!(px(&img, a, 100, 112), red);

        let (img, a) = draw(&shape(AnnotationKind::Box, (300.0, 150.0), (100.0, 50.0)));
        assert_eq!(
            px(&img, a, 200, 50),
            red,
            "an edge, whichever corner came first"
        );
        assert_eq!(px(&img, a, 200, 100)[3], 0, "empty inside");

        let (img, a) = draw(&shape(
            AnnotationKind::Highlight,
            (100.0, 50.0),
            (300.0, 150.0),
        ));
        let p = px(&img, a, 200, 100);
        assert!((100..=104).contains(&p[3]), "see-through: {p:?}");
        assert_eq!((p[1], p[2]), (0, 0));
    }

    #[test]
    fn a_shape_off_the_canvas_takes_no_pixels() {
        let far = shape(AnnotationKind::Box, (900.0, 900.0), (950.0, 950.0));
        assert_eq!(far.area(CANVAS), None);
        let wide = shape(AnnotationKind::Box, (-1e7, -1e7), (1e7, 1e7));
        assert_eq!(
            wide.area(CANVAS),
            Some(CANVAS),
            "never larger than the canvas"
        );
        rasterize_shape(&wide, CANVAS).expect("raster");
        let dot = shape(AnnotationKind::Arrow, (50.0, 50.0), (50.0, 50.0));
        rasterize_shape(&dot, dot.area(CANVAS).expect("area")).expect("raster");
    }
}
