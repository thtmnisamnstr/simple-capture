//! CPU reference renderer, the golden for GPU tests. Same stages and integer maths as the
//! shaders in `gpu.rs`.

use sc_core::image::RgbaImage;
use sc_geometry::SizePx;
use sc_platform::{Error, Nv12View, Result};

use crate::finish::{Finish, FinishPlan};
use crate::maths::{self, CameraPlan, ScreenPlan};
use crate::{CameraLayer, Film, FrameJob, OutputFormat, Pixels, RenderedFrame};

pub fn render_cpu(job: &FrameJob, out: OutputFormat) -> Result<RenderedFrame> {
    let canvas = job.canvas;
    check_job(job, out)?;
    let mut rgba = draw_job(job)?;
    if let Some(mix) = &job.mix {
        let from = draw_job(&mix.from)?;
        rgba = blend(
            &from,
            &rgba,
            canvas,
            maths::plan_mix(canvas, mix.kind, mix.amount),
        );
        if let Some(layer) = &mix.camera {
            draw_camera_layer(&mut rgba, canvas, layer)?;
        }
        draw_layers(&mut rgba, canvas, mix.over)?;
    }
    let data = match out {
        OutputFormat::Rgba8 => rgba,
        OutputFormat::I420Bt709Limited => rgba_to_i420(&rgba, canvas),
    };
    Ok(RenderedFrame {
        size: canvas,
        format: out,
        data,
    })
}

fn draw_job(job: &FrameJob) -> Result<Vec<u8>> {
    let canvas = job.canvas;
    let mut rgba = pack_background(job.background, canvas);
    if let Some(layer) = &job.screen {
        let mut result = Ok(());
        layer.frame.0.with_nv12(&mut |view| {
            result = draw_screen(&mut rgba, canvas, layer, &view);
        })?;
        result?;
    }
    draw_layers(&mut rgba, canvas, job.pointer.as_slice())?;
    if let Some(layer) = &job.camera {
        draw_camera_layer(&mut rgba, canvas, layer)?;
    }
    draw_layers(&mut rgba, canvas, job.text)?;
    Ok(rgba)
}

fn draw_camera_layer(rgba: &mut [u8], canvas: SizePx, layer: &CameraLayer<'_>) -> Result<()> {
    let mut result = Ok(());
    layer.frame.0.with_nv12(&mut |view| {
        result = draw_camera(rgba, canvas, layer, &view);
    })?;
    result
}

