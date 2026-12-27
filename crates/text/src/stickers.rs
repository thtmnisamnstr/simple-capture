//! Stickers and emoji as pictures to lay over the video (ADR-134). A sticker is drawn here, so it
//! is sharp at any size and the same on every device; an emoji comes from the bundled font.

use std::cell::RefCell;

use sc_core::image::RgbaImage;
use sc_core::{Error, Result};
use sc_geometry::SizePx;
use serde_json::{Value, json};
use skia_safe::paint::{Cap, Join};
use skia_safe::textlayout::{ParagraphBuilder, ParagraphStyle, TextStyle};
use skia_safe::utils::parse_path;
use skia_safe::utils::text_utils;
use skia_safe::{
    BlurStyle, Canvas, Color, Font, FontHinting, MaskFilter, Matrix, Paint, PaintStyle, Path,
    PathBuilder, PathOp, Point, RRect, Rect,
};

use crate::fonts::{EMOJI_FAMILY, FontLibrary};
use crate::raster::{blank, rgba_info};

/// The longer side of a sticker in a project: sharp when it fills a 1080 px frame.
pub const SIDE: u32 = 1024;

pub struct Sticker {
    pub id: &'static str,
    pub name: &'static str,
    /// More to find it by.
    pub words: &'static str,
    art: Art,
}

