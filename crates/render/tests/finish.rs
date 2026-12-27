//! Turning, colouring, cutting out and moving pictures (ADR-126, ADR-128): what each does to the
//! picture, and the GPU against the CPU reference.

use std::sync::Arc;

use sc_core::image::RgbaImage;
use sc_core::look::{Adjust, FILTERS, Look};
use sc_geometry::{PointF, RectPx, SizePx};
use sc_platform::{CpuNv12Frame, FrameBuffer};
use sc_render::{
    Backend, Behind, CameraLayer, Compositor, Cut, CutBy, Film, Finish, FrameJob, Grade, Mask,
    OutputFormat, Pixels, ScreenLayer, ScreenStyle, TextLayer, Turn, cpu, diff,
};

const CANVAS: SizePx = SizePx { w: 320, h: 180 };

fn gpu() -> Option<Compositor> {
    let c = Compositor::new(Backend::Auto).expect("compositor");
    let require = std::env::var("SC_REQUIRE_GPU").is_ok_and(|v| v == "1");
    assert!(c.adapter().is_some() || !require, "no wgpu adapter");
    c.adapter().is_some().then_some(c)
}

fn rect(x: i32, y: i32, w: u32, h: u32) -> RectPx {
    RectPx { x, y, w, h }
}

fn image(size: SizePx, px: impl Fn(u32, u32) -> [u8; 4]) -> RgbaImage {
    let mut data = Vec::new();
    for y in 0..size.h {
        for x in 0..size.w {
            data.extend(px(x, y));
        }
    }
    RgbaImage {
        size,
        stride: size.w as usize * 4,
        data,
    }
}

fn to_ycc([r, g, b]: [f64; 3]) -> (u8, u8, u8) {
    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let at = |v: f64| v.round().clamp(0.0, 255.0) as u8;
    (
        at(16.0 + y * 219.0 / 255.0),
        at(128.0 + (b - y) / 1.8556 * 224.0 / 255.0),
        at(128.0 + (r - y) / 1.5748 * 224.0 / 255.0),
    )
}

/// `px` on 2 × 2 blocks, so chroma keeps each colour.
fn frame(size: SizePx, px: impl Fn(u32, u32) -> [u8; 3]) -> FrameBuffer {
    let (w, h) = (size.w as usize, size.h as usize);
    let (mut y, mut uv) = (vec![0u8; w * h], vec![0u8; w * h / 2]);
    for r in 0..h {
        for c in 0..w {
            let v = to_ycc(px(c as u32 & !1, r as u32 & !1).map(f64::from));
            y[r * w + c] = v.0;
            uv[(r / 2) * w + (c & !1)] = v.1;
            uv[(r / 2) * w + (c & !1) + 1] = v.2;
        }
    }
    FrameBuffer(Arc::new(CpuNv12Frame {
        size,
        y,
        uv,
        full_range: false,
    }))
}

const RED: [u8; 3] = [220, 30, 30];
const GREEN: [u8; 3] = [20, 200, 40];
const BLUE: [u8; 3] = [30, 40, 210];
const WHITE: [u8; 3] = [235, 235, 235];

/// Red, green, blue and white quarters, clockwise from the top left.
fn quarters(size: SizePx) -> FrameBuffer {
    frame(size, |x, y| match (x < size.w / 2, y < size.h / 2) {
        (true, true) => RED,
        (false, true) => GREEN,
        (false, false) => BLUE,
        (true, false) => WHITE,
    })
}

fn textured(size: SizePx) -> FrameBuffer {
    frame(size, |x, y| {
        let v = (x * 7 + y * 13) % 256;
        [v as u8, (x * 255 / size.w) as u8, (y * 255 / size.h) as u8]
    })
}

fn black() -> RgbaImage {
    image(CANVAS, |_, _| [0, 0, 0, 255])
}

fn screen<'a>(f: &'a FrameBuffer, src: RectPx, finish: Finish<'a>) -> ScreenLayer<'a> {
    ScreenLayer {
        frame: f,
        src,
        dst: rect(0, 0, CANVAS.w, CANVAS.h),
        redact: &[],
        style: ScreenStyle::default(),
        finish,
    }
}