fn draw_layers(rgba: &mut [u8], canvas: SizePx, layers: &[crate::TextLayer<'_>]) -> Result<()> {
    for layer in layers {
        match &layer.pixels {
            Pixels::Image(image) => {
                if let Some(plan) = maths::plan_text(canvas, layer, image.size, layer.to_canvas) {
                    draw_text(rgba, canvas, image, &plan);
                }
            }
            Pixels::Film(film) => {
                let mut result = Ok(());
                film.frame.0.with_nv12(&mut |view| {
                    result = draw_film(rgba, canvas, layer, film, &view);
                })?;
                result?;
            }
        }
    }
    Ok(())
}

fn draw_film(
    rgba: &mut [u8],
    canvas: SizePx,
    layer: &crate::TextLayer<'_>,
    film: &Film<'_>,
    view: &Nv12View<'_>,
) -> Result<()> {
    check_view(view)?;
    let film_plan = maths::plan_film(film, layer.to_canvas, view.size, view.full_range)?;
    let Some((plan, to_canvas)) = film_plan else {
        return Ok(());
    };
    let size = SizePx {
        w: plan.p[0] as u32,
        h: plan.p[1] as u32,
    };
    let Some(text) = maths::plan_text(canvas, layer, size, to_canvas) else {
        return Ok(());
    };
    let pre = finished(&plan, prefilter(&plan, view), &film.finish, view.size);
    let image = RgbaImage {
        size,
        stride: size.w as usize * 4,
        data: pre.into_flattened(),
    };
    draw_text(rgba, canvas, &image, &text);
    Ok(())
}

fn finished(
    plan: &ScreenPlan,
    pre: Vec<[u8; 4]>,
    finish: &Finish<'_>,
    frame: SizePx,
) -> Vec<[u8; 4]> {
    match FinishPlan::new(finish, plan, frame) {
        Some(f) => f.run(&pre),
        None => pre,
    }
}

fn blend(from: &[u8], to: &[u8], canvas: SizePx, [kind, n]: [i32; 2]) -> Vec<u8> {
    let (w, h) = (canvas.w as i32, canvas.h as i32);
    let mut out = Vec::with_capacity(to.len());
    let at = |v: &[u8], x: i32, y: i32| {
        let o = (y * w + x) as usize * 4;
        [v[o], v[o + 1], v[o + 2], v[o + 3]]
    };
    for y in 0..h {
        for x in 0..w {
            let v = match kind {
                0 => {
                    let (a, b) = (at(from, x, y), at(to, x, y));
                    std::array::from_fn(|i| maths::mix256(b[i].into(), a[i].into(), n) as u8)
                }
                1 if x < w - n => at(from, x + n, y),
                1 => at(to, x - (w - n), y),
                2 if y < h - n => at(from, x, y + n),
                2 => at(to, x, y - (h - n)),
                _ if x < n => at(to, x, y),
                _ => at(from, x, y),
            };
            out.extend_from_slice(&v);
        }
    }
    out
}

pub(crate) fn check_job(job: &FrameJob, out: OutputFormat) -> Result<()> {
    let canvas = job.canvas;
    if let Some(mix) = &job.mix {
        if mix.from.canvas != canvas || mix.from.mix.is_some() {
            return Err(Error::Other(
                "sc_render: a mix needs two plain pictures of one size".into(),
            ));
        }
        check_job(&mix.from, out)?;
    }
    maths::check_size("canvas", canvas)?;
    if out == OutputFormat::I420Bt709Limited
        && (!canvas.w.is_multiple_of(2) || !canvas.h.is_multiple_of(2))
    {
        return Err(Error::Other(format!(
            "sc_render: I420 output needs an even canvas, got {}x{}",
            canvas.w, canvas.h
        )));
    }
    let bg = job.background;
    let row = canvas.w as usize * 4;
    if bg.size != canvas
        || bg.stride < row
        || bg.data.len() < bg.stride * (canvas.h as usize - 1) + row
    {
        return Err(Error::Other(format!(
            "sc_render: background {}x{} (stride {}, {} bytes) does not cover canvas {}x{}",
            bg.size.w,
            bg.size.h,
            bg.stride,
            bg.data.len(),
            canvas.w,
            canvas.h
        )));
    }
    Ok(())
}

pub(crate) fn check_view(view: &Nv12View<'_>) -> Result<()> {
    let (w, h) = (view.size.w as usize, view.size.h as usize);
    let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
    let y_ok = view.y_stride >= w && view.y.len() >= view.y_stride * (h - 1) + w;
    let uv_ok = view.uv_stride >= 2 * cw && view.uv.len() >= view.uv_stride * (ch - 1) + 2 * cw;
    if !(y_ok && uv_ok) {
        return Err(Error::Other(format!(
            "sc_render: NV12 view {w}x{h} has short planes (y {} bytes, stride {}; uv {} bytes, stride {})",
            view.y.len(),
            view.y_stride,
            view.uv.len(),
            view.uv_stride
        )));
    }
    Ok(())
}

fn pack_background(bg: &RgbaImage, canvas: SizePx) -> Vec<u8> {
    let row = canvas.w as usize * 4;
    let mut out = Vec::with_capacity(row * canvas.h as usize);
    for y in 0..canvas.h as usize {
        out.extend_from_slice(&bg.data[y * bg.stride..y * bg.stride + row]);
    }
    out
}

fn draw_screen(
    rgba: &mut [u8],
    canvas: SizePx,
    layer: &crate::ScreenLayer<'_>,
    view: &Nv12View<'_>,
) -> Result<()> {
    maths::check_size("frame", view.size)?;
    check_view(view)?;
    let Some(plan) = maths::plan_screen(
        canvas,
        view.size,
        layer.finish.turn,
        view.full_range,
        layer.src,
        layer.dst,
        layer.style.view,
    )?
    else {
        return Ok(());
    };
    let pre = prefilter(&plan, view);
    let pre = redact(&plan, pre, &maths::redact_rects(plan.p, layer.redact));
    let pre = finished(&plan, pre, &layer.finish, view.size);
    match maths::plan_framed(canvas, &plan, layer) {
        Some(framed) => composite_camera(rgba, canvas, &framed, &pre),
        None => composite(rgba, canvas, &plan, &pre),
    }
    Ok(())
}

fn redact(plan: &ScreenPlan, pre: Vec<[u8; 4]>, rects: &[maths::RedactRect]) -> Vec<[u8; 4]> {
    if rects.is_empty() {
        return pre;
    }
    let pw = plan.p[0];
    let mut out = pre.clone();
    for rr in rects {
        let [x0, y0, x1, y1] = rr.r;
        for y in y0..y1 {
            for x in x0..x1 {
                if let Some(v) = maths::redact_texel(&pre, pw, x, y, rects) {
                    out[(y * pw + x) as usize] = v;
                }
            }
        }
    }
    out
}

/// k×k box average of the converted source, one opaque colour per prefiltered texel.
fn prefilter(plan: &ScreenPlan, view: &Nv12View<'_>) -> Vec<[u8; 4]> {
    let c = maths::coeffs(plan.full_range);
    let [sx, sy, sw, sh] = plan.src;
    let [kx, ky] = plan.k;
    let [pw, ph] = plan.p;
    let [ax, bx, ox, ay, by, oy] = plan.turn;
    let mut row_rgb = vec![[0i32; 3]; sw as usize];
    let mut sums = vec![[0i32; 3]; pw as usize];
    let mut out = Vec::with_capacity((pw * ph) as usize);
    for j in 0..ph {
        let y0 = j * ky;
        let y1 = (y0 + ky).min(sh);
        sums.iter_mut().for_each(|s| *s = [0; 3]);
        for yy in y0..y1 {
            let ty = sy + yy;
            for (x, px) in row_rgb.iter_mut().enumerate() {
                let tx = sx + x as i32;
                let fx = (ax * tx + bx * ty + ox) as usize;
                let fy = (ay * tx + by * ty + oy) as usize;
                let ci = (fy >> 1) * view.uv_stride + (fx >> 1) * 2;
                *px = maths::yuv_to_rgb(
                    &c,
                    i32::from(view.y[fy * view.y_stride + fx]),
                    i32::from(view.uv[ci]),
                    i32::from(view.uv[ci + 1]),
                );
            }
            for (i, s) in sums.iter_mut().enumerate() {
                let x0 = i as i32 * kx;
                let x1 = (x0 + kx).min(sw);
                for px in &row_rgb[x0 as usize..x1 as usize] {
                    s[0] += px[0];
                    s[1] += px[1];
                    s[2] += px[2];
                }
            }
        }
        for (i, s) in sums.iter().enumerate() {
            let x0 = i as i32 * kx;
            let n = ((x0 + kx).min(sw) - x0) * (y1 - y0);
            out.push([
                ((s[0] + n / 2) / n) as u8,
                ((s[1] + n / 2) / n) as u8,
                ((s[2] + n / 2) / n) as u8,
                255,
            ]);
        }
    }
    out
}

fn composite(rgba: &mut [u8], canvas: SizePx, plan: &ScreenPlan, pre: &[[u8; 4]]) {
    let [dx, dy, _, _] = plan.dst;
    let [cx0, cy0, cx1, cy1] = plan.clip;
    let xs: Vec<_> = (cx0..cx1).map(|x| plan.taps(0, x - dx)).collect();
    for y in cy0..cy1 {
        let ys = plan.taps(1, y - dy);
        let row = (y as usize * canvas.w as usize + cx0 as usize) * 4;
        for (i, x) in xs.iter().enumerate() {
            let v = plan.sample(pre, x, &ys);
            let o = row + i * 4;
            for ch in 0..3 {
                rgba[o + ch] = v[ch] as u8;
            }
            rgba[o + 3] = 255;
        }
    }
}

fn draw_camera(
    rgba: &mut [u8],
    canvas: SizePx,
    layer: &CameraLayer<'_>,
    view: &Nv12View<'_>,
) -> Result<()> {
    maths::check_size("camera frame", view.size)?;
    check_view(view)?;
    let planned = maths::plan_camera(canvas, view.size, view.full_range, layer.src, layer)?;
    let Some(plan) = planned else {
        return Ok(());
    };
    let pre = prefilter(&plan.sample, view);
    let pre = finished(&plan.sample, pre, &layer.finish, view.size);
    composite_camera(rgba, canvas, &plan, &pre);
    Ok(())
}

fn composite_camera(rgba: &mut [u8], canvas: SizePx, plan: &CameraPlan, pre: &[[u8; 4]]) {
    let s = &plan.sample;
    let [dx, dy, dw, dh] = s.dst;
    let [x0, y0, x1, y1] = plan.region;
    let (hw, hh) = (dw as f32 * 0.5, dh as f32 * 0.5);
    let (cx, cy) = (dx as f32 + hw, dy as f32 + hh);
    for y in y0..y1 {
        let py = y as f32 + 0.5 - cy;
        for x in x0..x1 {
            let px = x as f32 + 0.5 - cx;
            let o = (y as usize * canvas.w as usize + x as usize) * 4;
            let mut c = [
                i32::from(rgba[o]),
                i32::from(rgba[o + 1]),
                i32::from(rgba[o + 2]),
                i32::from(rgba[o + 3]),
            ];
            if plan.shadow > 0 {
                let ds = maths::sdf_rrect(px, py - plan.shadow_dy as f32, hw, hh, plan.radius);
                let sa = maths::shadow_alpha(ds, plan.shadow_blur, plan.shadow);
                for v in &mut c[..3] {
                    *v = maths::mix256(0, *v, sa);
                }
                c[3] = maths::mix256(255, c[3], sa);
            }
            let d = maths::sdf_rrect(px, py, hw, hh, plan.radius);
            let cov = maths::coverage(d);
            if cov > 0 {
                let rx = if plan.mirror {
                    dw - 1 - (x - dx)
                } else {
                    x - dx
                };
                let shown = s.sample(pre, &s.taps(0, rx), &s.taps(1, y - dy));
                let shown = maths::over(shown, c);
                let inner = plan.border_rgb.map(|_| maths::coverage(d + plan.border_px));
                for ch in 0..3 {
                    let mut v = shown[ch].min(255);
                    if let (Some(b), Some(ci)) = (plan.border_rgb, inner) {
                        v = maths::mix256(v, b[ch], ci);
                    }
                    c[ch] = maths::mix256(v, c[ch], cov);
                }
                c[3] = maths::mix256(shown[3].min(255), c[3], cov);
            }
            for ch in 0..4 {
                rgba[o + ch] = c[ch] as u8;
            }
        }
    }
}

fn draw_text(rgba: &mut [u8], canvas: SizePx, img: &RgbaImage, plan: &maths::TextPlan) {
    let [w, h] = plan.size;
    let texel = |x: i32, y: i32| -> [i32; 4] {
        if x < 0 || y < 0 || x >= w || y >= h {
            return [0; 4];
        }
        let o = y as usize * img.stride + x as usize * 4;
        [
            i32::from(img.data[o]),
            i32::from(img.data[o + 1]),
            i32::from(img.data[o + 2]),
            i32::from(img.data[o + 3]),
        ]
    };
    let [x0, y0, x1, y1] = plan.region;
    for y in y0..y1 {
        for x in x0..x1 {
            let (tx, ty, wx, wy) = maths::text_sample(&plan.inv, x, y);
            let (p00, p10, p01, p11) = (
                texel(tx, ty),
                texel(tx + 1, ty),
                texel(tx, ty + 1),
                texel(tx + 1, ty + 1),
            );
            let mut s = [0; 4];
            for ch in 0..4 {
                let v = maths::bilerp(p00[ch], p10[ch], p01[ch], p11[ch], wx, wy);
                s[ch] = (v * plan.op256 + 128) >> 8;
            }
            if s[3] == 0 && s[0] == 0 && s[1] == 0 && s[2] == 0 {
                continue;
            }
            let o = (y as usize * canvas.w as usize + x as usize) * 4;
            let d = [
                i32::from(rgba[o]),
                i32::from(rgba[o + 1]),
                i32::from(rgba[o + 2]),
                i32::from(rgba[o + 3]),
            ];
            let c = maths::over(s, d);
            for ch in 0..4 {
                rgba[o + ch] = c[ch].clamp(0, 255) as u8;
            }
        }
    }
}

/// Y plane, then U, then V; chroma from 2×2 block sums.
pub(crate) fn rgba_to_i420(rgba: &[u8], canvas: SizePx) -> Vec<u8> {
    let (w, h) = (canvas.w as usize, canvas.h as usize);
    let (cw, ch) = (w / 2, h / 2);
    let mut out = vec![0u8; w * h + 2 * cw * ch];
    let (yp, rest) = out.split_at_mut(w * h);
    let (up, vp) = rest.split_at_mut(cw * ch);
    for (i, px) in rgba.as_chunks::<4>().0.iter().enumerate() {
        yp[i] = maths::rgb_to_y(i32::from(px[0]), i32::from(px[1]), i32::from(px[2])) as u8;
    }
    for cy in 0..ch {
        for cx in 0..cw {
            let mut s = [0i32; 3];
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let o = ((2 * cy + dy) * w + 2 * cx + dx) * 4;
                for c in 0..3 {
                    s[c] += i32::from(rgba[o + c]);
                }
            }
            let (u, v) = maths::rgb4_to_uv(s[0], s[1], s[2]);
            up[cy * cw + cx] = u as u8;
            vp[cy * cw + cx] = v as u8;
        }
    }
    out
}