enum Art {
    /// On a square 100 wide.
    Drawn(&'static [Layer]),
    Word {
        text: &'static str,
        font: (&'static str, u32),
        ink: u32,
        back: Back,
        tilt: f32,
    },
}

struct Layer {
    path: &'static str,
    /// Of the line, or 0 to fill it.
    line: f32,
    color: u32,
}

enum Back {
    /// Dark around the letters.
    Edge(u32),
    Pill(u32),
    Card(u32),
    Burst(u32),
    Disc(u32),
    Bubble(u32),
}

const fn fill(path: &'static str, color: u32) -> Layer {
    line(path, 0.0, color)
}

const fn line(path: &'static str, line: f32, color: u32) -> Layer {
    Layer { path, line, color }
}

const fn drawn(
    id: &'static str,
    name: &'static str,
    words: &'static str,
    layers: &'static [Layer],
) -> Sticker {
    Sticker {
        id,
        name,
        words,
        art: Art::Drawn(layers),
    }
}

const fn word(
    id: &'static str,
    text: &'static str,
    words: &'static str,
    font: (&'static str, u32),
    ink: u32,
    back: Back,
    tilt: f32,
) -> Sticker {
    Sticker {
        id,
        name: text,
        words,
        art: Art::Word {
            text,
            font,
            ink,
            back,
            tilt,
        },
    }
}

const RED: u32 = 0xFF_E5_2B_50;
const YELLOW: u32 = 0xFF_FF_CF_24;
const BLUE: u32 = 0xFF_2E_7C_F6;
const GREEN: u32 = 0xFF_22_B4_5E;
const PURPLE: u32 = 0xFF_8B_4D_F0;
const ORANGE: u32 = 0xFF_FF_85_1B;
const PINK: u32 = 0xFF_FF_5F_A8;
const INK: u32 = 0xFF_17_17_1C;
const WHITE: u32 = 0xFF_FF_FF_FF;
const PAPER: u32 = 0xFF_E9_EE_F6;

const HEART: &str = "M50 88C20 66 8 50 8 33C8 19 19 9 31 9C40 9 46 14 50 21C54 14 60 9 69 9C81 9 92 19 92 33C92 50 80 66 50 88Z";
const STAR: &str =
    "M50 6L62.9 35.2L94.7 38.5L70.9 59.8L77.6 91L50 75L22.4 91L29.1 59.8L5.3 38.5L37.1 35.2Z";
const SPARK: &str = "M50 4C53 34 66 47 96 50C66 53 53 66 50 96C47 66 34 53 4 50C34 47 47 34 50 4Z";
const BOLT: &str = "M58 4L18 56L45 56L38 96L82 40L54 40Z";
const DISC: &str = "M50 6A44 44 0 1 1 49.9 6Z";

#[rustfmt::skip]
pub const ALL: &[Sticker] = &[
    drawn("heart", "Heart", "love like red", &[
        fill(HEART, RED),
        line("M22 32C23 26 27 22 32 21", 6.0, 0xB3_FF_FF_FF),
    ]),
    drawn("star", "Star", "favourite yellow", &[fill(STAR, YELLOW)]),
    drawn("sparkles", "Sparkles", "shine new clean magic", &[
        fill("M40 14C43 40 54 51 80 54C54 57 43 68 40 94C37 68 26 57 0 54C26 51 37 40 40 14Z", YELLOW),
        fill("M80 2C81.5 14 86 18.5 98 20C86 21.5 81.5 26 80 38C78.5 26 74 21.5 62 20C74 18.5 78.5 14 80 2Z", YELLOW),
    ]),
    drawn("bolt", "Lightning", "fast power energy", &[fill(BOLT, YELLOW)]),
    drawn("twinkle", "Twinkle", "shine star", &[fill(SPARK, PINK)]),
    drawn("crown", "Crown", "king queen best winner", &[
        fill("M10 80L4 26L30 48L50 14L70 48L96 26L90 80Z", YELLOW),
        line("M18 68L82 68", 5.0, 0xFF_E0_9A_00),
    ]),
    drawn("check", "Check Mark", "yes done right correct tick", &[fill(DISC, GREEN), line("M29 52L44 67L72 36", 11.0, WHITE)]),
    drawn("cross", "Cross", "no wrong delete", &[
        fill(DISC, RED),
        line("M34 34L66 66M66 34L34 66", 11.0, WHITE),
    ]),
    drawn("question", "Question Mark", "what why ask", &[
        fill(DISC, PURPLE),
        line("M37 40C37 31 43 27 50 27C58 27 64 32 64 39C64 49 50 49 50 60", 9.5, WHITE),
        line("M50 74.500L50 74.6", 11.5, WHITE),
    ]),
    drawn("attention", "Attention", "warning careful important exclamation", &[
        fill("M43.5 12C46.5 7 53.5 7 56.5 12L95 80C98 85.5 94.5 92 88 92L12 92C5.5 92 2 85.5 5 80Z", YELLOW),
        line("M50 36L50 60", 9.5, INK),
        line("M50 75.500L50 75.6", 11.0, INK),
    ]),
    drawn("play", "Play", "video watch", &[
        fill("M14 20L86 20A12 12 0 0 1 98 32L98 68A12 12 0 0 1 86 80L14 80A12 12 0 0 1 2 68L2 32A12 12 0 0 1 14 20Z", RED),
        fill("M41 35L67 50L41 65Z", WHITE),
    ]),
    drawn("bell", "Bell", "notify subscribe remind", &[
        fill("M50 8C31 8 23 23 23 41C23 60 17 65 11 74L89 74C83 65 77 60 77 41C77 23 69 8 50 8Z", YELLOW),
        fill("M37 80A13 13 0 0 0 63 80Z", ORANGE),
    ]),
    drawn("pin", "Place", "location map where here", &[
        fill("M50 96C30 68 18 54 18 37A32 32 0 0 1 82 37C82 54 70 68 50 96Z", RED),
        fill("M50 24A13 13 0 1 1 49.9 24Z", WHITE),
    ]),
    drawn("bubble", "Speech Bubble", "talk say comment chat", &[
        fill("M22 12L78 12A18 18 0 0 1 96 30L96 54A18 18 0 0 1 78 72L46 72L24 92L26 72L22 72A18 18 0 0 1 4 54L4 30A18 18 0 0 1 22 12Z", BLUE),
        line("M30 42L30 42.100M50 42L50 42.100M70 42L70 42.1", 10.0, WHITE),
    ]),
    drawn("arrow", "Arrow", "right point look next", &[fill("M6 37L52 37L52 17L95 50L52 83L52 63L6 63Z", RED)]),
    drawn("curved-arrow", "Curved Arrow", "point look here hand drawn", &[line("M8 24C36 8 78 18 80 78M58 60L81 84L95 53", 10.0, RED)]),
    drawn("ring", "Circle", "around here look hand drawn", &[line("M68 13C40 4 8 18 6 48C4 78 32 92 58 88C84 84 98 62 92 42C86 22 62 12 34 20", 6.5, RED)]),
    drawn("underline", "Underline", "stroke hand drawn", &[line("M5 48C34 37 66 36 95 41C70 45 44 51 24 61C44 57 60 56 76 58", 7.0, RED)]),
    drawn("scribble", "Zigzag", "wave hand drawn", &[line("M5 58L18 40L31 58L44 40L57 58L70 40L83 58L95 41", 8.0, ORANGE)]),
    word("new", "NEW", "fresh", MONTSERRAT, WHITE, Back::Burst(RED), -10.0),
    word("wow", "WOW", "amazing", BALOO, YELLOW, Back::Edge(INK), -8.0),
    word("lol", "LOL", "funny laugh", BALOO, PINK, Back::Edge(INK), 7.0),
    word("omg", "OMG!", "shock surprise", BALOO, WHITE, Back::Edge(PURPLE), -6.0),
    word("boom", "BOOM!", "explosion bang", BEBAS, YELLOW, Back::Burst(RED), -8.0),
    word("live", "LIVE", "on air", INTER, WHITE, Back::Card(RED), 0.0),
    word("sale", "SALE", "price offer discount", MONTSERRAT, WHITE, Back::Burst(ORANGE), -10.0),
    word("free", "FREE", "price offer", MONTSERRAT, WHITE, Back::Burst(GREEN), -10.0),
    word("subscribe", "SUBSCRIBE", "youtube channel button", INTER, WHITE, Back::Pill(RED), 0.0),
    word("follow", "FOLLOW", "button", INTER, WHITE, Back::Pill(BLUE), 0.0),
    word("like", "LIKE", "button thumbs up", INTER, WHITE, Back::Pill(PINK), 0.0),
    word("link-below", "LINK BELOW", "description comments", INTER, INK, Back::Pill(YELLOW), 0.0),
    word("wait-for-it", "wait for it\u{2026}", "watch end", CAVEAT, INK, Back::Bubble(PAPER), -4.0),
    word("hello", "Hello!", "hi welcome", CAVEAT, WHITE, Back::Bubble(BLUE), -4.0),
    word("thanks", "Thank you!", "thanks bye", PACIFICO, PINK, Back::Edge(WHITE), -5.0),
    word("the-end", "The End", "finish bye", PACIFICO, WHITE, Back::Edge(INK), -5.0),
    word("tip", "TIP", "hint advice", MONTSERRAT, INK, Back::Card(YELLOW), -4.0),
    word("before", "BEFORE", "compare", MONTSERRAT, WHITE, Back::Card(INK), 0.0),
    word("after", "AFTER", "compare", MONTSERRAT, WHITE, Back::Card(GREEN), 0.0),
    word("part-1", "PART 1", "series episode one", MONTSERRAT, WHITE, Back::Card(PURPLE), 0.0),
    word("part-2", "PART 2", "series episode two", MONTSERRAT, WHITE, Back::Card(PURPLE), 0.0),
    word("part-3", "PART 3", "series episode three", MONTSERRAT, WHITE, Back::Card(PURPLE), 0.0),
    word("step-1", "1", "number one step first", MONTSERRAT, WHITE, Back::Disc(BLUE), 0.0),
    word("step-2", "2", "number two step second", MONTSERRAT, WHITE, Back::Disc(BLUE), 0.0),
    word("step-3", "3", "number three step third", MONTSERRAT, WHITE, Back::Disc(BLUE), 0.0),
    word("step-4", "4", "number four step", MONTSERRAT, WHITE, Back::Disc(BLUE), 0.0),
    word("step-5", "5", "number five step", MONTSERRAT, WHITE, Back::Disc(BLUE), 0.0),
];

const INTER: (&str, u32) = ("Inter", 800);
const MONTSERRAT: (&str, u32) = ("Montserrat", 900);
const BALOO: (&str, u32) = ("Baloo 2", 800);
const BEBAS: (&str, u32) = ("Bebas Neue", 400);
const CAVEAT: (&str, u32) = ("Caveat", 700);
const PACIFICO: (&str, u32) = ("Pacifico", 400);

/// Groups of `{id, name, words}`: the drawn ones, then the emoji, whose id is the emoji itself.
pub fn list() -> Value {
    let mut groups = vec![json!({
        "group": "Stickers",
        "items": ALL
            .iter()
            .map(|s| json!({ "id": s.id, "name": s.name, "words": s.words }))
            .collect::<Vec<_>>(),
    })];
    let emoji: Vec<Value> = serde_json::from_str(include_str!("emoji.json")).unwrap_or_default();
    for g in emoji {
        let items = g["items"].as_array().into_iter().flatten();
        let named =
            |i: &Value| json!({ "id": i[0], "name": i[1], "words": i[2].as_str().unwrap_or("") });
        groups.push(json!({ "group": g["group"], "items": items.map(named).collect::<Vec<_>>() }));
    }
    Value::Array(groups)
}

/// The sticker or emoji `id`, `side` pixels on its longer side with nothing around it.
pub fn picture(id: &str, side: u32) -> Result<RgbaImage> {
    let side = side.clamp(16, 4096);
    match ALL.iter().find(|s| s.id == id) {
        Some(s) => draw(s, side as f32),
        None => emoji(id, side as f32),
    }
}

thread_local! {
    static FONTS: RefCell<Option<FontLibrary>> = const { RefCell::new(None) };
}

fn with_fonts<T>(f: impl FnOnce(&mut FontLibrary) -> Result<T>) -> Result<T> {
    FONTS.with_borrow_mut(|lib| match lib {
        Some(l) => f(l),
        None => f(lib.insert(FontLibrary::new()?)),
    })
}

fn draw_on(size: SizePx, draw: impl FnOnce(&Canvas)) -> Result<RgbaImage> {
    let mut out = blank(size)?;
    let info = rgba_info(size)?;
    let stride = out.stride;
    let canvas = Canvas::from_raster_direct(&info, &mut out.data, Some(stride), None)
        .ok_or_else(|| Error::Other(format!("Skia rejected a {}x{} raster", size.w, size.h)))?;
    draw(&canvas);
    drop(canvas);
    Ok(out)
}

fn emoji(text: &str, side: f32) -> Result<RgbaImage> {
    let no = || Error::Invalid(format!("{text:?} is not an emoji"));
    if text.chars().count() > 12 || !text.chars().any(|c| c as u32 > 0xFF || "©®".contains(c)) {
        return Err(no());
    }
    let one = |font: f32| -> Result<(RgbaImage, Rect)> {
        let img = with_fonts(|lib| glyph(lib, text, font))?.ok_or_else(no)?;
        let ink = ink(&img).ok_or_else(no)?;
        Ok((img, ink))
    };
    let (_, rough) = one(100.0)?;
    let (img, ink) = one(100.0 * side / rough.width().max(rough.height()))?;
    let size = SizePx {
        w: ink.width() as u32,
        h: ink.height() as u32,
    };
    let mut out = blank(size)?;
    let row = size.w as usize * 4;
    for (y, to) in out.data.chunks_exact_mut(row).enumerate() {
        let at = (ink.top as usize + y) * img.stride + ink.left as usize * 4;
        to.copy_from_slice(&img.data[at..at + row]);
    }
    Ok(out)
}

/// `text` on a picture with room around it; `None` unless it is one emoji.
fn glyph(lib: &mut FontLibrary, text: &str, size: f32) -> Result<Option<RgbaImage>> {
    let mut ts = TextStyle::new();
    ts.set_font_families(&[EMOJI_FAMILY]);
    ts.set_font_size(size);
    ts.set_font_hinting(FontHinting::None);
    let mut b = ParagraphBuilder::new(&ParagraphStyle::new(), lib.collection());
    b.push_style(&ts);
    b.add_text(text);
    let mut para = b.build();
    para.layout(size * 40.0);
    let mut glyphs = 0;
    para.extended_visit(|_, info| glyphs += info.map_or(0, |i| i.glyphs().len()));
    if glyphs != 1 || para.unresolved_glyphs().unwrap_or(0) > 0 {
        return Ok(None);
    }
    let room = |v: f32| (v + size / 2.0).ceil() as u32;
    let on = SizePx {
        w: room(para.max_intrinsic_width()),
        h: room(para.height()),
    };
    draw_on(on, |c| para.paint(c, (size / 4.0, size / 4.0))).map(Some)
}

/// The part of `img` that isn't clear.
fn ink(img: &RgbaImage) -> Option<Rect> {
    let (mut l, mut t, mut r, mut b) = (u32::MAX, u32::MAX, 0, 0);
    for y in 0..img.size.h {
        let at = y as usize * img.stride;
        let row = &img.data[at..at + img.size.w as usize * 4];
        for (x, px) in (0u32..).zip(row.as_chunks::<4>().0) {
            if px[3] > 8 {
                (l, t, r, b) = (l.min(x), t.min(y), r.max(x + 1), b.max(y + 1));
            }
        }
    }
    (r > l).then(|| Rect::new(l as f32, t as f32, r as f32, b as f32))
}

fn paint(color: u32, line: f32) -> Paint {
    let mut p = Paint::default();
    p.set_anti_alias(true);
    p.set_color(Color::new(color));
    p.set_style(PaintStyle::Fill);
    if line > 0.0 {
        p.set_style(PaintStyle::Stroke);
        p.set_stroke_width(line);
        p.set_stroke_cap(Cap::Round);
        p.set_stroke_join(Join::Round);
    }
    p
}

/// How wide the white around a sticker is, for one 100 wide.
const RIM: f32 = 5.0;

fn draw(s: &Sticker, side: f32) -> Result<RgbaImage> {
    let layers = match &s.art {
        Art::Drawn(l) => {
            let parsed = |l: &Layer| Some((parse_path::from_svg(l.path)?, l.line, l.color));
            let all: Option<Vec<_>> = l.iter().map(parsed).collect();
            all.ok_or_else(|| Error::Other(format!("sticker {} can't be drawn", s.id)))?
        }
        Art::Word {
            text,
            font,
            ink,
            back,
            tilt,
        } => word_art(text, *font, *ink, back, *tilt)?,
    };
    let mut all = Rect::new_empty();
    for (path, line, _) in &layers {
        let half = line / 2.0 + RIM + 3.0;
        all.join(path.compute_tight_bounds().with_outset((half, half)));
    }
    let k = side / all.width().max(all.height());
    let size = SizePx {
        w: (all.width() * k).round().max(1.0) as u32,
        h: (all.height() * k).round().max(1.0) as u32,
    };
    draw_on(size, |c| {
        c.scale((k, k));
        c.translate((-all.left, -all.top));
        let rim = |c: &Canvas, shadow: bool| {
            for (path, line, _) in &layers {
                let mut p = paint(if shadow { 0x59_00_00_00 } else { WHITE }, line + 2.0 * RIM);
                p.set_style(PaintStyle::StrokeAndFill);
                if *line > 0.0 {
                    p.set_style(PaintStyle::Stroke);
                }
                if shadow {
                    p.set_mask_filter(MaskFilter::blur(BlurStyle::Normal, 1.2, true));
                }
                c.draw_path(path, &p);
            }
        };
        let below = c.save();
        c.translate((0.0, 0.8));
        rim(c, true);
        c.restore_to_count(below);
        rim(c, false);
        for (path, line, color) in &layers {
            c.draw_path(path, &paint(*color, *line));
        }
    })
}

type Drawn = Vec<(Path, f32, u32)>;

fn word_art(
    text: &str,
    (family, weight): (&str, u32),
    ink: u32,
    back: &Back,
    tilt: f32,
) -> Result<Drawn> {
    let typeface = with_fonts(|lib| lib.face(family, weight))?;
    let mut font = Font::from_typeface(typeface, 100.0);
    font.set_hinting(FontHinting::None);
    font.set_subpixel(true);
    font.set_linear_metrics(true);
    let raw = text_utils::get_path(text, Point::default(), &font);
    let at = raw.compute_tight_bounds();
    let k = match back {
        Back::Edge(_) => 100.0 / at.width(),
        _ => (72.0 / at.width()).min(34.0 / at.height()),
    };
    let mut place = Matrix::translate((-at.center_x(), -at.center_y()));
    place.post_scale((k, k), None);
    let letters = raw.with_transform(&place);
    let (w, h) = (at.width() * k, at.height() * k);
    let round = |pad: (f32, f32), r: f32| {
        let least = h + 2.0 * pad.1;
        let rect = Rect::from_size(((w + 2.0 * pad.0).max(least), least));
        let rect = rect.with_offset((-rect.width() / 2.0, -rect.height() / 2.0));
        let r = r.min(rect.height() / 2.0);
        let mut b = PathBuilder::new();
        b.add_rrect(RRect::new_rect_xy(rect, r, r), None, None);
        b
    };
    let mut layers = match back {
        Back::Edge(c) => vec![(letters.clone(), h * 0.16, *c)],
        Back::Pill(c) => vec![(round((h * 0.9, h * 0.6), 1e3).detach(), 0.0, *c)],
        Back::Card(c) => vec![(round((h * 0.45, h * 0.38), h * 0.28).detach(), 0.0, *c)],
        Back::Bubble(c) => {
            let body = round((h * 0.45, h * 0.4), h * 0.5).detach();
            let bottom = h * 0.9;
            let mut tail = PathBuilder::new();
            tail.add_polygon(
                &[
                    Point::new(-w * 0.32, bottom - 1.0),
                    Point::new(-w * 0.36, bottom + h * 0.38),
                    Point::new(-w * 0.12, bottom - 1.0),
                ],
                true,
            );
            let whole = body.op(&tail.detach(), PathOp::Union).unwrap_or(body);
            vec![(whole, 0.0, *c)]
        }
        Back::Disc(c) => {
            let mut b = PathBuilder::new();
            b.add_circle(Point::default(), 38.0, None);
            vec![(b.detach(), 0.0, *c)]
        }
        Back::Burst(c) => {
            let (rx, ry) = (w * 0.5 + 19.0, (h * 0.5 + 19.0).max(w * 0.36 + 14.0));
            let point = |i: u32| {
                let a = f32::to_radians(i as f32 * 360.0 / 32.0);
                let far = if i.is_multiple_of(2) { 1.0 } else { 0.84 };
                Point::new(a.cos() * rx * far, a.sin() * ry * far)
            };
            let points: Vec<Point> = (0..32).map(point).collect();
            let mut b = PathBuilder::new();
            b.add_polygon(&points, true);
            vec![(b.detach(), 0.0, *c)]
        }
    };
    layers.push((letters, 0.0, ink));
    let tilted = Matrix::rotate_deg(tilt);
    for (path, ..) in &mut layers {
        *path = path.with_transform(&tilted);
    }
    Ok(layers)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_sticker_and_emoji_can_be_drawn() {
        let list = list();
        let mut ids = HashSet::new();
        let mut n = 0;
        for group in list.as_array().expect("groups") {
            for i in group["items"].as_array().expect("items") {
                let id = i["id"].as_str().expect("id");
                assert!(ids.insert(id.to_owned()), "{id} twice");
                assert!(i["name"].as_str().is_some_and(|n| !n.is_empty()));
                let p = picture(id, 48).unwrap_or_else(|e| panic!("{id}: {e}"));
                let long = p.size.w.max(p.size.h);
                assert!((46..=50).contains(&long), "{id} is {long}");
                assert!(
                    p.data.as_chunks::<4>().0.iter().any(|p| p[3] == 255),
                    "{id}"
                );
                n += 1;
            }
        }
        assert_eq!(n, ALL.len() + 483);
        if let Some(out) = std::env::var_os("SC_STICKERS_OUT") {
            for s in ALL {
                let png = crate::encode_png(&picture(s.id, 240).expect("drawn")).expect("png");
                let file = std::path::Path::new(&out).join(format!("{}.png", s.id));
                std::fs::write(file, png).expect("written");
            }
        }
    }

    #[test]
    fn what_is_typed_can_be_any_emoji_but_nothing_else() {
        for ok in ["👩‍💻", "🇳🇱", "👍🏽", "❤", "❤️", "🫠", "👨‍👩‍👧‍👦"]
        {
            let p = picture(ok, 64).unwrap_or_else(|e| panic!("{ok}: {e}"));
            assert!(p.size.w <= 66 && p.size.h <= 66, "{ok}: {:?}", p.size);
        }
        for bad in ["", "a", "12", "hey", "é", "中", "😀 hello there everyone"] {
            assert!(picture(bad, 64).is_err(), "{bad}");
        }
    }
}