fn job<'a>(bg: &'a RgbaImage, screen: Option<ScreenLayer<'a>>) -> FrameJob<'a> {
    FrameJob {
        canvas: CANVAS,
        background: bg,
        background_key: None,
        screen,
        pointer: None,
        camera: None,
        text: &[],
        mix: None,
    }
}

/// The CPU's picture, after the GPU's was found to be the same.
fn drawn(name: &str, job: &FrameJob) -> Vec<u8> {
    let one = cpu::render_cpu(job, OutputFormat::Rgba8).expect("cpu");
    if let Some(mut c) = gpu() {
        for round in 0..2 {
            let two = c.render(job, OutputFormat::Rgba8).expect("gpu");
            let d = diff(&one, &two);
            assert!(d.max <= 2 && d.mean < 0.05, "{name}, round {round}: {d:?}");
        }
    }
    one.data
}

fn at(data: &[u8], x: u32, y: u32) -> [u8; 3] {
    let o = ((y * CANVAS.w + x) * 4) as usize;
    [data[o], data[o + 1], data[o + 2]]
}

fn near(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 6)
}

#[test]
fn a_turned_picture_has_its_corners_where_they_belong() {
    let size = SizePx { w: 160, h: 90 };
    let f = quarters(size);
    let bg = black();
    let clockwise = [
        [RED, GREEN, BLUE, WHITE],
        [WHITE, RED, GREEN, BLUE],
        [BLUE, WHITE, RED, GREEN],
        [GREEN, BLUE, WHITE, RED],
    ];
    for (q, corners) in clockwise.into_iter().enumerate() {
        for flip in [false, true] {
            let turn = Turn {
                quarters: q as u8,
                flip,
            };
            let SizePx { w, h } = turn.size(size);
            let finish = Finish {
                turn,
                ..Default::default()
            };
            let d = drawn(
                &format!("{turn:?}"),
                &job(&bg, Some(screen(&f, rect(0, 0, w, h), finish))),
            );
            let [mut tl, mut tr, mut br, mut bl] = corners;
            if flip {
                std::mem::swap(&mut tl, &mut tr);
                std::mem::swap(&mut bl, &mut br);
            }
            for (x, y, want) in [(40, 30, tl), (280, 30, tr), (280, 150, br), (40, 150, bl)] {
                let got = at(&d, x, y);
                assert!(
                    near(got, want),
                    "{turn:?} at {x},{y}: {got:?}, not {want:?}"
                );
            }
            let red = turn.point(PointF { x: 0.25, y: 0.25 });
            let (x, y) = ((red.x * 320.0) as u32, (red.y * 180.0) as u32);
            assert!(
                near(at(&d, x, y), RED),
                "{turn:?}: the red corner at {x},{y}"
            );
        }
    }
}

#[test]
fn a_crop_of_a_turned_picture_is_in_the_turned_picture() {
    let f = quarters(SizePx { w: 160, h: 90 });
    let bg = black();
    let finish = Finish {
        turn: Turn {
            quarters: 1,
            flip: false,
        },
        ..Default::default()
    };
    let d = drawn(
        "crop",
        &job(&bg, Some(screen(&f, rect(46, 2, 42, 70), finish))),
    );
    assert!(near(at(&d, 160, 90), RED), "{:?}", at(&d, 160, 90));
}

#[test]
fn some_degrees_turn_the_picture_clockwise_about_the_middle() {
    let size = SizePx { w: 320, h: 180 };
    let f = frame(size, |x, y| {
        if y.abs_diff(90) < 6 && x > 160 {
            RED
        } else {
            [40, 40, 40]
        }
    });
    let bg = black();
    let finish = Finish {
        angle_deg: 30.0,
        ..Default::default()
    };
    let d = drawn(
        "angle",
        &job(&bg, Some(screen(&f, rect(0, 0, 320, 180), finish))),
    );
    let (x, y) = (160.0 + 80.0 * 30f64.to_radians().cos(), 90.0 + 40.0);
    assert!(near(at(&d, x as u32, y as u32), RED));
    assert!(near(at(&d, 240, 90), [40, 40, 40]));
}

#[test]
fn what_a_crop_leaves_of_a_straightened_picture_has_its_own_vignette_and_background() {
    let f = frame(SizePx { w: 640, h: 360 }, |_, _| [30, 190, 60]);
    let bg = black();
    let photo = image(SizePx { w: 64, h: 36 }, |x, _| [x as u8 * 4, 90, 200, 255]);
    let look = Look {
        adjust: Adjust {
            vignette: 1.0,
            ..Adjust::default()
        },
        ..Look::default()
    };
    let shown = |name: &str, angle_deg: f64, part: Option<[f64; 4]>| {
        let finish = Finish {
            angle_deg,
            part,
            grade: Grade::of(&look),
            cut: Some(Cut {
                by: CutBy::Color {
                    rgb: [30, 190, 60],
                    near: 0.15,
                    soft: 0.1,
                    spill: 0.0,
                },
                behind: Behind::Picture {
                    image: &photo,
                    key: 9,
                },
            }),
            ..Default::default()
        };
        let src = if part.is_some() {
            rect(0, 0, 640, 360)
        } else {
            rect(400, 45, 160, 90)
        };
        let mut layer = screen(&f, src, finish);
        layer.style.view = part;
        drawn(name, &job(&bg, Some(layer)))
    };
    let level = shown("level", 0.0, None);
    let tilted = shown("tilted", 3.0, Some([0.625, 0.125, 0.25, 0.25]));
    assert!(at(&level, 160, 90)[2] > at(&level, 4, 4)[2] + 40);
    for (x, y) in [(4, 4), (160, 90), (315, 90), (4, 175), (240, 40)] {
        let (a, b) = (at(&level, x, y), at(&tilted, x, y));
        let off = (0..3).map(|i| a[i].abs_diff(b[i])).max();
        assert!(off <= Some(6), "at {x},{y}: {a:?} and {b:?}");
    }
}

#[test]
fn every_filter_and_adjustment_draws_the_same_on_both() {
    let f = textured(SizePx { w: 640, h: 360 });
    let bg = black();
    let plain = drawn(
        "plain",
        &job(
            &bg,
            Some(screen(&f, rect(0, 0, 640, 360), Finish::default())),
        ),
    );
    let mut looks: Vec<(String, Look)> = FILTERS
        .iter()
        .map(|f| {
            let look = Look {
                filter: Some(f.id.into()),
                ..Look::default()
            };
            (f.id.into(), look)
        })
        .collect();
    for by in [-1.0, 1.0] {
        for i in 0..9 {
            let mut n = -1;
            let v: Vec<f64> = (0..9)
                .map(|_| {
                    n += 1;
                    if n == i { by } else { 0.0 }
                })
                .collect();
            let adjust = Adjust {
                brightness: v[0],
                contrast: v[1],
                saturation: v[2],
                warmth: v[3],
                tint: v[4],
                highlights: v[5],
                shadows: v[6],
                fade: v[7].abs(),
                vignette: v[8].abs(),
            };
            looks.push((
                format!("{i} by {by}"),
                Look {
                    adjust,
                    ..Look::default()
                },
            ));
        }
    }
    for (name, look) in looks {
        let grade = Grade::of(&look);
        assert!(grade.is_some(), "{name}");
        let finish = Finish {
            grade,
            ..Default::default()
        };
        let d = drawn(
            &name,
            &job(&bg, Some(screen(&f, rect(0, 0, 640, 360), finish))),
        );
        assert!(d != plain, "{name} changes nothing");
    }
}

fn one_colour(look: &Look, rgb: [i32; 3]) -> [i32; 3] {
    Grade::of(look).expect("a grade").apply(rgb)
}

#[test]
fn adjustments_go_the_way_their_names_say() {
    let with = |adjust| Look {
        adjust,
        ..Look::default()
    };
    let grey = [128; 3];
    let up = |adjust| one_colour(&with(adjust), grey);
    let sum = |v: [i32; 3]| v.iter().sum::<i32>();
    let zero = Adjust::default();
    assert!(
        sum(up(Adjust {
            brightness: 0.5,
            ..zero
        })) > 3 * 150
    );
    assert!(
        sum(up(Adjust {
            brightness: -0.5,
            ..zero
        })) < 3 * 100
    );
    let warm = up(Adjust {
        warmth: 1.0,
        ..zero
    });
    assert!(warm[0] > warm[1] && warm[1] > warm[2], "{warm:?}");
    let green = up(Adjust { tint: -1.0, ..zero });
    assert!(green[1] > green[0] && green[1] > green[2], "{green:?}");
    let mono = one_colour(
        &with(Adjust {
            saturation: -1.0,
            ..zero
        }),
        [200, 60, 90],
    );
    assert!(
        mono[0].abs_diff(mono[1]) <= 1 && mono[1].abs_diff(mono[2]) <= 1,
        "{mono:?}"
    );
    for by in [-1.0, -0.3, 0.4, 1.0] {
        let look = with(Adjust {
            contrast: by,
            highlights: by,
            shadows: -by,
            ..zero
        });
        let ends: Vec<i32> = (0..256).map(|v| one_colour(&look, [v; 3])[1]).collect();
        assert!(
            ends.windows(2).all(|w| w[0] <= w[1]),
            "{by} is not monotonic"
        );
    }
    let half = Look {
        filter: Some("mono".into()),
        strength: 0.0,
        ..Look::default()
    };
    assert!(Grade::of(&half).is_none());
}

#[test]
fn a_green_wall_goes_and_the_person_in_front_of_it_stays() {
    let size = SizePx { w: 320, h: 180 };
    let f = frame(size, |x, y| {
        if x.abs_diff(160) < 60 && y > 40 {
            [200, 150, 120]
        } else {
            [30, 190, 60]
        }
    });
    let bg = image(CANVAS, |_, _| [10, 20, 200, 255]);
    let photo = image(SizePx { w: 64, h: 64 }, |x, _| [x as u8 * 3, 90, 200, 255]);
    let cut = |behind| Finish {
        cut: Some(Cut {
            by: CutBy::Color {
                rgb: [30, 190, 60],
                near: 0.15,
                soft: 0.1,
                spill: 1.0,
            },
            behind,
        }),
        ..Default::default()
    };
    let through = drawn(
        "through",
        &job(
            &bg,
            Some(screen(&f, rect(0, 0, 320, 180), cut(Behind::Nothing))),
        ),
    );
    assert!(
        near(at(&through, 20, 90), [10, 20, 200]),
        "{:?}",
        at(&through, 20, 90)
    );
    assert!(near(at(&through, 160, 120), [200, 150, 120]));
    let colour = drawn(
        "colour",
        &job(
            &bg,
            Some(screen(
                &f,
                rect(0, 0, 320, 180),
                cut(Behind::Color([250, 240, 10])),
            )),
        ),
    );
    assert!(near(at(&colour, 20, 90), [250, 240, 10]));
    assert!(near(at(&colour, 160, 120), [200, 150, 120]));
    let behind = Behind::Picture {
        image: &photo,
        key: 7,
    };
    let pictured = drawn(
        "picture",
        &job(&bg, Some(screen(&f, rect(0, 0, 320, 180), cut(behind)))),
    );
    assert!(at(&pictured, 20, 90)[0] + 80 < at(&pictured, 300, 90)[0]);
}

#[test]
fn a_mask_follows_a_picture_that_is_turned_and_cropped() {
    let size = SizePx { w: 160, h: 90 };
    let f = quarters(size);
    let mask = Mask {
        size: SizePx { w: 32, h: 18 },
        stride: 40,
        data: (0..18)
            .flat_map(|y| (0..40).map(move |x| if x < 16 && y < 9 { 255 } else { 0 }))
            .collect(),
    };
    let bg = black();
    for quarters in 0..4 {
        for flip in [false, true] {
            let turn = Turn { quarters, flip };
            let SizePx { w, h } = turn.size(size);
            let finish = Finish {
                turn,
                cut: Some(Cut {
                    by: CutBy::Mask(&mask),
                    behind: Behind::Color([90, 90, 90]),
                }),
                ..Default::default()
            };
            let d = drawn(
                "mask",
                &job(&bg, Some(screen(&f, rect(0, 0, w, h), finish))),
            );
            for (x, y) in [(40, 30), (280, 30), (280, 150), (40, 150)] {
                let red = turn.point(PointF { x: 0.25, y: 0.25 });
                let here = ((red.x > 0.5) == (x > 160)) && ((red.y > 0.5) == (y > 90));
                let want = if here { RED } else { [90, 90, 90] };
                assert!(
                    near(at(&d, x, y), want),
                    "{turn:?} at {x},{y}: {:?}",
                    at(&d, x, y)
                );
            }
        }
    }
}

#[test]
fn a_cut_out_camera_shows_the_screen_behind_it() {
    let f = quarters(SizePx { w: 160, h: 90 });
    let mask = Mask {
        size: SizePx { w: 2, h: 1 },
        stride: 2,
        data: vec![255, 0],
    };
    let blurred = image(SizePx { w: 4, h: 4 }, |x, _| [x as u8 * 60, 0, 0, 255]);
    let bg = image(CANVAS, |_, _| [10, 20, 200, 255]);
    let camera = |behind| CameraLayer {
        frame: &f,
        src: rect(0, 0, 160, 90),
        dst: rect(80, 45, 160, 90),
        radius_px: 45,
        mirror: true,
        border: Some((3, [255, 255, 255])),
        shadow: 200,
        finish: Finish {
            cut: Some(Cut {
                by: CutBy::Mask(&mask),
                behind,
            }),
            ..Default::default()
        },
    };
    let mut j = job(&bg, None);
    j.camera = Some(camera(Behind::Nothing));
    let d = drawn("cut camera", &j);
    assert!(
        near(at(&d, 100, 90), [10, 20, 200]),
        "{:?}",
        at(&d, 100, 90)
    );
    assert!(near(at(&d, 215, 70), RED), "{:?}", at(&d, 215, 70));
    assert!(near(at(&d, 160, 43), [10, 20, 200]), "no border, no shadow");
    j.camera = Some(camera(Behind::Frame(&blurred)));
    drawn("blurred camera", &j);
}

#[test]
fn a_moving_picture_is_placed_like_a_still_one() {
    let size = SizePx { w: 160, h: 90 };
    let f = quarters(size);
    let still = image(size, |x, y| {
        let c = match (x < 80, y < 45) {
            (true, true) => RED,
            (false, true) => GREEN,
            (false, false) => BLUE,
            (true, false) => WHITE,
        };
        [c[0], c[1], c[2], 255]
    });
    let bg = black();
    let to_canvas = [0.9, 0.5, -0.5, 0.9, 110.0, 20.0];
    let place = |pixels| {
        [TextLayer {
            pixels,
            key: 3,
            to_canvas,
            opacity: 0.8,
            clip: None,
        }]
    };
    let film = |finish| {
        Pixels::Film(Box::new(Film {
            frame: &f,
            src: rect(0, 0, 160, 90),
            finish,
        }))
    };
    let (a, b) = (place(film(Finish::default())), place(Pixels::Image(&still)));
    let mut j = job(&bg, None);
    j.text = &a;
    let moving = drawn("film", &j);
    j.text = &b;
    let fixed = drawn("still", &j);
    let off = moving
        .iter()
        .zip(&fixed)
        .filter(|(a, b)| a.abs_diff(**b) > 24)
        .count();
    assert!(off < moving.len() / 100, "{off} of {}", moving.len());

    let rounded = place(film(Finish {
        radius_px: 40.0,
        ..Default::default()
    }));
    j.text = &rounded;
    let r = drawn("rounded film", &j);
    assert!(
        near(at(&r, 113, 25), [0; 3]),
        "the corner is gone: {:?}",
        at(&r, 113, 25)
    );
    assert!(!near(at(&fixed, 113, 25), [0; 3]));

    let big = textured(SizePx { w: 1920, h: 1080 });
    let small = [TextLayer {
        pixels: Pixels::Film(Box::new(Film {
            frame: &big,
            src: rect(11, 7, 1901, 1069),
            finish: Finish::default(),
        })),
        key: 0,
        to_canvas: [0.1, 0.02, -0.02, 0.1, 60.0, 20.0],
        opacity: 1.0,
        clip: None,
    }];
    j.text = &small;
    drawn("a large film drawn small", &j);
    let two = [small[0].clone(), rounded[0].clone()];
    j.text = &two;
    drawn("two films", &j);
}
